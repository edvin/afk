//! Talking to keepers: starting one, asking it something, and opening a session in this terminal.

use crate::{agents, procs::{self, Proc}, spec::*, sys::{self, Conn}};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, BufReader, Read, Write}, time::{Duration, Instant},
};

pub fn connect(name: &str) -> Res<Conn> {
    let Spec { id, name, .. } = load(name)?;
    sys::connect(&sock_path(&id)?).map_err(|e| if !crate::kept::is_gone(&id) { format!("{name} can't be reached from here: {e}") } else { format!("{name}'s keeper is gone (the machine may have ended it). `afk rm {name}` clears it.") })
}

pub fn ask(name: &str, q: Value) -> Res<Value> {
    // No answer: its keeper was just becoming a newer version, and didn't do it.
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match ask_once(name, &q) {
            Err(e) if e == NO_ANSWER && Instant::now() < until && load(name).is_ok() => std::thread::sleep(Duration::from_millis(20)),
            r => return r,
        }
    }
}

const NO_ANSWER: &str = "no answer";

/// A session's keeper made this build of afk, with everything in it carrying on. False: it was already.
pub fn upgrade(name: &str) -> Res<bool> {
    let now = || ask(name, json!({ "op": "status" })).map(|v| v["build"] == build());
    if now()? { return Ok(false) }
    let me = sys::me()?;
    match ask_once(name, &json!({ "op": "upgrade", "bin": me })) { Err(e) if e == NO_ANSWER => {} Err(e) => return Err(e), Ok(_) => {} }
    if now()? { Ok(true) } else { Err("it's still on the version it had".into()) }
}

fn ask_once(name: &str, q: &Value) -> Res<Value> {
    let mut c = connect(name)?;
    let _ = c.set_read_timeout(Some(Duration::from_secs(20)));
    c.write_all(format!("{q}\n").as_bytes()).map_err(|_| NO_ANSWER.to_string())?;
    let mut s = String::new();
    BufReader::new(c).read_line(&mut s).map_err(|e| if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) { "it didn't answer in time".to_string() } else { NO_ANSWER.into() })?;
    let v: Value = serde_json::from_str(&s).map_err(|_| NO_ANSWER.to_string())?;
    match v["error"].as_str() { Some(e) => Err(e.into()), None => Ok(v) }
}


/// What runs in a session.
pub fn procs(id: &str) -> Res<Vec<Proc>> {
    let v = ask(id, json!({ "op": "procs" })).map_err(older)?;
    serde_json::from_value(v["processes"].clone()).map_err(|e| e.to_string())
}

fn older(e: String) -> String { if e != "unknown request" { return e } format!("it runs on an afk from before 0.7.0; `{}` gives it this one", if sys::HANDS_OVER { "afk upgrade" } else { "afk restart" }) }

/// End a process, in whichever session it is: what's said of it, and whether it's gone.
pub fn kill(pid: i32, force: bool) -> Res<(String, bool)> {
    let mut other = None;
    for s in list_brief()?.into_iter().filter(|s| s.pid.is_some()) {
        match kill_in(&s.id, pid, None, force) { Err(e) if e == procs::NOT_HERE => {} Err(e) if e.starts_with("it runs on an afk") => other = Some(format!("{}: {e}", s.name)), r => return r }
    }
    Err(format!("{pid} isn't a process in a session here{}", other.map(|o| format!(", as far as can be seen ({o})")).unwrap_or_default()))
}

pub fn kill_in(id: &str, pid: i32, started: Option<u64>, force: bool) -> Res<(String, bool)> {
    let v = ask(id, json!({ "op": "kill", "pid": pid, "started": started, "force": force })).map_err(older)?;
    Ok((v["said"].as_str().unwrap_or("").into(), v["gone"] == true))
}

fn status_of(s: Spec, brief: bool) -> Status {
    ask(&s.id, json!({ "op": "status", "brief": brief })).ok().and_then(|v| serde_json::from_value(v).ok()).unwrap_or(Status {
        id: s.id, called: s.called.unwrap_or_else(|| s.name.clone()), name: s.name, kind: s.kind, state: "lost".into(), why: "its keeper is gone".into(), created: s.created, since: s.created, cwd: s.cwd, account: s.account, parent: s.parent, session: s.session, ..Default::default()
    })
}

pub fn list() -> Res<Vec<Status>> { listed(false) }
/// Without what takes looking through all its processes.
pub fn list_brief() -> Res<Vec<Status>> { listed(true) }

fn listed(brief: bool) -> Res<Vec<Status>> {
    let hs: Vec<_> = specs()?.into_iter().map(|s| std::thread::spawn(move || status_of(s, brief))).collect();
    Ok(hs.into_iter().filter_map(|h| h.join().ok()).collect())
}

#[derive(Default)]
pub struct New { pub name: Option<String>, pub kind: String, pub cwd: Option<String>, pub account: Option<String>, pub model: Option<String>, pub memory: Option<u64>, pub yolo: bool, pub autoremove: bool, pub resume: Option<String>, pub prompt: Option<String>, pub helper: bool, pub worktree: bool, pub boot: bool, pub args: Vec<String> }

/// Start a session; its name.
pub fn new(n: New) -> Res<Spec> {
    let cwd = match n.cwd {
        Some(d) => { let d = match d.strip_prefix("~") { Some(r) => format!("{}{r}", home().display()), None => d }; sys::real(d.as_ref()).map_err(|e| format!("{d}: {e}"))? }
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    if !cwd.is_dir() { return Err(format!("{} isn't a folder", cwd.display())) }
    // The slow part first, then the name.
    let mut env = environment();
    if std::env::var("SSH_CONNECTION").is_ok() || std::env::var("AFK_SERVE").is_ok() { sys::login_env(&mut env) }
    crate::kept::notice();
    let lock = naming()?;
    let name = match n.name {
        Some(x) => x,
        None => {
            // A shell by its folder, or in your home folder by the shell it is.
            let base = if n.kind != "shell" { n.kind.clone() } else {
                let of = if cwd == home() { sys::named(&sys::shell(&env)).unwrap_or_default() } else { cwd.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default() };
                let of: String = of.chars().map(|c| if c.is_ascii_alphanumeric() || "_-.".contains(c) { c } else { '-' }).collect::<String>().trim_start_matches(['-', '.', '_']).chars().take(30).collect();
                if of.is_empty() || valid_name(&of).is_err() { "term".into() } else { of }
            };
            free_name(&base, "-", 1)?
        }
    };
    name_free(&name, "")?;
    if n.kind == "command" && n.args.is_empty() { return Err("Which command? `afk run <name> -- <command>`".into()) }
    if let Some(a) = &n.account { agents::account_dir(&n.kind, a)?; }
    if agents::is_agent(&n.kind) && agents::find(&n.kind, &env["PATH"]).is_none() { return Err(format!("{} isn't installed on this machine (not found on {})", n.kind, env["PATH"])) }
    if n.memory.is_some() && !sys::LIMITS { return Err("A memory limit needs Linux or Windows; macOS has none for a group of processes.".into()) }
    if let Some(id) = &n.resume { if !agents::has(&n.kind, n.account.as_deref(), id) { return Err(format!("There's no {} conversation {id} here.", n.kind)) } }
    let parent = std::env::var("AFK_SESSION").ok().and_then(|p| load(&p).ok()).map(|p| p.id);
    let id = random_hex(8);
    let cwd = if n.worktree { crate::worktrees::make(&cwd, &name, &id, parent.clone())? } else { cwd };
    let s = Spec { name: name.clone(), id, called: None, kind: n.kind, cwd: cwd.to_string_lossy().into(), account: n.account, parent, prompt: n.prompt, helper: n.helper, model: n.model, yolo: n.yolo, memory: n.memory, args: n.args, env, session: n.resume, created: now(), autoremove: n.autoremove, boot: n.boot };
    save(&s)?;
    drop(lock);
    let r = launch(&s, &[]);
    if r.is_err() { sys::end_lost(&s.id); forget(&s.id); if n.worktree { let _ = crate::worktrees::remove(&s.cwd, &[]); } }
    r.map(|_| s)
}


/// The keeper started, and answering.
pub fn launch(s: &Spec, how: &[&str]) -> Res<()> {
    let me = sys::me()?;
    let log = log_path(&s.id)?;
    sys::keep(&me, &s.id, &s.name, &log, &run_dir()?, how)?;
    // A machine that has just started may take its time; one that says what's wrong isn't waited for.
    let t = Instant::now();
    let said = || std::fs::read_to_string(&log).unwrap_or_default().trim().to_string();
    while t.elapsed() < Duration::from_secs(6) || (t.elapsed() < Duration::from_secs(25) && said().is_empty()) {
        if sys::connect(&sock_path(&s.id)?).is_ok() { return Ok(()) }
        // Over already, and gone as asked (--rm).
        if s.autoremove && !spec_path(&s.id)?.exists() { return Ok(()) }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(format!("its keeper didn't start: {}", said()))
}

/// Call a session something else. Nothing in it notices: everything goes by its id.
pub fn rename(which: &str, to: &str) -> Res<()> {
    let s = load(which)?;
    let _lock = naming()?;
    name_free(to, &s.id)?;
    ask(&s.id, json!({ "op": "rename", "to": to })).map(|_| ())
}

/// End a session and everything it started, the helper sessions of an agent included.
pub fn remove(name: &str) -> Res<()> {
    let s = load(name)?;
    for h in specs()?.into_iter().filter(|h| h.id != s.id && h.parent.as_ref() == Some(&s.id)) { let _ = remove(&h.id); }
    for _ in 0..5 { end(&s)?; if !spec_path(&s.id)?.exists() { break } }
    Ok(())
}

fn end(s: &Spec) -> Res<()> {
    let Ok(mut c) = sys::connect(&sock_path(&s.id)?) else { if !crate::kept::is_gone(&s.id) { return Err(format!("{} can't be reached from here, so it isn't removed.", s.name)) } sys::end_lost(&s.id); forget(&s.id); return Ok(()) };
    let _ = c.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = c.write_all(b"{\"op\":\"remove\"}\n");
    // The keeper goes last, and its end of the line with it.
    let r = c.read(&mut [0; 64]);
    if matches!(&r, Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)) { sys::end_lost(&s.id); forget(&s.id) }
    Ok(())
}
