//! What afk knows about each agent: how it's started and resumed, which account folder it uses, and where to read which
//! conversation it's in.

use crate::spec::{config, home, uuid, Res, Spec};
use std::{fs, path::{Path, PathBuf}};

pub const KINDS: [&str; 4] = ["claude", "codex", "kimi", "shell"];

pub fn is_agent(kind: &str) -> bool { matches!(kind, "claude" | "codex" | "kimi") }

pub use crate::sys::find;

/// The folder an account keeps its login in; the machine's own login has none.
pub fn account_dir(kind: &str, account: &str) -> Res<PathBuf> {
    crate::spec::valid_name(account)?;
    let base = match kind {
        "claude" => ".claude-accounts",
        "codex" => ".codex-accounts",
        _ => return Err(format!("{kind} has no accounts here")),
    };
    let d = home().join(base).join(account);
    // By just this name: on a Mac and on Windows one with other capitals leads to the same folder.
    let here = fs::read_dir(home().join(base)).is_ok_and(|l| l.flatten().any(|e| e.file_name() == account));
    if here && d.is_dir() { Ok(d) } else { Err(format!("There's no {kind} account named {account} on this machine ({} doesn't exist)", d.display())) }
}

fn claude_dir(s: &Spec) -> PathBuf {
    s.account.as_deref().and_then(|a| account_dir("claude", a).ok()).unwrap_or_else(|| home().join(".claude"))
}

fn codex_dir(s: &Spec) -> PathBuf {
    s.account.as_deref().and_then(|a| account_dir("codex", a).ok()).unwrap_or_else(|| home().join(".codex"))
}

fn claude_has(s: &Spec, id: &str) -> bool {
    fs::read_dir(claude_dir(s).join("projects")).map(|d| d.flatten().any(|e| e.path().join(format!("{id}.jsonl")).is_file())).unwrap_or(false)
}

/// On an account of its own an agent runs on that one, not on a key that happens to be in the environment.
pub const KEYS: &[&str] = &["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "OPENAI_API_KEY", "CODEX_API_KEY"];

/// Whether there's such a conversation here.
pub fn has(kind: &str, account: Option<&str>, id: &str) -> bool {
    let s = Spec { kind: kind.into(), account: account.map(String::from), session: Some(id.into()), ..Default::default() };
    !id.contains(['/', '\\']) && !id.is_empty() && transcript(&s).is_some()
}

/// The command line for this run, and what it adds to the environment. A conversation it already has is resumed.
pub fn command(s: &mut Spec) -> Res<(Vec<String>, Vec<(String, String)>)> {
    let mut env = vec![];
    let mut v: Vec<String> = vec![];
    let mut fresh = true;
    let extra = config()?.args.get(&s.kind).cloned().unwrap_or_default();
    match s.kind.as_str() {
        "claude" => {
            env.extend(crate::accounts::start_on(s)?);
            v.push("claude".into());
            if let Some(a) = &s.account { v.extend(crate::accounts::key_args(a)) }
            v.extend(extra);
            if s.yolo { v.push("--dangerously-skip-permissions".into()) }
            if let Some(m) = &s.model { v.extend(["--model".into(), m.clone()]) }
            // A new conversation gets its id from here, so it can be resumed whatever happens to it.
            match s.session.clone() {
                Some(id) if claude_has(s, &id) => { fresh = false; v.extend(["--resume".into(), id]) }
                _ => { let id = uuid(); s.session = Some(id.clone()); v.extend(["--session-id".into(), id]) }
            }
        }
        "codex" => {
            v.push("codex".into());
            // Its screen and its work in one process: with Codex's daemon the work would run outside this session.
            v.push("--no-daemon".into());
            // Its offer to update itself comes up as a menu in front of the conversation, where the next line typed picks
            // from it. Codex is updated with its package manager.
            v.extend(["-c".into(), "check_for_update_on_startup=false".into()]);
            v.extend(extra);
            if s.yolo { v.push("--dangerously-bypass-approvals-and-sandbox".into()) }
            if let Some(m) = &s.model { v.extend(["--model".into(), m.clone()]) }
            if let Some(id) = &s.session { fresh = false; v.extend(["resume".into(), id.clone()]) }
            if let Some(a) = &s.account { env.extend(crate::accounts::env("codex", a)?) }
        }
        "kimi" => {
            v.push("kimi".into());
            v.extend(extra);
            if s.yolo { v.push("--auto".into()) }
            if let Some(m) = &s.model { v.extend(["--model".into(), m.clone()]) }
        }
        "shell" => return Ok((shell(s), env)),
        _ => return Ok((s.args.clone(), env)),
    }
    v.extend(s.args.iter().cloned());
    if let Some(p) = s.prompt.as_ref().filter(|_| fresh) { v.extend(["--".into(), p.clone()]) }
    let called = |s: &Spec| s.called.clone().unwrap_or_else(|| s.name.clone());
    let parent = s.parent.as_ref().and_then(|p| crate::spec::load(p).ok()).map(|p| called(&p));
    for (k, v) in crate::spec::tools().into_iter().flat_map(|(_, t)| t.set) {
        if v.contains("{parent}") && parent.is_none() { continue }
        env.push((k, v.replace("{parent}", parent.as_deref().unwrap_or("")).replace("{name}", &called(s))));
    }
    Ok((v, env))
}

pub fn shell(s: &Spec) -> Vec<String> { crate::sys::shell(&s.env) }

pub fn can_resume(kind: &str) -> bool { matches!(kind, "claude" | "codex") }

/// The conversation the agent is in now, read from what it keeps: Claude Code's file for its process (it changes with
/// /clear), and the log Codex has open.
pub fn conversation(s: &Spec, pid: i32, pids: &[i32]) -> Option<String> {
    match s.kind.as_str() {
        "claude" => {
            let d: serde_json::Value = serde_json::from_str(&fs::read_to_string(claude_dir(s).join(format!("sessions/{pid}.json"))).ok()?).ok()?;
            d["sessionId"].as_str().map(String::from)
        }
        "codex" => {
            let mut logs: Vec<PathBuf> = crate::sys::open_files(pids, &codex_dir(s).join("sessions")).into_iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rollout-"))).collect();
            logs.sort();
            logs.dedup();
            // Its helpers have logs of their own, which say who started them.
            logs.iter().find_map(|p| {
                let mut line = String::new();
                std::io::BufRead::read_line(&mut std::io::BufReader::new(fs::File::open(p).ok()?), &mut line).ok()?;
                let d: serde_json::Value = serde_json::from_str(&line).ok()?;
                if d["payload"]["source"].is_object() { return None }
                d["payload"]["id"].as_str().map(String::from)
            })
        }
        _ => None,
    }
}

/// Where the agent is in its work, and what it last said: read from what it keeps on disk.
#[derive(Default, Clone, Debug, serde::Serialize)]
pub struct Turn {
    /// busy, idle, waiting (for an answer or approval in its terminal), or "" not known.
    pub state: String,
    /// When it got there (ms).
    pub at: u64,
    pub said: Option<String>,
    /// It was interrupted by whoever is at its terminal.
    pub cut: bool,
}

fn tail(p: &Path, max: u64) -> Vec<serde_json::Value> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(p) else { return vec![] };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let from = len.saturating_sub(max);
    let mut b = vec![];
    if f.seek(SeekFrom::Start(from)).is_err() || f.read_to_end(&mut b).is_err() { return vec![] }
    let s = String::from_utf8_lossy(&b);
    s.lines().skip((from > 0) as usize).filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The file an agent keeps this conversation in.
pub fn transcript(s: &Spec) -> Option<PathBuf> {
    let id = s.session.as_deref()?;
    if s.kind == "claude" { return fs::read_dir(claude_dir(s).join("projects")).ok()?.flatten().map(|e| e.path().join(format!("{id}.jsonl"))).find(|p| p.is_file()) }
    if s.kind != "codex" { return None }
    fn walk(d: &Path, end: &str, depth: u8) -> Option<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(d).ok()?.flatten().map(|e| e.path()).collect();
        v.sort();
        v.iter().rev().find_map(|p| if depth > 0 { p.is_dir().then(|| walk(p, end, depth - 1)).flatten() } else { p.to_string_lossy().ends_with(end).then(|| p.clone()) })
    }
    walk(&codex_dir(s).join("sessions"), &format!("{id}.jsonl"), 3)
}

pub fn turn(s: &Spec, pid: i32, file: Option<&Path>, said: bool) -> Turn {
    let mut t = Turn::default();
    match s.kind.as_str() {
        "claude" => {
            let Some(d) = fs::read_to_string(claude_dir(s).join(format!("sessions/{pid}.json"))).ok().and_then(|x| serde_json::from_str::<serde_json::Value>(&x).ok()) else { return t };
            t.state = match d["status"].as_str() { Some("idle") => "idle", Some("waiting") => "waiting", Some(_) => "busy", None => "" }.into();
            if d["waitingFor"].is_string() { t.state = "waiting".into() }
            t.at = d["statusUpdatedAt"].as_u64().unwrap_or(0);
            if !said { return t }
            // The text of its last answer: what it wrote after the last thing it did.
            let mut v = vec![];
            for d in file.map(|f| tail(f, 2 << 20)).unwrap_or_default().iter().rev().filter(|d| d["isSidechain"] != true) {
                match d["type"].as_str() {
                    Some("assistant") => { for b in d["message"]["content"].as_array().into_iter().flatten().rev() { if let Some(x) = b["text"].as_str() { v.push(x.to_string()) } else if b["type"] == "tool_use" && !v.is_empty() { break } } }
                    Some("user") => { let c = &d["message"]["content"]; t.cut = c.as_str().or(c[0]["text"].as_str()).is_some_and(|x| x.starts_with("[Request interrupted by user")); break }
                    _ => {}
                }
            }
            v.reverse();
            t.said = Some(v.join("\n\n")).filter(|x| !x.trim().is_empty());
        }
        "codex" => {
            let Some(f) = file else { return t };
            for d in tail(f, 2 << 20).iter().rev() {
                let p = &d["payload"];
                let n = |k: &str| p[k].as_u64().or_else(|| p[k].as_str()?.parse().ok()).unwrap_or(0) * 1000;
                match p["type"].as_str() {
                    Some("task_complete") => { t.state = "idle".into(); t.at = n("completed_at") + 999; t.said = p["last_agent_message"].as_str().map(String::from); break }
                    Some("turn_aborted") => { t.cut = true; t.state = "idle".into(); t.at = n("completed_at") + 999; break }
                    Some("task_started") => { t.state = "busy".into(); t.at = n("started_at"); break }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    t
}

/// Commands an agent has running behind its conversation, which end when it does: the shells it started for them.
pub fn behind(kind: &str, pids: &[i32]) -> Vec<String> {
    let mut v: Vec<String> = pids.iter().filter_map(|p| crate::sys::args(*p)).filter_map(|a| behind_of(kind, &a)).collect();
    v.sort();
    v.dedup();
    v
}
fn behind_of(kind: &str, a: &[String]) -> Option<String> {
    let (flag, text) = (a.get(1)?, a.get(2)?);
    let text = match kind {
        "claude" if flag == "-c" && text.contains("shell-snapshots") => text.split_once("eval '").map_or("a command", |x| x.1.rsplit_once("' ").map_or(x.1, |y| y.0)),
        "codex" if flag == "-lc" => text,
        _ => return None,
    };
    let t = text.replace("'\\''", "'").split_whitespace().collect::<Vec<_>>().join(" ");
    Some(if t.chars().count() > 50 { t.chars().take(49).chain(['…']).collect() } else { t })
}

/// A menu on the screen that a typed line would pick from: an option with the cursor on it, numbered.
pub fn menu(screen: &str) -> bool {
    let l: Vec<&str> = screen.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let n = |l: &str| l.split_once('.').is_some_and(|(d, r)| !d.is_empty() && d.len() < 3 && d.bytes().all(|b| b.is_ascii_digit()) && r.starts_with(' '));
    let bare = |l: &str| l.trim_start_matches(['│', ' ']).to_string();
    l.iter().rev().take(25).any(|x| { let x = bare(x); ['›', '❯'].iter().any(|c| x.strip_prefix(*c).is_some_and(|r| n(r.trim_start()))) }) && l.iter().filter(|x| n(bare(x).trim_start_matches(['›', '❯', ' ']))).count() > 1
}

#[cfg(test)]
mod tests {
    #[test]
    fn whats_behind() {
        let b = |k: &str, a: &[&str]| super::behind_of(k, &a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(b("claude", &["/bin/bash", "-c", "source /h/.claude/shell-snapshots/s.sh && eval 'npm run  dev' < /dev/null && pwd -P >| /tmp/x"]).as_deref(), Some("npm run dev"));
        assert_eq!(b("claude", &["/bin/sh", "-c", "npx some-mcp"]), None);
        assert_eq!(b("codex", &["/bin/bash", "-lc", "sleep 5"]).as_deref(), Some("sleep 5"));
        assert_eq!(b("codex", &["node", "x"]), None);
    }
    #[test]
    fn a_menu_is_told_from_a_prompt() {
        assert!(super::menu("Would you like to run it?\n› 1. Yes, proceed (y)\n  2. No (esc)\n  Press enter to confirm"));
        assert!(super::menu(" Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel"));
        assert!(!super::menu("The steps:\n 1. build\n 2. test\n────\n❯ \n────\n auto mode on"));
        assert!(!super::menu("› 1. is what I typed\n\n› Ask Codex"));
    }
}
