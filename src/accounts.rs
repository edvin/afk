//! Several logins on one machine. An account is a folder, ~/.claude-accounts/<name> or ~/.codex-accounts/<name>, that the
//! agent is started with: its login and what belongs to that are the account's own, everything else in it is a link to
//! the machine's usual folder, so conversations, settings and skills are the same whichever account an agent is on.
//! "default" is the usual folder itself.

use crate::{agents, spec::*, sys};
use serde::Serialize;
use serde_json::Value;
use std::{fs, io::{IsTerminal, Read, Write}, path::{Path, PathBuf}, process::{Command, Stdio}, time::{Duration, Instant}};

pub const KINDS: [&str; 2] = ["claude", "codex"];

#[derive(Serialize, Clone, Debug, Default)]
pub struct Account {
    pub kind: String,
    pub name: String,
    /// Asked yet, and whether it's signed in.
    pub known: bool,
    pub signed_in: bool,
    pub email: String,
    pub plan: String,
    pub usage: Vec<Window>,
    pub note: String,
}

/// How much of an allowance is used, and when it starts over.
#[derive(Serialize, Clone, Debug)]
pub struct Window { pub what: String, pub percent: u8, pub resets: u64 }

fn base(kind: &str) -> PathBuf { home().join(format!(".{kind}-accounts")) }
fn main_dir(kind: &str) -> PathBuf { home().join(format!(".{kind}")) }
fn dir_of(kind: &str, name: &str) -> PathBuf { if name == "default" { main_dir(kind) } else { base(kind).join(name) } }

/// What stays an account's own: its login, and what's kept for whoever is signed in.
fn own(kind: &str, f: &str) -> bool {
    match kind {
        "claude" => f == ".credentials.json" || f == "api-key" || f == "backups" || [".claude.json", "policy-limits.json", "remote-settings.json", "stats-cache.json"].iter().any(|p| f.starts_with(p)),
        // Its databases are found through CODEX_SQLITE_HOME.
        _ => f.starts_with("auth.") || f.starts_with("app-server-") || f.contains(".sqlite") || f.contains("sqlite-") || ["cache", "models_cache.json", "tmp", ".tmp", "ipc", "version.json", "log", ".sandbox_migration", "installation_id", "shell_snapshots", "tui-thread-reference-capabilities"].contains(&f),
    }
}

/// Links to everything of the usual folder that the account hasn't got yet.
pub fn link(kind: &str, name: &str) -> Res<()> {
    let (main, d) = (main_dir(kind), dir_of(kind, name));
    let e = |p: &Path| { let p = p.display().to_string(); move |e: std::io::Error| format!("{p}: {e}") };
    fs::create_dir_all(&d).map_err(e(&d))?;
    let _ = sys::make_private(&d);
    // Where conversations go must be there to be shared, also when the usual folder is new.
    // Else the first account that's used would have them to itself.
    let (dirs, files): (&[&str], &[(&str, &str)]) = if kind == "claude" {
        (&["projects", "sessions", "session-env", "file-history", "plans", "tasks", "plugins", "skills", "commands", "agents", "paste-cache", "shell-snapshots"], &[("settings.json", "{}\n"), ("history.jsonl", "")])
    } else { (&["sessions", "thread-writer-locks", "skills", "plugins"], &[("config.toml", ""), ("history.jsonl", ""), ("session_index.jsonl", "")]) };
    for d in dirs { let _ = fs::create_dir_all(main.join(d)); }
    for (f, text) in files { if let Ok(mut f) = sys::private(fs::OpenOptions::new().write(true).create_new(true)).open(main.join(f)) { let _ = f.write_all(text.as_bytes()); } }
    for f in fs::read_dir(&main).map_err(e(&main))?.flatten() {
        let n = f.file_name();
        let at = d.join(&n);
        if own(kind, &n.to_string_lossy()) || at.symlink_metadata().is_ok() { continue }
        match sys::link(&main.join(&n), &at) { Err(x) if x.kind() != std::io::ErrorKind::AlreadyExists => return Err(e(&at)(x)), _ => {} }
    }
    // Claude Code's global settings, without who is signed in and what's kept for them.
    let c = d.join(".claude.json");
    if kind == "claude" && !c.exists() {
        let mut v: Value = fs::read_to_string(home().join(".claude.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(serde_json::json!({}));
        if let Some(o) = v.as_object_mut() { o.retain(|k, _| { let k = k.to_lowercase(); !["oauth", "cache", "apikey", "token"].iter().any(|x| k.contains(x)) }) }
        fs::write(&c, serde_json::to_vec_pretty(&v).unwrap()).map_err(e(&c))?;
        let _ = sys::make_private(&c);
    }
    Ok(())
}

/// What an agent's environment needs to be on this account.
pub fn env(kind: &str, name: &str) -> Res<Vec<(String, String)>> {
    if name == "default" { return Ok(vec![]) }
    let d = agents::account_dir(kind, name)?.to_string_lossy().to_string();
    link(kind, name)?;
    Ok(if kind == "claude" { vec![("CLAUDE_CONFIG_DIR".into(), d)] } else { vec![("CODEX_HOME".into(), d), ("CODEX_SQLITE_HOME".into(), main_dir(kind).to_string_lossy().into())] })
}

/// Where a Claude Code session finds its account: a link of its own to the account's folder. Claude Code looks at its login
/// again with every request, so when the link leads to another account it goes on there, whatever it's in the middle of.
/// The folder itself stays the only place its login is in: agents renewing a copy each would sign one another out.
fn way(id: &str) -> PathBuf { home().join(".local/state/afk/on").join(id) }
pub fn unlink(id: &str) { let _ = fs::remove_file(way(id)); }

/// The folder such a link can lead to for this account, if it can: not one with a key or settings of its own, as those
/// are read when it starts.
fn followed(name: &str) -> Option<PathBuf> {
    let d = dir_of("claude", name);
    if !sys::LOGIN_IN_FOLDER || key_file(name).is_some() || !d.join(".credentials.json").is_file() { return None }
    if name != "default" { return (!d.join("settings.json").symlink_metadata().is_ok_and(|m| !m.is_symlink())).then_some(d) }
    // The usual folder has its .claude.json beside it, and Claude Code looks inside when it's told where its folder is.
    let c = d.join(".claude.json");
    if !home().join(".claude.json").is_file() { return None }
    // By its whole path: it's reached by way of another link, from where a shorter one could be taken to lead elsewhere.
    if fs::read_link(&c).is_ok_and(|l| l.is_relative()) { let _ = fs::remove_file(&c); }
    if c.symlink_metadata().is_err() { sys::link(&home().join(".claude.json"), &c).ok()? }
    (sys::real(&c).ok()? == sys::real(&home().join(".claude.json")).ok()?).then_some(d)
}

/// What a session's agent is started with to be on its account.
pub fn start_on(s: &Spec) -> Res<Vec<(String, String)>> {
    let name = s.account.as_deref().unwrap_or("default");
    let e = env(&s.kind, name)?;
    if s.kind == "claude" && !s.env.contains_key("CLAUDE_CONFIG_DIR") {
        if let Some(d) = followed(name) {
            let w = way(&s.id);
            fs::create_dir_all(w.parent().unwrap()).and_then(|_| sys::relink(&d, &w)).map_err(|e| format!("{}: {e}", w.display()))?;
            return Ok(vec![("CLAUDE_CONFIG_DIR".into(), w.to_string_lossy().into())])
        }
    }
    unlink(&s.id);
    Ok(e)
}

/// A running session on another account from its next request on. False: it has to be restarted for that.
pub fn switch(s: &Spec, name: &str) -> Res<bool> {
    let w = way(&s.id);
    if s.kind != "claude" || w.symlink_metadata().is_err() { return Ok(false) }
    // One that was started with a key in its environment goes on using that, whatever its login is.
    if (s.account.is_none() || name == "default") && agents::KEYS.iter().any(|k| s.env.contains_key(*k)) { return Ok(false) }
    let Some(d) = followed(name) else { return Ok(false) };
    sys::relink(&d, &w).map(|_| true).map_err(|e| format!("{}: {e}", w.display()))
}

/// The one with the most left, of those that say how much is used.
pub fn most_left<'a>(kind: &str, but: &str, l: &'a [Account]) -> Option<&'a Account> {
    let full = |a: &Account| a.usage.iter().map(|w| w.percent).max();
    l.iter().filter(|a| a.kind == kind && a.name != but && a.signed_in && full(a).is_some_and(|p| p < 100)).min_by_key(|a| full(a))
}

/// Everyone who runs on an account to another one; who, and how that went.
pub fn move_all(kind: &str, from: &str, to: &str, force: bool) -> Res<Vec<(String, Res<String>)>> {
    if from == to { return Err(format!("They're on {to} already.")) }
    let l: Vec<Status> = crate::client::list()?.into_iter().filter(|s| s.kind == kind && s.account.as_deref().unwrap_or("default") == from && s.pid.is_some()).collect();
    let hs: Vec<_> = l.into_iter().map(|s| { let to = to.to_string(); (s.name, std::thread::spawn(move || move_one(&s.id, &to, force))) }).collect();
    Ok(hs.into_iter().map(|(n, h)| (n, h.join().unwrap_or(Err("failed".into())))).collect())
}

/// One session to another account, and what came of it in words.
pub fn move_one(id: &str, to: &str, force: bool) -> Res<String> {
    let r = crate::client::ask(id, serde_json::json!({ "op": "move", "account": to, "force": force }))?;
    Ok(r["said"].as_str().unwrap_or("moved").to_string())
}

/// An account that runs on an API key instead of a login: for Claude Code a file in its folder, which it reads the key
/// from through apiKeyHelper. Codex keeps a key where it keeps its login.
fn key_file(name: &str) -> Option<PathBuf> { Some(dir_of("claude", name).join("api-key")).filter(|p| name != "default" && p.is_file()) }

/// What Claude Code is started with to use the account's key.
pub fn key_args(name: &str) -> Vec<String> {
    key_file(name).map(|p| vec!["--settings".into(), serde_json::json!({ "apiKeyHelper": sys::key_helper(&p, name) }).to_string()]).unwrap_or_default()
}

/// That key, for whoever starts Claude Code with it (`afk account-key`, on Windows).
pub fn key_of(name: &str) -> Res<String> {
    valid_name(name)?;
    key_file(name).and_then(|p| fs::read_to_string(p).ok()).ok_or(format!("{name} has no key"))
}

fn on_key(kind: &str, name: &str) -> bool {
    if kind == "claude" { key_file(name).is_some() } else { let v = json(dir_of(kind, name).join("auth.json")); v["OPENAI_API_KEY"].is_string() && !v["tokens"].is_object() }
}

pub fn names(kind: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(base(kind)).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| valid_name(n).is_ok() && n != "default").collect();
    v.sort();
    v.insert(0, "default".into());
    v
}

fn agent(kind: &str, name: &str, path: &str) -> Res<Command> {
    let bin = agents::find(kind, path).ok_or(format!("{kind} isn't installed on this machine"))?;
    let mut c = sys::command(bin);
    c.env("PATH", path).envs(env(kind, name)?);
    for k in ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "CODEX_SQLITE_HOME"].iter().chain(agents::KEYS.iter().filter(|_| name != "default")) { if !c.get_envs().any(|(x, v)| x == *k && v.is_some()) { c.env_remove(k); } }
    Ok(c)
}

/// What a command says, if it says it in time; never its errors.
fn said(mut c: Command, input: &str, secs: u64) -> Option<(bool, String)> {
    let mut ch = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let _ = ch.stdin.take()?.write_all(input.as_bytes());
    let mut o = ch.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let mut s = String::new(); let _ = o.read_to_string(&mut s); let _ = tx.send(s); });
    let until = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Ok(Some(st)) = ch.try_wait() { return Some((st.success(), rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default())) }
        if Instant::now() > until { let _ = ch.kill(); let _ = ch.wait(); return None }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Whether it's signed in, asked of the agent itself; Claude Code also says as whom.
fn status(kind: &str, name: &str, path: &str) -> Res<(bool, Value)> {
    let mut c = agent(kind, name, path)?;
    if kind == "claude" { c.args(key_args(name)); }
    c.args(if kind == "claude" { ["auth", "status"] } else { ["login", "status"] });
    let (ok, s) = said(c, "", 10).ok_or(format!("{kind} didn't say whether {name} is signed in"))?;
    if kind != "claude" { return Ok((ok, Value::Null)) }
    let v: Value = serde_json::from_str(&s).map_err(|_| format!("{kind} didn't say whether {name} is signed in"))?;
    Ok((v["loggedIn"] == true, v))
}

/// An agent can go on in its conversation on this account: it's signed in there, and has that conversation.
pub fn ready(s: &Spec, name: &str) -> Res<()> {
    let path = s.env.get("PATH").cloned().unwrap_or_default();
    if name != "default" { agents::account_dir(&s.kind, name)?; link(&s.kind, name)?; }
    let mut to = s.clone();
    to.account = Some(name.to_string()).filter(|n| n != "default");
    if agents::transcript(s).is_some() && agents::transcript(&to).is_none() {
        let f = dir_of(&s.kind, name).join(if s.kind == "claude" { "projects" } else { "sessions" });
        return Err(format!("The account {name} keeps its conversations to itself ({} is a folder of its own, not a link), so {} would start over there. It stays where it is.", f.display(), s.name));
    }
    if !status(&s.kind, name, &path)?.0 { return Err(format!("{name} isn't signed in. `afk account login {} {name}` signs it in.", s.kind)) }
    Ok(())
}

/// Asked with the account's own token, over curl's standard input, so it's in no command line. Never refreshed here:
/// that's the agent's.
fn fetch(url: &str, headers: &[String]) -> Option<Value> {
    let mut c = Command::new("curl");
    c.args(["-s", "-m", "8", "-K", "-"]);
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let input = format!("url = \"{}\"\n{}", q(url), headers.iter().map(|h| format!("header = \"{}\"\n", q(h))).collect::<String>());
    serde_json::from_str(&said(c, &input, 10)?.1).ok()
}

fn json(p: PathBuf) -> Value { fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null) }

/// A Claude login: a file, or on a Mac in the Keychain, under a name with a mark of the account's folder.
fn claude_login(name: &str) -> Value {
    let v = json(dir_of("claude", name).join(".credentials.json"));
    if !v.is_null() || !cfg!(target_os = "macos") { return v["claudeAiOauth"].clone() }
    let mut item = "Claude Code-credentials".to_string();
    if name != "default" {
        let mut c = Command::new("/usr/bin/shasum");
        c.args(["-a", "256"]);
        let Some((true, h)) = said(c, &dir_of("claude", name).to_string_lossy(), 3) else { return Value::Null };
        item = format!("{item}-{}", &h[..8.min(h.len())]);
    }
    let mut c = Command::new("/usr/bin/security");
    c.args(["find-generic-password", "-s", &item, "-w"]);
    said(c, "", 5).filter(|x| x.0).and_then(|x| serde_json::from_str::<Value>(&x.1).ok()).map(|v| v["claudeAiOauth"].clone()).unwrap_or(Value::Null)
}

/// Seconds since 1970 of a time like 2026-12-29T22:10:00+00:00 or …Z, in UTC.
fn when(s: &str) -> Option<u64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + d - 1 - 719468;
    u64::try_from(days * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?).ok()
}

fn span(secs: u64) -> String { match secs { 604800 => "week".into(), s if s >= 86400 => format!("{} d", s / 86400), s => format!("{} h", s / 3600) } }

/// All about one account.
pub fn info(kind: &str, name: &str, path: &str) -> Account {
    let mut a = Account { kind: kind.into(), name: name.into(), known: true, ..Default::default() };
    match status(kind, name, path) {
        Err(e) => { a.note = e; return a }
        Ok((on, v)) => {
            a.signed_in = on;
            a.email = v["email"].as_str().unwrap_or("").into();
            a.plan = v["subscriptionType"].as_str().unwrap_or("").into();
        }
    }
    if !a.signed_in { return a }
    if on_key(kind, name) { (a.email, a.plan, a.note) = (String::new(), "API key".into(), "paid by use".into()); return a }
    let pc = |v: &Value| v.as_f64().map(|p| p.round().clamp(0.0, 100.0) as u8);
    if kind == "claude" {
        let l = claude_login(name);
        let Some(t) = l["accessToken"].as_str() else { return a };
        if l["expiresAt"].as_u64().unwrap_or(0) < now() * 1000 + 30_000 { a.note = "its use shows once an agent has run on it again".into(); return a }
        let u = fetch("https://api.anthropic.com/api/oauth/usage", &[format!("Authorization: Bearer {t}"), "anthropic-beta: oauth-2025-04-20".into()]).unwrap_or(Value::Null);
        for (k, what) in [("five_hour", "5 h"), ("seven_day", "week"), ("seven_day_opus", "Opus week")] {
            if let Some(p) = pc(&u[k]["utilization"]) { a.usage.push(Window { what: what.into(), percent: p, resets: u[k]["resets_at"].as_str().and_then(when).unwrap_or(0) }) }
        }
    } else {
        let v = json(dir_of(kind, name).join("auth.json"));
        let t = &v["tokens"];
        let who: Value = t["id_token"].as_str().and_then(|x| x.split('.').nth(1)).and_then(unbase64).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        a.email = who["email"].as_str().unwrap_or("").into();
        a.plan = who["https://api.openai.com/auth"]["chatgpt_plan_type"].as_str().unwrap_or("").into();
        let (Some(k), Some(id)) = (t["access_token"].as_str(), t["account_id"].as_str()) else { return a };
        let u = fetch("https://chatgpt.com/backend-api/wham/usage", &[format!("Authorization: Bearer {k}"), format!("chatgpt-account-id: {id}")]).unwrap_or(Value::Null);
        for w in ["primary_window", "secondary_window"].map(|w| &u["rate_limit"][w]) {
            if let Some(p) = pc(&w["used_percent"]) { a.usage.push(Window { what: span(w["limit_window_seconds"].as_u64().unwrap_or(0)), percent: p, resets: w["reset_at"].as_u64().unwrap_or(0) }) }
        }
        if a.usage.is_empty() { a.note = "its use shows once an agent has run on it again".into() }
    }
    a
}

fn unbase64(s: &str) -> Option<Vec<u8>> {
    let (mut o, mut n, mut bits) = (vec![], 0u32, 0);
    for c in s.bytes().filter(|c| *c != b'=') {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'-' | b'+' => 62, b'_' | b'/' => 63, _ => return None };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; o.push((n >> bits) as u8); n &= (1 << bits) - 1 }
    }
    Some(o)
}

/// The accounts of these kinds, known only by name; then `info` tells the rest.
pub fn list(kinds: &[&str]) -> Vec<Account> {
    let path = environment()["PATH"].clone();
    kinds.iter().filter(|k| agents::find(k, &path).is_some()).flat_map(|k| names(k).into_iter().map(|n| Account { kind: k.to_string(), name: n, ..Default::default() })).collect()
}
pub fn full(l: Vec<Account>) -> Vec<Account> {
    let path = environment()["PATH"].clone();
    let hs: Vec<_> = l.into_iter().map(|a| { let p = path.clone(); std::thread::spawn(move || info(&a.kind, &a.name, &p)) }).collect();
    hs.into_iter().filter_map(|h| h.join().ok()).collect()
}

fn name_ok(name: &str) -> Res<()> {
    if name.is_empty() || name.len() > 40 || name.starts_with('-') || name == "default" || !name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') { return Err("An account's name has lowercase letters, digits and -.".into()) }
    Ok(())
}

/// A name for an account that wasn't given one.
fn a_name(kind: &str) -> String { let n = names(kind); (2..).map(|i| format!("account-{i}")).find(|x| !n.contains(x) && dir_of(kind, x).symlink_metadata().is_err()).unwrap() }

/// A session that signs an account in, a new one (named here when it isn't: "") or one that's here; it's gone when
/// that's done. `far`: whoever signs in isn't at this machine, so its own browser is of no use.
pub fn sign_in(kind: &str, name: &str, key: bool, far: bool) -> Res<Spec> {
    if !KINDS.contains(&kind) { return Err("Claude's or Codex's?".into()) }
    let given = if name.is_empty() { a_name(kind) } else { name.to_string() };
    let name = given.as_str();
    let new = !names(kind).iter().any(|n| n == name);
    if new { name_ok(name)? }
    let me = sys::me().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "afk".into());
    let called = free_name(&format!("sign-in-{}", name.chars().take(28).collect::<String>()), "-", 1)?;
    let mut args = vec![me, "account".into(), if new { "add" } else { "login" }.into(), kind.into(), name.into(), "--wait".into()];
    if key { args.push("--key".into()) }
    if far { args.push("--far".into()) }
    crate::client::new(crate::client::New { name: Some(called), kind: "command".into(), cwd: Some("~".into()), autoremove: true, args, ..Default::default() })
}

/// A sign-in under way: what's to be done for it, or how it went.
#[derive(Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub struct SignIn {
    /// Its session, to open it or to call it off (by removing it).
    pub id: String,
    pub kind: String,
    pub account: String,
    /// starting, open (go to the link), checking, done, failed
    pub state: String,
    pub link: String,
    /// To type in at the link.
    pub code: String,
    /// The page gives a code to bring back.
    pub asks: bool,
    pub email: String,
    pub plan: String,
    /// Another account here that is the same person's.
    #[serde(default)]
    pub same: String,
    /// What went wrong.
    pub said: String,
}

const CLOSES: &str = "Enter closes this.";

/// What the agent's own sign-in shows.
fn read_sign_in(text: &str, i: &mut SignIn) {
    let ls: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if let Some(n) = ls.iter().rposition(|l| *l == CLOSES) {
        i.state = "failed".into();
        // From where it was asked for the code on: what came of it.
        let from = ls[..n].iter().rposition(|l| l.starts_with("Paste code here") || l.contains("https://")).map_or(0, |p| p + 1);
        let said: Vec<&str> = ls[from..n].iter().copied().filter(|l| !l.ends_with('…')).collect();
        i.said = said[said.len().saturating_sub(3)..].iter().map(|l| if l.ends_with(['.', '!', '?', ':']) { l.to_string() } else { format!("{l}.") }).collect::<Vec<_>>().join(" ");
        return;
    }
    let link = ls.iter().rev().find_map(|l| l.find("https://").map(|p| l[p..].split_whitespace().next().unwrap_or("").to_string())).unwrap_or_default();
    // Only to the makers of the two; nothing else on screen is passed on as a place to sign in.
    let host = link[8.min(link.len())..].split(['/', '?', ':', '#']).next().unwrap_or("").to_string();
    if !["claude.ai", "claude.com", "anthropic.com", "openai.com", "chatgpt.com"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) { return }
    i.link = link;
    if i.kind == "codex" {
        i.code = ls.iter().find(|l| l.len() >= 7 && l.len() <= 14 && l.contains('-') && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-')).map(|l| l.to_string()).unwrap_or_default();
        i.state = "open".into();
    } else if let Some(l) = ls.iter().rev().find(|l| l.starts_with("Paste code here")) {
        i.asks = true;
        i.state = if l.split_once('>').is_some_and(|x| !x.1.trim().is_empty()) { "checking" } else { "open" }.into();
    }
}

/// How a sign-in is getting on.
pub fn signing_in(id: &str) -> Res<SignIn> {
    let over = || fs::read_to_string(signed_path(id).ok()?).ok().and_then(|s| serde_json::from_str::<SignIn>(&s).ok());
    if !id.bytes().all(|c| c.is_ascii_hexdigit()) { return Err("Not a sign-in.".into()) }
    if let Some(i) = over() { return Ok(i) }
    let gone = || over().unwrap_or(SignIn { id: id.into(), state: "failed".into(), said: "The sign-in was called off.".into(), ..Default::default() });
    let Ok(s) = load(id) else { return Ok(gone()) };
    let at = s.args.iter().position(|a| a == "account").filter(|_| s.args.iter().any(|a| a == "--wait")).ok_or("Not a sign-in.")?;
    let mut i = SignIn { id: s.id.clone(), kind: s.args[at + 2].clone(), account: s.args[at + 3].clone(), state: "starting".into(), ..Default::default() };
    let Ok(v) = crate::client::ask(&s.id, serde_json::json!({ "op": "text", "whole": true })) else { return Ok(gone()) };
    read_sign_in(v["text"].as_str().unwrap_or(""), &mut i);
    if i.state == "failed" { signed(&i); let _ = crate::client::remove(&s.id); }
    Ok(i)
}

fn signed(i: &SignIn) {
    // Those nobody asked about any more.
    for e in run_dir().ok().and_then(|d| fs::read_dir(d).ok()).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "signed")) {
        if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > 3600)) { let _ = fs::remove_file(e.path()); }
    }
    let Ok(p) = signed_path(&i.id) else { return };
    let t = p.with_extension("signing");
    let _ = sys::private(fs::OpenOptions::new().create(true).truncate(true).write(true)).open(&t).and_then(|mut f| f.write_all(&serde_json::to_vec(i).unwrap())).and_then(|_| fs::rename(&t, &p));
}

/// Until there's something to do for it, or it's over.
pub fn signing_in_soon(id: &str, not: &str, secs: u64) -> Res<SignIn> {
    let until = Instant::now() + Duration::from_secs(secs);
    loop {
        let i = signing_in(id)?;
        if (i.state != "starting" && i.state != not) || Instant::now() > until { return Ok(i) }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Called off: its session ended, and a new account it hadn't signed in yet gone with it.
pub fn call_off(id: &str) -> Res<SignIn> {
    let mut i = signing_in(id)?;
    if ["done", "failed"].contains(&i.state.as_str()) { return Ok(i) }
    let new = load(id)?.args.iter().any(|a| a == "add");
    crate::client::remove(id)?;
    // It may just have got there.
    let i = if status(&i.kind, &i.account, &environment()["PATH"]).is_ok_and(|s| s.0) && new { signing_in(id)? } else {
        if new { let _ = drop_dir(&i.kind, &i.account); }
        (i.state, i.said) = ("failed".into(), "The sign-in was called off.".into());
        signed(&i);
        i
    };
    Ok(i)
}

/// The code from the page, typed in.
pub fn give_code(id: &str, code: &str) -> Res<SignIn> {
    let code = code.trim();
    if code.len() < 6 || code.len() > 1000 || !code.bytes().all(|c| c.is_ascii_graphic()) { return Err("That isn't the code: copy it whole from the page.".into()) }
    let i = signing_in(id)?;
    if !i.asks { return Err(if i.said.is_empty() { "It isn't asking for a code.".into() } else { i.said }) }
    if i.state != "open" { return Ok(i) }
    crate::client::ask(id, serde_json::json!({ "op": "send", "text": code, "typed": true, "enter": true }))?;
    signing_in_soon(id, "checking", 1)
}

/// A line typed without showing it.
fn secret(ask: &str) -> Res<String> {
    print!("{ask}");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    let r = sys::unseen(|| std::io::stdin().read_line(&mut s));
    println!();
    r.map_err(|e| e.to_string())?;
    let s = s.trim().to_string();
    if s.len() < 20 || !s.bytes().all(|c| c.is_ascii_graphic()) { return Err("That isn't an API key.".into()) }
    Ok(s)
}

/// A key instead of a login, tried first. It's kept in the account's folder, for this user only.
fn take_key(kind: &str, name: &str) -> Res<()> {
    let k = secret(&format!("The API key for the {} account {name} (it isn't shown): ", title(kind)))?;
    let r = if kind == "claude" { fetch("https://api.anthropic.com/v1/models", &[format!("x-api-key: {k}"), "anthropic-version: 2023-06-01".into()]) } else { fetch("https://api.openai.com/v1/models", &[format!("Authorization: Bearer {k}")]) };
    match r {
        None => println!("It couldn't be tried now; it's kept as it is."),
        Some(v) => if !v["error"].is_null() { return Err(format!("{} doesn't take that key.", if kind == "claude" { "Anthropic" } else { "OpenAI" })) },
    }
    if kind == "claude" {
        let p = dir_of(kind, name).join("api-key");
        return sys::private(fs::OpenOptions::new().create(true).truncate(true).write(true)).open(&p).and_then(|mut f| f.write_all(k.as_bytes())).map_err(|e| format!("{}: {e}", p.display()));
    }
    let mut c = agent(kind, name, &environment()["PATH"])?;
    c.args(["login", "--with-api-key"]);
    said(c, &k, 20).filter(|r| r.0).map(|_| ()).ok_or("Codex didn't take that key.".into())
}

fn login(kind: &str, name: &str, key: bool, far: bool) -> Res<(Account, String)> {
    if !std::io::stdin().is_terminal() { return Err("Signing in needs a terminal.".into()) }
    let path = environment()["PATH"].clone();
    if key || on_key(kind, name) {
        if name == "default" { return Err("The machine's own login stays a login; add an account for the key: afk account add --key <name>".into()) }
        take_key(kind, name)?;
        let a = info(kind, name, &path);
        if !a.signed_in { return Err(format!("{name} isn't signed in.")) }
        println!("\n{name} runs on that key.");
        return Ok((a, String::new()));
    }
    let mut c = agent(kind, name, &path)?;
    if kind == "claude" { c.args(["auth", "login"]); } else {
        c.arg("login");
        // Its page answers to this machine: from another one, a code is typed in instead.
        if far || cfg!(target_os = "linux") || std::env::var("SSH_CONNECTION").is_ok() { c.arg("--device-auth"); }
    }
    println!("Signing in the {} account {name}. Your browser may be signed in as someone else: check who it is before you agree.\n", title(kind));
    let ok = c.status().map_err(|e| e.to_string())?.success();
    let mut a = info(kind, name, &path);
    // A slow answer isn't a no.
    for _ in 0..2 { if ok && !a.signed_in { a = info(kind, name, &path) } }
    if !ok || !a.signed_in { return Err(format!("{name} isn't signed in.")) }
    println!("\n{name} is signed in{}{}.", if a.email.is_empty() { String::new() } else { format!(" as {}", a.email) }, if a.plan.is_empty() { String::new() } else { format!(" ({})", a.plan) });
    let same = if a.email.is_empty() { String::new() } else { names(kind).iter().filter(|n| *n != name).map(|n| info(kind, n, &path)).find(|o| o.email == a.email && o.plan == a.plan).map(|o| o.name).unwrap_or_default() };
    if !same.is_empty() { println!("Note: {same} is signed in as the same person.") }
    Ok((a, same))
}

pub fn title(kind: &str) -> &'static str { if kind == "claude" { "Claude" } else { "Codex" } }

/// How it's asked for: as data, on a key, from elsewhere, and by a sign-in's own session.
#[derive(Default)]
pub struct How { pub json: bool, pub key: bool, pub far: bool, pub wait: bool }

pub fn command(mut w: Vec<String>, h: How) -> Res<()> {
    let How { json: as_json, key, far, wait } = h;
    let what = if w.is_empty() { "ls".into() } else { w.remove(0) };
    if ["sign-in", "code", "cancel"].contains(&what.as_str()) {
        let id = w.pop().filter(|_| w.is_empty()).ok_or(format!("afk account {what} <id>"))?;
        let i = if what == "code" { let mut c = String::new(); std::io::stdin().read_line(&mut c).map_err(|e| e.to_string())?; give_code(&id, &c)? } else if what == "cancel" { call_off(&id)? } else { signing_in(&id)? };
        println!("{}", serde_json::to_string_pretty(&i).unwrap());
        return Ok(());
    }
    let kind = if w.first().is_some_and(|k| KINDS.contains(&k.as_str())) && (w.len() > 1 || what == "ls" || what == "add") { w.remove(0) } else { String::new() };
    if what == "ls" {
        let l = full(list(&if kind.is_empty() { KINDS.to_vec() } else { vec![kind.as_str()] }));
        if as_json { println!("{}", serde_json::to_string_pretty(&l).unwrap()); return Ok(()) }
        let mut rows = vec![["ACCOUNT", "OF", "SIGNED IN AS", "PLAN", "USED"].map(String::from)];
        for a in l {
            let used = if a.usage.is_empty() { a.note.clone() } else { a.usage.iter().map(|u| format!("{} {}%{}", u.what, u.percent, left(u))).collect::<Vec<_>>().join(" · ") };
            rows.push([a.name, title(&a.kind).into(), if !a.signed_in { "not signed in".into() } else if a.email.is_empty() { "yes".into() } else { a.email }, a.plan, used]);
        }
        crate::table(&rows);
        return Ok(());
    }
    if what == "add" && w.is_empty() { w.push(a_name(if kind.is_empty() { "claude" } else { &kind })) }
    let name = w.pop().filter(|_| w.is_empty()).ok_or(format!("afk account {what} [claude|codex] <name>"))?;
    let kind = if kind.is_empty() {
        let has: Vec<_> = KINDS.iter().filter(|k| what != "add" && names(k).contains(&name)).collect();
        if has.len() > 1 { return Err(format!("Claude's or Codex's? afk account {what} claude {name}, or codex")) }
        has.first().unwrap_or(&&"claude").to_string()
    } else { kind };
    // Not in this terminal: started, and what to do for it said as data.
    if as_json && matches!(what.as_str(), "add" | "login") {
        if key { return Err("A key is typed in a terminal; leave out --json.".into()) }
        if what == "login" && name != "default" { agents::account_dir(&kind, &name)?; }
        if what == "add" && dir_of(&kind, &name).symlink_metadata().is_ok() { return Err(format!("There's a {} account {name} already.", title(&kind))) }
        println!("{}", serde_json::to_string_pretty(&signing_in_soon(&sign_in(&kind, &name, false, far)?.id, "", 15)?).unwrap());
        return Ok(());
    }
    // For whoever asked for it: this session is gone in a moment.
    let tell = |(a, same): (Account, String)| if wait { if let Ok(id) = std::env::var("AFK_ID") { signed(&SignIn { id, kind: a.kind, account: a.name, state: "done".into(), email: a.email, plan: a.plan, same, ..Default::default() }) } };
    match what.as_str() {
        "add" => {
            name_ok(&name)?;
            let d = dir_of(&kind, &name);
            if d.symlink_metadata().is_ok() { return Err(format!("There's a {} account {name} already. `afk account login {kind} {name}` signs it in again.", title(&kind))) }
            link(&kind, &name)?;
            login(&kind, &name, key, far).map(tell).inspect_err(|_| { let _ = drop_dir(&kind, &name); })
        }
        "login" => { if name != "default" { agents::account_dir(&kind, &name)?; } login(&kind, &name, key, far).map(tell) }
        "rm" => { remove(&kind, &name)?; println!("{name} is signed out and removed. Conversations had on it are still here."); Ok(()) }
        _ => Err("afk account · afk account add, login or rm [claude|codex] <name>".into()),
    }
}

/// Signed out, and its folder gone; not while a session is on it.
pub fn remove(kind: &str, name: &str) -> Res<()> {
    if !KINDS.contains(&kind) { return Err("Claude's or Codex's?".into()) }
    if name == "default" { return Err("That's the machine's own login; sign it out with the agent itself.".into()) }
    agents::account_dir(kind, name)?;
    let on: Vec<String> = specs()?.into_iter().chain(crate::kept::waiting().into_iter().map(|k| k.spec)).filter(|s| s.kind == kind && s.account.as_deref() == Some(name)).map(|s| s.name).collect();
    let on: std::collections::BTreeSet<String> = on.into_iter().collect();
    if !on.is_empty() { return Err(format!("{name} is used by {}. Move or remove them first.", on.into_iter().collect::<Vec<_>>().join(", "))) }
    holds(kind, name)?;
    let mut c = agent(kind, name, &environment()["PATH"])?;
    c.args(if kind == "claude" { &["auth", "logout"][..] } else { &["logout"] });
    let _ = said(c, "", 15);
    drop_dir(kind, name)
}

/// Refused when there's something in its folder that is nowhere else.
fn holds(kind: &str, name: &str) -> Res<()> {
    let d = dir_of(kind, name);
    let v: Vec<String> = fs::read_dir(&d).map_err(|e| e.to_string())?.flatten().filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()) && !sys::one_file(&e.path(), &main_dir(kind).join(e.file_name()))).map(|e| e.file_name().to_string_lossy().to_string()).filter(|f| !own(kind, f) && !["debug", ".DS_Store"].contains(&f.as_str())).collect();
    if v.is_empty() { Ok(()) } else { Err(format!("{} has things of its own: {}. Look there first, and remove the folder by hand.", d.display(), v.join(", "))) }
}

/// The folder with its links, not what they lead to.
fn drop_dir(kind: &str, name: &str) -> Res<()> { holds(kind, name)?; let d = dir_of(kind, name); fs::remove_dir_all(&d).map_err(|e| format!("{}: {e}", d.display())) }

/// Until it starts over, when that matters.
pub fn left(u: &Window) -> String {
    let s = u.resets.saturating_sub(now());
    if u.percent < 80 || s == 0 { String::new() } else if s >= 86400 { format!(" ({} d left)", s / 86400) } else if s >= 3600 { format!(" ({} h left)", s / 3600) } else { format!(" ({} min left)", s / 60 + 1) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sign_ins_are_read() {
        let read = |kind: &str, t: &str| { let mut i = super::SignIn { kind: kind.into(), state: "starting".into(), ..Default::default() }; super::read_sign_in(t, &mut i); i };
        let page = "Opening browser to sign in…\nIf the browser didn't open, visit:\nhttps://claude.ai/oauth/authorize?a=1&b=2\nPaste code here if prompted >";
        let i = read("claude", page);
        assert_eq!((i.state.as_str(), i.link.as_str(), i.asks), ("open", "https://claude.ai/oauth/authorize?a=1&b=2", true));
        assert_eq!(read("claude", &format!("{page} abc#def")).state, "checking");
        let i = read("claude", &format!("{page} abc\nFinishing sign-in…\nLogin failed: bad code\n\nwork isn't signed in.\n\nEnter closes this."));
        assert_eq!((i.state.as_str(), i.said.as_str()), ("failed", "Login failed: bad code. work isn't signed in."));
        let i = read("codex", "1. Open this link in your browser\n   https://auth.openai.com/codex/device\n2. Enter this one-time code (expires in 15 minutes)\n   WNP3-HK3DI\n");
        assert_eq!((i.state.as_str(), i.code.as_str(), i.asks), ("open", "WNP3-HK3DI", false));
        assert_eq!(read("claude", "https://claude.ai.evil.example/x\nPaste code here >").state, "starting");
    }
    #[test]
    fn times_and_text() {
        assert_eq!(super::when("2026-12-29T22:10:00+00:00"), Some(1798582200));
        assert_eq!(super::when("1970-01-01T00:00:01Z"), Some(1));
        assert_eq!(super::unbase64("eyJhIjoxfQ").unwrap(), b"{\"a\":1}");
        assert_eq!((super::span(18000), super::span(604800)), ("5 h".into(), "week".into()));
    }
}
