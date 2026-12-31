//! Accounts that run on an API key instead of a login. The key is in the account's folder, readable by this user only:
//! for Claude Code in a file that it reads through apiKeyHelper, for Codex where that keeps its login. It comes in over a
//! terminal, standard input or a browser, is tried first, and is never said again but for its last four.

use crate::{accounts::*, client, serve, spec::*, sys};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{fs, io::{Read, Write}, path::{Path, PathBuf}};

/// What there is to say of an account's key.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Key {
    /// Its last four.
    pub ends: String,
    /// When it was put in, and when it was last seen to be taken.
    pub added: u64,
    pub worked: u64,
    /// works, refused, credit (an agent was told there's none left), or unknown: it couldn't be tried just now.
    pub state: String,
}

/// Claude Code's; a Codex account has it in its auth.json.
pub fn file(name: &str) -> Option<PathBuf> { Some(dir_of("claude", name).join("api-key")).filter(|p| name != "default" && p.is_file()) }

/// The file an account's key is in, and the key.
fn read(kind: &str, name: &str) -> Option<(PathBuf, String)> {
    if name == "default" { return None }
    if kind == "claude" { let p = file(name)?; let k = fs::read_to_string(&p).ok()?; return Some((p, k.trim().into())) }
    let p = dir_of(kind, name).join("auth.json");
    let v = json_of(p.clone());
    Some((p, v["OPENAI_API_KEY"].as_str()?.to_string())).filter(|_| !v["tokens"].is_object())
}

pub fn on(kind: &str, name: &str) -> bool { read(kind, name).is_some() }

fn time(p: &Path) -> u64 { p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()) }

/// Since when it's on the key it has, if it's on one.
pub fn since(kind: &str, name: &str) -> Option<u64> { read(kind, name).map(|(p, _)| time(&p)) }

/// Its time is when the key was last seen to work.
fn mark(kind: &str, name: &str) -> PathBuf { dir_of(kind, name).join("afk-key-worked") }

fn ends(k: &str) -> String { k.get(k.len().saturating_sub(4)..).unwrap_or("").into() }
fn maker(kind: &str) -> &'static str { if kind == "claude" { "Anthropic" } else { "OpenAI" } }

/// Whether its maker takes it: None when that can't be known now. Asking which models there are costs nothing.
fn taken(kind: &str, key: &str) -> Option<bool> {
    let (code, v) = if kind == "claude" { asked("https://api.anthropic.com/v1/models", &[format!("x-api-key: {key}"), "anthropic-version: 2023-06-01".into()]) } else { asked("https://api.openai.com/v1/models", &[format!("Authorization: Bearer {key}")]) }?;
    judged(code, &v)
}
fn judged(code: u16, v: &Value) -> Option<bool> {
    // A key that's only for some things may not be for this one; it's a good key all the same.
    let narrow = v["error"]["message"].as_str().is_some_and(|m| m.contains("scope") || m.contains("insufficient permission"));
    match code { 200..=299 | 429 => Some(true), 401 | 403 if narrow => Some(true), 401 => Some(false), 403 if v["error"]["type"] == "permission_error" => Some(true), _ => None }
}

/// How the key of an account is doing, and that in words.
pub fn info(kind: &str, name: &str) -> Option<(Key, String)> {
    let (p, k) = read(kind, name)?;
    let m = mark(kind, name);
    let took = taken(kind, &k);
    if took == Some(true) { let _ = fs::write(&m, ""); }
    let mut i = Key { ends: ends(&k), added: time(&p), worked: time(&m), state: match took { Some(true) => "works", Some(false) => "refused", None => "unknown" }.into() };
    let mut note = match took {
        Some(true) => "paid by use".to_string(),
        Some(false) => format!("{} refuses this key: put in a new one", maker(kind)),
        None => format!("it couldn't be tried just now{}", if i.worked > 0 { format!("; it last worked {}", ago(i.worked)) } else { String::new() }),
    };
    // That there's no credit is only said to who asks for an answer.
    if took != Some(false) {
        let who: Vec<String> = mine(kind, name).into_iter().filter(|s| s.trouble == CREDIT).map(|s| s.name).collect();
        if !who.is_empty() { (i.state, note) = ("credit".into(), format!("out of credit, {} was told", who.join(", "))) }
    }
    Some((i, note))
}

pub const CREDIT: &str = "no credit";
pub const REFUSED: &str = "key refused";

fn ago(t: u64) -> String { match now().saturating_sub(t) { s if s < 120 => "a minute ago".into(), s if s < 7200 => format!("{} min ago", s / 60), s if s < 172800 => format!("{} h ago", s / 3600), s => format!("{} d ago", s / 86400) } }

/// Those running on an account.
fn mine(kind: &str, name: &str) -> Vec<Status> { client::list().unwrap_or_default().into_iter().filter(|s| s.kind == kind && s.pid.is_some() && s.account.as_deref().unwrap_or("default") == name).collect() }

/// What came of putting one in.
#[derive(Serialize, Clone, Debug, Default)]
pub struct Put { pub kind: String, pub account: String, pub ends: String, pub said: String }

fn checked(kind: &str, key: &str) -> Res<String> {
    let k = key.trim();
    if k.len() < 20 || k.len() > 400 || !k.bytes().all(|c| c.is_ascii_graphic()) { return Err("That isn't an API key: copy it whole.".into()) }
    // Not sent to the wrong one of the two.
    if kind == "codex" && k.starts_with("sk-ant-") { return Err("That's a key for Claude, and this is a Codex account.".into()) }
    if kind == "claude" && ["sk-proj-", "sk-svcacct-"].iter().any(|p| k.starts_with(p)) { return Err("That's a key for OpenAI, and this is a Claude account.".into()) }
    Ok(k.into())
}

/// A key for a new account (named here when it isn't: ""), or, `again`, another one for one that's here. It's tried before
/// anything is changed, so one that isn't any good leaves all as it was.
pub fn put(kind: &str, name: &str, key: &str, again: bool) -> Res<Put> {
    if !KINDS.contains(&kind) { return Err("Claude's or Codex's?".into()) }
    if name == "default" { return Err("The machine's own login stays a login; add an account for the key: afk account add --key <name>".into()) }
    let name = if name.is_empty() { a_name(kind) } else { name.to_string() };
    let new = !names(kind).contains(&name);
    if new { name_ok(&name)? } else if !again { return Err(format!("There's a {} account {name} already. `afk account login --key {kind} {name}` gives it another key.", title(kind))) }
    let key = checked(kind, key)?;
    let took = taken(kind, &key);
    if took == Some(false) { return Err(format!("{} doesn't accept that key.", maker(kind))) }
    let was = on(kind, &name);
    link(kind, &name)?;
    if let Err(e) = keep(kind, &name, &key) { if new { let _ = drop_dir(kind, &name); } return Err(e) }
    let m = mark(kind, &name);
    if took == Some(true) { let _ = fs::write(&m, ""); } else { let _ = fs::remove_file(&m); }
    let mut said = vec![if took == Some(true) { format!("{} accepts it.", maker(kind)) } else { "It couldn't be tried just now, and is kept as it is.".into() }];
    let twin = names(kind).into_iter().find(|n| *n != name && read(kind, n).is_some_and(|x| x.1 == key));
    if let Some(n) = twin { said.push(format!("The account {n} has the same key.")) }
    // Claude Code reads its key again every few minutes, and as soon as it's refused. Codex does when it starts.
    let l = mine(kind, &name);
    if kind == "claude" && was { if !l.is_empty() { said.push(if l.len() == 1 { format!("{} uses it within a few minutes, without a restart.", l[0].name) } else { format!("The {} agents on it use it within a few minutes, without a restart.", l.len()) }) } }
    else {
        for s in l {
            let r = client::ask(&s.id, json!({ "op": "move", "account": name, "again": true }));
            said.push(match r { Ok(r) if r["again"] == true => format!("{} {}.", s.name, r["said"].as_str().unwrap_or("restarts")), Ok(_) => format!("{} uses it once it's restarted.", s.name), Err(e) => format!("{} still has the old one: {e}", s.name) })
        }
    }
    Ok(Put { kind: kind.into(), account: name, ends: ends(&key), said: said.join(" ") })
}

fn keep(kind: &str, name: &str, key: &str) -> Res<()> {
    let d = dir_of(kind, name);
    // In one step: whoever reads it gets the one or the other, whole.
    let write = |p: PathBuf, b: &[u8]| { let t = d.join("afk-key-new"); sys::private(fs::OpenOptions::new().create(true).truncate(true).write(true)).open(&t).and_then(|mut f| f.write_all(b)).and_then(|_| fs::rename(&t, &p)).map_err(|e| { let _ = fs::remove_file(&t); format!("{}: {e}", p.display()) }) };
    if kind == "claude" { return write(d.join("api-key"), key.as_bytes()) }
    let auth = d.join("auth.json");
    let before = fs::read(&auth).ok();
    let mut c = agent(kind, name, &environment()["PATH"])?;
    c.args(["login", "--with-api-key"]);
    if said(c, key, 20).is_some_and(|r| r.0) && read(kind, name).is_some_and(|x| x.1 == key) { return Ok(()) }
    if let Some(b) = before { write(auth, &b)? }
    Err("Codex didn't accept that key.".into())
}

/// From a terminal, where it isn't shown, or from whatever is piped in.
pub fn typed(kind: &str, name: &str) -> Res<String> {
    use std::io::IsTerminal;
    let mut s = String::new();
    if std::io::stdin().is_terminal() {
        print!("The API key for the {} account{} (it isn't shown): ", title(kind), if name.is_empty() { String::new() } else { format!(" {name}") });
        let _ = std::io::stdout().flush();
        let r = sys::unseen(|| std::io::stdin().read_line(&mut s));
        println!();
        r.map_err(|e| e.to_string())?;
    } else { std::io::stdin().take(4096).read_to_string(&mut s).map_err(|e| e.to_string())?; }
    Ok(s)
}

// ---- links to put one in by ----

/// What such a link is for. It can do nothing else, and nothing about the key that's there can be had by it.
#[derive(Serialize, Deserialize)]
struct Ticket { at: u64, kind: String, account: String, again: bool }
const LASTS: u64 = 15 * 60;

fn tickets() -> Res<PathBuf> { let d = run_dir()?.join("key-tickets"); fs::create_dir_all(&d).map_err(|e| e.to_string())?; Ok(d) }

pub fn ticket(kind: &str, name: &str, again: bool) -> Res<String> {
    if !KINDS.contains(&kind) { return Err("Claude's or Codex's?".into()) }
    if !name.is_empty() && !names(kind).iter().any(|n| n == name) { name_ok(name)? }
    if name == "default" { return Err("The machine's own login stays a login.".into()) }
    if !again && !name.is_empty() && names(kind).iter().any(|n| n == name) { return Err(format!("There's a {} account {name} already.", title(kind))) }
    let at = serve::running(true)?;
    let t = random_hex(24);
    let k = Ticket { at: now(), kind: kind.into(), account: name.into(), again };
    sys::private(fs::OpenOptions::new().create_new(true).write(true)).open(tickets()?.join(&t)).and_then(|mut f| f.write_all(&serde_json::to_vec(&k).unwrap())).map_err(|e| e.to_string())?;
    Ok(format!("{at}/key#{t}"))
}

fn held(p: &Path) -> Option<Ticket> { fs::read(p).ok().and_then(|b| serde_json::from_slice::<Ticket>(&b).ok()).filter(|t| now().saturating_sub(t.at) <= LASTS) }

/// What the page that has such a link asks and does; None when the link is no good (any more).
pub fn by_ticket(b: &Value, put_in: bool) -> Option<Res<Value>> {
    let t = b["ticket"].as_str().filter(|t| t.len() == 48 && t.bytes().all(|c| c.is_ascii_hexdigit()))?;
    let d = tickets().ok()?;
    for e in fs::read_dir(&d).into_iter().flatten().flatten() { if now().saturating_sub(time(&e.path())) > LASTS + 60 { let _ = fs::remove_file(e.path()); } }
    let p = d.join(t);
    let k = held(&p)?;
    if !put_in {
        let here = !k.account.is_empty() && names(&k.kind).contains(&k.account);
        return Some(Ok(json!({ "host": serve::hostname(), "kind": k.kind, "account": k.account, "here": here, "again": k.again, "ends": read(&k.kind, &k.account).map(|x| ends(&x.1)) })))
    }
    // Taken away while it's being used, so it's used once; back again when nothing came of it.
    let busy = d.join(format!("{t}.busy"));
    fs::rename(&p, &busy).ok()?;
    let r = put(&k.kind, &k.account, b["key"].as_str().unwrap_or(""), k.again);
    let _ = if r.is_ok() { fs::remove_file(&busy) } else { fs::rename(&busy, &p) };
    Some(r.map(|r| json!(r)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers() {
        let e = |t: &str, m: &str| json!({ "error": { "type": t, "message": m } });
        for (code, v, is) in [
            (200, json!({ "data": [] }), Some(true)), (401, e("authentication_error", "invalid x-api-key"), Some(false)), (401, e("invalid_request_error", "Incorrect API key provided"), Some(false)),
            (403, e("invalid_request_error", "You have insufficient permissions for this operation. Missing scopes: api.model.read."), Some(true)), (403, e("permission_error", "no"), Some(true)),
            (403, e("request_forbidden", "Country not supported"), None), (429, Value::Null, Some(true)), (529, Value::Null, None), (0, Value::Null, None),
        ] { assert_eq!(judged(code, &v), is, "{code} {v}") }
        assert!(checked("codex", "sk-ant-api03-aaaaaaaaaaaaaaaaaaaa").is_err() && checked("claude", "sk-proj-aaaaaaaaaaaaaaaaaaaaaaa").is_err() && checked("claude", "sk-ant-api03 aaaaaaaaaaaaaaaaaaaa").is_err());
        assert_eq!(checked("claude", " sk-ant-api03-aaaaaaaaaaaaaaaaaaaa\n").unwrap(), "sk-ant-api03-aaaaaaaaaaaaaaaaaaaa");
        assert_eq!((ends("sk-abcd"), ends("ab")), ("abcd".into(), "ab".into()));
    }
}
