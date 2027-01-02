//! The keeper: one small process per session, which holds its terminal and screen. It outlives the agent in it, and
//! nothing else needs to be running for it to work.
//!
//! Its socket takes one line of JSON per connection. "attach" then turns the connection into frames both ways:
//! a type byte, a length (4 bytes, big-endian) and the content. To the keeper: `i` typed input, `r` new size
//! ("cols rows"). From it: `o` output, `s` status (JSON), `x` the session was removed.

use crate::{accounts, agents, facts, kept, keys, procs, screen::{Screen, Size}, spec::*, sys::{self, Conn, Exit, Group, Launch, Listener, Term}, worktrees};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque, fs, io::{self, BufRead, BufReader, Read, Write}, process::{Command, Stdio},
    sync::{atomic::{AtomicUsize, Ordering}, mpsc, Arc, Condvar, Mutex, MutexGuard, RwLock}, thread, time::{Duration, Instant},
};

pub fn frame(t: u8, b: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(b.len() + 5);
    v.push(t);
    v.extend((b.len() as u32).to_be_bytes());
    v.extend(b);
    v
}

pub fn read_frame(r: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut h = [0; 5];
    r.read_exact(&mut h)?;
    let n = u32::from_be_bytes([h[1], h[2], h[3], h[4]]) as usize;
    if n > 64 << 20 { return Err(io::Error::other("frame too long")) }
    let mut b = vec![0; n];
    r.read_exact(&mut b)?;
    Ok((h[0], b))
}

#[derive(Default)]
struct Out { q: VecDeque<Vec<u8>>, bytes: usize, shut: bool }
struct Client { id: u64, out: Arc<(Mutex<Out>, Condvar)>, size: Size, browser: bool }
/// Behind by more than this, a client gets the screen as it is instead of everything it missed.
const BEHIND: usize = 2 << 20;

impl Client {
    fn push(&self, t: u8, b: &[u8]) -> bool {
        let mut o = self.out.0.lock().unwrap();
        if o.bytes > BEHIND { o.q.clear(); o.bytes = 0; return false }
        o.bytes += b.len();
        o.q.push_back(frame(t, b));
        self.out.1.notify_one();
        true
    }
    fn shut(&self) { self.out.0.lock().unwrap().shut = true; self.out.1.notify_one() }
}

/// What's typed, on its way to the program; `waiting` of it hasn't been written yet.
struct Input { to: mpsc::Sender<Vec<u8>>, waiting: Arc<AtomicUsize> }
impl Input {
    fn put(&self, b: Vec<u8>) -> bool {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        self.to.send(b).is_ok() || { self.waiting.fetch_sub(1, Ordering::SeqCst); false }
    }
}

struct Keep {
    spec: Spec,
    st: Status,
    screen: Screen,
    group: Group,
    clients: Vec<Client>,
    next: u64,
    /// Which run of a command this is: output of an earlier one's leftovers is dropped.
    run: u64,
    master: Option<Term>,
    input: Option<Input>,
    ended: Instant,
    crashes: Vec<Instant>,
    /// It crashed, and is resumed after this many seconds.
    again: Option<u64>,
    /// It's being quit to be started again.
    turning: bool,
    /// Something was put in its input and not sent off yet.
    unsent: bool,
    socket: i32,
    ooms: u64,
    /// When it was last given something to do (ms), and the file its conversation is in.
    asked: u64,
    file: Option<std::path::PathBuf>,
    facts: facts::Reader,
    /// What was last put on record of its screen.
    shown: String,
}
type K = Arc<Mutex<Keep>>;
fn lock(k: &K) -> MutexGuard<'_, Keep> { k.lock().unwrap_or_else(|e| e.into_inner()) }

/// Held (shared) by what mustn't be cut in half by a new version taking over: a request being answered, a look around.
static QUIET: RwLock<()> = RwLock::new(());

pub fn main(id: &str, moved: bool, check: bool, back: bool) -> Res<()> {
    if check { return restored(id).map(|_| println!("ok")) }
    let build = build().to_string();
    let spec = load(id)?;
    // Taken over from a version that had its files under its name.
    if spec.id != id { for f in [spec_path, sock_path, log_path, moved_path] { let _ = fs::rename(f(id)?, f(&spec.id)?); } }
    let id = &spec.id.clone();
    let group = Group::new(&spec.id, spec.memory)?;
    let t0 = Instant::now();
    let (k, l) = if moved {
        let (m, screen) = restored(id)?;
        let _ = fs::remove_file(moved_path(id)?);
        for p in &m.sids { group.leads(*p) }
        let ago = |s: u64| t0.checked_sub(Duration::from_secs(s)).unwrap_or(t0);
        let st = Status { build, clients: 0, ..m.st };
        let k: K = Arc::new(Mutex::new(Keep { spec, st, screen, group, clients: vec![], next: 0, run: m.run, master: None, input: None, ended: t0, crashes: m.crashes.iter().map(|s| ago(*s)).collect(), ooms: m.ooms, asked: m.asked, file: None, facts: Default::default(), again: m.again, turning: false, unsent: m.unsent, socket: m.socket, shown: String::new() }));
        let pid = lock(&k).st.pid;
        if let (Some(fd), Some(pid)) = (m.master, pid) { follow(&k, lock(&k), pid, Term::handed(fd)?) }
        if let Some(wait) = m.again { again(&k, m.run, wait) }
        if lock(&k).st.to.is_some() { move_later(&k) }
        { let g = lock(&k); if g.st.state == "ended" && g.spec.kind == "shell" && g.st.why.ends_with(STILL) { till_over(&k, m.run) } }
        (k, Listener::handed(m.socket)?)
    } else {
        let path = sock_path(id)?;
        let _ = fs::remove_file(&path);
        let l = Listener::on(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let size = Size { cols: 120, rows: 40 };
        let st = Status { id: spec.id.clone(), name: spec.name.clone(), called: spec.called.clone().unwrap_or_else(|| spec.name.clone()), kind: spec.kind.clone(), cwd: spec.cwd.clone(), account: spec.account.clone(), parent: spec.parent.clone(), helper: spec.helper, session: spec.session.clone(), created: spec.created, since: now(), memory_limit: spec.memory, cols: size.cols, rows: size.rows, build, ..Default::default() };
        let light = config()?.theme == "light";
        let k: K = Arc::new(Mutex::new(Keep { spec, st, screen: Screen::new(size, light), group, clients: vec![], next: 0, run: 0, master: None, input: None, ended: t0, crashes: vec![], ooms: 0, asked: now_ms(), file: None, facts: Default::default(), again: None, turning: false, unsent: false, socket: l.number(), shown: String::new() }));
        match kept::get(id).filter(|_| back) { Some(r) => bring_back(&k, r.ended), None => start(&k, false) }
        (k, l)
    };
    { let g = lock(&k); g.record((g.st.state == "ended").then(|| g.st.why.clone())) }
    let q = k.clone();
    sys::on_quit(move || going_down(&q));
    let t = k.clone();
    thread::spawn(move || watch(&t));
    loop {
        let Ok(c) = l.accept() else { continue };
        let k = k.clone();
        // No room for another one at the moment: whoever it is asks again.
        let _ = thread::Builder::new().spawn(move || { let _ = serve(&k, c); });
    }
}

/// As it was before the machine was restarted: an agent in its conversation, waiting; a shell in its folder, under what was
/// on its screen. What can't go on is shown as it was, ended.
fn bring_back(k: &K, ended: Option<String>) {
    let mut g = lock(k);
    let agent = agents::can_resume(&g.spec.kind) && g.spec.session.is_some();
    let runs = ended.is_none() && (agent || g.spec.kind == "shell" || g.spec.boot);
    if !(runs && agent) {
        if let Some(t) = kept::screen(&g.spec.id) {
            g.shown = t.clone();
            let t = format!("{}\x1b[0m\r\n\x1b[2m── from before the restart ──\x1b[0m\r\n", t.replace('\n', "\r\n"));
            g.screen.feed(t.as_bytes());
        }
    }
    if runs { drop(g); return start(k, false) }
    g.st.state = "ended".into();
    g.st.why = ended.unwrap_or_else(|| "was running when the machine went down".into());
    g.ended = Instant::now();
    let (what, why) = (g.spec.name.clone(), g.st.why.clone());
    let next = choices(&g.spec.kind);
    g.say_ended(&what, &why, &next);
    let left = g.spec.kind == "shell" && why.ends_with(STILL);
    g.record(Some(why));
    if left { let run = g.run; drop(g); till_over(k, run) }
}

fn choices(kind: &str) -> String { format!("\x1b[1mr\x1b[22m {}   \x1b[1ms\x1b[22m shell here   \x1b[1mx\x1b[22m remove", if agents::can_resume(kind) { "resume" } else { "start again" }) }

/// The machine is going down (or its service is stopped): all is put on record, and what runs is asked to quit first.
fn going_down(k: &K) {
    // Kept to the end, so that what ends now isn't taken for having ended by itself.
    let mut g = lock(k);
    if g.st.pid.is_some() { g.record_screen(); g.record(None) }
    if let Some(p) = g.st.pid.filter(|_| g.spec.kind != "shell" && g.st.state != "shell") {
        sys::stop(p, false, &g.group);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || { sys::wait(p); let _ = tx.send(()); });
        let _ = rx.recv_timeout(Duration::from_secs(4));
    }
    std::process::exit(0);
}

/// A keeper as its next version takes it over. Fields are only ever added, with a default: the version before wrote it.
#[derive(Serialize, Deserialize)]
struct Moved {
    st: Status,
    run: u64,
    /// The session's terminal and the keeper's socket, open under these numbers.
    master: Option<i32>,
    socket: i32,
    /// Seconds since each crash; how long until it's resumed from the last, when that's to come.
    crashes: Vec<u64>,
    again: Option<u64>,
    ooms: u64,
    asked: u64,
    #[serde(default)]
    unsent: bool,
    sids: Vec<i32>,
    /// What the screen shows, to check the drawing of it against.
    text: String,
}

fn restored(id: &str) -> Res<(Moved, Screen)> {
    let b = fs::read(moved_path(id)?).map_err(|e| e.to_string())?;
    let i = b.iter().position(|c| *c == b'\n').ok_or("cut short")?;
    let m: Moved = serde_json::from_slice(&b[..i]).map_err(|e| e.to_string())?;
    let mut s = Screen::new(Size { cols: m.st.cols, rows: m.st.rows }, config()?.theme == "light");
    s.feed(&b[i + 1..]);
    // Versions before 0.1.0 wrote a tab as one.
    if s.text(0) != m.text.replace('\t', " ") { return Err("the screen doesn't come out the same".into()) }
    Ok((m, s))
}

/// Carry on as another build of afk, in this same process: what runs in the session, its terminal and the keeper's socket
/// stay as they are. The new program shows first that it can take the session over; if it can't, nothing changes.
fn upgrade(k: &K, bin: &str) -> Res<Value> {
    if !sys::HANDS_OVER { return Err("On Windows a session stays on the version it was started with; new ones get the new version.".into()) }
    let _alone = QUIET.write().unwrap_or_else(|e| e.into_inner());
    let until = Instant::now() + Duration::from_secs(3);
    let mut g = loop {
        let g = lock(k);
        if g.input.as_ref().is_none_or(|i| i.waiting.load(Ordering::SeqCst) == 0) { break g }
        drop(g);
        if Instant::now() > until { return Err("What was typed into it hasn't all been read yet; try again later.".into()) }
        thread::sleep(Duration::from_millis(5));
    };
    let (id, name) = (g.spec.id.clone(), g.spec.name.clone());
    let path = moved_path(&id)?;
    let screen = g.screen.carry();
    let m = Moved { run: g.run, master: g.master.as_ref().map(|m| m.number()), socket: g.socket, crashes: g.crashes.iter().map(|t| t.elapsed().as_secs()).collect(), again: g.again, ooms: g.ooms, asked: g.asked, unsent: g.unsent, sids: g.group.led(), text: g.screen.text(0), st: g.st.clone() };
    let mut b = serde_json::to_vec(&m).unwrap();
    b.push(b'\n');
    b.extend(screen);
    let _ = fs::remove_file(&path);
    let r = sys::private(fs::OpenOptions::new().create_new(true).write(true)).open(&path).and_then(|mut f| f.write_all(&b)).map_err(|e| e.to_string())
        .and_then(|_| tried(bin, &id))
        .and_then(|_| {
            let fds: Vec<i32> = m.master.into_iter().chain([m.socket]).collect();
            Err::<(), _>(sys::become_version(bin, &["keep", &id, &name, "--moved"], &fds))
        });
    let _ = fs::remove_file(&path);
    Err(format!("It stays on the version it has: {}", r.unwrap_err()))
}

/// The new program reads what it would take over, and says so.
fn tried(bin: &str, id: &str) -> Res<()> {
    let mut c = Command::new(bin).args(["keep", id, "--check"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{bin}: {e}"))?;
    let until = Instant::now() + Duration::from_secs(5);
    while c.try_wait().map_err(|e| e.to_string())?.is_none() {
        if Instant::now() > until { let _ = c.kill(); let _ = c.wait(); return Err("the new one didn't answer".into()) }
        thread::sleep(Duration::from_millis(2));
    }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() && o.stdout == b"ok\n" { return Ok(()) }
    Err(format!("the new one can't take it over ({})", String::from_utf8_lossy(&o.stderr).trim()))
}

/// Run the session's command (or a shell in its place), in a terminal of its own.
fn start(k: &K, shell: bool) {
    let mut g = lock(k);
    if g.st.pid.is_some() { return }
    let made = if shell { agents::command(&mut g.spec.clone()).map(|(_, e)| (agents::shell(&g.spec), e)) } else { let mut s = g.spec.clone(); let r = agents::command(&mut s); g.spec = s; r };
    g.st.session = g.spec.session.clone();
    let _ = save(&g.spec);
    g.record(None);
    g.run += 1;
    g.again = None;
    g.st.since = now();
    let r = made.and_then(|(cmd, env)| spawn(&g, &cmd, &env).map_err(|e| format!("{}: {e}", cmd[0])));
    let (pid, master) = match r {
        Ok(x) => x,
        Err(e) => return ended(k, g, None, Some(format!("couldn't start: {e}"))),
    };
    g.st.pid = Some(pid);
    g.group.leads(pid);
    g.st.state = if shell { "shell" } else { "running" }.into();
    g.st.why.clear();
    g.st.again = 0;
    g.st.code = None;
    g.ooms = g.group.oom_kills();
    follow(k, g, pid, master);
}

/// Pass what's typed to the program, take in what it writes, and notice when it ends.
fn follow(k: &K, mut g: MutexGuard<Keep>, pid: i32, master: Term) {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let (mut rd, mut wr) = (master.output().unwrap(), master.input().unwrap());
    let waiting = Arc::new(AtomicUsize::new(0));
    g.master = Some(master);
    g.input = Some(Input { to: tx, waiting: waiting.clone() });
    let run = g.run;
    g.tell();
    drop(g);
    thread::spawn(move || for b in rx { let r = wr.write_all(&b); waiting.fetch_sub(1, Ordering::SeqCst); if r.is_err() { break } });
    let kr = k.clone();
    let (done, drained) = mpsc::channel::<()>();
    thread::spawn(move || {
        let _done = done;
        let mut b = vec![0; 65536];
        loop {
            // Read only with the keeper in hand, so nothing is ever read and not yet on the screen when another version takes over.
            // Where that can't happen (Windows, where one can't wait for output either), it's read first.
            let early = if sys::HANDS_OVER { rd.wait(); None } else { Some(rd.read(&mut b)) };
            let mut g = lock(&kr);
            if g.run != run && early.is_none() { break }
            // Its terminal is closing, which takes someone reading what's left.
            if early.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|n| *n > 0)) && (g.run != run || g.master.is_none()) { continue }
            match early.unwrap_or_else(|| rd.read(&mut b)) {
                Ok(0) => break,
                Ok(n) => g.output(&b[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    let kw = k.clone();
    thread::spawn(move || {
        // Seen first, and taken note of (which can be done once) with the keeper in hand.
        sys::wait(pid);
        // What it wrote last comes first; something it left behind may hold the terminal open, so not for long.
        let _ = drained.recv_timeout(Duration::from_millis(150));
        let g = lock(&kw);
        ended(&kw, g, sys::reap(pid), None);
    });
}

fn spawn(g: &Keep, cmd: &[String], env: &[(String, String)]) -> Result<(i32, Term), String> {
    if cmd.is_empty() { return Err("no command".into()) }
    let path = g.spec.env.get("PATH").cloned().unwrap_or_default();
    // One given by its place is found from the session's folder.
    let p = std::path::Path::new(&cmd[0]);
    let first = if p.is_relative() && p.components().count() > 1 || cmd[0].starts_with("./") { std::path::Path::new(&g.spec.cwd).join(p).to_string_lossy().to_string() } else { cmd[0].clone() };
    let bin = agents::find(&first, &path).ok_or("not found on this machine's PATH")?;
    if !std::path::Path::new(&g.spec.cwd).is_dir() { return Err(format!("the folder {} is gone", g.spec.cwd)) }
    let mut all = g.spec.env.clone();
    if g.spec.account.is_some() { for k in agents::KEYS { all.remove(*k); } }
    all.extend(env.iter().cloned().chain([("AFK_SESSION".into(), g.spec.id.clone()), ("AFK_ID".into(), g.spec.id.clone())]).chain(std::env::var("AFK_DIR").map(|d| ("AFK_DIR".into(), d))));
    sys::spawn(Launch { bin, args: &cmd[1..], env: all, cwd: &g.spec.cwd, cols: g.screen.size.cols, rows: g.screen.size.rows }, &g.group)
}

fn ended<'a>(k: &'a K, mut g: MutexGuard<'a, Keep>, s: Option<Exit>, failed: Option<String>) {
    let was_shell = g.st.state == "shell";
    // Which of its terminal sessions have anything left in them is looked up now, before their numbers can be someone else's.
    if !sys::LIMITS { g.group.pids(None); }
    let oom = g.group.oom_kills() > g.ooms;
    let code = s.and_then(|s| s.code);
    let (why, crash) = failed.clone().map(|f| (f, false)).unwrap_or_else(|| s.unwrap_or_default().why(oom));
    let lasted = Duration::from_secs(now().saturating_sub(g.st.since));
    g.st.pid = None;
    g.master = None;
    g.input = None;
    g.ended = Instant::now();
    g.st.since = now();
    g.st.state = "ended".into();
    g.st.code = code;
    g.st.why = why.clone();
    // Killed: perhaps the machine is going down, and it should be back after. This process is ended too then.
    let forced = code.is_none_or(|c| !(0..=128).contains(&c)) && failed.is_none();
    // A shell you leave is done with, unless it never got going.
    let left = g.spec.kind == "shell" && code.is_some() && (code == Some(0) || lasted > Duration::from_secs(2));
    // What it left running on purpose (nohup) isn't ended with it: the session stays for as long as that takes.
    let (mut still, run) = (vec![], g.run);
    if left {
        for _ in 0..10 {
            still = lingering(&g.group);
            if still.is_empty() { break }
            drop(g);
            thread::sleep(Duration::from_millis(100));
            g = lock(k);
            if g.run != run { return }
        }
    }
    if !still.is_empty() {
        g.st.why = format!("{why}, with {}{STILL}", worktrees::some(&still));
        till_over(k, run);
    }
    let why = g.st.why.clone();
    if (left && still.is_empty()) || (g.spec.autoremove && code == Some(0) && !g.turning) {
        if forced { let run = g.run; drop(g); thread::sleep(Duration::from_secs(1)); g = lock(k); if g.run != run { return } }
        return remove(g)
    }
    let (kr, run) = (k.clone(), g.run);
    thread::spawn(move || {
        if forced { thread::sleep(Duration::from_secs(1)) }
        let g = lock(&kr);
        if g.run == run && g.st.state == "ended" { let why = g.st.why.clone(); g.record(g.again.is_none().then_some(why)) }
    });
    // Codex has had its task by now, though which conversation it's in may not be known yet.
    if g.spec.kind == "codex" && !was_shell && lasted > Duration::from_secs(5) && g.spec.prompt.take().is_some() { let _ = save(&g.spec); }
    g.crashes.retain(|t| t.elapsed() < Duration::from_secs(3600));
    let back = crash && !was_shell && agents::can_resume(&g.spec.kind) && g.crashes.len() < 3;
    let what = if was_shell { "The shell".into() } else { g.spec.name.clone() };
    let wait = [2, 10, 30][g.crashes.len().min(2)];
    let next = if back { format!("Resuming in {wait} s ({} of 3 this hour)", g.crashes.len() + 1) } else { choices(&g.spec.kind) };
    g.record_screen();
    g.say_ended(&what, &why, &next);
    g.st.again = if back { wait } else { 0 };
    g.tell();
    if back {
        g.crashes.push(Instant::now());
        g.st.restarts += 1;
        g.again = Some(wait);
        again(k, g.run, wait);
    }
}

/// A shell that was left goes when what it left running is done.
fn till_over(k: &K, run: u64) {
    let k = k.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(3));
        let _quiet = QUIET.read().unwrap_or_else(|e| e.into_inner());
        let group = lock(&k).group.clone();
        let over = lingering(&group).is_empty();
        let g = lock(&k);
        if g.run != run || g.st.state != "ended" { return }
        if over { return remove(g) }
    });
}

const STILL: &str = " still running";
/// What a session's programs left running, by name, without the helpers that stay in the background of anything.
fn lingering(g: &Group) -> Vec<String> {
    let mut v: Vec<String> = g.pids(None).into_iter().filter_map(sys::args).filter_map(|a| a.first().map(|a| a.rsplit(['/', '\\']).next().unwrap_or(a).trim_start_matches('-').to_string())).filter(|n| !n.is_empty() && !["ssh-agent", "gpg-agent", "scdaemon", "keyboxd", "dirmngr", "dbus-daemon", "conhost.exe"].contains(&n.as_str()) && !n.contains("[mux]")).collect();
    v.sort();
    v.dedup();
    v
}

fn again(k: &K, run: u64, wait: u64) {
    let k = k.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(wait));
        if lock(&k).run == run { start(&k, false) }
    });
}

/// Everything of the session ended, its files gone, and the keeper with it.
fn remove(mut g: MutexGuard<Keep>) {
    let gone = g.group.end(g.st.pid);
    // Nothing is put on record any more.
    g.spec.autoremove = true;
    forget(&g.spec.id);
    for c in g.clients.drain(..) { c.push(b'x', if gone { b"" } else { b"some of its processes wouldn't end" }); c.shut() }
    // Kept to the end, so that nothing is started in it meanwhile.
    thread::sleep(Duration::from_millis(30));
    std::process::exit(0);
}

impl Keep {
    fn say_ended(&mut self, what: &str, why: &str, next: &str) {
        let mut o = self.screen.after_exit();
        o.extend(format!("\r\n\x1b[7m {what} {why} \x1b[0m\r\n{next}\r\n").bytes());
        self.output(&o);
    }
    /// What lasts of it, for after a reboot. One that goes when it's done isn't brought back.
    fn record(&self, ended: Option<String>) { if !self.spec.autoremove { let _ = kept::put(&self.spec, ended); } }
    fn record_screen(&mut self) {
        if self.spec.autoremove { return }
        let t = self.screen.lines(kept::LINES);
        if t != self.shown && kept::put_screen(&self.spec.id, &t).is_ok() { self.shown = t }
    }
    fn turn(&self, said: bool) -> agents::Turn {
        self.st.pid.filter(|_| self.st.state == "running").map(|p| agents::turn(&self.spec, p, self.file.as_deref(), said)).unwrap_or_default()
    }
    fn output(&mut self, b: &[u8]) {
        let (reply, pass) = self.screen.feed(b);
        // A program that asks and never reads the answers would have them pile up.
        if !reply.is_empty() { if let Some(i) = self.input.as_ref().filter(|i| i.waiting.load(Ordering::SeqCst) < 64) { i.put(reply); } }
        if pass.is_empty() { return }
        let behind: Vec<usize> = self.clients.iter().enumerate().filter(|(_, c)| !c.push(b'o', &pass)).map(|(i, _)| i).collect();
        for i in behind { self.redraw(i, false) }
        let t = self.screen.title();
        if t != self.st.title { self.st.title = t; self.tell() }
    }
    fn redraw(&mut self, i: usize, first: bool) {
        let browser = self.clients[i].browser;
        let d = self.screen.draw(if browser { 5000 } else if first { 1000 } else { 0 }, browser);
        self.clients[i].push(b'o', &d);
    }
    fn tell(&mut self) {
        self.st.clients = self.clients.len();
        let s = serde_json::to_vec(&self.st).unwrap();
        // One that's too far behind loses what was on its way to it, and gets the screen as it is.
        let behind: Vec<usize> = self.clients.iter().enumerate().filter(|(_, c)| !c.push(b's', &s)).map(|(i, _)| i).collect();
        for i in behind { self.clients[i].push(b's', &s); self.redraw(i, false) }
    }
    fn resize(&mut self, size: Size) {
        let size = Size { cols: size.cols.clamp(10, 500), rows: size.rows.clamp(3, 300) };
        if (size.cols, size.rows) == (self.screen.size.cols, self.screen.size.rows) { return }
        self.screen.resize(size);
        (self.st.cols, self.st.rows) = (size.cols, size.rows);
        self.tell();
        for i in 0..self.clients.len() { self.redraw(i, false) }
        if let Some(m) = &self.master {
            m.resize(size.cols, size.rows);
        }
    }
}

/// Whether it's only the mouse moving with no button down, or a window saying it's left.
fn passing(mut b: &[u8]) -> bool {
    if b.is_empty() { return false }
    while !b.is_empty() {
        let code = |c: u32| c & 32 > 0 && c & 3 == 3 && c < 64;
        b = if let Some(r) = b.strip_prefix(b"\x1b[O") { r }
            else if let Some(r) = b.strip_prefix(b"\x1b[<") {
                let Some(end) = r.iter().position(|c| matches!(c, b'M' | b'm')) else { return false };
                if !std::str::from_utf8(&r[..end]).ok().and_then(|s| s.split(';').next()?.parse().ok()).is_some_and(code) { return false }
                &r[end + 1..]
            }
            else if let Some(r) = b.strip_prefix(b"\x1b[M").filter(|r| r.len() >= 3 && r[0] >= 32 && code(r[0] as u32 - 32)) { &r[3..] }
            else { return false };
    }
    true
}

fn typed(k: &K, b: Vec<u8>) {
    let mut g = lock(k);
    if g.input.is_some() {
        // Not the mouse, an arrow and the like; a paste is.
        if b.ends_with(b"\r") { g.unsent = false } else if !b.starts_with(b"\x1b") || b.starts_with(b"\x1b[200~") { g.unsent = true }
    }
    if let Some(i) = &g.input { i.put(b); return }
    // Ended: single keys choose what's next. Not at once, as someone may be in the middle of typing to it.
    if g.ended.elapsed() < Duration::from_millis(1200) { return }
    match b.as_slice() {
        b"r" => { drop(g); start(k, false) }
        b"s" => { drop(g); start(k, true) }
        b"x" => remove(g),
        _ => {}
    }
}

fn serve(k: &K, c: Conn) -> io::Result<()> {
    let mut rd = BufReader::new(c.try_clone()?);
    let mut line = String::new();
    rd.read_line(&mut line)?;
    let q: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
    let mut w = c;
    if q["op"] == "attach" { return attach(k, rd, w, &q) }
    // No answer means it wasn't done: a new version took over first, and it can be asked again.
    let quiet = (q["op"] != "upgrade").then(|| QUIET.read().unwrap_or_else(|e| e.into_inner()));
    let a = answer(k, &q).unwrap_or_else(|e| json!({ "error": e }));
    let r = w.write_all(format!("{a}\n").as_bytes());
    drop(quiet);
    r
}

fn answer(k: &K, q: &Value) -> Res<Value> {
    match q["op"].as_str().unwrap_or("") {
        "status" => {
            let mut g = lock(k);
            let pid = g.st.pid;
            let brief = q["brief"] == true;
            let pids = if brief { pid.into_iter().collect() } else { g.group.pids(pid) };
            if !brief { g.st.processes = pids.len() }
            g.st.cwds = worktrees::cwds(&pids).iter().map(|c| c.to_string_lossy().to_string()).collect();
            let mut t = g.turn(false);
            if t.state == "busy" && agents::menu(&g.screen.text(0)) { t.state = "waiting".into() }
            (g.st.turn, g.st.turn_at) = (t.state, t.at);
            { let g = &mut *g; g.facts.read(g.file.as_deref(), &mut g.st) }
            g.st.memory = g.group.memory();
            g.st.runs = g.master.as_ref().and_then(|m| m.front(pid, &g.group)).unwrap_or_default();
            g.st.clients = g.clients.len();
            let mut v = serde_json::to_value(&g.st).unwrap();
            // On a login it says so itself, and what was said to the key before this one is no matter.
            if !g.st.trouble.is_empty() && keys::since(&g.spec.kind, g.spec.account.as_deref().unwrap_or("default")).is_none_or(|t| t > g.st.trouble_at) { v["trouble"] = json!("") }
            Ok(v)
        }
        "procs" => { let (group, pid) = { let g = lock(k); (g.group.clone(), g.st.pid) }; Ok(json!({ "processes": procs::list(&group, pid) })) }
        "kill" => {
            let (group, pid) = { let g = lock(k); (g.group.clone(), g.st.pid) };
            let p = q["pid"].as_i64().and_then(|p| i32::try_from(p).ok()).filter(|p| *p > 1).ok_or("which process?")?;
            let (said, gone) = procs::stop(&group, pid, p, q["started"].as_u64(), q["force"] == true)?;
            Ok(json!({ "ok": true, "said": said, "gone": gone }))
        }
        "text" => {
            let mut g = lock(k);
            let h = q["history"].as_u64().unwrap_or(0) as usize;
            let (x, y) = g.screen.cursor();
            let text = if q["whole"] == true { g.screen.whole() } else if q["ansi"] == true { g.screen.lines(h) } else { g.screen.text(h) };
            Ok(json!({ "text": text, "cols": g.screen.size.cols, "rows": g.screen.size.rows, "cursor": [x, y] }))
        }
        // Where it is with what it was last asked, and its answer.
        "result" => {
            let mut g = lock(k);
            // Looked for now and then only, which may be a while from now.
            if g.file.is_none() { g.file = agents::transcript(&g.spec) }
            let mut t = g.turn(true);
            if t.state == "busy" && agents::menu(&g.screen.text(0)) { t.state = "waiting".into() }
            Ok(json!({ "kind": g.spec.kind, "cut": t.cut, "state": if g.turning { "running" } else { &g.st.state }, "why": g.st.why, "turn": t.state, "fresh": t.at >= g.asked, "for": now_ms().saturating_sub(t.at), "said": t.said }))
        }
        "send" => {
            if q["text"].is_string() && q["enter"] == true && q["force"] != true {
                let mut g = lock(k);
                if agents::is_agent(&g.spec.kind) && g.st.state == "running" && agents::menu(&g.screen.text(0)) { return Err("It shows a menu, and a typed line would pick from it. Look with `afk screen`, answer with --key (e.g. --key esc).".into()) }
            }
            let (paste, app, run) = { let g = lock(k); if g.input.is_none() { return Err("Nothing is running in it.".into()) } (g.screen.pastes(), g.screen.app_cursor(), g.run) };
            let send = |b: Vec<u8>| { let g = lock(k); if g.run == run && g.input.as_ref().is_some_and(|i| i.put(b)) { Ok(()) } else { Err("It just ended.".to_string()) } };
            if let Some(t) = q["text"].as_str().filter(|_| q["typed"] == true) { send(t.as_bytes().to_vec())? }
            else if let Some(t) = q["text"].as_str().filter(|t| !t.is_empty()) {
                // The mark that ends a paste, also one that's left when another is taken out of it: what follows would be typed.
                let mut t = t.to_string();
                while t.contains("\x1b[201~") { t = t.replace("\x1b[201~", "") }
                let t = t.replace("\r\n", "\n").replace('\n', "\r");
                send(if paste { format!("\x1b[200~{t}\x1b[201~") } else { t }.into_bytes())?;
            }
            // An Enter is something to do for it when there was something to send off or to answer.
            let mut picks = { let mut g = lock(k); g.unsent = q["enter"] != true && (g.unsent || q["text"].is_string()); g.unsent || g.turn(false).state != "idle" || agents::menu(&g.screen.text(0)) };
            for key in q["keys"].as_array().into_iter().flatten().filter_map(|k| k.as_str()) {
                send(key_bytes(key, app).ok_or(format!("I don't know the key {key}"))?)?;
                thread::sleep(Duration::from_millis(20));
                if key == "enter" { let mut g = lock(k); if picks { g.asked = now_ms() } g.unsent = false }
                // One that types something.
                else if key.chars().count() == 1 || key == "space" { picks = true; lock(k).unsent = q["enter"] != true }
            }
            if q["enter"] == true {
                // Agents take an Enter that comes along with a paste as part of it.
                if q["text"].is_string() { thread::sleep(Duration::from_millis(150)) }
                send(b"\r".to_vec())?;
                lock(k).asked = now_ms();
            }
            Ok(json!({ "ok": true }))
        }
        op @ ("resume" | "shell") => {
            if let Some(a) = q["account"].as_str().filter(|_| q["ready"] != true) {
                let s = { let g = lock(k); if g.st.pid.is_some() { return Err("It's running.".into()) } g.spec.clone() };
                accounts::ready(&s, a)?;
            }
            {
                let mut g = lock(k);
                if g.st.pid.is_some() { return Err("It's running.".into()) }
                if let Some(a) = q["account"].as_str() {
                    let a = Some(a.to_string()).filter(|a| a != "default");
                    g.st.account = a.clone();
                    g.st.to = None;
                    g.spec.account = a;
                    g.file = None;
                }
            }
            start(k, op == "shell");
            Ok(json!({ "ok": true }))
        }
        // On another account: at once where that can be, else restarted there, when it's done with what it's doing.
        "move" => {
            let to = q["account"].as_str().ok_or("to which account?")?.to_string();
            let s = lock(k).spec.clone();
            if !agents::can_resume(&s.kind) { return Err("Only Claude Code and Codex have accounts here.".into()) }
            // Or on the one it's on, started again there: it has another key.
            let again = q["again"] == true && s.account.as_deref().unwrap_or("default") == to;
            let said = |t: String| Ok(json!({ "ok": true, "again": again, "said": t }));
            if !again && s.account.as_deref().unwrap_or("default") == to {
                let mut g = lock(k);
                let was = g.st.to.take();
                g.tell();
                return said(if was.is_some() { format!("stays on {to}") } else { format!("is on {to} already") })
            }
            accounts::ready(&s, &to)?;
            {
                let mut g = lock(k);
                if !again && g.st.pid.is_some() && accounts::switch(&g.spec, &to)? {
                    let a = Some(to.clone()).filter(|a| a != "default");
                    g.st.account = a.clone();
                    g.st.to = None;
                    g.spec.account = a;
                    g.file = None;
                    let _ = save(&g.spec);
                    g.record(None);
                    g.tell();
                    return said(format!("is on {to} from its next request on"))
                }
            }
            if q["force"] != true {
                if let Some(why) = occupied(k) {
                    let mut g = lock(k);
                    let new = g.st.to.replace(to.clone()).is_none();
                    g.tell();
                    drop(g);
                    if new { move_later(k) }
                    return Ok(json!({ "ok": true, "later": true, "again": again, "said": if again { format!("restarts with it when it's done: {why}") } else { format!("moves to {to} when it's done: {why}") } }))
                }
            }
            answer(k, &json!({ "op": "restart", "account": to, "force": true }))?;
            said(if again { "carries on with it".into() } else { format!("carries on on {to}") })
        }
        // Quit and carried on in the same conversation: with a new version, or on another account.
        "restart" => {
            // Whether it can go on there is known before it's stopped.
            if let Some(a) = q["account"].as_str() { let s = lock(k).spec.clone(); if !agents::can_resume(&s.kind) { return Err("Only Claude Code and Codex have accounts here.".into()) } accounts::ready(&s, a)?; }
            let pid = {
                let mut g = lock(k);
                if !agents::can_resume(&g.spec.kind) { return Err("Only Claude Code and Codex can be restarted in their conversation.".into()) }
                let busy = matches!(g.turn(false).state.as_str(), "busy" | "waiting") || agents::menu(&g.screen.text(0));
                if busy && q["force"] != true { return Err("It's in the middle of something; --force restarts it anyway.".into()) }
                if g.st.state == "shell" && q["force"] != true { return Err("A shell is open in its place; --force ends that.".into()) }
                if g.st.state == "running" && g.spec.session.is_none() { return Err("Its conversation isn't known yet; try again in a moment.".into()) }
                g.st.pid
            };
            struct Turning<'a>(&'a K);
            impl Drop for Turning<'_> { fn drop(&mut self) { lock(self.0).turning = false } }
            lock(k).turning = true;
            let _turning = Turning(k);
            if let Some(p) = pid {
                for (hard, tries) in [(false, 60), (true, 40)] {
                    if lock(k).st.pid != Some(p) { break }
                    let group = lock(k).group.clone();
                    sys::stop(p, hard, &group);
                    for _ in 0..tries { if lock(k).st.pid != Some(p) { break } thread::sleep(Duration::from_millis(100)) }
                }
                if lock(k).st.pid == Some(p) { return Err("It wouldn't quit.".into()) }
            }
            let mut r = q.clone();
            r["op"] = json!("resume");
            r["ready"] = json!(true);
            answer(k, &r)
        }
        "rename" => {
            let mut g = lock(k);
            let to = q["to"].as_str().ok_or("to what?")?;
            let mut s = g.spec.clone();
            // Other programs know an agent by the name it started with, also after a restart.
            if s.called.is_none() { s.called = Some(s.name.clone()) }
            s.name = to.into();
            save(&s)?;
            g.spec = s;
            g.record((g.st.state == "ended").then(|| g.st.why.clone()));
            g.st.name = to.into();
            g.tell();
            Ok(json!({ "ok": true }))
        }
        "upgrade" => upgrade(k, q["bin"].as_str().ok_or("to what?")?),
        "remove" => { remove(lock(k)); Ok(Value::Null) }
        _ => Err("unknown request".into()),
    }
}

pub fn key_bytes(key: &str, app: bool) -> Option<Vec<u8>> {
    let arrow = |c: char| format!("\x1b{}{c}", if app { 'O' } else { '[' }).into_bytes();
    Some(match key {
        "enter" => b"\r".to_vec(), "tab" => b"\t".to_vec(), "esc" => b"\x1b".to_vec(), "space" => b" ".to_vec(), "backspace" => b"\x7f".to_vec(),
        "up" => arrow('A'), "down" => arrow('B'), "right" => arrow('C'), "left" => arrow('D'), "home" => arrow('H'), "end" => arrow('F'),
        "shift-tab" => b"\x1b[Z".to_vec(), "delete" => b"\x1b[3~".to_vec(), "pageup" => b"\x1b[5~".to_vec(), "pagedown" => b"\x1b[6~".to_vec(),
        _ => {
            if key.len() == 1 && key.is_ascii() { return Some(key.as_bytes().to_vec()) }
            let c = key.strip_prefix("ctrl-").filter(|c| c.len() == 1)?.as_bytes()[0];
            if c.is_ascii_lowercase() { vec![c & 0x1f] } else { return None }
        }
    })
}

fn attach(k: &K, mut rd: BufReader<Conn>, w: Conn, q: &Value) -> io::Result<()> {
    let n = |f: &str, d: u64| q[f].as_u64().unwrap_or(d).min(1000) as u16;
    let size = Size { cols: n("cols", 120), rows: n("rows", 40) };
    let out = Arc::new((Mutex::new(Out::default()), Condvar::new()));
    let id = {
        let mut g = lock(k);
        g.next += 1;
        let id = g.next;
        g.resize(size);
        g.clients.push(Client { id, out: out.clone(), size, browser: q["browser"] == true });
        g.tell();
        let i = g.clients.len() - 1;
        g.redraw(i, true);
        id
    };
    let mut wr = w.try_clone()?;
    thread::spawn(move || {
        loop {
            let mut o = out.0.lock().unwrap();
            while o.q.is_empty() && !o.shut { o = out.1.wait(o).unwrap() }
            let Some(b) = o.q.pop_front() else { break };
            o.bytes = o.bytes.saturating_sub(b.len() - 5);
            drop(o);
            if wr.write_all(&b).is_err() { break }
        }
        let _ = wr.shutdown(std::net::Shutdown::Both);
    });
    while let Ok((t, b)) = read_frame(&mut rd) {
        match t {
            b'i' => {
                // Whoever types or clicks has the session at their size; not who only moves the mouse over it or leaves it.
                if !passing(&b) { let mut g = lock(k); if let Some(s) = g.clients.iter().find(|c| c.id == id).map(|c| c.size) { g.resize(s) } }
                typed(k, b)
            }
            b'r' => {
                let s = String::from_utf8_lossy(&b).to_string();
                let mut p = s.split(' ').filter_map(|x| x.parse::<u16>().ok());
                if let (Some(cols), Some(rows)) = (p.next(), p.next()) {
                    let mut g = lock(k);
                    if let Some(c) = g.clients.iter_mut().find(|c| c.id == id) { c.size = Size { cols, rows } }
                    g.resize(Size { cols, rows });
                }
            }
            _ => {}
        }
    }
    let mut g = lock(k);
    if let Some(i) = g.clients.iter().position(|c| c.id == id) { g.clients.remove(i).shut(); g.tell() }
    Ok(())
}

/// Now and then: which conversation the agent is in, and an unfinished screen update shown.
/// What an agent would lose by being restarted now.
fn occupied(k: &K) -> Option<String> {
    let (kind, pid, group) = {
        let mut g = lock(k);
        if g.st.state == "shell" { return Some("a shell is open in its place".into()) }
        if g.st.state != "running" { return None }
        match g.turn(false).state.as_str() { "busy" => return Some("it's working".into()), "waiting" => return Some("it waits for an answer".into()), _ => {} }
        if agents::menu(&g.screen.text(0)) { return Some("it waits for an answer".into()) }
        if g.spec.session.is_none() { return Some("its conversation isn't known yet".into()) }
        (g.spec.kind.clone(), g.st.pid?, g.group.clone())
    };
    agents::behind(&kind, &group.pids(Some(pid))).first().map(|c| format!("it has `{c}` running"))
}

/// It's moved once nothing is lost by it, for a few seconds on end: an agent may be about to go on by itself.
fn move_later(k: &K) {
    let k = k.clone();
    thread::spawn(move || {
        let mut free = 0;
        loop {
            thread::sleep(Duration::from_secs(1));
            let _quiet = QUIET.read().unwrap_or_else(|e| e.into_inner());
            let Some(to) = lock(&k).st.to.clone() else { return };
            {
                // It was quit meanwhile, and isn't started for this: it's on the other account when it's next started.
                let mut g = lock(&k);
                if g.st.pid.is_none() && !g.turning {
                    let a = Some(to.clone()).filter(|a| a != "default");
                    (g.st.account, g.st.to, g.file) = (a.clone(), None, None);
                    g.spec.account = a;
                    let _ = save(&g.spec);
                    let e = (g.st.state == "ended" && g.again.is_none()).then(|| g.st.why.clone());
                    g.record(e);
                    g.tell();
                    return
                }
            }
            free = if occupied(&k).is_none() { free + 1 } else { 0 };
            if free < 3 { continue }
            if let Err(e) = answer(&k, &json!({ "op": "restart", "account": to })) {
                eprintln!("moving to {to}: {e}");
                // Busy again just now; else it can't be done, and it stays.
                if e.contains("--force") { free = 0; continue }
                let mut g = lock(&k);
                g.st.to = None;
                g.tell();
                return
            }
        }
    });
}

fn watch(k: &K) {
    let mut known = std::collections::HashSet::new();
    let every = if cfg!(target_os = "macos") { 15 } else { 3 };
    let mut n = 0;
    loop {
        thread::sleep(Duration::from_secs(every));
        n += 1;
        let _quiet = QUIET.read().unwrap_or_else(|e| e.into_inner());
        let (spec, pid, group) = {
            let mut g = lock(k);
            g.screen.settle(false);
            let Some(p) = g.st.pid else { continue };
            // A shell comes back in the folder it's in; it starts again (`r`, or after a crash) there too.
            if g.spec.kind == "shell" { if let Some(d) = sys::cwd(p).map(|d| d.to_string_lossy().to_string()).filter(|d| *d != g.spec.cwd) { g.spec.cwd = d; g.record(None) } }
            if n % (30 / every) == 0 { g.record_screen() }
            (g.spec.clone(), p, g.group.clone())
        };
        let pids = group.pids(Some(pid));
        worktrees::seen(&spec, &worktrees::cwds(&pids), &mut known);
        if !agents::can_resume(&spec.kind) || lock(k).st.state != "running" { continue }
        if lock(k).file.is_none() { if let Some(f) = agents::transcript(&spec) { lock(k).file = Some(f) } }
        let Some(id) = agents::conversation(&spec, pid, &pids) else { continue };
        let mut g = lock(k);
        if g.st.pid == Some(pid) && g.spec.session.as_ref() != Some(&id) {
            g.spec.session = Some(id.clone());
            g.file = None;
            facts::none(&mut g.st);
            g.st.session = Some(id);
            let _ = save(&g.spec);
            g.record(None);
            g.tell();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn who_only_passes_by() {
        for b in ["\x1b[<35;10;5M", "\x1b[<35;10;5M\x1b[<35;11;5M", "\x1b[<39;1;1M", "\x1b[O", "\x1b[MC!!"] { assert!(super::passing(b.as_bytes()), "{b:?}") }
        for b in ["", "a", "\x1b", "\x1b[A", "\x1b[I", "\x1b[<0;10;5M", "\x1b[<0;10;5m", "\x1b[<32;10;5M", "\x1b[<64;10;5M", "\x1b[<35;10;5Ma", "\x1b[<35;10", "\x1b[M !!"] { assert!(!super::passing(b.as_bytes()), "{b:?}") }
    }
}
