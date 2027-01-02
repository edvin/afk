mod accounts;
mod agents;
mod client;
mod facts;
mod keeper;
mod kept;
mod keys;
mod procs;
mod screen;
mod serve;
mod spec;
mod sys;
mod view;
mod wire;
mod worktrees;

use client::New;
use serde_json::json;
use spec::*;
use std::{io::{IsTerminal, Read}};

const HELP: &str = "\
afk: named terminal sessions for shells and agents. Each keeps running when you leave it.

  afk new shell|claude|codex|kimi [name]   start one and open it
      -C <folder>        where (this folder)
      -a <account>       its login: a folder in ~/.claude-accounts or ~/.codex-accounts
      -m <model>         its model
      --yolo             without asking for permission
      --memory <8G>      at most this much memory, all its processes together (not on a Mac)
      --resume <id>      carry on a conversation (Claude Code, Codex)
      --worktree         in a git worktree of its own, on a branch of its name
      --prompt <text>    what to begin with
      -d                 don't open it
      -- <arguments>     passed on to the agent
  afk run <name> -- <command>              a command of your own (--rm: gone when it ends well; --boot: started again
                                          after a reboot)
  afk                                      the session you were in last, with the others as tabs under it
  afk a                                    the same, with the list of sessions up to pick from
  afk a <name>                             open one; Ctrl+B then d leaves it running, then ? shows the other keys
  afk ls [--json]                          what's here
  afk info <name> [--json]                 all about one: an agent's model, context, turns and tokens too
  afk ps [name]... [--json]                what runs in them: each process with its time, processor, memory and ports
  afk kill <process>...                    end one of those by its number, with what it started: asked to, or with
                                          --force at once
  afk rm <name>...                         end it and everything it started, at once
                                          (an agent's helpers, the sessions it started, too)
      --worktrees        and its git worktrees, those that hold nothing of their own
  afk resume <name> · afk shell <name>      after it ended: start it again, or a shell in its place
  afk restart <name> [-a <account>]        quit an idle agent and carry on in the same conversation
  afk move <name>... <account>             to another account, in the same conversation. Claude Code on Linux goes on there
                                          at once; others are restarted, once they're done (--force: now)
      --from <account>   everyone on that one      --best   to the one with the most left (instead of <account>)
  afk upgrade [name]...                    after installing a new afk: have running sessions use it, with everything
                                          in them carrying on
  afk boot on [--serve <name>:7420]        sessions come back when the machine starts (and are served to browsers);
                                          without it, when you first run afk. Agents come back in their conversations,
                                          and wait; shells in their folders. off: not any more
  afk restore                              bring back now what's on record and not running
  afk rename [name] <new name>             call it something else; what runs in it doesn't notice
  afk account                              the logins agents can run on, and how much of each is used
  afk account add [claude|codex] [name]    another one: signs in, and shares conversations and settings with the others
                                          (--key: it runs on an API key instead of a login; asked for, or piped in)
  afk account login|rm [claude|codex] <name>
                                          sign it in again, or with --key give it another key; or remove it
  afk account key-link [claude|codex] [name]
                                          a link to put in a key by in a browser, once, within 15 minutes
                                          (--again: also in place of the key it has)
  afk screen <name> [--history <lines>]    what it shows
  afk send <name> [text|-] [--enter] [--key ctrl-c]...
  afk helper [claude|codex] [name] [-C <folder>] [-m <model>] [--worktree] [--wait] -- <task>
                                          for agents: start a helper on a piece of work, in a session of its own under
                                          yours; prints its name, or with --wait its answer
  afk wait <name> [--timeout <minutes>]    wait until it's done, and print its answer (or more work: afk send, then wait)
  afk wt [--size]                          git worktrees: whose, and what's in them that is nowhere else
  afk wt rm <path or session>...           remove those that hold nothing of their own
  afk serve [--addr 127.0.0.1:7420]        these sessions in a browser · afk key: the link that signs one in (--new: a new key)
                                           elsewhere than here it's HTTPS: --addr <name>:7420, with ~/.config/afk/cert.pem and cert.key

  afk @<machine> ...                       any of these on another machine, over SSH
";

fn main() {
    // Whoever read this had enough of it (`afk help | head -1`).
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| { if i.to_string().contains("failed printing to") { std::process::exit(0) } usual(i) }));
    let a: Result<Vec<String>, _> = std::env::args_os().skip(1).map(|a| a.into_string()).collect();
    let Ok(a) = a else { eprintln!("afk: these arguments aren't all text (UTF-8)"); std::process::exit(1) };
    // The keeper of a session is in another folder than this.
    if let Some(d) = std::env::var_os("AFK_DIR").filter(|d| !d.is_empty()) { if let Ok(d) = std::path::absolute(d) { std::env::set_var("AFK_DIR", d) } }
    if let Err(e) = run(&a) { eprintln!("afk: {}", shown(&e)); std::process::exit(1) }
}

pub fn bytes(s: &str) -> Res<u64> {
    let t = s.trim().to_uppercase();
    let t = t.trim_end_matches('B').trim_end_matches('I');
    let (n, m) = match t.chars().last() { Some('K') => (&t[..t.len() - 1], 1u64 << 10), Some('M') => (&t[..t.len() - 1], 1 << 20), Some('G') => (&t[..t.len() - 1], 1 << 30), Some('T') => (&t[..t.len() - 1], 1 << 40), _ => (t, 1) };
    let b = n.parse::<f64>().ok().filter(|n| *n > 0.0).map(|n| (n * m as f64) as u64).ok_or(format!("{s} isn't an amount of memory (8G, 500M)"))?;
    if b < 16 << 20 { return Err(format!("{s} is too little to run anything (8G, 500M)")) }
    Ok(b)
}

/// Options out of the arguments; what's left are the words.
struct Args { words: Vec<String>, rest: Vec<String> }
impl Args {
    fn of(a: &[String]) -> Args {
        let i = a.iter().position(|x| x == "--").unwrap_or(a.len());
        Args { words: a[..i].to_vec(), rest: a.get(i + 1..).unwrap_or(&[]).to_vec() }
    }
    fn flag(&mut self, n: &[&str]) -> bool { let l = self.words.len(); self.words.retain(|w| !n.contains(&w.as_str())); self.words.len() < l }
    fn value(&mut self, n: &[&str]) -> Res<Option<String>> {
        let Some(i) = self.words.iter().position(|w| n.contains(&w.as_str())) else { return Ok(None) };
        if i + 1 >= self.words.len() { return Err(format!("{} needs a value", self.words[i])) }
        self.words.remove(i);
        Ok(Some(self.words.remove(i)))
    }
    fn done(self, max: usize) -> Res<Vec<String>> {
        if let Some(w) = self.words.iter().find(|w| w.starts_with('-') && w.len() > 1) { return Err(format!("I don't know {w}. `afk help` lists what there is.")) }
        if self.words.len() > max { return Err(format!("What is \"{}\"? `afk help` lists what there is.", self.words[max])) }
        Ok(self.words)
    }
}

fn run(a: &[String]) -> Res<()> {
    let Some(cmd) = a.first() else {
        // In a terminal: where you were, or a first shell.
        if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() || std::env::var("AFK_SESSION").is_ok() { return ls(false) }
        kept::restore_and_say(true);
        let n = match view::last() { Some(n) => n, None => client::new(New { kind: "shell".into(), ..Default::default() })?.id };
        return view::open(&n, false);
    };
    if let Some(host) = cmd.strip_prefix('@') { return remote(host, &a[1..]) }
    let mut o = Args::of(&a[1..]);
    let one = |v: Vec<String>| v.into_iter().next().ok_or_else(|| "Which session?".to_string());
    match cmd.as_str() {
        "help" | "-h" | "--help" => { print!("{HELP}"); Ok(()) }
        "version" | "--version" => { println!("afk {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        "keep" => { let (m, c, r) = (o.flag(&["--moved"]), o.flag(&["--check"]), o.flag(&["--restored"])); keeper::main(&one(o.words)?, m, c, r) }
        "ls" => { let j = o.flag(&["--json"]); o.done(0)?; ls(j) }
        "new" | "run" => {
            let mut n = New { name: None, kind: "command".into(), cwd: o.value(&["-C", "--dir"])?, account: o.value(&["-a", "--account"])?, model: o.value(&["-m", "--model"])?, memory: o.value(&["--memory"])?.map(|m| bytes(&m)).transpose()?, yolo: o.flag(&["--yolo"]), autoremove: o.flag(&["--rm"]), resume: o.value(&["--resume"])?, prompt: o.value(&["--prompt"])?, helper: false, worktree: o.flag(&["--worktree"]), boot: cmd == "run" && o.flag(&["--boot"]), args: std::mem::take(&mut o.rest) };
            let stay = o.flag(&["-d"]);
            let mut w = o.done(if cmd == "new" { 2 } else { 1 })?.into_iter();
            if cmd == "new" {
                n.kind = w.next().ok_or("What kind? shell, claude, codex or kimi")?;
                if !agents::KINDS.contains(&n.kind.as_str()) { return Err(format!("{} isn't a kind: shell, claude, codex or kimi. For a command of your own: afk run <name> -- <command>", n.kind)) }
                if n.kind == "shell" && (n.model.is_some() || n.yolo || n.resume.is_some()) { return Err("A shell has no model, permissions or conversation.".into()) }
                if n.resume.is_some() && !agents::can_resume(&n.kind) { return Err(format!("{} can't be resumed by its id here", n.kind)) }
            }
            n.name = w.next();
            let s = client::new(n)?;
            let name = &s.name;
            if stay || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() { println!("{name}"); return Ok(()) }
            view::open(&s.id, false)
        }
        "helper" => {
            let me = std::env::var("AFK_SESSION").ok().and_then(|p| load(&p).ok());
            let wait = o.flag(&["--wait"]);
            let task = std::mem::take(&mut o.rest).join(" ");
            if task.trim().is_empty() { return Err("What should it do? afk helper [name] -- <task>".into()) }
            let mut n = New { name: None, kind: String::new(), cwd: o.value(&["-C", "--dir"])?, account: o.value(&["-a", "--account"])?, model: o.value(&["-m", "--model"])?, memory: o.value(&["--memory"])?.map(|m| bytes(&m)).transpose()?, yolo: me.as_ref().is_some_and(|m| m.yolo), autoremove: false, resume: None, prompt: None, helper: true, worktree: o.flag(&["--worktree"]), boot: false, args: vec![] };
            let mut w = o.done(2)?;
            n.kind = if w.first().is_some_and(|k| agents::can_resume(k)) { w.remove(0) } else { me.as_ref().map(|m| m.kind.clone()).filter(|k| agents::can_resume(k)).unwrap_or_else(|| "claude".into()) };
            if w.len() > 1 { return Err(format!("{} isn't claude or codex", w[0])) }
            // Named after whoever it's for.
            let base: String = me.as_ref().map(|m| m.name.chars().take(28).collect()).unwrap_or_else(|| n.kind.clone());
            n.name = Some(match w.pop() { Some(n) => n, None => free_name(&base, "-h", 1)? });
            // On its parent's account, unless told otherwise.
            if n.account.is_none() { n.account = me.as_ref().filter(|m| m.kind == n.kind).and_then(|m| m.account.clone()) }
            let who = me.as_ref().map(|m| format!("the agent {}", m.name)).unwrap_or_else(|| "another agent".into());
            n.prompt = Some(format!("You are a helper, started by {who} for one piece of its work. When you end your turn, your last message is handed to it as your answer: make it complete, and don't end the turn while something you started is still running. If you can't go on without an answer, end the turn with the question.\n\n{task}"));
            let Spec { name, .. } = client::new(n)?;
            if wait { eprintln!("{name} is on it."); wait_for(&name, 0) } else { println!("{name}"); Ok(()) }
        }
        "wait" => {
            let m = o.value(&["--timeout"])?.map(|m| m.parse::<u64>().map_err(|_| format!("{m} isn't a number of minutes"))).transpose()?.unwrap_or(0);
            wait_for(&one(o.done(1)?)?, m)
        }
        "wt" => {
            let (size, json) = (o.flag(&["--size"]), o.flag(&["--json"]));
            let mut w = o.done(usize::MAX)?;
            if w.is_empty() { return wt(size, json) }
            if w.remove(0) != "rm" || w.is_empty() { return Err("afk wt lists them; afk wt rm <path or session> removes one".into()) }
            let mut bad = vec![];
            for x in w { match worktrees::remove(&x, &places()) { Ok(p) => println!("removed {p}"), Err(e) => bad.push(e) } }
            if bad.is_empty() { Ok(()) } else { Err(bad.join("\nafk: ")) }
        }
        "rm" => {
            let trees = o.flag(&["--worktrees"]);
            let w = o.done(usize::MAX)?;
            let left: Vec<_> = w.iter().flat_map(|n| worktrees_of(n)).collect();
            if w.is_empty() { return Err("Which session?".into()) }
            let hs: Vec<_> = w.into_iter().map(|n| std::thread::spawn(move || client::remove(&n))).collect();
            let bad: Vec<String> = hs.into_iter().filter_map(|h| h.join().unwrap_or(Err("failed".into())).err()).collect();
            if trees { for l in clear(&left) { println!("{l}") } }
            else { for t in &left { println!("Its worktree stays: {} ({}). `afk wt rm {}` removes it.", t.path, holds(t), t.path) } }
            if bad.is_empty() { Ok(()) } else { Err(bad.join("\nafk: ")) }
        }
        "ps" => { let j = o.flag(&["--json"]); ps(o.done(usize::MAX)?, j) }
        "kill" => {
            let force = o.flag(&["--force"]);
            let w = o.done(usize::MAX)?;
            if w.is_empty() { return Err("Which process? `afk ps` lists them.".into()) }
            let mut bad = vec![];
            for x in w {
                let Ok(p) = x.parse::<i32>() else { bad.push(format!("{x} isn't the number of a process: `afk ps` lists them, and `afk rm` ends a session")); continue };
                match client::kill(p, force) { Ok((said, true)) => println!("{said}"), Ok((said, false)) => bad.push(format!("{said} (--force kills it)")), Err(e) => bad.push(e) }
            }
            if bad.is_empty() { Ok(()) } else { Err(bad.join("\nafk: ")) }
        }
        "resume" | "shell" | "restart" => {
            let mut q = json!({ "op": cmd, "force": o.flag(&["--force"]) });
            if let Some(a) = o.value(&["-a", "--account"])? { q["account"] = json!(a) }
            client::ask(&one(o.done(1)?)?, q).map(|_| ())
        }
        "move" => {
            let (force, best) = (o.flag(&["--force"]), o.flag(&["--best"]));
            let (from, of) = (o.value(&["--from"])?, o.value(&["--of"])?);
            let mut w = o.done(100)?;
            let to = if best { None } else { Some(w.pop().ok_or("afk move <name>... <account>, or --best for the one with the most left")?) };
            let all = client::list()?;
            // Whose accounts these are about: one kind at a time.
            let on = |s: &Status, a: &str| s.account.as_deref().unwrap_or("default") == a;
            let mut which = vec![];
            if let Some(f) = &from {
                if !w.is_empty() { return Err("Those on an account, or these? afk move --from <account> [<to>|--best]".into()) }
                which.extend(all.iter().filter(|s| s.pid.is_some() && accounts::KINDS.contains(&s.kind.as_str()) && on(s, f) && of.as_ref().is_none_or(|k| *k == s.kind)).cloned());
                if which.is_empty() { return Err(format!("No agent runs on {f} here.")) }
            } else {
                for n in &w { let id = load(n)?.id; which.extend(all.iter().find(|s| s.id == id).cloned()) }
                if which.is_empty() { return Err("Which session?".into()) }
            }
            let kind = which[0].kind.clone();
            if which.iter().any(|s| s.kind != kind) { return Err("Claude's and Codex's accounts are their own: --of claude, or --of codex.".into()) }
            let to = match to {
                Some(t) => t,
                None => { let l = accounts::full(accounts::list(&[kind.as_str()])); let but = which[0].account.clone().unwrap_or_else(|| "default".into()); accounts::most_left(&kind, &but, &l).ok_or("No other account says it has something left; name one.")?.name.clone() }
            };
            let went = match from { Some(f) => accounts::move_all(&kind, &f, &to, force)?, None => which.into_iter().map(|s| (s.name, accounts::move_one(&s.id, &to, force))).collect() };
            let mut bad = vec![];
            for (n, r) in went { match r { Ok(t) => println!("{n} {t}"), Err(e) => bad.push(format!("{n}: {e}")) } }
            if bad.is_empty() { Ok(()) } else { Err(bad.join("\nafk: ")) }
        }
        "rename" => {
            let mut w = o.done(2)?;
            let to = w.pop().ok_or("What should it be called? afk rename <name> <new name>")?;
            let which = w.pop().or_else(|| std::env::var("AFK_SESSION").ok()).ok_or("Which session? afk rename <name> <new name>")?;
            client::rename(&which, &to)
        }
        "account" | "accounts" => { let h = accounts::How { json: o.flag(&["--json"]), wait: o.flag(&["--wait"]), key: o.flag(&["--key"]), far: o.flag(&["--far"]), again: o.flag(&["--again"]) };
            let wait = h.wait;
            accounts::command(o.done(3)?, h).inspect_err(|e| if wait { print!("\n{e}\n\nEnter closes this."); let _ = std::io::Write::flush(&mut std::io::stdout()); let _ = std::io::stdin().read_line(&mut String::new()); })
        }
        "account-key" => { print!("{}", accounts::key_of(&one(o.done(1)?)?)?); Ok(()) }
        "restore" => {
            let after = o.flag(&["--boot"]);
            o.done(0)?;
            // It's run when the machine starts or you log in: whatever isn't here then is to come back.
            let v = kept::restore(false)?;
            if v.is_empty() && !after { println!("Every session on record is here.") }
            let bad = v.iter().filter(|(_, r)| r.is_err()).count();
            for (n, r) in &v { match r { Ok(()) => println!("{n} is back"), Err(e) => eprintln!("{n}: {e}") } }
            if bad > 0 { Err(format!("{bad} of {} couldn't be brought back", v.len())) } else { Ok(()) }
        }
        "boot" => {
            let serve = o.value(&["--serve"])?;
            match o.done(1)?.first().map(|s| s.as_str()) {
                Some("on") => { for l in sys::at_boot(true, serve.as_deref())? { println!("{l}") } Ok(()) }
                Some("off") => { for l in sys::at_boot(false, None)? { println!("{l}") } Ok(()) }
                None if serve.is_none() => { println!("{}", if sys::is_at_boot() { "Sessions come back by themselves when this machine starts. `afk boot off` stops that." } else { "Sessions come back when you first run `afk` after a restart. `afk boot on` has them come back when the machine starts." }); Ok(()) }
                _ => Err("afk boot on [--serve <name>:7420], or afk boot off".into()),
            }
        }
        "a" | "attach" if { kept::restore_and_say(true); false } => Ok(()),
        "a" | "attach" => match o.done(1)?.first() {
            Some(n) => view::open(n, false),
            None => view::open(&view::last().ok_or("No sessions here. `afk` starts one.")?, true),
        },
        "info" => { let j = o.flag(&["--json"]); info(&one(o.done(1)?)?, j) }
        "screen" => {
            let h = o.value(&["--history"])?.map(|h| h.parse::<u64>().map_err(|_| format!("{h} isn't a number"))).transpose()?.unwrap_or(0);
            let (j, ansi) = (o.flag(&["--json"]), o.flag(&["--ansi"]));
            let v = client::ask(&one(o.done(1)?)?, json!({ "op": "text", "history": h, "ansi": ansi }))?;
            if j { println!("{v}"); return Ok(()) }
            println!("{}", v["text"].as_str().unwrap_or(""));
            Ok(())
        }
        "send" => {
            let (enter, typed, force) = (o.flag(&["--enter"]), o.flag(&["--typed"]), o.flag(&["--force"]));
            let mut keys = vec![];
            while let Some(k) = o.value(&["--key"])? { keys.push(k) }
            // Text may start with a dash, so it isn't looked at for options.
            let mut w = std::mem::take(&mut o.words).into_iter().chain(o.rest);
            let n = w.next().ok_or("Which session?")?;
            let mut t = w.collect::<Vec<_>>().join(" ");
            if t == "-" { t.clear(); std::io::stdin().read_to_string(&mut t).map_err(|e| e.to_string())?; }
            let mut q = json!({ "op": "send", "keys": keys, "enter": enter, "typed": typed, "force": force });
            if !t.is_empty() { q["text"] = json!(t) }
            client::ask(&n, q).map(|_| ())
        }
        #[cfg(windows)]
        "serve" if o.flag(&["--kept"]) => { let a = o.value(&["--addr"])?.ok_or("--addr")?; o.done(0)?; serve::kept(&a) }
        #[cfg(windows)]
        "serve" if o.flag(&["--apart"]) => { let a = o.value(&["--addr"])?.ok_or("--addr")?; o.done(0)?; sys::start_web(&a) }
        "serve" => { let a = o.value(&["--addr"])?.unwrap_or_else(|| "127.0.0.1:7420".into()); o.done(0)?; serve::main(&a) }
        "upgrade" => {
            let w = o.done(usize::MAX)?;
            let w = if w.is_empty() { specs()?.into_iter().map(|s| s.name).collect() } else { w };
            let mut bad = 0;
            for n in &w {
                match client::upgrade(n) { Ok(true) => println!("{n}: now this version"), Ok(false) => println!("{n}: this version already"), Err(e) => { bad += 1; eprintln!("{n}: {e}") } }
            }
            if bad > 0 { Err(format!("{bad} of {} not upgraded", w.len())) } else { Ok(()) }
        }
        "ticket" => { println!("{}", serve::ticket()?); Ok(()) }
        "key" => { let new = o.flag(&["--new"]); let a = o.value(&["--addr"])?.map(|a| wire::url(&a)).or_else(serve::served).unwrap_or_else(|| "http://127.0.0.1:7420".into()); println!("{a}/#key={}", serve::a_key(new)?); if new { eprintln!("Browsers signed in before aren't any more. A running `afk serve` takes the new key when it's started again.") } Ok(()) }
        n if load(n).is_ok() => Err(format!("`afk a {n}` opens {n}.")),
        n => Err(format!("I don't know {n}. `afk help` lists what there is.")),
    }
}

/// Folders whose repos `afk wt` looks at, besides those on record.
pub fn places() -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = specs().unwrap_or_default().into_iter().map(|s| s.cwd.into()).collect();
    if std::env::var("AFK_SERVE").is_err() { v.extend(std::env::current_dir()) }
    v
}

/// The worktrees on record for a session and its helpers.
pub fn worktrees_of(name: &str) -> Vec<worktrees::Tree> {
    let Ok(me) = load(name) else { return vec![] };
    let mut of = vec![me.id.clone()];
    for s in specs().unwrap_or_default() { if s.parent.as_ref() == Some(&me.id) { of.push(s.id) } }
    let notes: Vec<_> = worktrees::notes().into_values().filter(|n| of.contains(&n.id)).collect();
    if notes.is_empty() { return vec![] }
    worktrees::list(&[], false).into_iter().filter(|t| notes.iter().any(|n| n.path == t.path)).collect()
}

pub fn clear(w: &[worktrees::Tree]) -> Vec<String> {
    w.iter().map(|t| match worktrees::remove(&t.path, &[]) { Ok(p) => format!("Removed its worktree {p}."), Err(e) => format!("Its worktree stays: {e}.") }).collect()
}

fn many(n: usize, what: &str) -> String { format!("{n} {what}{}", if n == 1 { "" } else { "s" }) }

fn holds(t: &worktrees::Tree) -> String {
    let mut v = vec![];
    if t.gone { v.push("its folder is gone".into()) }
    if t.changed > 0 { v.push(format!("{} not committed", many(t.changed, "file"))) }
    if !t.ignored.is_empty() { v.push(format!("ignored: {}", worktrees::some(&t.ignored))) }
    if t.unpushed > 0 { v.push(format!("{} nowhere else", many(t.unpushed, "commit"))) }
    if t.locked { v.push("locked".into()) }
    if v.is_empty() { v.push(if t.safe { "nothing of its own".into() } else { "couldn't be read".into() }) }
    v.join(", ")
}

fn wt(size: bool, as_json: bool) -> Res<()> {
    let l = worktrees::list(&places(), size);
    if as_json { println!("{}", serde_json::to_string_pretty(&l).unwrap()); return Ok(()) }
    if l.is_empty() { println!("No worktrees on record here."); return Ok(()) }
    let h = home().to_string_lossy().to_string();
    let mut rows = vec![["WORKTREE", "BRANCH", "SESSION", "LAST COMMIT", "SIZE", "HOLDS"].map(String::from)];
    for t in &l {
        let who = match &t.session { Some(s) if t.here => s.clone(), Some(s) => format!("{s} (gone)"), None => "-".into() };
        rows.push([t.path.strip_prefix(&h).map(|r| format!("~{r}")).unwrap_or(t.path.clone()), t.branch.clone(), who, if t.committed > 0 { ago(t.committed) } else { "-".into() }, t.size.map(|b| format!("{:.1}G", b as f64 / (1u64 << 30) as f64)).unwrap_or_else(|| "-".into()), holds(t)]);
    }
    table(&rows);
    Ok(())
}

fn ps(names: Vec<String>, as_json: bool) -> Res<()> {
    let some = !names.is_empty();
    let which: Vec<(String, String, String)> = if some { names.iter().map(|n| load(n).map(|s| (s.id, s.name, s.kind))).collect::<Res<_>>()? } else { client::list_brief()?.into_iter().filter(|s| s.pid.is_some()).map(|s| (s.id, s.name, s.kind)).collect() };
    let hs: Vec<_> = which.into_iter().map(|(id, name, kind)| std::thread::spawn(move || { let p = client::procs(&id); (id, name, kind, p) })).collect();
    let (mut all, mut bad) = (vec![], vec![]);
    for (id, name, kind, p) in hs.into_iter().filter_map(|h| h.join().ok()) { match p { Ok(p) => all.push((id, name, kind, p)), Err(e) => bad.push(format!("{name}: {e}")) } }
    if as_json { println!("{}", serde_json::to_string_pretty(&all.iter().map(|(id, name, kind, p)| json!({ "id": id, "name": name, "kind": kind, "processes": p })).collect::<Vec<_>>()).unwrap()) }
    else {
        let mut rows = vec![["SESSION", "PID", "UP", "CPU", "MEMORY", "PORTS", "COMMAND"].map(String::from)];
        for (_, name, _, l) in &all {
            for (i, p) in l.iter().enumerate() {
                let c: String = p.short.chars().take(120).collect();
                rows.push([if i == 0 { name.clone() } else { String::new() }, p.pid.to_string(), ago(p.started / 1000), format!("{:.0}%", p.cpu), mem(p.memory), p.ports.iter().map(|n| format!(":{n}")).collect::<Vec<_>>().join(" "), format!("{}{c}", "  ".repeat(p.depth))]);
            }
        }
        if rows.len() > 1 { table(&rows) } else if bad.is_empty() { println!("Nothing runs in {}.", if some { "it" } else { "any session here" }) }
    }
    // Asked for all of them, those that can't be read are only told of.
    if !some { for b in &bad { eprintln!("afk: {b}") } }
    if bad.is_empty() || !some { Ok(()) } else { Err(bad.join("\nafk: ")) }
}

pub fn mem(b: u64) -> String { if b >= 1 << 30 { format!("{:.1}G", b as f64 / (1u64 << 30) as f64) } else { format!("{}M", b >> 20) } }

fn wait_for(name: &str, minutes: u64) -> Res<()> {
    let start = std::time::Instant::now();
    let mut told = false;
    loop {
        let v = client::ask(name, json!({ "op": "result" }))?;
        let said = v["said"].as_str();
        if v["state"] == "ended" { return Err(format!("{name} {} before it was done. `afk screen {name}` shows its last screen, `afk resume {name}` carries it on.", v["why"].as_str().unwrap_or("ended"))) }
        if v["state"] == "shell" { return Err(format!("{name} has ended, and there's a shell in its place. Leave that, and `afk resume {name}` carries it on.")) }
        // A moment's rest isn't the end: a queued message or a finished background job starts the next turn at once.
        if v["turn"] == "idle" && v["fresh"] == true && v["for"].as_u64().unwrap_or(0) > 4000 {
            if let Some(s) = said { println!("{}", shown(s)); return Ok(()) }
        }
        if v["turn"] == "idle" && v["fresh"] == true && v["cut"] == true && v["for"].as_u64().unwrap_or(0) > 4000 { return Err(format!("{name} was interrupted, and gave no answer.")) }
        if v["kind"].as_str().is_some_and(|k| !agents::can_resume(k)) { return Err(format!("{name} is a {}, and only Claude Code and Codex say when they're done. `afk screen {name}` shows it.", v["kind"].as_str().unwrap_or(""))) }
        if v["turn"] == "waiting" && !told { told = true; eprintln!("{name} waits for an answer or approval in its terminal (afk screen {name}).") }
        if minutes > 0 && start.elapsed().as_secs() > minutes * 60 { return Err(format!("{name} is still at it after {minutes} minutes. `afk wait {name}` waits on.")) }
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
}

pub fn table<const N: usize>(rows: &[[String; N]]) {
    let rows: Vec<_> = rows.iter().map(|r| r.each_ref().map(|c| shown(c).replace(['\n', '\t'], " "))).collect();
    let w: Vec<usize> = (0..N).map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0)).collect();
    for r in &rows { println!("{}", r.iter().enumerate().map(|(i, c)| format!("{c:<n$}", n = w[i])).collect::<Vec<_>>().join("  ").trim_end()) }
}

pub fn ago(t: u64) -> String {
    let s = now().saturating_sub(t);
    match s { 0..=59 => format!("{s}s"), 60..=3599 => format!("{}m", s / 60), 3600..=86399 => format!("{}h", s / 3600), _ => format!("{}d", s / 86400) }
}

/// What it's at, and for how long an agent has been at work or waiting.
fn does(s: &Status) -> String {
    if s.state == "running" && !s.trouble.is_empty() && !matches!(s.turn.as_str(), "busy" | "waiting") { return s.trouble.clone() }
    if s.state != "running" || s.turn.is_empty() { return s.state.clone() }
    if s.turn_at > 0 && s.turn != "idle" { format!("{} {}", s.turn, ago(s.turn_at / 1000)) } else { s.turn.clone() }
}

fn info(name: &str, as_json: bool) -> Res<()> {
    let spec = load(name)?;
    let s: Status = serde_json::from_value(client::ask(&spec.id, json!({ "op": "status" }))?).map_err(|e| e.to_string())?;
    let file = agents::transcript(&spec);
    let all = file.as_ref().map(|f| facts::totals(&s.kind, f)).transpose().map_err(|e| e.to_string())?;
    if as_json {
        let mut v = serde_json::to_value(&s).unwrap();
        v["file"] = json!(file);
        v["totals"] = json!(all);
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        return Ok(())
    }
    let mut rows = vec![];
    let mut put = |k: &str, v: String| if !v.is_empty() { rows.push([k.to_string(), v]) };
    let kind = match s.kind.as_str() { "claude" => "Claude Code", "codex" => "Codex", "kimi" => "Kimi", "shell" => "a shell", _ => "a command" };
    put(&s.name, match &s.account { Some(a) => format!("{kind}, on {a}"), None => kind.into() });
    put("State", if s.state == "ended" { s.why.clone() } else { does(&s) });
    put("Model", [facts::model(&s.model), if s.effort.is_empty() { String::new() } else { format!("{} effort", s.effort) }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "));
    put("Context", match facts::percent(&s) { Some(p) => format!("{p}%: {} of {} tokens", facts::count(s.context), facts::count(s.window)), None if s.context > 0 => format!("{} tokens", facts::count(s.context)), None => String::new() });
    if let Some(t) = &all {
        if t.compacted > 0 { put("Compacted", many(t.compacted as usize, "time")) }
        let m = t.worked / 60_000;
        if t.turns > 0 { put("Turns", format!("{}, {} of work", t.turns, if m >= 60 { format!("{}h {}m", m / 60, m % 60) } else { format!("{m}m") })) }
        if t.input + t.output > 0 { put("Tokens", format!("{} read, {} more from the cache, {} written", facts::count(t.input), facts::count(t.cached), facts::count(t.output))) }
    }
    put("Started", format!("{} ago", ago(s.created)));
    if s.restarts > 0 { put("Crashed", many(s.restarts, "time")) }
    let procs = format!("{} process{}", s.processes, if s.processes == 1 { "" } else { "es" });
    match s.memory { Some(m) => put("Memory", format!("{:.1}G in {procs}", m as f64 / (1u64 << 30) as f64)), None => put("Running", procs) }
    put("Folder", s.cwds.first().unwrap_or(&s.cwd).clone());
    put("Conversation", s.session.clone().unwrap_or_default());
    put("In", file.map(|f| f.display().to_string()).unwrap_or_default());
    table(&rows);
    Ok(())
}

/// Helpers under the session that started them.
fn tree(l: Vec<Status>) -> Vec<(usize, Status)> {
    fn put(l: &[Status], of: Option<&str>, d: usize, out: &mut Vec<(usize, Status)>) {
        for s in l {
            let p = s.parent.as_deref().filter(|p| *p != s.id && l.iter().any(|x| x.id == *p));
            if p == of && d < 10 { out.push((d, s.clone())); put(l, Some(&s.id), d + 1, out) }
        }
    }
    let mut out = vec![];
    put(&l, None, 0, &mut out);
    out
}

fn ls(as_json: bool) -> Res<()> {
    let l = client::list()?;
    if as_json { println!("{}", serde_json::to_string_pretty(&l).unwrap()); return Ok(()) }
    if l.is_empty() { println!("No sessions here. `afk new claude <name>` or `afk new shell` starts one."); return Ok(()) }
    let h = home().to_string_lossy().to_string();
    let agents = l.iter().any(|s| s.context > 0 || !s.model.is_empty());
    let mut rows = vec![["NAME", "KIND", "STATE", "FOR", "MODEL", "CONTEXT", "MEMORY", "PROCS", "FOLDER"].map(String::from)];
    for (depth, s) in tree(l) {
        let mem = s.memory.map(|m| format!("{:.1}G", m as f64 / (1u64 << 30) as f64)).unwrap_or_else(|| "-".into());
        let mem = match s.memory_limit { Some(l) if l < 1 << 30 => format!("{mem}/{}M", l >> 20), Some(l) => format!("{mem}/{:.0}G", l as f64 / (1u64 << 30) as f64), None => mem };
        let dash = |x: String| if x.is_empty() { "-".into() } else { x };
        let (model, full) = (dash(facts::model(&s.model)), dash(facts::context(&s)));
        let st = if s.state == "ended" { s.why } else { does(&s) };
        let st = match s.to { Some(a) if a == s.account.as_deref().unwrap_or("default") => format!("{st}, then restarts"), Some(a) => format!("{st}, then to {a}"), None => st };
        let kind = match s.account { Some(a) => format!("{} ({a})", s.kind), None if s.helper => format!("{} helper", s.kind), None => s.kind };
        rows.push([format!("{}{}", "  ".repeat(depth), s.name), kind, st, ago(s.since), model, full, mem, s.processes.to_string(), s.cwd.strip_prefix(&h).map(|r| format!("~{r}")).unwrap_or(s.cwd.clone())]);
    }
    // Without an agent there's nothing to say of one.
    if !agents { table(&rows.into_iter().map(|[a, b, c, d, _, _, e, f, g]| [a, b, c, d, e, f, g]).collect::<Vec<_>>()); return Ok(()) }
    table(&rows);
    Ok(())
}

fn remote(host: &str, a: &[String]) -> Res<()> {
    let h = config()?.hosts.get(host).cloned().unwrap_or_else(|| host.into());
    if h.is_empty() || h.starts_with('-') { return Err("Which machine?".into()) }
    let quote = |s: &String| format!("'{}'", s.replace('\'', "'\\''"));
    let line = format!("PATH=\"$HOME/.local/bin:$PATH\" exec afk {}", a.iter().map(quote).collect::<Vec<_>>().join(" "));
    let mut c = std::process::Command::new("ssh");
    // One connection, kept for a while: the next command doesn't sign in again.
    if cfg!(unix) { c.args(["-o", "ControlMaster=auto", "-o", "ControlPath=~/.ssh/afk-%C", "-o", "ControlPersist=10m"]); }
    c.args(["-o", "ServerAliveInterval=15"]);
    let opens = match a.first().map(|s| s.as_str()) { Some("account" | "accounts") => a.len() > 2, Some("new" | "run") => !a.iter().any(|x| x == "-d"), Some("ls" | "rm" | "move" | "helper" | "wait" | "wt" | "screen" | "send" | "resume" | "restart" | "shell" | "upgrade" | "rename" | "ticket" | "help" | "key" | "serve" | "version" | "boot" | "restore") => false, _ => true };
    if opens && std::io::stdin().is_terminal() { c.arg("-t"); } else { c.arg("-T"); }
    c.arg(h).arg(line);
    Err(sys::become_command(c))
}
