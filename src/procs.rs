//! What runs in a session: each process with what it uses, under the one that started it; and ending one, with what that
//! started.

use crate::{spec::*, sys::{self, Group}};
use serde::{Deserialize, Serialize};
use std::{thread, time::{Duration, Instant}};

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Proc {
    pub pid: i32,
    /// The one that started it, when that's in the session too.
    pub parent: Option<i32>,
    /// How far down it's from one without.
    pub depth: usize,
    /// When it was started (ms), which tells it from a later one with its number.
    pub started: u64,
    /// Percent of one core, just now.
    pub cpu: f64,
    pub memory: u64,
    pub command: String,
    /// The same with its program by name only, for a list.
    pub short: String,
    pub cwd: String,
    /// The TCP ports it listens on.
    pub ports: Vec<u16>,
    /// The session's own program: with this one it ends.
    pub main: bool,
    /// How many there are under it.
    pub under: usize,
}

/// What the system says of a process.
#[derive(Default, Clone)]
pub struct Use { pub pid: i32, pub parent: i32, pub started: u64, pub cpu: Duration, pub memory: u64 }

/// A process's command, and that in short, as one line each.
fn said(a: &[String]) -> (String, String, bool) {
    let line = |s: &str| s.replace(['\n', '\r', '\t'], " ").chars().filter(|c| !c.is_control()).take(1000).collect::<String>();
    let (all, wrapped) = command(a);
    if wrapped { return (line(&all), line(&all), true) }
    let first = a.first().map(String::as_str).unwrap_or("");
    let name = first.rsplit(std::path::is_separator).next().filter(|n| !n.is_empty()).unwrap_or(first);
    (line(&all), line(&[name].into_iter().chain(a.iter().skip(1).map(String::as_str)).collect::<Vec<_>>().join(" ")), false)
}

/// A command as one would write it. Claude Code's are wrapped up in its own, with what it's about inside.
fn command(a: &[String]) -> (String, bool) {
    let all = a.join(" ");
    if all.contains("shell-snapshots") {
        if let Some(c) = all.split_once("eval '").and_then(|(_, r)| quoted(r)) { return (c, true) }
    }
    if all.contains("$__claudeCodeScript") { return ("a PowerShell command".into(), true) }
    (all, false)
}

/// What's up to the quote that ends it, as a shell reads it.
fn quoted(s: &str) -> Option<String> {
    let (mut o, mut r) = (String::new(), s);
    loop {
        let (a, b) = r.split_once('\'')?;
        o.push_str(a);
        // One inside is written '\'' or '"'"'.
        match b.strip_prefix("\\''").or_else(|| b.strip_prefix("\"'\"'")) { Some(b) => { o.push('\''); r = b } None => return Some(o) }
    }
}

/// What runs in a session, each after the one that started it.
pub fn list(group: &Group, main: Option<i32>) -> Vec<Proc> {
    let pids = group.pids(main);
    let (was, at) = (sys::usage(&pids), Instant::now());
    let ports = sys::ports(&pids);
    thread::sleep(Duration::from_millis(250).saturating_sub(at.elapsed()));
    let (now, took) = (sys::usage(&pids), at.elapsed());
    let mut inside = vec![];
    let all: Vec<Proc> = now.iter().map(|r| {
        let (command, short, wrapped) = sys::args_all(r.pid).map(|a| said(&a)).unwrap_or_default();
        if wrapped { inside.push(r.pid) }
        let before = was.iter().find(|w| w.pid == r.pid).map_or(r.cpu, |w| w.cpu);
        Proc {
            pid: r.pid, started: r.started, memory: r.memory, main: Some(r.pid) == main,
            parent: now.iter().find(|p| p.pid == r.parent && p.pid != r.pid && p.started <= r.started + 1000).map(|p| p.pid),
            cpu: (r.cpu.saturating_sub(before).as_secs_f64() / took.as_secs_f64() * 1000.0).round() / 10.0,
            command, short,
            cwd: sys::cwd(r.pid).map(|c| c.to_string_lossy().to_string()).unwrap_or_default(),
            ports: ports.iter().filter(|p| p.0 == r.pid).map(|p| p.1).collect(), ..Default::default()
        }
    }).filter(|p| !sys::beside(&p.command)).collect();
    grow(fold(all, &inside))
}

/// Shells within shells that run one wrapped command are one.
fn fold(mut all: Vec<Proc>, inside: &[i32]) -> Vec<Proc> {
    while let Some(i) = all.iter().position(|p| inside.contains(&p.pid) && p.parent.is_some_and(|q| inside.contains(&q) && all.iter().any(|x| x.pid == q && x.command == p.command))) {
        let p = all.remove(i);
        for c in &mut all { if c.parent == Some(p.pid) { c.parent = p.parent } }
        if let Some(q) = all.iter_mut().find(|q| Some(q.pid) == p.parent) { q.memory += p.memory; q.cpu += p.cpu; q.ports.extend(p.ports) }
    }
    all
}

/// In the order of a tree, oldest first.
fn grow(mut all: Vec<Proc>) -> Vec<Proc> {
    all.sort_by_key(|p| (!p.main, p.started, p.pid));
    fn put(all: &[Proc], of: Option<i32>, depth: usize, out: &mut Vec<Proc>) {
        for p in all.iter().filter(|p| p.parent == of) {
            if out.iter().any(|x| x.pid == p.pid) { continue }
            let i = out.len();
            out.push(Proc { depth, ..p.clone() });
            put(all, Some(p.pid), depth + 1, out);
            out[i].under = out.len() - i - 1;
        }
    }
    let mut out = vec![];
    for p in &mut all { p.ports.sort(); p.ports.dedup() }
    put(&all, None, 0, &mut out);
    out
}

pub const NOT_HERE: &str = "no such process in this session";

/// End one with what it started: asked to, or (`force`) at once. What came of it, and whether it's gone.
pub fn stop(group: &Group, main: Option<i32>, pid: i32, started: Option<u64>, force: bool) -> Res<(String, bool)> {
    let pids = group.pids(main);
    let all = sys::usage(&pids);
    let it = all.iter().find(|p| p.pid == pid && started.is_none_or(|s| s.abs_diff(p.started) < 2000)).ok_or(NOT_HERE)?.clone();
    if Some(pid) == main { return Err("That's the session's own program: `afk rm` ends the session, and `afk restart --force` starts an agent again.".into()) }
    let mut which = vec![it];
    let mut i = 0;
    while i < which.len() {
        let p = which[i].clone();
        for c in all.iter().filter(|c| c.parent == p.pid && p.started <= c.started + 1000) { if Some(c.pid) != main && !which.iter().any(|w| w.pid == c.pid) { which.push(c.clone()) } }
        i += 1;
    }
    let name: String = sys::args_all(pid).map(|a| said(&a).1).unwrap_or_default();
    let name = if name.chars().count() > 60 { name.chars().take(59).chain(['…']).collect() } else { name };
    let n = which.len() - 1;
    let what = format!("{name} ({pid}){}", match n { 0 => String::new(), 1 => " and the one under it".into(), n => format!(" and the {n} under it") });
    let left = || { let l = sys::usage(&which.iter().map(|p| p.pid).collect::<Vec<_>>()); which.iter().filter(|w| l.iter().any(|x| x.pid == w.pid && x.started.abs_diff(w.started) < 2000)).map(|w| w.pid).collect::<Vec<_>>() };
    sys::end(&which.iter().map(|p| p.pid).collect::<Vec<_>>(), force);
    let until = Instant::now() + Duration::from_secs(if force { 5 } else { 3 });
    loop {
        let l = left();
        if l.is_empty() { return Ok((format!("{} {what}", if force || !sys::ASKS { "Killed" } else { "Stopped" }), true)) }
        if Instant::now() > until {
            return if force { Err(format!("{what} wouldn't end, not even killed")) } else { Ok((format!("{name} ({pid}) was asked to stop, and is still running"), false)) }
        }
        // Another may have been started meanwhile by one that was still going.
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_command_is_about() {
        let c = |s: &[&str]| command(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>()).0;
        assert_eq!(c(&["npm", "run", "dev"]), "npm run dev");
        assert_eq!(c(&["/bin/zsh", "-c", "source /x/.claude/shell-snapshots/a.sh && eval 'echo '\\''hi'\\'' there' < /dev/null && pwd"]), "echo 'hi' there");
        assert_eq!(c(&["/bin/zsh", "-c", "source /x/.claude/shell-snapshots/a.sh && eval 'echo '\"'\"'hi'\"'\"'' < /dev/null"]), "echo 'hi'");
        assert_eq!(c(&["zsh", "-c", "source /x/shell-snapshots/a.sh && eval 'never ends"]), "zsh -c source /x/shell-snapshots/a.sh && eval 'never ends");
    }

    #[test]
    fn a_tree_with_one_of_shells_within_shells() {
        let p = |pid, parent, command: &str| Proc { pid, parent, started: pid as u64, memory: 1, command: command.into(), ..Default::default() };
        let l = grow(fold(vec![p(9, None, "left"), p(4, Some(3), "srv"), p(1, None, "claude"), p(2, Some(1), "x"), p(3, Some(2), "x"), p(5, Some(1), "mcp")], &[2, 3]));
        assert_eq!(l.iter().map(|p| (p.pid, p.depth, p.under, p.memory)).collect::<Vec<_>>(), [(1, 0, 3, 1), (2, 1, 1, 2), (4, 2, 0, 1), (5, 1, 0, 1), (9, 0, 0, 1)]);
    }
}
