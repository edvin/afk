//! What a session is (its spec), where it's kept, and the environment it runs in.
//!
//! Everything lives in one private folder that a reboot clears: `<name>.json` (the spec, with the environment it was
//! started from) and `<name>.sock` (its keeper).

use crate::sys;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

pub type Res<T> = Result<T, String>;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Spec {
    /// What it's called: for people, and changed as they like. No two here have the same.
    pub name: String,
    /// What it is, for good: its files, its service and its helpers go by this, and its processes have it in AFK_ID and AFK_SESSION.
    pub id: String,
    /// What an agent was called when it started, when its name here was changed after: other programs know it by that.
    #[serde(default)]
    pub called: Option<String>,
    /// claude, codex, kimi, shell or command.
    pub kind: String,
    pub cwd: String,
    pub account: Option<String>,
    /// The session it was started from (its id): an agent's helper.
    #[serde(default)]
    pub parent: Option<String>,
    pub model: Option<String>,
    pub yolo: bool,
    /// Bytes; none is no limit.
    pub memory: Option<u64>,
    pub args: Vec<String>,
    /// What a new conversation begins with; never sent again when it's resumed.
    #[serde(default)]
    pub prompt: Option<String>,
    /// Started by an agent, to do a piece of its work and hand the answer back.
    #[serde(default)]
    pub helper: bool,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// The agent's conversation, once known: what a resume opens.
    pub session: Option<String>,
    pub created: u64,
    /// Remove the session when its command ends well.
    pub autoremove: bool,
    /// A command of your own that starts again after a reboot.
    #[serde(default)]
    pub boot: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Status {
    pub id: String,
    pub name: String,
    /// The name an agent started with, which it keeps for other programs.
    pub called: String,
    pub kind: String,
    /// The program its terminal is given to now: an agent also when it was started from a shell.
    pub runs: String,
    /// running, shell (one opened after the agent ended), ended, or lost (its keeper is gone).
    pub state: String,
    pub why: String,
    pub code: Option<i32>,
    pub since: u64,
    pub created: u64,
    pub pid: Option<i32>,
    pub cwd: String,
    pub account: Option<String>,
    /// The account it moves to when it's done with what it's doing.
    pub to: Option<String>,
    pub parent: Option<String>,
    pub session: Option<String>,
    pub restarts: usize,
    /// It crashed, and is resumed by itself this many seconds after.
    pub again: u64,
    pub helper: bool,
    /// busy, idle or waiting (for an answer in its terminal), when the agent says.
    pub turn: String,
    pub turn_at: u64,
    /// The agent's model, how hard it thinks, and the tokens in its context and room for them: 0 when it doesn't say.
    pub model: String,
    pub effort: String,
    pub context: u64,
    pub window: u64,
    /// What its last answer was instead, when it runs on an API key: "no credit" or "key refused"; and when.
    pub trouble: String,
    pub trouble_at: u64,
    /// The folders its processes are in.
    pub cwds: Vec<String>,
    pub cols: u16,
    pub rows: u16,
    pub clients: usize,
    pub title: String,
    pub processes: usize,
    pub memory: Option<u64>,
    pub memory_limit: Option<u64>,
    /// Which build of afk its keeper is.
    pub build: String,
}

/// This build of afk: a mark of the program file this process runs from, read once, before it can be replaced.
pub fn build() -> &'static str {
    static B: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    B.get_or_init(|| {
        let b = sys::own_file().and_then(fs::read).unwrap_or_default();
        format!("{:016x}", b.chunks(8).fold(0xcbf29ce484222325u64, |h, c| { let mut w = [0; 8]; w[..c.len()].copy_from_slice(c); (h ^ u64::from_le_bytes(w)).wrapping_mul(0x100000001b3).rotate_left(23) }))
    })
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn home() -> PathBuf {
    PathBuf::from(sys::home_var().unwrap_or_else(|| "/".into()))
}

/// Where that is when nothing else is asked for.
pub fn usual_dir() -> PathBuf { sys::runtime_dir().unwrap_or_else(|| home().join(".local/state/afk/run")) }

/// The private folder of specs and sockets.
pub fn run_dir() -> Res<PathBuf> {
    let dir = match std::env::var("AFK_DIR") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => usual_dir(),
    };
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    sys::make_private(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

// By a session's id.
pub fn spec_path(id: &str) -> Res<PathBuf> { Ok(run_dir()?.join(format!("{id}.json"))) }
pub fn sock_path(id: &str) -> Res<PathBuf> { Ok(run_dir()?.join(format!("{id}.sock"))) }
pub fn log_path(id: &str) -> Res<PathBuf> { Ok(run_dir()?.join(format!("{id}.log"))) }

/// How a sign-in went, for whoever started it: its session is gone by then.
pub fn signed_path(id: &str) -> Res<PathBuf> { Ok(run_dir()?.join(format!("{id}.signed"))) }

/// What a keeper leaves its next version, for the moment between them.
pub fn moved_path(id: &str) -> Res<PathBuf> { Ok(run_dir()?.join(format!("{id}.moved"))) }

pub fn valid_name(n: &str) -> Res<()> {
    let ok = !n.is_empty() && n.len() <= 40 && n.starts_with(|c: char| c.is_ascii_alphanumeric()) && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if ok { Ok(()) } else { Err(format!("\"{n}\" can't be a name: use up to 40 letters, digits, - _ and ., starting with a letter or digit")) }
}

fn read(p: &std::path::Path) -> Res<Spec> {
    serde_json::from_str(&fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?).map_err(|e| format!("{}: {e}", p.display()))
}

fn an_id(s: &str) -> bool { s.len() == 16 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) }

/// A session, by its name or its id.
pub fn load(which: &str) -> Res<Spec> {
    valid_name(which)?;
    if an_id(which) && spec_path(which)?.exists() { return read(&spec_path(which)?) }
    specs()?.into_iter().find(|s| s.name == which).ok_or_else(|| format!("There's no session named {which}. `afk ls` lists them."))
}

/// Every session here.
pub fn specs() -> Res<Vec<Spec>> {
    let mut v: Vec<Spec> = fs::read_dir(run_dir()?).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| read(&p).ok()).collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(v)
}

/// While a name is chosen: nobody else chooses one, so it's free until it's saved.
pub fn naming() -> Res<fs::File> {
    let f = sys::private(fs::OpenOptions::new().create(true).truncate(false).write(true)).open(run_dir()?.join("names.lock")).map_err(|e| e.to_string())?;
    f.lock().map_err(|e| e.to_string())?;
    Ok(f)
}

/// Whether the session `id` may be called this. Names that differ in capitals only are too alike.
pub fn name_free(name: &str, id: &str) -> Res<()> {
    valid_name(name)?;
    if an_id(name) { return Err(format!("{name} looks like a session's id; pick another name")) }
    match specs()?.into_iter().find(|s| s.id != id && s.name.eq_ignore_ascii_case(name)) {
        Some(s) => Err(format!("There's a session named {} already. `afk a {}` opens it, `afk rm {}` removes it.", s.name, s.name, s.name)),
        None => Ok(()),
    }
}

/// `base`, or with the first number after it that makes it free.
pub fn free_name(base: &str, sep: &str, from: usize) -> Res<String> {
    let all = specs()?;
    (from..from + 10_000).map(|i| if i == 1 && sep == "-" { base.to_string() } else { format!("{base}{sep}{i}") }).find(|x| !an_id(x) && !all.iter().any(|s| s.name.eq_ignore_ascii_case(x))).ok_or_else(|| format!("no name like {base} is free"))
}

/// Written whole or not at all.
pub fn save(s: &Spec) -> Res<()> {
    let p = spec_path(&s.id)?;
    let t = p.with_extension("new");
    sys::private(fs::OpenOptions::new().write(true).create(true).truncate(true)).open(&t).and_then(|mut f| f.write_all(&serde_json::to_vec_pretty(s).unwrap())).and_then(|_| fs::rename(&t, &p)).map_err(|e| format!("{}: {e}", p.display()))
}

pub fn forget(id: &str) {
    for p in [spec_path(id), sock_path(id), log_path(id), moved_path(id)].into_iter().flatten() {
        let _ = fs::remove_file(p);
    }
    crate::kept::forget(id);
}

/// What another program asks for in the environment of sessions, in a file of its own: ~/.config/afk/env/<program>.json.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Tool {
    /// Set for agents: {name} is what the agent was called when it started, {parent} that of the one it was started by.
    pub set: BTreeMap<String, String>,
    /// Not handed on from the agent or shell a session is started from; NAME_* is all that start with NAME_.
    pub drop: Vec<String>,
    /// Handed on all the same, and still there after a reboot, for which a session's environment isn't kept else.
    pub keep: Vec<String>,
}

/// Those, by the program's name.
pub fn tools() -> Vec<(String, Tool)> {
    let mut v: Vec<_> = fs::read_dir(home().join(".config/afk/env")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| {
        let t = fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string())).inspect_err(|e| eprintln!("afk: {}: {e}", p.display())).ok()?;
        Some((p.file_stem()?.to_string_lossy().to_string(), t))
    }).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}
pub fn fits(x: &str, k: &str) -> bool { x.strip_suffix('*').map_or(x == k, |x| k.starts_with(x)) }

/// The environment a session gets: the caller's, without what belongs to the terminal, agent or SSH login it was
/// called from, and with the usual places for programs on the PATH (a command over SSH has a short one).
pub fn environment() -> BTreeMap<String, String> {
    let ssh = std::env::var("SSH_CONNECTION").is_ok();
    let own = tools();
    let drop = |k: &str| {
        ["TMUX", "TMUX_PANE", "STY", "WINDOW", "CLAUDECODE", "TERM_PROGRAM", "TERM_PROGRAM_VERSION", "TERM_SESSION_ID", "SHLVL", "OLDPWD", "PWD", "_", "COLUMNS", "LINES", "SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY", "CLAUDE_CONFIG_DIR", "CODEX_HOME", "INVOCATION_ID", "JOURNAL_STREAM"].contains(&k)
            || own.iter().any(|(_, t)| !t.keep.iter().any(|x| fits(x, k)) && (t.set.contains_key(k) || t.drop.iter().any(|x| fits(x, k))))
            || ["CLAUDE_CODE_", "AFK_", "ITERM_", "KITTY_", "WEZTERM_", "GHOSTTY_", "CODEX_"].iter().any(|p| k.starts_with(p))
            || (ssh && k == "SSH_AUTH_SOCK")
    };
    let mut env: BTreeMap<String, String> = std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).filter(|(k, _)| !drop(k)).collect();
    // Windows calls it Path.
    if let Some(k) = env.keys().find(|k| *k != "PATH" && k.eq_ignore_ascii_case("PATH")).cloned().filter(|_| cfg!(windows)) { let v = env.remove(&k).unwrap(); env.insert("PATH".into(), v); }
    let mut path: Vec<String> = env.get("PATH").map(|p| p.split(sys::PATH_SEP).map(String::from).collect()).unwrap_or_default();
    let h = home();
    for d in [h.join(".local/bin"), h.join(".cargo/bin"), h.join(".kimi-code/bin")].into_iter().chain(sys::bins()) {
        let s = d.to_string_lossy().to_string();
        if d.is_dir() && !path.contains(&s) { path.push(s) }
    }
    env.insert("PATH".into(), path.join(&sys::PATH_SEP.to_string()));
    env.insert("TERM".into(), "xterm-256color".into());
    env.insert("COLORTERM".into(), "truecolor".into());
    env.insert("TERM_PROGRAM".into(), "afk".into());
    env.entry("LANG".into()).or_insert_with(|| "C.UTF-8".into());
    env
}

/// ~/.config/afk/config.json: `args` for each kind of agent, `hosts` for short names of machines, `theme` light or dark, `shell` the one to start.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub args: BTreeMap<String, Vec<String>>,
    pub hosts: BTreeMap<String, String>,
    pub theme: String,
    /// In a terminal: the letter that with Ctrl begins afk's own keys (b), and "plain" for a bar without a Nerd Font.
    pub key: String,
    pub bar: String,
    /// The shell to start, when not the usual one.
    pub shell: String,
}

pub fn config() -> Res<Config> {
    let p = home().join(".config/afk/config.json");
    match fs::read_to_string(&p) {
        Ok(s) => serde_json::from_str(&s).map_err(|e| format!("{}: {e}", p.display())),
        Err(_) => Ok(Config::default()),
    }
}

/// Text from elsewhere (a folder's name, what an agent said) on its way to a terminal: without what the terminal would act on.
pub fn shown(s: &str) -> String { s.chars().map(|c| if c.is_control() && c != '\n' && c != '\t' { '\u{fffd}' } else { c }).collect() }

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    sys::random(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn uuid() -> String {
    let mut h: Vec<char> = random_hex(16).chars().collect();
    h[12] = '4';
    h[16] = ['8', '9', 'a', 'b'][h[16].to_digit(16).unwrap() as usize % 4];
    let s: String = h.into_iter().collect();
    format!("{}-{}-{}-{}-{}", &s[..8], &s[8..12], &s[12..16], &s[16..20], &s[20..])
}
