//! Windows 10 and later: a session's terminal is a pseudoconsole, its processes are kept together in a job object, and
//! the socket is a Unix one, which Windows has too (Rust's own library doesn't offer it there yet).

use super::{Exit, Launch};
use crate::{procs::Use, spec::{config, home, Res}};
use std::{
    collections::{BTreeMap, HashMap}, ffi::{c_void, OsStr}, fs::{self, File, OpenOptions}, io::{self, Read, Write}, net::{TcpListener, TcpStream},
    os::windows::{ffi::OsStrExt, io::{AsRawHandle, AsRawSocket, FromRawHandle, FromRawSocket, OwnedHandle}, process::CommandExt},
    path::{Path, PathBuf}, process::{Command, Stdio}, ptr::{null, null_mut}, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, Once}, time::{Duration, Instant},
};
use windows_sys::Win32::{
    NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER}, Foundation::*, Networking::WinSock as ws, Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG},
    System::{Console::*, DataExchange::*, Diagnostics::{Debug::ReadProcessMemory, ToolHelp::*}, JobObjects::*, Memory::*, Pipes::CreatePipe, ProcessStatus::*, RestartManager::*, SystemInformation::GetLocalTime, Threading::*},
    UI::Shell::CommandLineToArgvW,
};

/// A process can't become another program here, nor a pseudoconsole change hands: a session keeps the version it has.
pub const HANDS_OVER: bool = false;
pub const LIMITS: bool = true;
pub const PATH_SEP: char = ';';

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> { s.as_ref().encode_wide().chain([0]).collect() }
fn os() -> io::Error { io::Error::last_os_error() }

// ---- files ----

// What's in your user folder is yours only already.
pub fn many_files() {}

pub fn me() -> Res<PathBuf> { std::env::current_exe().map_err(|e| e.to_string()) }

/// One file under two names.
pub fn one_file(a: &Path, b: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let id = |p: &Path| {
        let f = fs::File::open(p).ok()?;
        let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        (unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } != 0).then_some((i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow))
    };
    matches!((id(a), id(b)), (Some(a), Some(b)) if a == b)
}

pub fn private(o: &mut OpenOptions) -> &mut OpenOptions { o }
pub fn make_private(_: &Path) -> io::Result<()> { Ok(()) }

/// `at` becomes another name for `to`. Links take Developer Mode (or an administrator); without it a folder gets a
/// junction, which does the same, and a file a second name, which is lost when a program replaces the file.
pub fn link(to: &Path, at: &Path) -> io::Result<()> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let r = if to.is_dir() { symlink_dir(to, at) } else { symlink_file(to, at) };
    let Err(e) = r else { return Ok(()) };
    if e.kind() == io::ErrorKind::AlreadyExists { return Err(e) }
    second_name(to, at).map_err(|_| e)
}

fn second_name(to: &Path, at: &Path) -> io::Result<()> {
    if !to.is_dir() { return fs::hard_link(to, at) }
    let q = |p: &Path| format!("\"{}\"", p.display());
    let ok = Command::new("cmd.exe").raw_arg(format!("/d /c mklink /J {} {}", q(at), q(to))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?.success();
    if ok { Ok(()) } else { Err(io::Error::other("mklink")) }
}

/// The whole of a path, links followed, in the form programs know (not \\?\C:\…).
pub fn real(p: &Path) -> io::Result<PathBuf> { fs::canonicalize(p).map(|p| plain(&p.to_string_lossy()).into()) }

fn plain(p: &str) -> String {
    if let Some(r) = p.strip_prefix(r"\\?\UNC\") { return format!(r"\\{r}") }
    p.strip_prefix(r"\\?\").unwrap_or(p).into()
}

/// A path as git writes it, in the system's own form.
pub fn native(p: String) -> String { p.replace('/', "\\") }

/// Bytes in a folder and all under it.
pub fn folder_size(p: &Path) -> Option<u64> {
    Some(fs::read_dir(p).ok()?.flatten().map(|e| match e.file_type() { Ok(t) if t.is_dir() => folder_size(&e.path()).unwrap_or(0), Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()), _ => 0 }).sum())
}

/// A program by its name, with the endings Windows tries.
pub fn find(bin: &str, path: &str) -> Option<PathBuf> {
    let known = Path::new(bin).extension().is_some_and(|x| ["exe", "com", "cmd", "bat"].iter().any(|k| x.eq_ignore_ascii_case(k)));
    let at = |p: PathBuf| {
        if known { return p.is_file().then_some(p) }
        ["exe", "com", "cmd", "bat"].iter().map(|x| PathBuf::from(format!("{}.{x}", p.display()))).find(|p| p.is_file())
    };
    if bin.contains(['/', '\\']) || bin.as_bytes().get(1) == Some(&b':') { return at(bin.into()) }
    path.split(PATH_SEP).filter(|d| !d.is_empty()).find_map(|d| at(Path::new(d.trim_matches('"')).join(bin)))
}

/// npm puts a .cmd file in front of its programs. What that would start is started instead: a batch file reads some
/// characters in its arguments as commands, and a prompt can have any.
fn behind(bin: PathBuf) -> (PathBuf, Vec<String>) {
    if !is_batch(&bin) { return (bin, vec![]) }
    let (Ok(s), Some(dir)) = (fs::read_to_string(&bin), bin.parent()) else { return (bin, vec![]) };
    let Some(file) = s.lines().filter_map(|l| Some(l.rsplit_once("\"%dp0%\\")?.1.split_once('"')?)).filter(|(_, rest)| rest.contains("%*")).map(|(f, _)| dir.join(f)).next_back().filter(|f| f.is_file()) else { return (bin, vec![]) };
    match file.extension().and_then(|x| x.to_str()) {
        Some("exe") => (file, vec![]),
        Some("js" | "cjs" | "mjs") => {
            let own = dir.join("node.exe");
            let node = if own.is_file() { Some(own) } else { find("node", &std::env::var("PATH").unwrap_or_default()) };
            node.map_or((bin, vec![]), |n| (n, vec![file.to_string_lossy().into()]))
        }
        _ => (bin, vec![]),
    }
}
fn is_batch(p: &Path) -> bool { p.extension().is_some_and(|x| x.eq_ignore_ascii_case("cmd") || x.eq_ignore_ascii_case("bat")) }

pub fn command(bin: PathBuf) -> Command {
    let (b, first) = behind(bin);
    let mut c = Command::new(b);
    c.args(first);
    c
}

pub fn home_var() -> Option<String> { std::env::var("USERPROFILE").ok() }
pub fn runtime_dir() -> Option<PathBuf> { None }
pub fn own_file() -> io::Result<PathBuf> { std::env::current_exe() }

pub fn bins() -> Vec<PathBuf> {
    let at = |v: &str, d: &str| std::env::var(v).ok().map(|r| Path::new(&r).join(d));
    [at("APPDATA", "npm"), at("SystemRoot", "System32"), at("SystemRoot", r"System32\WindowsPowerShell\v1.0")].into_iter().flatten().collect()
}

/// Read by afk itself: which of Windows' shells Claude Code asks with isn't known, and they've no command in common for it.
pub fn key_helper(_file: &Path, account: &str) -> String {
    let me = std::env::current_exe().map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| "afk".into());
    format!("\"{me}\" account-key {account}")
}

// ---- the machine ----

pub fn random(b: &mut [u8]) { assert_eq!(unsafe { BCryptGenRandom(null_mut(), b.as_mut_ptr(), b.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }, 0, "random bytes") }
pub fn hostname() -> String { std::env::var("COMPUTERNAME").unwrap_or_default() }

pub fn local_time() -> [i32; 5] {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    [t.wYear as i32, t.wMonth as i32, t.wDay as i32, t.wHour as i32, t.wMinute as i32]
}

pub fn copy(t: &str) {
    if std::env::var("SSH_CONNECTION").is_ok() { return }
    let w = wide(t.replace('\n', "\r\n"));
    unsafe {
        if OpenClipboard(null_mut()) == 0 { return }
        EmptyClipboard();
        let m = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let p = GlobalLock(m);
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(w.as_ptr(), p.cast(), w.len());
            GlobalUnlock(m);
            if SetClipboardData(windows_sys::Win32::System::Ole::CF_UNICODETEXT as u32, m).is_null() { GlobalFree(m); }
        }
        CloseClipboard();
    }
}

/// PowerShell, the newer one if it's there; or what the settings say, such as cmd.
pub fn shell(env: &BTreeMap<String, String>) -> Vec<String> {
    let path = env.get("PATH").cloned().unwrap_or_default();
    let own = config().ok().map(|c| c.shell).filter(|s| !s.is_empty());
    let sh = own.unwrap_or_else(|| ["pwsh", "powershell"].into_iter().find(|s| find(s, &path).is_some()).unwrap_or("cmd").into());
    let powershell = super::named(&[sh.clone()]).is_some_and(|n| n == "pwsh" || n == "powershell");
    if powershell { vec![sh, "-NoLogo".into()] } else { vec![sh] }
}

/// The nearest to becoming it: run it, and end as it ends.
pub fn become_command(mut c: Command) -> String {
    match c.status() { Ok(s) => std::process::exit(s.code().unwrap_or(1)), Err(e) => e.to_string() }
}

/// Programs get their whole environment here also over SSH.
pub fn login_env(_: &mut BTreeMap<String, String>) {}

// ---- the socket ----

/// Any stream socket will do for this type: it's read, written and closed the same.
pub type Conn = TcpStream;

fn unix_socket(p: &Path) -> io::Result<(ws::SOCKET, ws::SOCKADDR_UN)> {
    static UP: Once = Once::new();
    UP.call_once(|| unsafe { ws::WSAStartup(0x202, &mut std::mem::zeroed()); });
    let mut a: ws::SOCKADDR_UN = unsafe { std::mem::zeroed() };
    a.sun_family = ws::AF_UNIX;
    let b = p.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "an odd path"))?.as_bytes();
    if b.len() >= a.sun_path.len() { return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is too long for a socket; set AFK_DIR to a shorter folder", p.display()))) }
    for (d, s) in a.sun_path.iter_mut().zip(b) { *d = *s as _ }
    let s = unsafe { ws::WSASocketW(ws::AF_UNIX as i32, ws::SOCK_STREAM, 0, null(), 0, ws::WSA_FLAG_OVERLAPPED | ws::WSA_FLAG_NO_HANDLE_INHERIT) };
    if s == ws::INVALID_SOCKET { Err(sock_err()) } else { Ok((s, a)) }
}
fn sock_err() -> io::Error { io::Error::from_raw_os_error(unsafe { ws::WSAGetLastError() }) }

pub fn connect(p: &Path) -> io::Result<Conn> {
    let (s, a) = unix_socket(p)?;
    let c = unsafe { TcpStream::from_raw_socket(s as _) };
    if unsafe { ws::connect(s, (&a as *const ws::SOCKADDR_UN).cast(), size_of_val(&a) as i32) } != 0 { return Err(sock_err()) }
    Ok(c)
}

pub struct Listener(TcpListener);
impl Listener {
    pub fn on(p: &Path) -> io::Result<Listener> {
        let (s, a) = unix_socket(p)?;
        let l = Listener(unsafe { TcpListener::from_raw_socket(s as _) });
        if unsafe { ws::bind(s, (&a as *const ws::SOCKADDR_UN).cast(), size_of_val(&a) as i32) } != 0 || unsafe { ws::listen(s, 128) } != 0 { return Err(sock_err()) }
        Ok(l)
    }
    pub fn accept(&self) -> io::Result<Conn> {
        let s = unsafe { ws::accept(self.0.as_raw_socket() as _, null_mut(), null_mut()) };
        if s == ws::INVALID_SOCKET { return Err(sock_err()) }
        unsafe { SetHandleInformation(s as _, HANDLE_FLAG_INHERIT, 0); }
        Ok(unsafe { TcpStream::from_raw_socket(s as _) })
    }
    pub fn number(&self) -> i32 { -1 }
    pub fn handed(_: i32) -> Res<Listener> { Err(NOT_HERE.into()) }
}
const NOT_HERE: &str = "A session can't be handed to another version on Windows.";
pub fn become_version(_: &str, _: &[&str], _: &[i32]) -> String { NOT_HERE.into() }

pub type Fd = ws::SOCKET;
pub fn fd(s: &impl AsRawSocket) -> Fd { s.as_raw_socket() as _ }

/// Waits until one of these can be read (or is closed) or, where asked for, written. Which can be read; None: look again.
pub fn ready<const N: usize>(w: [(Fd, bool, bool); N], ms: i32) -> Option<[bool; N]> {
    let mut at = vec![];
    let mut p = vec![];
    for (i, (fd, r, w)) in w.into_iter().enumerate() {
        if r || w { at.push(i); p.push(ws::WSAPOLLFD { fd, events: if r { ws::POLLRDNORM } else { 0 } | if w { ws::POLLWRNORM } else { 0 }, revents: 0 }) }
    }
    if unsafe { ws::WSAPoll(p.as_mut_ptr(), p.len() as u32, ms) } < 0 { std::thread::sleep(Duration::from_millis(5)); return None }
    let mut out = [false; N];
    for (i, p) in at.into_iter().zip(p) { out[i] = p.revents & !ws::POLLWRNORM != 0 }
    Some(out)
}

/// Two ends of a connection within this process: keys and wake-ups come over it, as only sockets can be waited for together.
fn pair() -> io::Result<(TcpStream, TcpStream)> {
    let l = TcpListener::bind("127.0.0.1:0")?;
    let a = TcpStream::connect(l.local_addr()?)?;
    let me = a.local_addr()?;
    // Someone else on this machine may have been first.
    loop { let (b, who) = l.accept()?; if who == me { a.set_nodelay(true)?; b.set_nodelay(true)?; return Ok((a, b)) } }
}

// ---- this terminal, for looking at a session ----

#[derive(Clone)]
pub struct Bell(Arc<TcpStream>);
pub struct Ear(TcpStream);
impl Bell { pub fn ring(&self) { let _ = (&*self.0).write(b"x"); } }
impl Ear {
    pub fn fd(&self) -> Fd { fd(&self.0) }
    pub fn hear(&self) { let _ = (&self.0).read(&mut [0u8; 64]); }
}
pub fn bell() -> io::Result<(Ear, Bell)> {
    let (a, b) = pair()?;
    a.set_nonblocking(true)?;
    Ok((Ear(b), Bell(Arc::new(a))))
}

fn std_handle(n: STD_HANDLE) -> HANDLE { unsafe { GetStdHandle(n) } }

pub struct Keys(TcpStream);
impl Keys {
    /// Read by a thread of their own, for as long as this process is there.
    pub fn open() -> io::Result<Keys> {
        let (mut a, b) = pair()?;
        std::thread::spawn(move || {
            let (mut w, mut n, mut high) = ([0u16; 4096], 0u32, None);
            while unsafe { ReadConsoleW(std_handle(STD_INPUT_HANDLE), w.as_mut_ptr().cast(), w.len() as u32, &mut n, null()) } != 0 {
                if n > 0 && a.write_all(utf8(&w[..n as usize], &mut high).as_bytes()).is_err() { break }
            }
        });
        Ok(Keys(b))
    }
    pub fn fd(&self) -> Fd { fd(&self.0) }
    pub fn read(&mut self, b: &mut [u8]) -> usize { self.0.read(b).unwrap_or(0) }
}

/// Half of a character that came at the end of one read waits for its other half.
fn utf8(w: &[u16], high: &mut Option<u16>) -> String {
    let mut v: Vec<u16> = high.take().into_iter().chain(w.iter().copied()).collect();
    if v.last().is_some_and(|c| (0xd800..0xdc00).contains(c)) { *high = v.pop() }
    String::from_utf16_lossy(&v)
}

static RESIZED: AtomicBool = AtomicBool::new(false);
/// Looked at now and then: the console tells of a new size only among keys read in another way.
pub fn watch_size(b: Bell) {
    std::thread::spawn(move || {
        let mut was = window();
        loop {
            std::thread::sleep(Duration::from_millis(120));
            let now = window();
            if now != was { was = now; RESIZED.store(true, Ordering::Relaxed); b.ring() }
        }
    });
}
pub fn resized() -> bool { RESIZED.swap(false, Ordering::Relaxed) }

pub fn window() -> Option<(u16, u16)> {
    let mut i: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
    if unsafe { GetConsoleScreenBufferInfo(std_handle(STD_OUTPUT_HANDLE), &mut i) } == 0 { return None }
    Some(((i.srWindow.Right - i.srWindow.Left + 1).max(1) as u16, (i.srWindow.Bottom - i.srWindow.Top + 1).max(1) as u16))
}

pub fn leader() -> Option<i32> { None }

/// The console handing everything on as it's typed and taking what it's sent as a terminal does, until this is dropped.
pub struct Raw { modes: (u32, u32), pages: (u32, u32) }
impl Raw {
    pub fn on() -> io::Result<Raw> {
        unsafe {
            let (i, o) = (std_handle(STD_INPUT_HANDLE), std_handle(STD_OUTPUT_HANDLE));
            let (mut a, mut b) = (0, 0);
            if GetConsoleMode(i, &mut a) == 0 || GetConsoleMode(o, &mut b) == 0 { return Err(io::Error::other("it isn't a Windows console. Use Windows Terminal, PowerShell or cmd")) }
            let r = Raw { modes: (a, b), pages: (GetConsoleCP(), GetConsoleOutputCP()) };
            SetConsoleCP(65001);
            SetConsoleOutputCP(65001);
            if SetConsoleMode(o, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN) == 0 || SetConsoleMode(i, ENABLE_EXTENDED_FLAGS | ENABLE_VIRTUAL_TERMINAL_INPUT) == 0 { return Err(os()) }
            Ok(r)
        }
    }
}
impl Drop for Raw {
    fn drop(&mut self) {
        unsafe {
            SetConsoleMode(std_handle(STD_INPUT_HANDLE), self.modes.0 | ENABLE_EXTENDED_FLAGS);
            SetConsoleMode(std_handle(STD_OUTPUT_HANDLE), self.modes.1);
            SetConsoleCP(self.pages.0);
            SetConsoleOutputCP(self.pages.1);
        }
    }
}

pub fn unseen<T>(f: impl FnOnce() -> T) -> T {
    let (h, mut was) = (std_handle(STD_INPUT_HANDLE), 0);
    let ok = unsafe { GetConsoleMode(h, &mut was) != 0 && SetConsoleMode(h, was & !ENABLE_ECHO_INPUT) != 0 };
    let r = f();
    if ok { unsafe { SetConsoleMode(h, was); } }
    r
}

// ---- a session's terminal ----

pub struct Term { con: HPCON, input: File, output: File }
// The number of a pseudoconsole may be used from any thread.
unsafe impl Send for Term {}
pub struct Output(File);

impl Term {
    pub fn output(&self) -> io::Result<Output> { self.output.try_clone().map(Output) }
    pub fn input(&self) -> io::Result<File> { self.input.try_clone() }
    pub fn resize(&self, cols: u16, rows: u16) { unsafe { ResizePseudoConsole(self.con, COORD { X: cols as i16, Y: rows as i16 }); } }
    /// The program in front. Windows has no such notion: the agent if there's one, or else the last one started by the last.
    pub fn front(&self, root: Option<i32>, g: &Group) -> Option<String> {
        let own = g.pids(None);
        let all: Vec<(i32, i32)> = tree().into_iter().filter(|(p, _)| own.contains(p)).collect();
        let (mut at, mut last) = (root?, None);
        for _ in 0..20 {
            last = super::program(at).or(last);
            if last.as_deref().is_some_and(crate::agents::is_agent) { break }
            let Some(next) = all.iter().filter(|(_, pp)| *pp == at).map(|(p, _)| *p).max_by_key(|p| started(*p)) else { break };
            at = next;
        }
        last
    }
    pub fn number(&self) -> i32 { -1 }
    pub fn handed(_: i32) -> Res<Term> { Err(NOT_HERE.into()) }
}
impl Drop for Term {
    /// Closing waits until all that's left has been read, by a thread that may be waiting for whoever closes it.
    fn drop(&mut self) { let c = self.con; std::thread::spawn(move || unsafe { ClosePseudoConsole(c) }); }
}

impl Output {
    pub fn wait(&self) {}
    pub fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { self.0.read(b) }
}

/// Programs started here, until it's been asked how they ended.
static STARTED: Mutex<Option<HashMap<i32, usize>>> = Mutex::new(None);
fn started_handle(pid: i32, take: bool) -> Option<HANDLE> {
    let mut m = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    let m = m.get_or_insert_default();
    if take { m.remove(&pid) } else { m.get(&pid).copied() }.map(|h| h as HANDLE)
}

/// An argument as programs here take a command line apart.
fn quoted(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '\n', '\x0b', '"']) { return a.into() }
    let (mut o, mut slashes) = (String::from("\""), 0);
    for c in a.chars() {
        if c == '\\' { slashes += 1; continue }
        o.extend(std::iter::repeat_n('\\', if c == '"' { slashes * 2 + 1 } else { slashes }));
        slashes = 0;
        o.push(c);
    }
    o.extend(std::iter::repeat_n('\\', slashes * 2));
    o.push('"');
    o
}

fn command_line(bin: PathBuf, args: &[String]) -> Res<String> {
    let (bin, first) = behind(bin);
    let all: Vec<&String> = first.iter().chain(args).collect();
    if all.iter().any(|a| a.contains('\0')) { return Err("an argument has a zero character in it".into()) }
    let line = std::iter::once(format!("\"{}\"", bin.display())).chain(all.iter().map(|a| quoted(a))).collect::<Vec<_>>().join(" ");
    if !is_batch(&bin) { return Ok(line) }
    if all.iter().any(|a| a.contains(['%', '"', '&', '|', '<', '>', '^', '!', '\n', '\r'])) { return Err(format!("{} is a batch file, which can't be given those characters safely", bin.display())) }
    Ok(format!("cmd.exe /d /s /c \"{line}\""))
}

fn block(env: &BTreeMap<String, String>) -> Vec<u16> {
    // One of each, whatever its capitals; in the order Windows keeps them.
    let v: BTreeMap<String, (&String, &String)> = env.iter().filter(|(k, _)| !k.is_empty()).map(|(k, v)| (k.to_uppercase(), (k, v))).collect();
    let mut b: Vec<u16> = v.values().flat_map(|(k, v)| wide(format!("{k}={v}"))).collect();
    b.push(0);
    if b.len() == 1 { b.push(0) }
    b
}

fn pipe() -> io::Result<(File, File)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    if unsafe { CreatePipe(&mut r, &mut w, null(), 0) } == 0 { return Err(os()) }
    Ok(unsafe { (File::from_raw_handle(r), File::from_raw_handle(w)) })
}

pub fn spawn(l: Launch, g: &Group) -> Result<(i32, Term), String> {
    let mut line = wide(command_line(l.bin, l.args)?);
    let env = block(&l.env);
    let cwd = wide(l.cwd);
    let e = |e: io::Error| e.to_string();
    let ((its_in, input), (output, its_out)) = (pipe().map_err(e)?, pipe().map_err(e)?);
    unsafe {
        // Ctrl+C is taken by what runs in the session, also when afk itself was started by something that ignores it.
        SetConsoleCtrlHandler(None, 0);
        let mut con: HPCON = 0;
        let r = CreatePseudoConsole(COORD { X: l.cols as i16, Y: l.rows as i16 }, its_in.as_raw_handle(), its_out.as_raw_handle(), 0, &mut con);
        if r != 0 { return Err(format!("Windows gave it no terminal ({r:#x})")) }
        let term = Term { con, input, output };
        let mut n = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut n);
        // Aligned as the list wants it.
        let mut list = vec![0usize; n.div_ceil(size_of::<usize>())];
        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // With none given, it doesn't get this process's own files as its input and output.
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.lpAttributeList = list.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(si.lpAttributeList, 1, 0, &mut n) == 0 { return Err(e(os())) }
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = UpdateProcThreadAttribute(si.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, con as *const c_void, size_of::<HPCON>(), null_mut(), null()) != 0
            && CreateProcessW(null(), line.as_mut_ptr(), null(), null(), 0, EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED, env.as_ptr().cast(), cwd.as_ptr(), &si.StartupInfo, &mut pi) != 0;
        let failed = os();
        DeleteProcThreadAttributeList(si.lpAttributeList);
        if !ok { return Err(e(failed)) }
        let thread = OwnedHandle::from_raw_handle(pi.hThread);
        // In the job before it does anything, so all it starts is in it too.
        if AssignProcessToJobObject(g.job(), pi.hProcess) == 0 {
            let why = os();
            TerminateProcess(pi.hProcess, 1);
            CloseHandle(pi.hProcess);
            return Err(e(why));
        }
        let pid = pi.dwProcessId as i32;
        STARTED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(pid, pi.hProcess as usize);
        ResumeThread(thread.as_raw_handle());
        Ok((pid, term))
    }
}

pub fn wait(pid: i32) { if let Some(h) = started_handle(pid, false) { unsafe { WaitForSingleObject(h, INFINITE); } } }
pub fn reap(pid: i32) -> Option<Exit> {
    let h = started_handle(pid, true)?;
    let mut c = 0;
    let ok = unsafe { GetExitCodeProcess(h, &mut c) != 0 };
    unsafe { CloseHandle(h); }
    ok.then_some(Exit { code: Some(c as i32) })
}

/// There's no asking here: all that runs in the session ends. An agent keeps its conversation as it goes.
pub fn stop(_pid: i32, _now: bool, g: &Group) { unsafe { TerminateJobObject(g.job(), 130); } }

impl Exit {
    pub fn why(&self, _oom: bool) -> (String, bool) {
        match self.code.map(|c| c as u32) {
            Some(0) => ("quit".into(), false),
            // Ctrl+C, or its terminal closed.
            Some(130 | 0xC000_013A) => ("was interrupted".into(), false),
            Some(n @ 0xC000_0000..) => (format!("crashed (code {n:#X})"), true),
            Some(n) => (format!("ended with an error (code {n})"), ![129, 143].contains(&n)),
            None => ("ended".into(), false),
        }
    }
}

// ---- the keeper ----

/// A session's keeper started, apart from this process and its window: with a console of its own that isn't shown, which
/// the programs it runs for itself (git, curl) then use too, instead of opening one each.
pub fn keep(me: &Path, id: &str, name: &str, log: &Path, _dir: &Path, how: &[&str]) -> Res<()> {
    // Else whoever reads this command's output would wait for the keeper to end as well.
    for h in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] { unsafe { SetHandleInformation(std_handle(h), HANDLE_FLAG_INHERIT, 0); } }
    let start = |flags: u32| {
        let f = File::create(log)?;
        Command::new(me).args(["keep", id, name]).args(how).stdin(Stdio::null()).stdout(Stdio::null()).stderr(f).current_dir(home()).env_remove("AFK_ID").env_remove("AFK_SESSION").creation_flags(flags).spawn()
    };
    // Out of the job of the terminal or SSH login it's started from, which would end it along with that, where it's let go.
    start(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(CREATE_NO_WINDOW)).map(|_| ()).map_err(|e| e.to_string())
}

/// Done when Windows closes this process's console: at logging out and shutting down.
pub fn on_quit(f: impl FnOnce() + Send + 'static) {
    static DO: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);
    unsafe extern "system" fn asked(what: u32) -> windows_sys::core::BOOL {
        if ![CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT].contains(&what) { return 0 }
        let f = DO.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(f) = f { f() }
        1
    }
    *DO.lock().unwrap() = Some(Box::new(f));
    unsafe { SetConsoleCtrlHandler(Some(asked), 1); }
}

/// A folder's link can't be replaced in one go here, and Claude Code hasn't been tried with it: moving restarts it.
pub const LOGIN_IN_FOLDER: bool = false;
pub fn relink(_: &Path, _: &Path) -> io::Result<()> { Err(io::ErrorKind::Unsupported.into()) }

/// WSAEMFILE, WSAENOBUFS.
pub fn too_many(e: &io::Error) -> bool { matches!(e.raw_os_error(), Some(10024 | 10055)) }

/// Logging out ends the sessions and leaves the folder they were in.
pub const RUN_DIR_STAYS: bool = true;

/// When the machine started, in seconds. The clock may be set meanwhile, so nearly the same is the same.
pub fn boot() -> String { crate::spec::now().saturating_sub(unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() } / 1000).to_string() }
pub fn same_boot(a: &str, b: &str) -> bool { matches!((a.trim().parse::<u64>(), b.trim().parse::<u64>()), (Ok(a), Ok(b)) if a.abs_diff(b) < 90) }

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
fn reg(a: &[&str]) -> Res<()> {
    let o = Command::new("reg.exe").args(a).stdin(Stdio::null()).output().map_err(|e| format!("reg: {e}"))?;
    if o.status.success() { Ok(()) } else { Err(format!("reg: {}", String::from_utf8_lossy(&o.stderr).trim())) }
}
pub fn is_at_boot() -> bool { reg(&["query", RUN, "/v", "afk"]).is_ok() }

fn web(what: &str) -> Res<PathBuf> { Ok(crate::spec::run_dir()?.join(format!("web.{what}"))) }

/// The web page served by a process of its own, without a window; the one there was ends. Windows itself starts only
/// services that an administrator put there and that run as someone else, so this is started at login instead.
pub fn start_web(addr: &str) -> Res<()> {
    stop_web()?;
    for h in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] { unsafe { SetHandleInformation(std_handle(h), HANDLE_FLAG_INHERIT, 0); } }
    let log = web("log")?;
    let start = |flags: u32| {
        let f = File::create(&log)?;
        Command::new(std::env::current_exe()?).args(["serve", "--kept", "--addr", addr]).stdin(Stdio::null()).stdout(f.try_clone()?).stderr(f).current_dir(home()).env_remove("AFK_ID").env_remove("AFK_SESSION").creation_flags(flags).spawn()
    };
    let c = start(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(CREATE_NO_WINDOW)).map_err(|e| e.to_string())?;
    fs::write(web("pid")?, c.id().to_string()).map_err(|e| e.to_string())
}

fn stop_web() -> Res<()> {
    let f = web("pid")?;
    let Some(pid) = fs::read_to_string(&f).ok().and_then(|s| s.trim().parse::<i32>().ok()) else { return Ok(()) };
    // Its number may be another's by now.
    if args(pid).is_some_and(|a| a.get(1).is_some_and(|x| x == "serve") && a.get(2).is_some_and(|x| x == "--kept")) {
        let h = open(pid, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE).ok_or("The web page's process can't be ended.")?;
        unsafe { TerminateProcess(h.as_raw_handle(), 0); WaitForSingleObject(h.as_raw_handle(), 5000); }
    }
    let _ = fs::remove_file(f);
    Ok(())
}

pub fn at_boot(on: bool, serve: Option<&str>) -> Res<Vec<String>> {
    if !on {
        for v in ["afk", "afk-web"] { if reg(&["query", RUN, "/v", v]).is_ok() { reg(&["delete", RUN, "/v", v, "/f"])? } }
        stop_web()?;
        return Ok(vec!["Sessions don't come back by themselves any more, but when you first run `afk` after a restart.".into()])
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let put = |v: &str, a: &str| reg(&["add", RUN, "/v", v, "/t", "REG_SZ", "/d", &format!("\"{}\" {a}", me.display()), "/f"]);
    let mut say = vec!["Sessions come back when you log in to Windows.".to_string()];
    if let Some(a) = serve {
        crate::serve::can(a)?;
        stop_web()?;
        let used = match std::net::TcpListener::bind(a) { Ok(_) => false, Err(e) if e.kind() == io::ErrorKind::AddrInUse => true, Err(e) => return Err(format!("{a}: {e}")) };
        put("afk-web", &format!("serve --apart --addr {a}"))?;
        start_web(a)?;
        let url = crate::wire::url(a);
        if used { say.push(format!("{a} is in use, by an `afk serve` in another window most likely. Close that one, and {url} is served without a window a few seconds later.")) }
        else {
            let up = (0..100).any(|_| { std::thread::sleep(Duration::from_millis(100)); crate::serve::running(true).is_ok() });
            if !up { return Err(format!("The web page didn't start: {}", fs::read_to_string(web("log")?).unwrap_or_default().trim())) }
            say.push(format!("They're served at {url} from now on, without a window (`afk key` signs a browser in)."));
        }
    }
    put("afk", "restore --boot")?;
    Ok(say)
}

/// Nothing is left: a job ends with its keeper.
pub fn end_lost(_: &str) {}

// ---- processes ----

/// The processes of a session, in a job object: limited and ended together, and gone when the keeper is.
#[derive(Clone)]
pub struct Group { job: Arc<Job> }
struct Job(HANDLE);
unsafe impl Send for Job {}
unsafe impl Sync for Job {}
impl Drop for Job { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }

impl Group {
    pub fn new(_: &str, memory: Option<u64>) -> Result<Group, String> {
        unsafe {
            let h = CreateJobObjectW(null(), null());
            if h.is_null() { return Err(os().to_string()) }
            let job = Job(h);
            let mut i: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            // A session started from inside this one asks to be let out of it (`keep`), to have one of its own.
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            if let Some(m) = memory { i.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY; i.JobMemoryLimit = m as usize }
            if SetInformationJobObject(h, JobObjectExtendedLimitInformation, (&i as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), size_of_val(&i) as u32) == 0 { return Err(os().to_string()) }
            Ok(Group { job: Arc::new(job) })
        }
    }
    fn job(&self) -> HANDLE { self.job.0 }
    pub fn leads(&self, _: i32) {}
    pub fn led(&self) -> Vec<i32> { vec![] }
    /// At its limit a program is refused more memory here, and nothing is killed for it.
    pub fn oom_kills(&self) -> u64 { 0 }

    /// Bytes its programs have for themselves.
    pub fn memory(&self) -> Option<u64> {
        Some(self.pids(None).into_iter().filter_map(|p| {
            let h = open(p, PROCESS_QUERY_LIMITED_INFORMATION)?;
            let mut m: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
            m.cb = size_of_val(&m) as u32;
            (unsafe { K32GetProcessMemoryInfo(h.as_raw_handle(), (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), m.cb) } != 0).then_some(m.PrivateUsage as u64)
        }).sum())
    }

    pub fn pids(&self, _: Option<i32>) -> Vec<i32> {
        let head = size_of::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() / size_of::<usize>();
        let mut room = 256;
        loop {
            let mut b = vec![0usize; head + room];
            let ok = unsafe { QueryInformationJobObject(self.job(), JobObjectBasicProcessIdList, b.as_mut_ptr().cast(), (b.len() * size_of::<usize>()) as u32, null_mut()) } != 0;
            if !ok && unsafe { GetLastError() } == ERROR_MORE_DATA && room < 1 << 16 { room *= 4; continue }
            if !ok { return vec![] }
            let l = b.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
            return unsafe { std::slice::from_raw_parts((&raw const (*l).ProcessIdList).cast::<usize>(), (*l).NumberOfProcessIdsInList as usize) }.iter().map(|p| *p as i32).collect();
        }
    }

    pub fn end(&self, _: Option<i32>) -> bool {
        unsafe { TerminateJobObject(self.job(), 130); }
        let until = Instant::now() + Duration::from_secs(5);
        while !self.pids(None).is_empty() {
            if Instant::now() > until { return false }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }
}

fn open(pid: i32, what: PROCESS_ACCESS_RIGHTS) -> Option<OwnedHandle> {
    let h = unsafe { OpenProcess(what, 0, pid as u32) };
    (!h.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(h) })
}

/// Every process with the one that started it.
fn tree() -> Vec<(i32, i32)> {
    let mut v = vec![];
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE { return v }
        let h = OwnedHandle::from_raw_handle(h);
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of_val(&e) as u32;
        let mut more = Process32FirstW(h.as_raw_handle(), &mut e);
        while more != 0 { v.push((e.th32ProcessID as i32, e.th32ParentProcessID as i32)); more = Process32NextW(h.as_raw_handle(), &mut e) }
    }
    v
}

fn started(pid: i32) -> u64 {
    let Some(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return 0 };
    let (mut a, mut b, mut c, mut d) = unsafe { std::mem::zeroed::<(FILETIME, FILETIME, FILETIME, FILETIME)>() };
    if unsafe { GetProcessTimes(h.as_raw_handle(), &mut a, &mut b, &mut c, &mut d) } == 0 { return 0 }
    (a.dwHighDateTime as u64) << 32 | a.dwLowDateTime as u64
}

fn asked(h: &OwnedHandle, what: i32, b: &mut [usize]) -> bool {
    let mut n = 0;
    (unsafe { windows_sys::Wdk::System::Threading::NtQueryInformationProcess(h.as_raw_handle(), what, b.as_mut_ptr().cast(), size_of_val(b) as u32, &mut n) }) >= 0
}

/// A process is only ever killed here: there's nothing to ask it to end by.
pub const ASKS: bool = false;
pub fn end(pids: &[i32], _force: bool) { for &p in pids { if let Some(h) = open(p, PROCESS_TERMINATE) { unsafe { TerminateProcess(h.as_raw_handle(), 130); } } } }

/// The system's own around a program, of no interest to who looks: what stands for a console, one for each.
pub fn beside(command: &str) -> bool { let c = command.to_lowercase(); c.split_whitespace().next().is_some_and(|f| f.trim_matches('"').ends_with("\\conhost.exe")) }

/// Who started each of these, when, and what it uses. Those that are gone aren't in it.
pub fn usage(pids: &[i32]) -> Vec<Use> {
    let by: HashMap<i32, i32> = tree().into_iter().collect();
    pids.iter().filter_map(|&pid| unsafe {
        let parent = *by.get(&pid)?;
        let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let (mut a, mut b, mut c, mut d) = std::mem::zeroed::<(FILETIME, FILETIME, FILETIME, FILETIME)>();
        if GetProcessTimes(h.as_raw_handle(), &mut a, &mut b, &mut c, &mut d) == 0 { return None }
        let n = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        let mut m: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        m.cb = size_of_val(&m) as u32;
        let memory = if K32GetProcessMemoryInfo(h.as_raw_handle(), (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), m.cb) != 0 { m.PrivateUsage as u64 } else { 0 };
        // Counted in tenths of a microsecond, from 1601.
        Some(Use { pid, parent, started: (n(&a) / 10_000).saturating_sub(11_644_473_600_000), cpu: Duration::from_nanos((n(&c) + n(&d)) * 100), memory })
    }).collect()
}

/// The TCP ports these listen on.
pub fn ports(pids: &[i32]) -> Vec<(i32, u16)> {
    let mut v = vec![];
    // Rows of numbers, after how many there are: an IPv4 one is (state, address, port, …, process), an IPv6 one has its process last.
    for (family, wide, port, who) in [(ws::AF_INET as u32, 6, 2, 5), (ws::AF_INET6 as u32, 14, 5, 13)] {
        let mut b = vec![0u32; 1 << 12];
        for _ in 0..5 {
            let mut n = size_of_val(&b[..]) as u32;
            match unsafe { GetExtendedTcpTable(b.as_mut_ptr().cast(), &mut n, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0) } {
                0 => { for r in b[1..].chunks_exact(wide).take(b[0] as usize) { if pids.contains(&(r[who] as i32)) { v.push((r[who] as i32, (r[port] as u16).swap_bytes())) } } break }
                ERROR_INSUFFICIENT_BUFFER => b = vec![0; n as usize / 4 + 1024],
                _ => break,
            }
        }
    }
    v
}

/// The first few of the arguments it was started with.
pub fn args(pid: i32) -> Option<Vec<String>> { args_to(pid, 3) }
pub fn args_all(pid: i32) -> Option<Vec<String>> { args_to(pid, 2000) }
fn args_to(pid: i32, most: usize) -> Option<Vec<String>> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut b = vec![0usize; 8 << 10];
    // ProcessCommandLineInformation: a UNICODE_STRING with its text after it.
    if !asked(&h, 60, &mut b) { return None }
    unsafe {
        let s = &*b.as_ptr().cast::<UNICODE_STRING>();
        if s.Buffer.is_null() || s.Length == 0 { return None }
        let line: Vec<u16> = std::slice::from_raw_parts(s.Buffer, s.Length as usize / 2).iter().copied().chain([0]).collect();
        let mut n = 0;
        let v = CommandLineToArgvW(line.as_ptr(), &mut n);
        if v.is_null() { return None }
        let out = (0..(n as usize).min(most)).map(|i| { let p = *v.add(i); let l = (0..).take_while(|j| *p.add(*j) != 0).count(); String::from_utf16_lossy(std::slice::from_raw_parts(p, l)) }).collect();
        LocalFree(v.cast());
        Some(out)
    }
}

/// The folder a process is in, read from its own memory. PowerShell's `cd` doesn't change this one.
#[cfg(target_pointer_width = "64")]
pub fn cwd(pid: i32) -> Option<PathBuf> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ)?;
    let read = |at: usize, b: &mut [u16]| unsafe { ReadProcessMemory(h.as_raw_handle(), at as *const c_void, b.as_mut_ptr().cast(), size_of_val(b), null_mut()) != 0 };
    let word = |at: usize| { let mut w = [0u16; 4]; read(at, &mut w).then(|| w.iter().rev().fold(0usize, |n, x| n << 16 | *x as usize)) };
    // ProcessBasicInformation, whose second field is where the process's own description of itself is.
    let mut b = [0usize; 6];
    if !asked(&h, 0, &mut b) || b[1] == 0 { return None }
    let params = word(b[1] + 0x20)?;
    let len = (word(params + 0x38)? & 0xffff) / 2;
    let mut w = vec![0u16; len];
    if len == 0 || !read(word(params + 0x40)?, &mut w) { return None }
    let s = plain(&String::from_utf16_lossy(&w));
    Some(PathBuf::from(if s.len() > 3 { s.trim_end_matches('\\') } else { &s }))
}
#[cfg(not(target_pointer_width = "64"))]
pub fn cwd(_: i32) -> Option<PathBuf> { None }

/// Which of the newest logs these processes have open. (Windows tells who has a file, not which files someone has.)
pub fn open_files(pids: &[i32], logs: &Path) -> Vec<PathBuf> {
    fn under(d: &Path, v: &mut Vec<(std::time::SystemTime, PathBuf)>) {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() { under(&e.path(), v) } else if let Ok(m) = fs::metadata(e.path()).and_then(|m| m.modified()) { v.push((m, e.path())) }
        }
    }
    let mut v = vec![];
    under(logs, &mut v);
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter().take(12).map(|x| x.1).filter(|p| holders(p).iter().any(|h| pids.contains(h))).collect()
}

fn holders(p: &Path) -> Vec<i32> {
    unsafe {
        let (mut s, mut key) = (0, [0u16; CCH_RM_SESSION_KEY as usize + 1]);
        if RmStartSession(&mut s, 0, key.as_mut_ptr()) != 0 { return vec![] }
        let f = wide(p);
        let mut v: Vec<RM_PROCESS_INFO> = vec![std::mem::zeroed(); 16];
        let (mut need, mut n, mut why) = (0, v.len() as u32, 0);
        let ok = RmRegisterResources(s, 1, &f.as_ptr(), 0, null(), 0, null()) == 0 && RmGetList(s, &mut need, &mut n, v.as_mut_ptr(), &mut why) == 0;
        RmEndSession(s);
        if ok { v[..n as usize].iter().map(|i| i.Process.dwProcessId as i32).collect() } else { vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_come_back() {
        for a in ["", "plain", "two words", r"C:\dir\", r"C:\my dir\", r#"say "hi""#, r#"a\\"b"#, "line\nbreak", "æøå 👻"] {
            let line = wide(format!("x.exe {}", quoted(a)));
            let mut n = 0;
            let v = unsafe { CommandLineToArgvW(line.as_ptr(), &mut n) };
            let p = unsafe { *v.add(1) };
            let l = (0..).take_while(|j| unsafe { *p.add(*j) } != 0).count();
            assert_eq!((n, String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, l) }).as_str()), (2, a));
        }
    }

    #[test]
    fn halves_of_a_character() {
        let w: Vec<u16> = "a👻b".encode_utf16().collect();
        let mut high = None;
        assert_eq!(utf8(&w[..2], &mut high) + &utf8(&w[2..], &mut high), "a👻b");
    }

    #[test]
    fn plain_paths() {
        assert_eq!(plain(r"\\?\C:\x"), r"C:\x");
        assert_eq!(plain(r"\\?\UNC\srv\x"), r"\\srv\x");
        assert_eq!(plain(r"C:\x"), r"C:\x");
    }

    #[test]
    fn a_socket_and_its_answer() {
        let p = std::env::temp_dir().join(format!("afk{}.sock", std::process::id()));
        let _ = fs::remove_file(&p);
        let l = Listener::on(&p).unwrap();
        let t = std::thread::spawn(move || { let mut c = l.accept().unwrap(); let mut b = [0; 5]; c.read_exact(&mut b).unwrap(); c.write_all(&b).unwrap(); });
        let mut c = connect(&p).unwrap();
        c.try_clone().unwrap().write_all(b"hello").unwrap();
        assert_eq!(ready([(fd(&c), true, false)], 3000), Some([true]));
        let mut b = [0; 5];
        c.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"hello");
        t.join().unwrap();
        fs::remove_file(&p).unwrap();
        assert!(connect(&p).is_err());
    }

    #[test]
    fn a_program_in_a_terminal() {
        let g = Group::new("0", None).unwrap();
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let cmd = find("cmd", &format!(r"{}\System32", std::env::var("SystemRoot").unwrap())).unwrap();
        let args = ["/d", "/c", "echo hel^lo-42 & exit 7"].map(String::from);
        let (pid, t) = spawn(Launch { bin: cmd, args: &args, env, cwd: r"C:\", cols: 80, rows: 25 }, &g).unwrap();
        let (mut o, got) = (t.output().unwrap(), Arc::new(Mutex::new(vec![])));
        let to = got.clone();
        std::thread::spawn(move || { let mut b = [0; 4096]; while let Ok(n @ 1..) = o.read(&mut b) { to.lock().unwrap().extend(&b[..n]) } });
        wait(pid);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(reap(pid).unwrap().code, Some(7));
        assert!(String::from_utf8_lossy(&got.lock().unwrap()).contains("hello-42"));
        assert!(g.end(None));
    }

    #[test]
    fn names_without_the_right_to_link() {
        let d = std::env::temp_dir().join(format!("afk links {}", std::process::id()));
        fs::create_dir_all(d.join("to dir")).unwrap();
        fs::write(d.join("to dir").join("f"), "x").unwrap();
        second_name(&d.join("to dir"), &d.join("at dir")).unwrap();
        second_name(&d.join("to dir").join("f"), &d.join("at file")).unwrap();
        assert_eq!(fs::read_to_string(d.join("at dir").join("f")).unwrap(), "x");
        assert_eq!(fs::read_to_string(d.join("at file")).unwrap(), "x");
        // Told from a folder of its own, and removed without what it leads to.
        assert!(fs::symlink_metadata(d.join("at dir")).unwrap().file_type().is_symlink());
        fs::create_dir(d.join("account")).unwrap();
        second_name(&d.join("to dir"), &d.join("account").join("projects")).unwrap();
        fs::remove_dir_all(d.join("account")).unwrap();
        assert!(d.join("to dir").join("f").is_file());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn about_this_process() {
        let me = std::process::id() as i32;
        assert_eq!(cwd(me).unwrap(), std::env::current_dir().unwrap());
        assert!(args(me).unwrap()[0].contains("afk"));
        assert!(started(me) > 0);
        assert!(tree().iter().any(|(p, _)| *p == me));
        let f = std::env::temp_dir().join(format!("afk{me}.log"));
        let _open = File::create(&f).unwrap();
        assert!(holders(&f).contains(&me));
    }
}
