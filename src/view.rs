//! A machine's sessions in this terminal: one at a time, whole, with a bar of tabs under it. The session's screen is kept
//! here as well (as the keeper keeps it) and drawn from that, so switching, scrolling back, selecting and the list of
//! sessions work the same whatever runs in it.

use crate::{accounts::{self, Account}, client::{self, New}, facts, keys, keeper::{frame, read_frame}, procs::Proc, screen::{Screen, Size, RESET}, spec::*, sys::{self, Bell, Conn}};
use serde_json::json;
use std::{
    io::{self, BufReader, IsTerminal, Write},
    sync::mpsc, time::{Duration, Instant},
};

fn size() -> Size { sys::window().map_or(Size { cols: 120, rows: 40 }, |(c, r)| Size { cols: c.max(10), rows: r.max(4) }) }

/// The terminal as it was, once this is dropped.
struct Raw { _was: sys::Raw }
impl Drop for Raw {
    fn drop(&mut self) {
        let mut o = io::stdout();
        let _ = o.write_all(format!("{}\x1b[?1049l\x1b[0m", plain()).as_bytes()).and_then(|_| o.flush());
    }
}

/// Every mode off, on the screen it's in: one of these moves the cursor to the top, which on the shell's own screen would
/// have what comes next written over what was there.
fn plain() -> String { RESET.replace("\x1b[?1049l", "") }

// ---- keys ----

#[derive(Debug, PartialEq, Clone, Copy)]
enum Key { Ch(char), Ctrl(char), Up, Down, Left, Right, Enter, Esc, Back, Tab, BackTab, Other, Nothing }

#[derive(Debug, PartialEq, Clone, Copy)]
struct Mouse { b: u16, x: u16, y: u16, up: bool }

#[derive(Debug, PartialEq)]
enum In { Key(Key, usize), Mouse(Mouse, usize), Paste(usize), More }

/// What the input starts with, and how long it is; More when the rest of it is still to come.
fn first(b: &[u8]) -> In {
    if b[0] != 0x1b {
        let n = match b[0] { 0xc2..=0xdf => 2, 0xe0..=0xef => 3, 0xf0..=0xf4 => 4, _ => 1 };
        if b.len() < n { return In::More }
        return In::Key(match b[0] {
            b'\r' => Key::Enter, b'\t' => Key::Tab, 0x7f | 8 => Key::Back, 0 => Key::Ctrl(' '),
            c @ 1..=0x1a => Key::Ctrl((c + 0x60) as char), c @ 0x1b..=0x1f => Key::Ctrl((c + 0x40) as char),
            _ => std::str::from_utf8(&b[..n]).ok().and_then(|s| s.chars().next()).map_or(Key::Other, Key::Ch),
        }, n);
    }
    match b.get(1) {
        None | Some(0x1b) => In::Key(Key::Esc, 1),
        Some(b'O') => match b.get(2) { None => In::More, Some(c) => In::Key(arrow(*c), 3) },
        Some(b'[') => {
            let Some(n) = b[2..].iter().position(|c| (0x40..=0x7e).contains(c)).map(|i| i + 3) else { return if b.len() > 64 { In::Key(Key::Other, b.len()) } else { In::More } };
            let (p, f) = (String::from_utf8_lossy(&b[2..n - 1]).to_string(), b[n - 1]);
            if p == "200" && f == b'~' { return In::Paste(n) }
            if let (Some(m), b'M' | b'm') = (p.strip_prefix('<'), f) {
                let v: Vec<u16> = m.split(';').filter_map(|x| x.parse().ok()).collect();
                return if let [b, x, y] = v[..] { In::Mouse(Mouse { b, x: x.saturating_sub(1), y: y.saturating_sub(1), up: f == b'm' }, n) } else { In::Key(Key::Nothing, n) };
            }
            // code:others ; modifiers:event ; text
            let v: Vec<Vec<u32>> = p.split(';').map(|x| x.split(':').map(|x| x.parse().unwrap_or(0)).collect()).collect();
            let at = |i: usize, j: usize| v.get(i).and_then(|x| x.get(j)).copied().unwrap_or(0);
            let (code, mods, event) = if f == b'~' && at(0, 0) == 27 { (at(2, 0), at(1, 0), 1) } else { (at(0, 0), at(1, 0), at(1, 1)) };
            if event == 3 { return In::Key(Key::Nothing, n) }
            let mods = mods.saturating_sub(1);
            In::Key(match f {
                b'u' | b'~' if f == b'u' || at(0, 0) == 27 => match code {
                    13 | 57414 => Key::Enter, 27 => Key::Esc, 9 if mods & 1 > 0 => Key::BackTab, 9 => Key::Tab, 127 => Key::Back,
                    57344..=57454 => Key::Nothing,
                    c => char::from_u32(if mods & 1 > 0 && at(0, 1) > 0 { at(0, 1) } else { c }).map_or(Key::Other, |c| if mods & 4 > 0 { Key::Ctrl(c) } else { Key::Ch(c) }),
                },
                b'Z' => Key::BackTab,
                b'I' | b'O' if p.is_empty() => Key::Other,
                _ => arrow(f),
            }, n)
        }
        Some(_) => match first(&b[1..]) { In::Key(_, n) => In::Key(Key::Other, n + 1), _ => In::More },
    }
}

fn arrow(c: u8) -> Key { match c { b'A' => Key::Up, b'B' => Key::Down, b'C' => Key::Right, b'D' => Key::Left, _ => Key::Other } }

// ---- colours: Catppuccin, Mocha or Latte ----

struct Theme { ink: &'static str, text: &'static str, tab: &'static str, on: &'static str, num: &'static str, mauve: &'static str, green: &'static str, red: &'static str, yellow: &'static str, blue: &'static str, rose: &'static str, sky: &'static str, dim: &'static str, base: &'static str, peach: &'static str, plain: bool }
const MOCHA: Theme = Theme { ink: "17;17;27", text: "205;214;244", tab: "49;50;68", on: "69;71;90", num: "147;153;178", mauve: "203;166;247", green: "166;227;161", red: "243;139;168", yellow: "249;226;175", blue: "137;180;250", rose: "245;224;220", sky: "116;199;236", dim: "127;132;156", base: "30;30;46", peach: "250;179;135", plain: false };
const LATTE: Theme = Theme { ink: "239;241;245", text: "76;79;105", tab: "204;208;218", on: "188;192;204", num: "124;127;147", mauve: "136;57;239", green: "64;160;43", red: "210;15;57", yellow: "223;142;29", blue: "30;102;245", rose: "220;138;120", sky: "32;159;181", dim: "140;143;161", base: "239;241;245", peach: "254;100;11", plain: false };

/// A pill: a short head on a colour, and text after it.
fn pill(t: &Theme, colour: &str, head: &str, text: &str, ground: &str) -> (String, usize) {
    let (l, r) = if t.plain { (" ", " ") } else { ("\u{e0b6}", "\u{e0b4}") };
    let edge = |c: &str, s: &str| if t.plain { String::new() } else { format!("\x1b[0;38;2;{c}m{s}") };
    let w = head.chars().count() + text.chars().count() + 3 + if t.plain { 0 } else { 2 };
    (format!("{}\x1b[0;38;2;{};48;2;{colour}m{head} \x1b[0;38;2;{};48;2;{ground}m {text} {}\x1b[0m", edge(colour, l), t.ink, t.text, edge(ground, r)).replace(&format!("{text} \x1b[0;38"), &format!("{text}\x1b[0;38")), w - if t.plain { 0 } else { 1 })
}

/// What a session is, at a glance: the agent in it, or the program that has its terminal.
fn icon(t: &Theme, s: &Status) -> (&'static str, &'static str) {
    let what = if s.runs.is_empty() || s.state == "ended" { s.kind.as_str() } else { s.runs.as_str() };
    match what {
        "claude" => ("✻", t.peach),
        "codex" => ("⬢", t.sky),
        "kimi" => ("☾", t.blue),
        _ if t.plain => ("", t.num),
        "vi" | "vim" | "nvim" => ("\u{e62b}", t.green),
        "python" | "python3" | "Python" | "ipython" => ("\u{e73c}", t.yellow),
        "node" | "npm" | "npx" | "bun" | "deno" => ("\u{e718}", t.green),
        "ssh" | "mosh" | "mosh-client" => ("\u{f233}", t.mauve),
        "git" | "lazygit" | "tig" => ("\u{e702}", t.peach),
        "docker" => ("\u{f308}", t.blue),
        "top" | "htop" | "btop" => ("\u{f0e4}", t.rose),
        "psql" | "mysql" | "sqlite3" => ("\u{f1c0}", t.sky),
        "less" | "man" | "more" | "bat" => ("\u{f0f6}", t.num),
        "cargo" | "rustc" => ("\u{e7a8}", t.peach),
        "make" | "just" | "ninja" => ("\u{f085}", t.num),
        _ => ("\u{f120}", t.num),
    }
}

fn cut(s: &str, n: usize) -> String { let s = &shown(s).replace(['\n', '\t'], " "); if s.chars().count() <= n { s.clone() } else { s.chars().take(n.saturating_sub(1)).chain(['…']).collect() } }

// ---- the view ----

#[derive(PartialEq)]
enum Mode { Plain, Prefix, Pick { typed: String, at: usize }, Name { typed: String, bad: String }, Accounts { at: usize }, NewAccount { kind: String, typed: String, bad: String, key: bool }, Key { kind: String, name: String, typed: String, bad: String, wait: bool, again: bool }, Account { kind: String, name: String, at: usize, bad: String, wait: bool }, Sure { at: usize }, Help { at: usize },
    /// What runs in the session, once that's known, with the one picked; `sure`: what to do with that one is being asked.
    Procs { list: Option<Vec<Proc>>, at: usize, sure: Option<usize>, said: String, wait: bool } }

/// What can be done with a process.
const ENDS: &[(&str, &str)] = if sys::ASKS { &[("s", "Stop"), ("k", "Kill"), ("Esc", "Keep")] } else { &[("k", "Kill"), ("Esc", "Keep")] };

/// Said when a move waits, and what Enter does then.
const NOW: &str = ". Enter again moves it now, which stops that.";

/// What can be done with an account, a line each.
#[derive(Clone)]
enum Act { Move(String), All(String, usize), Open(String), New, SignIn }

/// The keys after the first one, and what each does; those with a key can be picked in the list of them.
const HELP: [(&str, &str, Option<Key>); 14] = [
    ("n  →", "next session", Some(Key::Ch('n'))),
    ("p  ←", "previous session", Some(Key::Ch('p'))),
    ("again", "back to the session before", Some(Key::Nothing)),
    ("s", "find a session by typing", Some(Key::Ch('s'))),
    ("c", "a new shell, in this folder", Some(Key::Ch('c'))),
    ("a", "accounts: who runs on which, move, add", Some(Key::Ch('a'))),
    ("t", "what runs in this session: look, stop, kill", Some(Key::Ch('t'))),
    ("r", "rename this session", Some(Key::Ch('r'))),
    ("x", "remove this session", Some(Key::Ch('x'))),
    ("d", "leave: everything carries on", Some(Key::Ch('d'))),
    ("", "", None),
    ("0-9", "the session with that number", None),
    ("↑ ↓", "scroll back (or the mouse wheel)", None),
    ("mouse", "click a tab; drag to copy; double click for a word", None),
];

/// Up or down a list of n, round its ends.
fn moved(k: Key, at: usize, n: usize) -> Option<usize> {
    match k {
        Key::Up | Key::Left | Key::BackTab | Key::Ch('k') | Key::Ctrl('p') => Some((at + n.max(1) - 1) % n.max(1)),
        Key::Down | Key::Right | Key::Tab | Key::Ch('j') | Key::Ctrl('n') => Some((at + 1) % n.max(1)),
        _ => None,
    }
}

/// Which numbers and names are where on the bar.
type Spots = Vec<(usize, usize, String)>;

struct View {
    /// The session on screen, by its id, as everywhere here.
    id: String,
    before: Option<String>,
    conn: Conn,
    rd: BufReader<Conn>,
    screen: Screen,
    st: Status,
    size: Size,
    all: Vec<Status>,
    mode: Mode,
    pasting: bool,
    held: Vec<u8>,
    drawn: Vec<String>,
    modes: String,
    spots: Spots,
    first_tab: usize,
    theme: Theme,
    /// The answer picked in the box over a session that ended.
    end_at: usize,
    key: char,
    note: Option<(String, Instant)>,
    down: Option<(u16, u16)>,
    clicks: (Instant, u16, u16, u8),
    news: mpsc::Receiver<News>,
    tell: mpsc::Sender<News>,
    wake: Bell,
    accounts: Vec<Account>,
    /// Which look at its processes counts.
    looks: u32,
    /// The box saying that it ended was put away.
    aside: bool,
}

/// What comes in from beside: the sessions as they are now, what's known of the accounts, how a move went.
enum News { All(Vec<Status>), Accounts(Vec<Account>), Moved(String, Res<Option<String>>), Key(Res<keys::Put>), Procs(u32, Res<Vec<Proc>>), Ended(u32, Res<(String, bool)>) }

enum After { Go, Left, Removed(String), Gone }

fn join(name: &str, s: Size) -> Res<(Conn, BufReader<Conn>)> {
    let mut c = client::connect(name)?;
    c.write_all(format!("{}\n", json!({ "op": "attach", "browser": true, "cols": s.cols, "rows": s.rows - 1 })).as_bytes()).map_err(|e| e.to_string())?;
    let r = BufReader::with_capacity(1 << 17, c.try_clone().map_err(|e| e.to_string())?);
    Ok((c, r))
}

/// Sessions in the order of their tabs: as they were started, an agent's helpers after it.
fn order(mut l: Vec<Status>) -> Vec<Status> {
    l.sort_by(|a, b| (a.created, &a.name).cmp(&(b.created, &b.name)));
    crate::tree(l).into_iter().map(|(_, s)| s).collect()
}

fn brief() -> Vec<Status> { order(client::list_brief().unwrap_or_default()) }

fn last_path() -> Res<std::path::PathBuf> { Ok(run_dir()?.join("last")) }

/// The session last looked at here, or the newest.
pub fn last() -> Option<String> {
    let l = brief();
    let was = std::fs::read_to_string(last_path().ok()?).unwrap_or_default();
    l.iter().find(|s| s.id == was).or(l.iter().rev().find(|s| !s.helper)).or(l.first()).map(|s| s.id.clone())
}

/// `pick`: with the list of sessions up, to choose from.
pub fn open(name: &str, pick: bool) -> Res<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() { return Err("Opening a session needs a terminal.".into()) }
    // By its mark, or by leading this terminal: the mark is missing in what an older version started (or a cleared environment).
    let inside = std::env::var("AFK_SESSION").ok().and_then(|s| load(&s).ok()).map(|s| s.name).or_else(|| { let lead = sys::leader()?; brief().into_iter().find(|s| s.pid == Some(lead)).map(|s| s.name) });
    if let Some(s) = inside { return Err(format!("You're in afk already, in {s}: Ctrl+B then s lists the sessions to go to.")) }
    let Spec { id, name, .. } = load(name)?;
    let sz = size();
    let (conn, rd) = join(&id, sz)?;
    let (tx, news) = mpsc::channel();
    let (ear, wake) = sys::bell().map_err(|e| e.to_string())?;
    let (tell, ring) = (tx.clone(), wake.clone());
    std::thread::spawn(move || loop {
        if tx.send(News::All(brief())).is_err() { break }
        ring.ring();
        std::thread::sleep(Duration::from_millis(1500));
    });
    sys::watch_size(wake.clone());
    let c = config()?;
    let mut theme = if c.theme == "light" { LATTE } else { MOCHA };
    theme.plain = c.bar == "plain";
    let raw = Raw { _was: sys::Raw::on().map_err(|e| format!("This terminal can't be used for it: {e}"))? };
    let keys = sys::Keys::open().map_err(|e| e.to_string())?;
    let mut v = View {
        id: id.clone(), before: None, conn, rd, screen: Screen::new(Size { cols: sz.cols, rows: sz.rows - 1 }, c.theme == "light"), st: Status { id: id.clone(), name, ..Default::default() }, size: sz, all: brief(), mode: Mode::Plain,
        pasting: false, held: vec![], drawn: vec![], modes: String::new(), spots: vec![], first_tab: 0, theme, key: c.key.chars().next().unwrap_or('b').to_ascii_lowercase(), note: None, down: None, clicks: (Instant::now(), 0, 0, 0), news, tell, wake, end_at: 0, accounts: vec![], looks: 0, aside: false,
    };
    if let Some(s) = v.all.iter().find(|s| s.id == id) { v.st = s.clone() }
    v.now(&id);
    if pick { v.mode = Mode::Pick { typed: String::new(), at: v.all.iter().position(|s| s.id == id).unwrap_or(0) } }
    out(format!("\x1b[?1049h{}\x1b[?7l\x1b[2J", plain()).as_bytes());
    let r = v.run(ear, keys);
    drop(raw);
    match r? {
        After::Left => println!("{} carries on. `afk` opens it again.", v.name()),
        After::Removed(n) => println!("{n} is removed."),
        _ => return Err(format!("Lost {}'s keeper.", v.name())),
    }
    Ok(())
}

fn out(b: &[u8]) { let mut o = io::stdout().lock(); let _ = o.write_all(b).and_then(|_| o.flush()); }

impl View {
    fn now(&mut self, n: &str) {
        if let Ok(p) = last_path() { let _ = std::fs::write(p, n); }
    }

    fn run(&mut self, ear: sys::Ear, mut keys: sys::Keys) -> Res<After> {
        let mut dirty = true;
        let mut last = Instant::now() - Duration::from_secs(1);
        // It may have changed before that was listened for.
        let now = size();
        let mut other = (now.cols, now.rows) != (self.size.cols, self.size.rows);
        loop {
            if sys::resized() || std::mem::take(&mut other) {
                self.size = size();
                let _ = self.conn.write_all(&frame(b'r', format!("{} {}", self.size.cols, self.size.rows - 1).as_bytes()));
                self.drawn.clear();
                out(b"\x1b[0m\x1b[2J");
                dirty = true;
            }
            let more = !self.rd.buffer().is_empty();
            // Drawn at once, but not more than some 120 times a second while it pours in.
            if dirty && (last.elapsed() > Duration::from_millis(8)) && !(more && last.elapsed() < Duration::from_millis(40)) { self.draw(); dirty = false; last = Instant::now() }
            let wait = if more { 0 } else if dirty { 8 } else if !self.held.is_empty() { 40 } else { 1000 };
            let Some([typed, shown, told]) = sys::ready([(keys.fd(), true, false), (sys::fd(&self.conn), true, false), (ear.fd(), true, false)], wait) else { continue };
            if !typed && !shown && !told && !more {
                if !self.held.is_empty() && !dirty { let h = std::mem::take(&mut self.held); self.send(h) }
                dirty |= wait == 1000;
                if self.note.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(3)) { self.note = None; dirty = true }
            }
            if told {
                ear.hear();
                while let Ok(n) = self.news.try_recv() {
                    dirty = true;
                    match n {
                        News::All(l) => self.all = l,
                        News::Procs(n, r) if n == self.looks => if let Mode::Procs { list, at, sure, said, .. } = &mut self.mode {
                            match r {
                                Ok(l) => {
                                    // The one picked stays so wherever it is now; asked about and gone, there's nothing to ask.
                                    let had = list.as_ref().and_then(|o| o.get(*at)).map(|p| p.pid);
                                    let now = l.iter().position(|p| Some(p.pid) == had);
                                    if now.is_none() { *sure = None }
                                    *at = now.unwrap_or((*at).min(l.len().saturating_sub(1)));
                                    *list = Some(l);
                                }
                                Err(e) => { *said = e; list.get_or_insert_default(); }
                            }
                            self.look_procs(1500);
                        },
                        News::Ended(n, r) if n == self.looks => {
                            if let Mode::Procs { said, wait, .. } = &mut self.mode {
                                *wait = false;
                                *said = match r { Ok((t, true)) => format!("{t}."), Ok((t, false)) => format!("{t}. Kill ends it at once."), Err(e) => format!("{e}.") };
                            }
                            self.look_again();
                        }
                        News::Procs(..) | News::Ended(..) => {}
                        News::Accounts(l) => for a in l { if let Some(x) = self.accounts.iter_mut().find(|x| (&x.kind, &x.name) == (&a.kind, &a.name)) { *x = a } },
                        News::Key(r) => match (&mut self.mode, r) {
                            (Mode::Key { wait: true, .. }, Ok(p)) => {
                                self.look_accounts();
                                self.mode = Mode::Account { kind: p.kind, name: p.account, at: 0, bad: format!("The key …{} is saved. {}", p.ends, p.said), wait: false };
                            }
                            (Mode::Key { wait, bad, .. }, Err(e)) if *wait => { *wait = false; *bad = e }
                            (_, Ok(p)) => self.say(format!("{} runs on the key …{}", p.account, p.ends)),
                            (_, Err(e)) => self.say(e),
                        },
                        News::Moved(id, r) => match (&mut self.mode, r) {
                            // Later, or all of them: that's said, with a way to have it now.
                            (Mode::Account { wait, bad, .. }, Ok(Some(t))) if *wait => { *wait = false; *bad = t }
                            (_, Ok(Some(t))) => self.say(t),
                            (Mode::Account { wait, .. }, Ok(None)) if *wait => {
                                // This one: back to it. Another: it's seen moving over in the list.
                                if id == self.id { self.mode = Mode::Plain } else { *wait = false }
                            }
                            (Mode::Account { wait, bad, .. }, Err(e)) if *wait => { *wait = false; *bad = e }
                            (_, Err(e)) => self.say(e),
                            _ => {}
                        },
                    }
                }
            }
            if typed {
                let mut b = [0u8; 16384];
                let n = keys.read(&mut b);
                if n == 0 { return Ok(After::Left) }
                match self.input(&b[..n])? { After::Go => {} a => return Ok(a) }
                dirty = true;
            }
            if !shown && !more { continue }
            match read_frame(&mut self.rd) {
                Ok((b'o', b)) => {
                    self.screen.feed(&b);
                    let h = self.screen.heard();
                    if !h.is_empty() { out(&h) }
                }
                Ok((b's', b)) => if let Ok(s) = serde_json::from_slice::<Status>(&b) {
                    if (s.cols, s.rows) != (self.screen.size.cols, self.screen.size.rows) { self.screen.resize(Size { cols: s.cols, rows: s.rows }); self.drawn.clear() }
                    if let Some(x) = self.all.iter_mut().find(|x| x.id == s.id) { x.name = s.name.clone() }
                    if s.state != self.st.state || s.since != self.st.since { self.aside = false }
                    self.st = s;
                },
                Ok((b'x', _)) => match self.removed() { After::Go => {} a => return Ok(a) },
                Ok(_) => {}
                // Its keeper became a newer version: there again at once.
                Err(_) => {
                    let (n, s) = (self.id.clone(), self.size);
                    let Some((c, r)) = (0..40).find_map(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(50)) } join(&n, s).ok() }) else {
                        match self.removed() { After::Go => { dirty = true; continue } After::Removed(_) => return Ok(After::Gone), a => return Ok(a) }
                    };
                    (self.conn, self.rd) = (c, r);
                }
            }
            dirty = true;
        }
    }

    /// The session here is gone: the one before it, or its neighbour.
    fn removed(&mut self) -> After {
        let (gone, name) = (self.id.clone(), self.name());
        let i = self.all.iter().position(|s| s.id == gone).unwrap_or(0);
        self.all.retain(|s| s.id != gone);
        let mut next: Vec<String> = self.before.clone().into_iter().filter(|b| self.all.iter().any(|s| s.id == *b)).collect();
        next.extend(self.all.get(i.min(self.all.len().saturating_sub(1))).map(|s| s.id.clone()));
        next.extend(self.all.iter().map(|s| s.id.clone()));
        for n in next { if self.go(&n) { self.before = None; self.say(format!("{name} is removed")); return After::Go } }
        After::Removed(name)
    }

    fn name(&self) -> String { self.all.iter().find(|s| s.id == self.id).unwrap_or(&self.st).name.clone() }

    /// Whose accounts are of use here: the agent's own kind, or in a shell those of both.
    fn kinds(&self) -> Vec<&'static str> {
        let one: Vec<&str> = accounts::KINDS.into_iter().filter(|k| *k == self.st.kind).collect();
        if !one.is_empty() { return one }
        accounts::KINDS.into_iter().filter(|k| self.accounts.iter().any(|a| a.kind == *k)).collect()
    }

    /// Ask what runs in the session, in a while.
    fn look_procs(&self, after: u64) {
        let (tell, wake, id, n) = (self.tell.clone(), self.wake.clone(), self.id.clone(), self.looks);
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(after)); let _ = tell.send(News::Procs(n, client::procs(&id))); wake.ring(); });
    }
    /// At once; what was asked before no longer counts.
    fn look_again(&mut self) { self.looks += 1; self.look_procs(0) }

    fn look_accounts(&mut self) {
        if matches!(self.st.kind.as_str(), "kimi") { return self.say("Kimi has no accounts here".into()) }
        let had = std::mem::take(&mut self.accounts);
        let of: Vec<&str> = accounts::KINDS.into_iter().filter(|k| self.st.kind == *k || !accounts::KINDS.contains(&self.st.kind.as_str())).collect();
        // At once with what was known before; asked again meanwhile.
        self.accounts = accounts::list(&of).into_iter().map(|a| had.iter().find(|h| (&h.kind, &h.name) == (&a.kind, &a.name)).cloned().unwrap_or(a)).collect();
        let mine = self.st.account.clone().unwrap_or_else(|| "default".into());
        self.mode = Mode::Accounts { at: self.accounts.iter().position(|a| a.name == mine).unwrap_or(0) };
        for a in self.accounts.clone() {
            let (tell, wake) = (self.tell.clone(), self.wake.clone());
            std::thread::spawn(move || { let _ = tell.send(News::Accounts(accounts::full(vec![a]))); wake.ring(); });
        }
    }

    /// What can be done with an account: this agent moved to it, those on it opened, others moved to it, a new one.
    /// Each with the session it's about.
    fn acts(&self, kind: &str, name: &str) -> Vec<(Act, Option<Status>)> {
        let on = |s: &Status| s.account.as_deref().unwrap_or("default") == name;
        let all: Vec<&Status> = self.all.iter().filter(|s| s.kind == kind).collect();
        let mut v = vec![];
        if let Some(s) = all.iter().find(|s| s.id == self.id && !on(s)) { v.push((Act::Move(s.id.clone()), Some((*s).clone()))) }
        v.extend(all.iter().filter(|s| on(s)).map(|s| (Act::Open(s.id.clone()), Some((*s).clone()))));
        v.extend(all.iter().filter(|s| !on(s) && s.id != self.id).map(|s| (Act::Move(s.id.clone()), Some((*s).clone()))));
        for a in self.accounts.iter().filter(|a| a.kind == kind && a.name != name) {
            let n = all.iter().filter(|s| s.account.as_deref().unwrap_or("default") == a.name && s.state == "running").count();
            if n > 1 { v.push((Act::All(a.name.clone(), n), None)) }
        }
        v.push((Act::New, None));
        v.push((Act::SignIn, None));
        v
    }

    fn act(&mut self, a: Act, kind: String, name: String, at: usize, force: bool) {
        let failed = |bad: String| Mode::Account { kind: kind.clone(), name: name.clone(), at, bad, wait: false };
        match a {
            Act::Open(id) => { self.go(&id); }
            Act::New => {
                let account = Some(name.clone()).filter(|n| n != "default");
                match client::new(New { kind: kind.clone(), account, cwd: Some(self.folder()), ..Default::default() }) { Ok(s) => { self.all = brief(); self.go(&s.id); } Err(e) => self.mode = failed(e) }
            }
            Act::SignIn if keys::on(&kind, &name) => self.mode = Mode::Key { kind, name, typed: String::new(), bad: String::new(), wait: false, again: true },
            Act::SignIn => match accounts::sign_in(&kind, &name, false) { Ok(s) => { self.all = brief(); self.go(&s.id); } Err(e) => self.mode = failed(e) },
            Act::All(from, _) => {
                self.mode = Mode::Account { kind: kind.clone(), name: name.clone(), at, bad: String::new(), wait: true };
                let (tell, wake) = (self.tell.clone(), self.wake.clone());
                std::thread::spawn(move || {
                    let r = accounts::move_all(&kind, &from, &name, false).map(|v| Some(v.into_iter().map(|(n, r)| format!("{n} {}", r.unwrap_or_else(|e| format!("stays: {e}")))).collect::<Vec<_>>().join("; ") + "."));
                    let _ = tell.send(News::All(brief()));
                    let _ = tell.send(News::Moved(String::new(), r));
                    wake.ring();
                });
            }
            Act::Move(id) => {
                self.mode = Mode::Account { kind, name: name.clone(), at, bad: String::new(), wait: true };
                let (tell, wake) = (self.tell.clone(), self.wake.clone());
                std::thread::spawn(move || {
                    let r = client::ask(&id, json!({ "op": "move", "account": name, "force": force })).map(|r| r["said"].as_str().filter(|_| r["later"] == true).map(|t| format!("It {t}{NOW}")));
                    let _ = tell.send(News::All(brief()));
                    let _ = tell.send(News::Moved(id, r));
                    wake.ring();
                });
            }
        }
    }

    fn say(&mut self, s: String) { self.note = Some((s, Instant::now())) }

    fn go(&mut self, name: &str) -> bool {
        if name == self.id { return true }
        match join(name, self.size) {
            Ok((c, r)) => {
                (self.conn, self.rd) = (c, r);
                self.before = Some(std::mem::replace(&mut self.id, name.into()));
                self.screen = Screen::new(Size { cols: self.size.cols, rows: self.size.rows - 1 }, false);
                self.st = self.all.iter().find(|s| s.id == name).cloned().unwrap_or(Status { id: name.into(), ..Default::default() });
                (self.pasting, self.aside) = (false, false);
                self.now(name);
                true
            }
            Err(e) => { self.say(e); false }
        }
    }

    fn step(&mut self, by: isize) {
        let n = self.all.len() as isize;
        if n == 0 { return }
        let i = self.all.iter().position(|s| s.id == self.id).unwrap_or(0) as isize;
        let to = self.all[(i + by).rem_euclid(n) as usize].id.clone();
        self.go(&to);
    }

    fn send(&mut self, b: Vec<u8>) {
        if b.is_empty() { return }
        self.screen.bottom();
        self.screen.unselect();
        let _ = self.conn.write_all(&frame(b'i', &b));
    }

    /// The first key of afk's own: Ctrl and the chosen one, or, where that has another letter on the same key, that.
    fn prefix(&self, k: Key) -> bool { matches!(k, Key::Ctrl(c) if c.eq_ignore_ascii_case(&self.key) || (self.key == ']' && c == 'å')) }

    fn input(&mut self, new: &[u8]) -> Res<After> {
        let mut b = std::mem::take(&mut self.held);
        b.extend(new);
        let (mut i, mut pass) = (0, vec![]);
        while i < b.len() {
            if self.pasting {
                const END: &[u8] = b"\x1b[201~";
                let r = &b[i..];
                let n = match r.windows(END.len()).position(|w| w == END) {
                    Some(p) => { self.pasting = false; p + END.len() }
                    None => { let keep = (1..END.len()).rev().find(|n| r.ends_with(&END[..*n])).unwrap_or(0); self.held = r[r.len() - keep..].to_vec(); r.len() - keep }
                };
                if self.mode == Mode::Plain { pass.extend(&r[..n]) }
                else if let Mode::Pick { typed, at } = &mut self.mode { typed.extend(String::from_utf8_lossy(&r[..n]).replace("\x1b[201~", "").chars().filter(|c| !c.is_control())); *at = 0 }
                else if let Mode::NewAccount { typed, .. } = &mut self.mode { typed.extend(String::from_utf8_lossy(&r[..n]).to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-')) }
                else if let Mode::Key { typed, wait: false, .. } = &mut self.mode { typed.extend(String::from_utf8_lossy(&r[..n]).replace("\x1b[201~", "").chars().filter(char::is_ascii_graphic)) }
                else if let Mode::Name { typed, .. } = &mut self.mode { typed.extend(String::from_utf8_lossy(&r[..n]).chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c))) }
                i += n;
                if self.pasting { break }
                continue;
            }
            match first(&b[i..]) {
                In::More => { self.held = b[i..].to_vec(); break }
                In::Paste(n) => { self.pasting = true; if self.mode == Mode::Plain { pass.extend(&b[i..i + n]) } i += n }
                In::Mouse(m, n) => { i += n; self.send(std::mem::take(&mut pass)); self.mouse(m) }
                In::Key(k, n) => {
                    let raw = b[i..i + n].to_vec();
                    i += n;
                    if k == Key::Esc && self.over_ended() { self.aside = true; continue }
                    if self.over_ended() && self.mode == Mode::Plain {
                        if let Some(to) = moved(k, self.end_at, 4).filter(|_| !matches!(k, Key::Ch(_) | Key::Ctrl(_))) { self.end_at = to; continue }
                        if k == Key::Enter {
                            match std::mem::take(&mut self.end_at) { 0 => pass.push(b'r'), 1 => pass.push(b's'), 2 => pass.push(b'x'), _ => self.aside = true }
                            continue;
                        }
                    }
                    if self.mode == Mode::Plain && !self.prefix(k) { pass.extend(raw); continue }
                    if k == Key::Nothing || (k == Key::Other && self.mode != Mode::Plain) { continue }
                    self.send(std::mem::take(&mut pass));
                    match self.command(k, raw)? { After::Go => {} a => return Ok(a) }
                }
            }
        }
        self.send(pass);
        Ok(After::Go)
    }

    fn found(&self, typed: &str) -> Vec<Status> {
        let t = typed.to_lowercase();
        self.all.iter().filter(|s| t.split_whitespace().all(|w| format!("{} {} {}", s.name, s.kind, s.cwd).to_lowercase().contains(w))).cloned().collect()
    }

    fn command(&mut self, k: Key, raw: Vec<u8>) -> Res<After> {
        match std::mem::replace(&mut self.mode, Mode::Plain) {
            Mode::Plain => self.mode = Mode::Prefix,
            Mode::Help { at } => {
                let n = HELP.iter().filter(|h| h.2.is_some()).count();
                if let Some(at) = moved(k, at, n).filter(|_| !matches!(k, Key::Ch(_) | Key::Ctrl(_))) { self.mode = Mode::Help { at }; return Ok(After::Go) }
                // Picked, or its key pressed while the list is up.
                let k = match k { Key::Enter => HELP[at].2.unwrap(), Key::Ch('q') | Key::Esc => return Ok(After::Go), k => k };
                self.mode = Mode::Prefix;
                return self.command(if k == Key::Nothing { Key::Ctrl(self.key) } else { k }, raw);
            }
            Mode::Sure { at } => {
                if let Some(at) = moved(k, at, 2) { self.mode = Mode::Sure { at }; return Ok(After::Go) }
                if matches!(k, Key::Ch('y' | 'Y')) || (k == Key::Enter && at == 0) {
                    let n = self.id.clone();
                    self.say(format!("Removing {}…", self.name()));
                    std::thread::spawn(move || client::remove(&n));
                }
            }
            Mode::Procs { list, at, sure, mut said, mut wait } => {
                let n = list.as_ref().map_or(0, Vec::len);
                let it = list.as_ref().and_then(|l| l.get(at)).cloned();
                if let Some(i) = sure {
                    let pick = match k { Key::Ch('s') if sys::ASKS => 0, Key::Ch('k') => ENDS.len() - 2, Key::Enter => i, Key::Esc | Key::Ctrl('c') | Key::Ch('q' | 'n') => ENDS.len() - 1, _ => { let to = moved(k, i, ENDS.len()).unwrap_or(i); self.mode = Mode::Procs { list, at, sure: Some(to), said, wait }; return Ok(After::Go) } };
                    if let Some(p) = it.filter(|_| pick + 1 < ENDS.len()) {
                        let force = ENDS[pick].0 == "k";
                        (wait, said) = (true, format!("{} {}…", if force { "Killing" } else { "Stopping" }, cut(&p.short, 50)));
                        let (tell, wake, id, n) = (self.tell.clone(), self.wake.clone(), self.id.clone(), self.looks);
                        std::thread::spawn(move || { let _ = tell.send(News::Ended(n, client::kill_in(&id, p.pid, Some(p.started), force))); wake.ring(); });
                    }
                    self.mode = Mode::Procs { list, at, sure: None, said, wait };
                    return Ok(After::Go);
                }
                let mut sure = None;
                match k {
                    Key::Esc | Key::Ctrl('c') | Key::Ch('q') => return Ok(After::Go),
                    Key::Enter | Key::Ch('x') if !wait => match it {
                        Some(p) if p.main => said = format!("That's the session's own program: Ctrl+{} x removes the session.", self.key.to_ascii_uppercase()),
                        Some(_) => { sure = Some(0); said.clear() }
                        None => {}
                    },
                    _ => {}
                }
                let to = moved(k, at, n).unwrap_or(at);
                if to != at && !wait { said.clear() }
                self.mode = Mode::Procs { list, at: to, sure, said, wait };
            }
            Mode::Pick { mut typed, mut at } => {
                let f = self.found(&typed);
                match k {
                    Key::Esc | Key::Ctrl('c') => return Ok(After::Go),
                    Key::Enter => {
                        match f.get(at) { Some(s) => { let n = s.id.clone(); self.go(&n); } None => self.say("No such session".into()) }
                        return Ok(After::Go);
                    }
                    Key::Up | Key::BackTab | Key::Ctrl('p') => at = if at == 0 { f.len().saturating_sub(1) } else { at - 1 },
                    Key::Down | Key::Tab | Key::Ctrl('n') => at = if at + 1 >= f.len() { 0 } else { at + 1 },
                    Key::Back => { typed.pop(); at = 0 }
                    Key::Ctrl('u') => { typed.clear(); at = 0 }
                    Key::Ch(c) => { typed.push(c); at = 0 }
                    _ => {}
                }
                self.mode = Mode::Pick { typed, at };
            }
            Mode::Name { mut typed, mut bad } => {
                bad.clear();
                match k {
                    Key::Esc | Key::Ctrl('c') => return Ok(After::Go),
                    Key::Enter => match if typed == self.name() { Ok(()) } else { client::rename(&self.id, &typed) } {
                        Ok(()) => { self.st.name = typed.clone(); if let Some(s) = self.all.iter_mut().find(|s| s.id == self.id) { s.name = typed } return Ok(After::Go) }
                        Err(e) => bad = e,
                    },
                    Key::Back => { typed.pop(); }
                    Key::Ctrl('u') => typed.clear(),
                    Key::Ch(' ') => typed.push('-'),
                    Key::Ch(c) => typed.push(c),
                    _ => {}
                }
                self.mode = Mode::Name { typed, bad };
            }
            Mode::Accounts { at } => {
                let n = self.accounts.len() + self.kinds().len();
                match k {
                    Key::Esc | Key::Ctrl('c') | Key::Ch('q') => {}
                    Key::Enter => match self.accounts.get(at) {
                        Some(a) => self.mode = Mode::Account { kind: a.kind.clone(), name: a.name.clone(), at: 0, bad: String::new(), wait: false },
                        None => if let Some(k) = self.kinds().get(at - self.accounts.len()) { self.mode = Mode::NewAccount { kind: k.to_string(), typed: String::new(), bad: String::new(), key: false } },
                    },
                    _ => self.mode = Mode::Accounts { at: moved(k, at, n).unwrap_or(at) },
                }
            }
            Mode::Account { kind, name, at, bad, wait } => {
                let acts = self.acts(&kind, &name);
                let at = at.min(acts.len().saturating_sub(1));
                match k {
                    Key::Ctrl('c') | Key::Ch('q') => {}
                    // Back to the list; a move under way goes on.
                    Key::Esc => self.mode = Mode::Accounts { at: self.accounts.iter().position(|a| a.kind == kind && a.name == name).unwrap_or(0) },
                    _ if wait => self.mode = Mode::Account { kind, name, at, bad, wait },
                    Key::Enter => { if let Some((a, ..)) = acts.get(at).cloned() { self.act(a, kind, name, at, bad.ends_with(NOW)) } }
                    _ => { let to = moved(k, at, acts.len()).unwrap_or(at); self.mode = Mode::Account { kind, name, at: to, bad: if to == at { bad } else { String::new() }, wait } }
                }
            }
            Mode::NewAccount { kind, mut typed, mut bad, mut key } => {
                bad.clear();
                match k {
                    Key::Esc | Key::Ctrl('c') => return Ok(After::Go),
                    Key::Enter if !typed.is_empty() && accounts::names(&kind).contains(&typed) => bad = format!("There's an account {typed} already."),
                    Key::Enter if key => {
                        if let Some(e) = Some(&typed).filter(|t| !t.is_empty()).and_then(|t| accounts::name_ok(t).err()) { bad = e } else { self.mode = Mode::Key { kind, name: typed, typed: String::new(), bad, wait: false, again: false }; return Ok(After::Go) }
                    }
                    // Signed in in a tab of its own, which closes when that's done.
                    Key::Enter => {
                        match accounts::sign_in(&kind, &typed, false) {
                            Ok(s) => { self.all = brief(); self.go(&s.id); return Ok(After::Go) }
                            Err(e) => bad = e,
                        }
                    }
                    Key::Back => { typed.pop(); }
                    Key::Ctrl('u') => typed.clear(),
                    Key::Tab | Key::BackTab | Key::Up | Key::Down | Key::Left | Key::Right => key = !key,
                    Key::Ch(' ') => typed.push('-'),
                    Key::Ch(c) if c.is_ascii_alphanumeric() || c == '-' => typed.push(c.to_ascii_lowercase()),
                    _ => {}
                }
                self.mode = Mode::NewAccount { kind, typed, bad, key };
            }
            Mode::Key { kind, name, mut typed, mut bad, mut wait, again } => {
                match k {
                    Key::Esc | Key::Ctrl('c') => return Ok(After::Go),
                    _ if wait => {}
                    Key::Enter if typed.is_empty() => bad = "Paste the key first.".into(),
                    Key::Enter => {
                        (wait, bad) = (true, String::new());
                        let (tell, wake, kind, name, key) = (self.tell.clone(), self.wake.clone(), kind.clone(), name.clone(), typed.clone());
                        std::thread::spawn(move || { let _ = tell.send(News::Key(keys::put(&kind, &name, &key, again))); let _ = tell.send(News::All(brief())); wake.ring(); });
                    }
                    Key::Back => { typed.pop(); bad.clear() }
                    Key::Ctrl('u') => { typed.clear(); bad.clear() }
                    Key::Ch(c) if c.is_ascii_graphic() => { typed.push(c); bad.clear() }
                    _ => {}
                }
                self.mode = Mode::Key { kind, name, typed, bad, wait, again };
            }
            Mode::Prefix => match k {
                _ if self.prefix(k) => { if let Some(b) = self.before.clone().filter(|b| self.all.iter().any(|s| s.id == *b)) { self.go(&b); } }
                Key::Ch('n') | Key::Ctrl('n') | Key::Right | Key::Tab => self.step(1),
                Key::Ch('p') | Key::Ctrl('p') | Key::Left | Key::BackTab => self.step(-1),
                Key::Ch(c @ '0'..='9') => { let i = c as usize - '0' as usize; match self.all.get(i).map(|s| s.id.clone()) { Some(n) => { self.go(&n); } None => self.say(format!("There's no session {i}")) } }
                Key::Ch('s' | 'w') | Key::Ctrl('s' | 'w') => { let at = self.all.iter().position(|s| s.id == self.id).unwrap_or(0); self.mode = Mode::Pick { typed: String::new(), at } }
                Key::Ch('c') | Key::Ctrl('c') => {
                    let cwd = self.folder();
                    match client::new(New { kind: "shell".into(), cwd: Some(cwd), ..Default::default() }) { Ok(n) => { self.all = brief(); self.go(&n.id); } Err(e) => self.say(e) }
                }
                Key::Ch('d') | Key::Ctrl('d') => return Ok(After::Left),
                Key::Ch('a') | Key::Ctrl('a') => self.look_accounts(),
                Key::Ch('t') | Key::Ctrl('t') => if self.st.state == "ended" { self.say("Nothing runs in it: it has ended".into()) } else { self.mode = Mode::Procs { list: None, at: 0, sure: None, said: String::new(), wait: false }; self.look_again() },
                Key::Ch('r' | ',' | '$') | Key::Ctrl('r') => self.mode = Mode::Name { typed: self.name(), bad: String::new() },
                Key::Ch('x' | '&') if self.st.state == "ended" => { let n = self.id.clone(); std::thread::spawn(move || client::remove(&n)); }
                Key::Ch('x' | '&') => self.mode = Mode::Sure { at: 0 },
                Key::Ch('?' | 'h') => self.mode = Mode::Help { at: 0 },
                // The key itself, for an afk on another machine inside this one.
                Key::Ch(c) if c == self.key => self.send(vec![(self.key as u8) & 0x1f]),
                Key::Up => { self.screen.scroll(self.size.rows as i32 / 2) }
                Key::Down => { self.screen.scroll(-(self.size.rows as i32) / 2) }
                Key::Esc | Key::Other | Key::Nothing => {}
                _ => { let _ = raw; self.say(format!("Ctrl+{} ? shows the keys", self.key.to_ascii_uppercase())) }
            },
        }
        Ok(After::Go)
    }

    /// The folder its first process is in now, or it was started in.
    fn folder(&self) -> String {
        let s = self.all.iter().find(|s| s.id == self.id).unwrap_or(&self.st);
        s.cwds.first().cloned().filter(|c| !c.is_empty()).unwrap_or_else(|| s.cwd.clone())
    }

    fn mouse(&mut self, m: Mouse) {
        let (bar, wheel, moved, button) = (self.size.rows - 1, m.b & 64 > 0, m.b & 32 > 0, m.b & 3);
        if let Mode::Pick { typed, at } = &mut self.mode {
            if wheel { *at = if button == 0 { at.saturating_sub(1) } else { *at + 1 }; let (t, a) = (typed.clone(), *at); let n = self.found(&t).len(); if a >= n { self.mode = Mode::Pick { typed: t, at: n.saturating_sub(1) } } }
            else if !m.up && !moved { self.mode = Mode::Plain }
            return;
        }
        if self.mode != Mode::Plain { if !m.up && !moved { self.mode = Mode::Plain } return }
        if m.y == bar && self.down.is_none() {
            if !m.up && !moved && !wheel { if let Some((_, _, n)) = self.spots.iter().find(|(a, z, _)| (*a..*z).contains(&(m.x as usize))).cloned() { self.go(&n); } }
            return;
        }
        let (x, y) = (m.x.min(self.screen.size.cols - 1), m.y.min(self.screen.size.rows - 1).min(bar - 1));
        // The program's own, when it asks for the mouse (Shift still selects).
        if let Some(b) = self.screen.mouse(m.b, x, y, m.up).filter(|_| m.b & 4 == 0 && self.down.is_none()) { if !b.is_empty() { let _ = self.conn.write_all(&frame(b'i', &b)); } return }
        if self.screen.takes_mouse() && m.b & 4 == 0 && self.down.is_none() { return }
        if wheel {
            let up = button == 0;
            match self.screen.wheel(up) { Some(b) => { let _ = self.conn.write_all(&frame(b'i', &b)); } None => self.screen.scroll(if up { 3 } else { -3 }) }
        } else if m.up {
            if self.down.take().is_some() { if let Some(t) = self.screen.selected() { self.copy(&t) } }
        } else if moved {
            if self.down.is_some() {
                if m.y == 0 { self.screen.scroll(1) } else if m.y >= bar { self.screen.scroll(-1) }
                self.screen.select(x, y, 0)
            }
        } else if button == 0 {
            let c = &mut self.clicks;
            let n = if c.0.elapsed() < Duration::from_millis(400) && (c.1, c.2) == (x, y) { c.3 % 3 + 1 } else { 1 };
            *c = (Instant::now(), x, y, n);
            self.down = Some((x, y));
            self.screen.select(x, y, n);
        }
    }

    fn copy(&mut self, t: &str) {
        out(format!("\x1b]52;c;{}\x07", base64(t.as_bytes())).as_bytes());
        sys::copy(t);
        self.say("Copied".into());
    }

    /// Whether the box that says it ended is up: not once put away, or while looking back at what it said.
    fn over_ended(&self) -> bool { self.st.state == "ended" && !self.aside && self.screen.scrolled() == 0 && matches!(self.mode, Mode::Plain | Mode::Prefix) }

    fn draw(&mut self) {
        let h = self.size.rows as usize - 1;
        let mut rows = self.screen.rows(self.size.cols, h as u16, self.theme.on);
        self.over(&mut rows);
        rows.push(self.bar());
        let mut o = String::new();
        // Cleared first: after a row as wide as the window, clearing the rest of it takes its last character too.
        for (y, r) in rows.iter().enumerate() {
            if self.drawn.get(y) != Some(r) { o.push_str(&format!("\x1b[{};1H\x1b[0m\x1b[K{r}\x1b[0m", y + 1)) }
        }
        let title = if self.st.title.is_empty() { self.name() } else { format!("{} · {}", self.name(), self.st.title) };
        let modes = format!("{}\x1b[?1000h\x1b[?100{}h\x1b[?1006h\x1b]2;{}\x07", self.screen.modes(), if self.screen.all_motion() { 3 } else { 2 }, title.chars().filter(|c| !c.is_control()).collect::<String>());
        if modes != self.modes { o.push_str("\x1b[?1l\x1b>\x1b[?1003l\x1b[?1004l\x1b[?2004l\x1b[=0;1u"); o.push_str(&modes); self.modes = modes }
        let at = self.screen.shown_cursor().filter(|(x, y)| *y < h && *x < self.size.cols as usize && matches!(self.mode, Mode::Plain | Mode::Prefix) && !self.over_ended());
        o.push_str(&match at { Some((x, y)) => format!("\x1b[{};{}H\x1b[?25h", y + 1, x + 1), None => String::new() });
        self.drawn = rows;
        // Nothing wraps meanwhile: a row that turns out wider here than it should be is cut off, and doesn't spill into the next.
        out(format!("\x1b[?2026h\x1b[?25l\x1b[?7l{o}\x1b[?7h\x1b[?2026l").as_bytes());
    }

    fn bar(&mut self) -> String {
        let t = &self.theme;
        let w = self.size.cols as usize;
        let p = t.plain;
        let ico = |nerd: &'static str, plain: &'static str| if p { plain } else { nerd };
        let up = self.screen.scrolled();
        let left = match (&self.mode, &self.note) {
            (_, Some((n, _))) => pill(t, t.yellow, ico("\u{f05a}", "i"), &cut(n, w.saturating_sub(10)), t.tab),
            (Mode::Prefix, _) => pill(t, t.red, ico("\u{e795}", ">"), "n p 0-9 s c a t r d x ?", t.tab),
            _ if up > 0 => pill(t, t.yellow, ico("\u{f062}", "^"), &format!("{up}"), t.tab),
            _ => pill(t, t.green, ico("\u{e795}", ">"), "afk", t.tab),
        };
        let dir = self.folder();
        let dir = if dir == home().to_string_lossy() { "~".into() } else { dir.rsplit(std::path::is_separator).next().filter(|d| !d.is_empty()).unwrap_or("/").to_string() };
        // Of an agent, how much is in its context: yellow and red as it fills up, where it says what there's room for.
        let full = (self.st.state == "running").then(|| self.all.iter().find(|s| s.id == self.id)).flatten().filter(|s| s.context > 0).map(|s| pill(t, match facts::percent(s) { Some(85..) => t.red, Some(70..) => t.yellow, _ => t.num }, ico("\u{f035b}", "%"), &facts::context(s).trim_end_matches(if p { '%' } else { ' ' }), t.tab));
        let mut right = vec![pill(t, t.rose, ico("\u{f07b}", "/"), &cut(&dir, 24), t.tab), pill(t, t.mauve, ico("\u{f048b}", "@"), &cut(&crate::serve::hostname(), 28), t.tab), pill(t, t.sky, ico("\u{f00f0}", "-"), &clock(), t.tab)];
        if let Some(f) = full { right.insert(2, f) }
        let tabs: Vec<(String, usize)> = self.all.iter().enumerate().map(|(i, s)| {
            let on = s.id == self.id;
            let (colour, mark) = match (s.state.as_str(), s.turn.as_str()) {
                (_, "waiting") => (t.yellow, ico(" \u{f009e}", " !")),
                ("ended" | "lost", _) => (t.red, ico(" \u{f0159}", " x")),
                (_, "busy") => (t.blue, ico(" \u{f051f}", " *")),
                _ => (t.num, ""),
            };
            let (what, tint) = icon(t, s);
            let tab = pill(t, if on { t.mauve } else { colour }, &i.to_string(), &format!("{what}{}{}{}{}{mark}", if what.is_empty() { "" } else { " " }, if s.parent.is_some() { "↳ " } else { "" }, cut(&s.name, 24), s.account.as_ref().map(|a| format!("@{}", cut(a, 14))).unwrap_or_default() + &s.to.as_ref().map(|a| format!("→{}", cut(a, 14))).unwrap_or_default()), if on { t.on } else { t.tab });
            if what.is_empty() { tab } else { (tab.0.replacen(&format!("m {what} "), &format!("m \x1b[38;2;{tint}m{what}\x1b[38;2;{}m ", t.text), 1), tab.1) }
        }).collect();
        let sum = |v: &[(String, usize)]| v.iter().map(|x| x.1 + 1).sum::<usize>();
        // What there's least need of goes first: the folder, the machine, the time, the context.
        let some = right.len() > 3;
        while !right.is_empty() && left.1 + 1 + sum(&tabs) + sum(&right) > w { right.remove(if some && right.len() == 2 { 1 } else { 0 }); }
        let room = w.saturating_sub(left.1 + 1 + sum(&right));
        let on = self.all.iter().position(|s| s.id == self.id).unwrap_or(0);
        // More tabs than fit: a stretch of them with the open one in it.
        let mut a = self.first_tab.min(on).min(tabs.len());
        let fits = |a: usize| { let mut z = a; let mut n = if a > 0 { 2 } else { 0 }; while z < tabs.len() && n + tabs[z].1 + 1 + if z + 1 < tabs.len() { 2 } else { 0 } <= room { n += tabs[z].1 + 1; z += 1 } z };
        while a < on && fits(a) <= on { a += 1 }
        while a > 0 && fits(a - 1) == tabs.len() { a -= 1 }
        let z = fits(a);
        let mut o = format!("{} ", left.0);
        let mut x = left.1 + 1;
        self.spots.clear();
        let dim = format!("\x1b[0;38;2;{}m", t.dim);
        if a > 0 { o.push_str(&format!("{dim}‹ ")); self.spots.push((x, x + 1, self.all[a - 1].id.clone())); x += 2 }
        for i in a..z { o.push_str(&tabs[i].0); o.push(' '); self.spots.push((x, x + tabs[i].1, self.all[i].id.clone())); x += tabs[i].1 + 1 }
        if z < tabs.len() { o.push_str(&format!("{dim}› ")); self.spots.push((x, x + 1, self.all[z].id.clone())); x += 2 }
        let r = sum(&right);
        if x + r <= w + 1 { o.push_str(&" ".repeat((w + 1).saturating_sub(x + r))); for (i, (s, _)) in right.iter().enumerate() { if i > 0 { o.push(' ') } o.push_str(s) } }
        self.first_tab = a;
        o
    }

    /// The list of sessions, or the keys, in a box over the session.
    fn over(&mut self, rows: &mut [String]) {
        let t = &self.theme;
        let (w, h) = (self.size.cols as usize, rows.len());
        let mut lines: Vec<(String, usize)> = vec![];
        let wide = match self.mode { Mode::Pick { .. } | Mode::Accounts { .. } | Mode::Account { .. } => 84, Mode::Procs { .. } => 104, Mode::Help { .. } => 66, _ => 60 }.min(w.saturating_sub(6));
        let c = |s: &str| format!("\x1b[38;2;{s}m");
        match &self.mode {
            Mode::Pick { typed, at } => {
                let f = self.found(typed);
                lines.push((format!("{}› {}{}{}", c(t.mauve), c(t.text), cut(typed, wide - 4), if typed.is_empty() { format!("{}type to find a session", c(t.dim)) } else { "▏".into() }), 2 + if typed.is_empty() { 22 } else { cut(typed, wide - 4).chars().count() + 1 }));
                lines.push((String::new(), 0));
                let room = h.saturating_sub(7).max(1);
                let top = (at + 1).saturating_sub(room);
                let hm = home().to_string_lossy().to_string();
                for (i, s) in f.iter().enumerate().skip(top).take(room) {
                    let state = if s.state == "running" && !s.turn.is_empty() { &s.turn } else if s.state == "running" { "" } else { &s.state };
                    let name = format!("{}{}", if s.parent.is_some() { "↳ " } else { "" }, s.name);
                    let name = cut(&name, 24);
                    let (what, tint) = icon(t, s);
                    let sc = match state { "waiting" => t.yellow, "busy" => t.blue, "ended" | "lost" => t.red, _ => t.dim };
                    let d = s.cwds.first().unwrap_or(&s.cwd);
                    let d = d.strip_prefix(&hm).map(|r| format!("~{r}")).unwrap_or(d.clone());
                    let long = crate::does(s);
                    let full = if s.state == "running" { facts::context(s) } else { String::new() };
                    let d = cut(&d, wide.saturating_sub(26 + 9 + 12 + 6 + 2));
                    let line = format!("{}{what:<2}{}{name:<24}{}{:<9}{}{:<12}{}{full:<6}{d}", c(tint), c(if i == *at { t.mauve } else { t.text }), c(t.dim), cut(if s.runs.is_empty() || s.state == "ended" { &s.kind } else { &s.runs }, 8), c(sc), if state.is_empty() { "" } else { &long }, c(t.dim));
                    lines.push((if i == *at { format!("\x1b[48;2;{}m{line}", t.on) } else { line }, 53 + d.chars().count()));
                }
                if f.is_empty() { lines.push((format!("{}No session like that", c(t.dim)), 20)) }
            }
            Mode::Procs { list: None, .. } => lines.push((format!("{}Looking…", c(t.dim)), 8)),
            Mode::Procs { list: Some(l), at, sure, said, .. } => {
                let room = h.saturating_sub(12).max(2);
                let top = (at + 1).saturating_sub(room);
                let long = wide.saturating_sub(21);
                let head = format!("{:<long$}{:>5}{:>8}{:>6}", "", "cpu", "memory", "up");
                lines.push((format!("{}{head}", c(t.dim)), long + 19));
                for (i, p) in l.iter().enumerate().skip(top).take(room) {
                    let ports = p.ports.iter().map(|n| format!(" :{n}")).collect::<String>();
                    let ports = cut(&ports, 24);
                    let deep = "  ".repeat(p.depth.min(8));
                    let name = cut(&p.short, long.saturating_sub(deep.len() + ports.chars().count() + 2));
                    let pad = " ".repeat(long.saturating_sub(deep.len() + name.chars().count() + ports.chars().count()));
                    let busy = if p.cpu >= 50.0 { t.yellow } else if p.cpu >= 1.0 { t.text } else { t.dim };
                    let line = format!("{deep}{}{name}{}{ports}{pad}{}{:>4.0}%{}{:>8}{:>6}", c(if i == *at { t.mauve } else { t.text }), c(t.green), c(busy), p.cpu, c(t.dim), crate::mem(p.memory), crate::ago(p.started / 1000));
                    lines.push(row(t, wide, i == *at, line, long + 19));
                }
                if l.is_empty() && said.is_empty() { lines.push((format!("{}Nothing runs in it.", c(t.dim)), 19)) }
                lines.push((String::new(), 0));
                if let Some(p) = l.get(*at) {
                    // The whole of it, as far as a few lines go, and where it is.
                    let w = wrap(&format!("{} {}", p.pid, p.command), wide);
                    for x in w.iter().take(3) { lines.push((format!("{}{x}", c(t.text)), x.chars().count())) }
                    let hm = home().to_string_lossy().to_string();
                    let d = cut(&p.cwd.strip_prefix(&hm).map(|r| format!("~{r}")).unwrap_or(p.cwd.clone()), wide.saturating_sub(4));
                    if !d.is_empty() { lines.push((format!("{}in {d}", c(t.dim)), 3 + d.chars().count())) }
                    lines.push((String::new(), 0));
                }
                if let (Some(s), Some(p)) = (sure, l.get(*at)) {
                    let ask = format!("End it{}?{}", match p.under { 0 => String::new(), 1 => ", and the one under it".into(), n => format!(", and the {n} under it") }, if sys::ASKS { " Stop asks it to, Kill does it at once." } else { "" });
                    for x in wrap(&ask, wide) { let n = x.chars().count(); lines.push((format!("{}{x}", c(t.text)), n)) }
                    lines.push((String::new(), 0));
                    lines.push(choices(t, wide, *s, &ENDS.iter().map(|(k, w)| (*k, *w, match *w { "Stop" => t.yellow, "Kill" => t.red, _ => t.num })).collect::<Vec<_>>()));
                } else {
                    let (say, colour) = if said.is_empty() { (if sys::ASKS { "Enter stops or kills the one picked. Esc closes." } else { "Enter kills the one picked. Esc closes." }, t.dim) } else { (said.as_str(), t.yellow) };
                    for x in wrap(say, wide) { let n = x.chars().count(); lines.push((format!("{}{x}", c(colour)), n)) }
                }
            }
            Mode::Accounts { at } => {
                let agent = accounts::KINDS.contains(&self.st.kind.as_str());
                let mine = self.st.account.as_deref().unwrap_or("default");
                let both = self.kinds().len() > 1;
                for (i, a) in self.accounts.iter().enumerate() {
                    if both && i > 0 && self.accounts[i - 1].kind != a.kind { lines.push((String::new(), 0)) }
                    let here = agent && a.name == mine;
                    let (what, tint) = icon(t, &Status { kind: a.kind.clone(), ..Default::default() });
                    let who = if !a.known { "…".into() } else if !a.signed_in { "not signed in".into() } else if let Some(k) = &a.key { format!("API key …{}", k.ends) } else if a.email.is_empty() { a.plan.clone() } else { a.email.clone() };
                    let (name, who) = (cut(&a.name, 14), cut(&who, 28));
                    let n = self.all.iter().filter(|s| s.kind == a.kind && s.account.as_deref().unwrap_or("default") == a.name).count();
                    let on = if n == 0 { String::new() } else { format!("{n} here") };
                    let line = format!("{}{what} {}{name:<14}{}{} {}{who:<28} {}{on:<8}", c(tint), c(if i == *at { t.mauve } else { t.text }), c(t.green), if here { "●" } else { " " }, c(if a.known && !a.signed_in { t.yellow } else { t.dim }), c(t.blue));
                    let (used, m) = used(t, a, wide.saturating_sub(55));
                    lines.push(row(t, wide, i == *at, line + &used, 55 + m));
                }
                lines.push((String::new(), 0));
                for (j, k) in self.kinds().iter().enumerate() {
                    let i = self.accounts.len() + j;
                    let x = format!("+ Add a {} account", accounts::title(k));
                    lines.push(row(t, wide, i == *at, format!("{}{x}", c(if i == *at { t.mauve } else { t.text })), x.chars().count()));
                }
                lines.push((String::new(), 0));
                let best = (self.accounts.iter().filter(|a| a.usage.len() > 0).count() > 1).then(|| accounts::most_left(&self.st.kind, "", &self.accounts)).flatten().map(|a| format!(" Most left: {}.", a.name)).unwrap_or_default();
                let say = &format!("Enter opens one: who runs on it, and moving agents to it.{best} Esc closes.");
                lines.push((format!("{}{}", c(t.dim), cut(say, wide)), cut(say, wide).chars().count()));
            }
            Mode::Account { kind, name, at, bad, wait } => {
                if let Some(a) = self.accounts.iter().find(|a| a.kind == *kind && a.name == *name) {
                    let who = [if !a.known { "…" } else if !a.signed_in { "not signed in" } else { &a.email }, &a.plan].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                    let who = cut(&who, 46);
                    let who = match &a.key { Some(k) => cut(&format!("API key …{} · {}", k.ends, a.note), wide - 2), None => who };
                    let (used, m) = used(t, a, wide.saturating_sub(48));
                    lines.push((format!("{}{who}  {used}", c(t.dim)), who.chars().count() + 2 + m));
                    lines.push((String::new(), 0));
                }
                let acts = self.acts(kind, name);
                let at = (*at).min(acts.len().saturating_sub(1));
                // The ones picked from stay in sight when there are more than fit.
                let room = h.saturating_sub(11).max(3);
                let top = (at + 1).saturating_sub(room);
                let mut before = 0;
                for (i, (a, s)) in acts.iter().enumerate().skip(top).take(room) {
                    let group = match a { Act::Open(_) => 1, Act::Move(_) | Act::All(..) => 2, _ => 3 };
                    if before != 0 && before != group { lines.push((String::new(), 0)) }
                    before = group;
                    let col = c(if i == at { t.mauve } else { t.text });
                    let (line, n) = match s {
                        Some(s) => {
                            let (what, tint) = icon(t, s);
                            let does = match a { _ if s.to.is_some() && s.to.as_deref() == Some(s.account.as_deref().unwrap_or("default")) => "restarts when it's done, with the new key".to_string(), _ if s.to.is_some() => format!("moves to {} when it's done", cut(s.to.as_deref().unwrap_or(""), 16)), Act::Open(_) => "open".to_string(), _ => format!("move here from {}", cut(s.account.as_deref().unwrap_or("default"), 16)) };
                            let state = if s.state != "running" { &s.state } else { &s.turn };
                            let sc = match state.as_str() { "waiting" => t.yellow, "busy" => t.blue, "ended" | "lost" => t.red, _ => t.dim };
                            (format!("{}{what} {col}{:<28}{}{state:<10}{}{does}", c(tint), cut(&format!("{}{}", s.name, if s.id == self.id { " (this one)" } else { "" }), 27), c(sc), c(t.dim)), 40 + does.chars().count())
                        }
                        None => { let x = match a { Act::All(from, n) => format!("⇉ Move all {n} here from {}", cut(from, 16)), Act::New => "+ New agent on it, in this folder".into(), _ if self.accounts.iter().any(|a| a.kind == *kind && a.name == *name && a.key.is_some()) => "↻ Put in another key".into(), _ => "↻ Sign it in again".into() }; (format!("{col}{x}"), x.chars().count()) }
                    };
                    lines.push(row(t, wide, i == at, line, n));
                }
                lines.push((String::new(), 0));
                let (say, colour) = if *wait { ("Moving it over, in the same conversation…".into(), t.blue) }
                    else if bad.ends_with(NOW) { (bad.clone(), t.yellow) }
                    else if bad.contains(" is on ") || bad.contains(" carries on ") || bad.contains(" moves to ") || bad.contains(" is saved. ") { (bad.clone(), t.green) }
                    else if !bad.is_empty() { (bad.clone(), t.red) }
                    else { ("A moved agent goes on in the same conversation. Esc goes back.".into(), t.dim) };
                for l in wrap(&say, wide) { let n = l.chars().count(); lines.push((format!("{}{l}", c(colour)), n)) }
            }
            Mode::NewAccount { kind, typed, bad, key } => {
                lines.push((format!("{}› {}{}{}▏", c(t.mauve), c(t.text), cut(typed, wide - 4), c(t.mauve)), 3 + cut(typed, wide - 4).chars().count()));
                lines.push((String::new(), 0));
                for (on, what) in [(!key, format!("Sign in with a {} login", accounts::title(kind))), (*key, "Run on an API key".to_string())] {
                    let n = what.chars().count() + 2;
                    lines.push(row(t, wide, on, format!("{}{} {}{what}", c(t.green), if on { "●" } else { " " }, c(if on { t.mauve } else { t.text })), n));
                }
                lines.push((String::new(), 0));
                let say = cut(if bad.is_empty() { "A name, like work, or none. ↑ ↓ choose how, then Enter." } else { bad }, wide);
                lines.push((format!("{}{say}", c(if bad.is_empty() { t.dim } else { t.red })), say.chars().count()));
            }
            Mode::Key { kind, typed, bad, wait, again, .. } => {
                // Only its last four are shown, to see that it's the right one.
                let n = typed.len().min(wide - 4);
                let end = if typed.len() >= 20 { 4 } else { 0 };
                lines.push((format!("{}› {}{}{}{}▏", c(t.mauve), c(t.text), "•".repeat(n - end), &typed[typed.len() - end..], c(t.mauve)), 3 + n));
                lines.push((String::new(), 0));
                let (say, col) = if *wait { (format!("Asking {} about it…", if kind == "claude" { "Anthropic" } else { "OpenAI" }), t.blue) } else if !bad.is_empty() { (bad.clone(), t.red) } else if *again { ("Paste the new key, then Enter. It's tried before the old one goes.".into(), t.dim) } else { ("Paste it, then Enter. It's tried first, and kept on this machine.".into(), t.dim) };
                for l in wrap(&say, wide) { let n = l.chars().count(); lines.push((format!("{}{l}", c(col)), n)) }
            }
            Mode::Name { typed, bad } => {
                lines.push((format!("{}› {}{}{}▏", c(t.mauve), c(t.text), cut(typed, wide - 4), c(t.mauve)), 3 + cut(typed, wide - 4).chars().count()));
                lines.push((String::new(), 0));
                let s = &self.st;
                let (say, col) = if !bad.is_empty() { (bad.clone(), t.red) } else if let Some(who) = Some(tools().into_iter().filter(|(_, t)| t.set.values().any(|v| v.contains("{name}"))).map(|x| x.0).collect::<Vec<_>>().join(" and ")).filter(|w| !w.is_empty() && matches!(s.kind.as_str(), "claude" | "codex" | "kimi")) { (format!("For {who} it stays {}.", s.called), t.dim) } else { ("Enter renames it, Esc leaves it as it was.".into(), t.dim) };
                let say = cut(&say, wide);
                lines.push((format!("{}{say}", c(col)), say.chars().count()));
            }
            Mode::Help { at } => for (i, (k, s, _)) in HELP.iter().enumerate() {
                let k = if *k == "again" { format!("Ctrl+{}", self.key.to_ascii_uppercase()) } else { k.to_string() };
                lines.push(row(t, wide, i == *at, format!("{}{k:<12}{}{s}", c(t.mauve), c(t.text)), 12 + s.chars().count()));
            },
            Mode::Sure { at } => {
                let n = self.all.iter().filter(|s| s.parent.as_ref() == Some(&self.id)).count();
                let s = cut(&match n { 0 => "Everything running in it is stopped.".into(), 1 => "Everything running in it is stopped, its helper too.".into(), n => format!("Everything running in it is stopped, {n} helpers too.") }, wide);
                lines.push((format!("{}{s}", c(t.text)), s.chars().count()));
                lines.push((String::new(), 0));
                lines.push(choices(t, wide, *at, &[("y", "Remove", t.red), ("n", "Keep", t.num)]));
            }
            _ if self.over_ended() => {
                let s = &self.st;
                let agent = matches!(s.kind.as_str(), "claude" | "codex");
                let mut why = s.why.clone();
                if let Some(f) = why.get(..1).map(str::to_uppercase) { why.replace_range(..1, &f) }
                let why = cut(&why, wide - 2);
                lines.push((format!("{}{why}.", c(t.text)), why.chars().count() + 1));
                if s.again > 0 { let a = format!("It's resumed by itself in {} s.", s.again); lines.push((format!("{}{a}", c(t.dim)), a.chars().count())) }
                lines.push((String::new(), 0));
                lines.push(choices(t, wide, self.end_at, &[("r", if agent { "Resume" } else { "Start again" }, t.green), ("s", "Shell here", t.blue), ("x", "Remove", t.red), ("Esc", "Look", t.num)]));
            }
            _ => return,
        }
        let title = match &self.mode { Mode::Help { .. } => format!(" After Ctrl+{}{} ", self.key.to_ascii_uppercase(), if self.key == ']' { " (Ctrl+Å)" } else { "" }), Mode::Name { .. } => format!(" Rename {} ", self.name()), Mode::Account { kind, name, .. } => format!(" {} {name} ", accounts::title(kind)), Mode::Sure { .. } => format!(" Remove {}? ", self.name()), Mode::Procs { .. } => format!(" Running in {} ", self.name()), Mode::Accounts { .. } => " Accounts ".into(), Mode::NewAccount { kind, .. } => format!(" New {} account ", accounts::title(kind)), Mode::Key { kind, name, .. } => format!(" {} API key{}{name} ", accounts::title(kind), if name.is_empty() { "" } else { " · " }), Mode::Pick { .. } => " Sessions ".into(), _ => format!(" {} ", self.name()) };
        let bg = format!("\x1b[0;48;2;{}m", t.base);
        let x = (w - wide - 4) / 2;
        // Room above and below in the small ones.
        let small = !matches!(self.mode, Mode::Pick { .. } | Mode::Help { .. } | Mode::Accounts { .. } | Mode::Account { .. } | Mode::Procs { .. });
        if small { lines.insert(0, (String::new(), 0)); lines.push((String::new(), 0)) }
        let y = h.saturating_sub(lines.len() + 2) / if small { 2 } else { 3 };
        let edge = c(match self.mode { Mode::Sure { .. } => t.red, Mode::Plain | Mode::Prefix => if self.st.code == Some(0) { t.num } else { t.yellow }, _ => t.mauve });
        let mut boxed = vec![format!("{bg}{edge}╭─{title}{}╮", "─".repeat((wide + 1).saturating_sub(title.chars().count())))];
        for (s, n) in &lines { boxed.push(format!("{bg}{edge}│{bg} {s}{}{bg}{edge} │", " ".repeat(wide.saturating_sub(*n)))) }
        boxed.push(format!("{bg}{edge}╰{}╯", "─".repeat(wide + 2)));
        for (i, b) in boxed.into_iter().enumerate() { if let Some(r) = rows.get_mut(y + i) { r.push_str(&format!("\x1b[0m\x1b[K\x1b[{}G{b}", x + 1)); r.push_str(&self.screen.piece((y + i) as u16, (x + wide + 4) as u16, self.size.cols)) } }
    }
}

fn wrap(s: &str, n: usize) -> Vec<String> {
    let mut v = vec![String::new()];
    for w in s.split(' ') {
        if v.last().is_some_and(|l| !l.is_empty() && l.chars().count() + 1 + w.chars().count() > n) { v.push(String::new()) }
        let l = v.last_mut().unwrap();
        if !l.is_empty() { l.push(' ') }
        l.push_str(&cut(w, n));
    }
    v
}

/// Keys and what they do, side by side.
/// A line of a list, marked all the way when it's the one picked.
fn row(t: &Theme, wide: usize, on: bool, line: String, n: usize) -> (String, usize) {
    if on { (format!("\x1b[48;2;{}m{line}{}", t.on, " ".repeat(wide.saturating_sub(n))), wide.max(n)) } else { (line, n) }
}

/// How much of an account is used, as much of it as fits.
fn used(t: &Theme, a: &Account, room: usize) -> (String, usize) {
    let (mut o, mut n) = (String::new(), 0);
    for u in &a.usage {
        let x = format!("{} {}%{}", u.what, u.percent, accounts::left(u));
        let m = x.chars().count() + if n > 0 { 2 } else { 0 };
        if n + m > room { break }
        o.push_str(&format!("{}\x1b[38;2;{}m{x}", if n > 0 { "  " } else { "" }, if u.percent >= 95 { t.red } else if u.percent >= 80 { t.yellow } else { t.green }));
        n += m;
    }
    (o, n)
}

fn choices(t: &Theme, wide: usize, at: usize, mut l: &[(&str, &str, &str)]) -> (String, usize) {
    // In a narrow terminal, those that fit.
    while l.iter().map(|(k, s, _)| k.len() + s.len() + 6).sum::<usize>() > wide + 2 && l.len() > 1 { l = &l[..l.len() - 1] }
    let (mut o, mut n) = (String::new(), 0);
    for (i, (k, s, colour)) in l.iter().enumerate() {
        let ground = if i == at { t.on } else { t.base };
        if n > 0 { o.push_str("  "); n += 2 }
        o.push_str(&format!("\x1b[1;38;2;{};48;2;{colour}m {k} \x1b[22;38;2;{};48;2;{ground}m {s} \x1b[48;2;{}m", t.ink, t.text, t.base));
        n += k.chars().count() + s.chars().count() + 4;
    }
    (o, n)
}

fn clock() -> String {
    let [y, m, d, h, min] = sys::local_time();
    format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}")
}

pub fn base64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..4).map(move |i| if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_are_told_apart() {
        for (b, k) in [(&b"\x1d"[..], Key::Ctrl(']')), (b"\x1b[93;5u", Key::Ctrl(']')), (b"\x1b[229;5u", Key::Ctrl('å')), (b"\x1b[27;5;93~", Key::Ctrl(']')), (b"n", Key::Ch('n')), ("å".as_bytes(), Key::Ch('å')), (b"\x1b[C", Key::Right), (b"\x1bOC", Key::Right), (b"\x1b[1;1:1C", Key::Right), (b"\x1b[110u", Key::Ch('n')), (b"\x1b[47:63;2u", Key::Ch('?')), (b"\x1b[93;5:3u", Key::Nothing), (b"\x1b[57442;5u", Key::Nothing), (b"\x1b", Key::Esc), (b"\r", Key::Enter), (b"\x1b[Z", Key::BackTab), (b"\x1bx", Key::Other), (b"\x1b[3~", Key::Other)] {
            assert_eq!(first(b), In::Key(k, b.len()), "{:?}", String::from_utf8_lossy(b));
            if b.len() > 2 && b[1] == b'[' { assert_eq!(first(&b[..b.len() - 1]), In::More) }
        }
        assert_eq!(first(b"\x1b[<64;10;5Mrest"), In::Mouse(Mouse { b: 64, x: 9, y: 4, up: false }, 11));
        assert_eq!(first(b"\x1b[200~x"), In::Paste(6));
        assert_eq!((base64(b"a"), base64(b"ab"), base64(b"abc")), ("YQ==".into(), "YWI=".into(), "YWJj".into()));
    }
}
