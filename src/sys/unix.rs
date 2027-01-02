//! Linux and macOS.

use super::{Exit, Launch};
use crate::{procs::Use, spec::{config, home, Res}};
use std::{
    collections::BTreeMap, fs::{self, File, OpenOptions}, io::{self, Read, Write}, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::{fs::{OpenOptionsExt, PermissionsExt}, net::{UnixListener, UnixStream}, process::{CommandExt, ExitStatusExt}}},
    path::{Path, PathBuf}, process::{Command, ExitStatus, Stdio}, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}, time::{Duration, Instant},
};

/// A keeper can become a newer version of afk with everything in it carrying on.
pub const HANDS_OVER: bool = true;
/// A session can be held to an amount of memory.
pub const LIMITS: bool = cfg!(target_os = "linux");
pub const PATH_SEP: char = ':';

// ---- files ----

/// As many files and connections open at once as the system lets us: on a Mac it's 256 for what starts by itself.
pub fn many_files() {
    unsafe {
        let mut l: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) == 0 && l.rlim_cur < 4096 { l.rlim_cur = l.rlim_max.min(4096); libc::setrlimit(libc::RLIMIT_NOFILE, &l); }
    }
}

/// Of this user only.
pub fn private(o: &mut OpenOptions) -> &mut OpenOptions { o.mode(0o600) }
pub fn make_private(p: &Path) -> io::Result<()> { fs::set_permissions(p, fs::Permissions::from_mode(if p.is_dir() { 0o700 } else { 0o600 })) }

/// `at` becomes another name for `to`.
pub fn link(to: &Path, at: &Path) -> io::Result<()> { std::os::unix::fs::symlink(to, at) }

/// The whole of a path, links followed.
pub fn real(p: &Path) -> io::Result<PathBuf> { fs::canonicalize(p) }

/// A path as git writes it.
pub fn native(p: String) -> String { p }

/// Bytes in a folder and all under it.
pub fn folder_size(p: &Path) -> Option<u64> {
    let o = Command::new("du").arg("-sk").arg(p).stderr(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).split_whitespace().next()?.parse::<u64>().ok().map(|k| k * 1024)
}

/// A program by its name.
pub fn find(bin: &str, path: &str) -> Option<PathBuf> {
    if bin.contains('/') { return Path::new(bin).is_file().then(|| bin.into()) }
    path.split(':').map(|d| Path::new(d).join(bin)).find(|p| p.is_file())
}

pub fn command(bin: PathBuf) -> Command { Command::new(bin) }

pub fn home_var() -> Option<String> {
    std::env::var("HOME").ok().filter(|h| h.starts_with('/')).or_else(|| unsafe {
        let p = libc::getpwuid(libc::getuid());
        (!p.is_null() && !(*p).pw_dir.is_null()).then(|| std::ffi::CStr::from_ptr((*p).pw_dir).to_string_lossy().to_string())
    })
}

/// This program's file, to start another by. When a new version took its place, Linux says so in the name of it.
pub fn me() -> Res<PathBuf> {
    let p = std::env::current_exe().map_err(|e| e.to_string())?;
    let new = p.to_str().and_then(|s| s.strip_suffix(" (deleted)")).map(PathBuf::from).filter(|n| n.is_file());
    Ok(new.unwrap_or(p))
}

/// One file under two names (hard links are only used on Windows).
pub fn one_file(_: &Path, _: &Path) -> bool { false }

pub fn too_many(e: &io::Error) -> bool { matches!(e.raw_os_error(), Some(libc::EMFILE | libc::ENFILE)) }

/// Logging out ends the sessions and leaves the folder they were in. (On Linux systemd clears it.)
pub const RUN_DIR_STAYS: bool = cfg!(target_os = "macos");

/// Where sockets of this user go, cleared by a reboot, if the system has such a place.
pub fn runtime_dir() -> Option<PathBuf> {
    // The system's own first: a terminal inside some program (a snap) may name another, and the sessions are to be found from there too.
    let own = PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }));
    let rt = if own.is_dir() { own } else { std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or(own) };
    (cfg!(target_os = "linux") && rt.is_dir()).then(|| rt.join("afk"))
}

/// The program file this process runs from, also when another has taken its place.
pub fn own_file() -> io::Result<PathBuf> { if cfg!(target_os = "linux") { Ok("/proc/self/exe".into()) } else { std::env::current_exe() } }

/// Places for programs that a PATH may lack.
pub fn bins() -> Vec<PathBuf> { ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from).to_vec() }

/// How Claude Code is told to read an account's key.
pub fn key_helper(file: &Path, _account: &str) -> String { format!("cat '{}'", file.display().to_string().replace('\'', "'\\''")) }

// ---- the machine ----

pub fn random(b: &mut [u8]) { File::open("/dev/urandom").and_then(|mut f| f.read_exact(b)).expect("/dev/urandom") }

pub fn hostname() -> String {
    let mut b = [0u8; 256];
    unsafe { libc::gethostname(b.as_mut_ptr().cast(), 255); }
    String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]).to_string()
}

/// Year, month, day, hour and minute, here.
pub fn local_time() -> [i32; 5] {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut m: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut m);
        [m.tm_year + 1900, m.tm_mon + 1, m.tm_mday, m.tm_hour, m.tm_min]
    }
}

/// Into the clipboard, where that takes a program of the system's.
pub fn copy(t: &str) {
    if !cfg!(target_os = "macos") || std::env::var("SSH_CONNECTION").is_ok() { return }
    if let Ok(mut c) = Command::new("/usr/bin/pbcopy").stdin(Stdio::piped()).spawn() { let _ = c.stdin.take().map(|mut i| i.write_all(t.as_bytes())); let _ = c.wait(); }
}

/// A shell of the user's.
pub fn shell(env: &BTreeMap<String, String>) -> Vec<String> {
    let own = config().ok().map(|c| c.shell).filter(|s| !s.is_empty());
    vec![own.or_else(|| env.get("SHELL").cloned()).unwrap_or_else(|| "/bin/sh".into()), "-l".into()]
}

/// This process becomes that command; only returns when it can't.
pub fn become_command(mut c: Command) -> String { c.exec().to_string() }

// ---- the socket ----

pub type Conn = UnixStream;
pub fn connect(p: &Path) -> io::Result<Conn> { UnixStream::connect(p) }

pub struct Listener(UnixListener);
impl Listener {
    pub fn on(p: &Path) -> io::Result<Listener> { UnixListener::bind(p).map(Listener) }
    pub fn accept(&self) -> io::Result<Conn> { self.0.accept().map(|c| c.0) }
    /// What a next version finds it by.
    pub fn number(&self) -> i32 { self.0.as_raw_fd() }
    pub fn handed(n: i32) -> Res<Listener> { Ok(Listener(UnixListener::from(own(n)))) }
}

fn own(fd: i32) -> OwnedFd { unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC); OwnedFd::from_raw_fd(fd) } }

/// This process becomes another build of afk, which finds these open under the same numbers. Only returns when it can't.
pub fn become_version(bin: &str, args: &[&str], keep: &[i32]) -> String {
    let c = |s: &str| std::ffi::CString::new(s);
    let Ok(a) = std::iter::once(bin).chain(args.iter().copied()).map(c).collect::<Result<Vec<_>, _>>() else { return "an odd name".into() };
    let p: Vec<_> = a.iter().map(|s| s.as_ptr()).chain([std::ptr::null()]).collect();
    for f in keep { unsafe { libc::fcntl(*f, libc::F_SETFD, 0); } }
    unsafe { libc::execv(p[0], p.as_ptr()); }
    let e = io::Error::last_os_error().to_string();
    for f in keep { unsafe { libc::fcntl(*f, libc::F_SETFD, libc::FD_CLOEXEC); } }
    e
}

pub type Fd = i32;
pub fn fd(s: &impl AsRawFd) -> Fd { s.as_raw_fd() }

/// Waits until one of these can be read (or is closed) or, where asked for, written. Which can be read; None: look again.
pub fn ready<const N: usize>(w: [(Fd, bool, bool); N], ms: i32) -> Option<[bool; N]> {
    let mut p = w.map(|(fd, r, w)| libc::pollfd { fd: if r || w { fd } else { -1 }, events: if r { libc::POLLIN } else { 0 } | if w { libc::POLLOUT } else { 0 }, revents: 0 });
    if unsafe { libc::poll(p.as_mut_ptr(), N as _, ms) } < 0 { return None }
    Some(p.map(|p| p.revents & !libc::POLLOUT != 0))
}

// ---- this terminal, for looking at a session ----

/// Wakes whoever waits in `ready`, from another thread.
#[derive(Clone)]
pub struct Bell(i32);
pub struct Ear(i32);
impl Bell { pub fn ring(&self) { unsafe { libc::write(self.0, b"x".as_ptr().cast(), 1); } } }
impl Ear {
    pub fn fd(&self) -> Fd { self.0 }
    pub fn hear(&self) { let mut b = [0u8; 64]; unsafe { libc::read(self.0, b.as_mut_ptr().cast(), 64); } }
}
pub fn bell() -> io::Result<(Ear, Bell)> {
    let mut w = [0; 2];
    if unsafe { libc::pipe(w.as_mut_ptr()) } != 0 { return Err(io::Error::last_os_error()) }
    Ok((Ear(w[0]), Bell(w[1])))
}

/// What's typed here, byte by byte as it comes.
pub struct Keys;
impl Keys {
    pub fn open() -> io::Result<Keys> { Ok(Keys) }
    pub fn fd(&self) -> Fd { 0 }
    /// 0: there's nobody any more.
    pub fn read(&mut self, b: &mut [u8]) -> usize { unsafe { libc::read(0, b.as_mut_ptr().cast(), b.len()) }.max(0) as usize }
}

static RESIZED: AtomicBool = AtomicBool::new(false);
extern "C" fn on_winch(_: i32) { RESIZED.store(true, Ordering::Relaxed) }
pub fn watch_size(_: Bell) {
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_winch as *const () as usize;
        libc::sigaction(libc::SIGWINCH, &sa, std::ptr::null_mut());
    }
}
pub fn resized() -> bool { RESIZED.swap(false, Ordering::Relaxed) }

/// Columns and rows.
pub fn window() -> Option<(u16, u16)> {
    let mut w: libc::winsize = unsafe { std::mem::zeroed() };
    (unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut w) } == 0 && w.ws_col > 0).then_some((w.ws_col, w.ws_row))
}

/// The process that leads this terminal.
pub fn leader() -> Option<i32> { Some(unsafe { libc::getsid(0) }) }

/// The terminal handing everything on as it's typed, until this is dropped.
pub struct Raw(libc::termios);
impl Raw {
    pub fn on() -> io::Result<Raw> {
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            libc::tcgetattr(0, &mut t);
            let old = t;
            libc::cfmakeraw(&mut t);
            libc::tcsetattr(0, libc::TCSANOW, &t);
            Ok(Raw(old))
        }
    }
}
impl Drop for Raw { fn drop(&mut self) { unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.0); } } }

/// What's typed isn't shown meanwhile.
pub fn unseen<T>(f: impl FnOnce() -> T) -> T {
    let mut was: libc::termios = unsafe { std::mem::zeroed() };
    unsafe { libc::tcgetattr(0, &mut was); let mut t = was; t.c_lflag &= !libc::ECHO; libc::tcsetattr(0, libc::TCSAFLUSH, &t); }
    let r = f();
    unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &was); }
    r
}

// ---- a session's terminal ----

pub struct Term(File);
pub struct Output(File);

impl Term {
    pub fn output(&self) -> io::Result<Output> { self.0.try_clone().map(Output) }
    pub fn input(&self) -> io::Result<File> { self.0.try_clone() }
    pub fn resize(&self, cols: u16, rows: u16) {
        let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        unsafe { libc::ioctl(self.0.as_raw_fd(), libc::TIOCSWINSZ, &ws); }
    }
    /// The program in front.
    pub fn front(&self, _root: Option<i32>, _g: &Group) -> Option<String> { Some(unsafe { libc::tcgetpgrp(self.0.as_raw_fd()) }).filter(|p| *p > 0).and_then(super::program) }
    pub fn number(&self) -> i32 { self.0.as_raw_fd() }
    pub fn handed(n: i32) -> Res<Term> { Ok(Term(File::from(own(n)))) }
}

impl Output {
    /// Until there's something to read.
    pub fn wait(&self) {
        let mut p = libc::pollfd { fd: self.0.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        while unsafe { libc::poll(&mut p, 1, -1) } < 0 {}
    }
    pub fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { self.0.read(b) }
}

pub fn spawn(l: Launch, g: &Group) -> Result<(i32, Term), String> {
    let (mut m, mut s) = (0, 0);
    let ws = libc::winsize { ws_row: l.rows, ws_col: l.cols, ws_xpixel: 0, ws_ypixel: 0 };
    let (master, slave) = unsafe {
        if libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null_mut(), &ws as *const _ as *mut _) != 0 { return Err(io::Error::last_os_error().to_string()) }
        for f in [m, s] { libc::fcntl(f, libc::F_SETFD, libc::FD_CLOEXEC); }
        let mut t: libc::termios = std::mem::zeroed();
        libc::tcgetattr(s, &mut t);
        t.c_iflag |= libc::IUTF8;
        libc::tcsetattr(s, libc::TCSANOW, &t);
        (File::from_raw_fd(m), OwnedFd::from_raw_fd(s))
    };
    let e = |e: io::Error| e.to_string();
    let mut c = Command::new(l.bin);
    c.args(l.args).env_clear().envs(&l.env).current_dir(l.cwd);
    c.stdin(slave.try_clone().map_err(e)?).stdout(slave.try_clone().map_err(e)?).stderr(slave);
    let procs = g.procs_file();
    unsafe {
        c.pre_exec(move || {
            if let Some(f) = &procs {
                if libc::write(f.as_raw_fd(), b"0".as_ptr().cast(), 1) != 1 { return Err(io::Error::last_os_error()) }
                // When the whole machine runs out, the work goes before the keepers.
                let o = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY);
                if o >= 0 { libc::write(o, b"200".as_ptr().cast(), 3); libc::close(o); }
            }
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 { return Err(io::Error::last_os_error()) }
            Ok(())
        });
    }
    Ok((c.spawn().map_err(e)?.id() as i32, Term(master)))
}

/// Until it has ended. How is asked once, with `reap`.
pub fn wait(pid: i32) {
    let mut i: libc::siginfo_t = unsafe { std::mem::zeroed() };
    while unsafe { libc::waitid(libc::P_PID, pid as _, &mut i, libc::WEXITED | libc::WNOWAIT) } < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {}
}
pub fn reap(pid: i32) -> Option<Exit> {
    let mut s = 0;
    let r = unsafe { libc::waitpid(pid, &mut s, 0) };
    (r == pid).then(|| { let s = ExitStatus::from_raw(s); Exit { code: s.code(), signal: s.signal() } })
}

/// Ask it to quit, or `now` make it.
pub fn stop(pid: i32, now: bool, _g: &Group) { unsafe { libc::kill(pid, if now { libc::SIGKILL } else { libc::SIGTERM }); } }

impl Exit {
    /// What happened to it, and whether that was a crash. `oom`: something in it was killed for want of memory.
    pub fn why(&self, oom: bool) -> (String, bool) {
        match (self.signal, self.code) {
            (Some(libc::SIGKILL), _) if oom => ("ran out of memory and was killed".into(), true),
            (Some(n), _) => (format!("was killed (signal {n})"), ![libc::SIGTERM, libc::SIGHUP, libc::SIGINT].contains(&n)),
            (_, Some(0)) => ("quit".into(), false),
            (_, Some(n)) => (format!("ended with an error (code {n})"), ![129, 130, 143].contains(&n)),
            _ => ("ended".into(), false),
        }
    }
}

// ---- the keeper ----

fn unit(id: &str) -> String { format!("afk-{id}.service") }

fn systemctl(cmd: &str) -> Command {
    let mut c = Command::new(cmd);
    let own = format!("/run/user/{}", unsafe { libc::getuid() });
    if std::env::var("XDG_RUNTIME_DIR").is_err() || Path::new(&own).is_dir() { c.env("XDG_RUNTIME_DIR", own); }
    c.arg("--user").stdin(Stdio::null());
    c
}

/// A session's keeper started, apart from this process: on Linux a service of your own systemd, on macOS a process of its own.
pub fn keep(me: &Path, id: &str, name: &str, log: &Path, dir: &Path, how: &[&str]) -> Res<()> {
    if cfg!(target_os = "linux") {
        let mut c = systemctl("systemd-run");
        c.args(["--quiet", "--collect", "--unit", &unit(id), "--description", &format!("afk session {name}")]);
        for p in ["Delegate=yes", "OOMPolicy=continue", "TasksMax=infinity", "LimitNOFILE=65536:524288", "TimeoutStopSec=6", "KillMode=mixed"] { c.args(["-p", p]); }
        c.arg("-p").arg(format!("StandardError=file:{}", log.display())).arg(format!("--setenv=AFK_DIR={}", dir.display())).arg(format!("--setenv=HOME={}", home().display()));
        let o = c.arg(me).args(["keep", id, name]).args(how).output().map_err(|e| format!("systemd-run: {e}"))?;
        if !o.status.success() { return Err(format!("systemd wouldn't start it: {}", String::from_utf8_lossy(&o.stderr).trim())) }
    } else {
        let f = File::create(log).map_err(|e| e.to_string())?;
        let mut c = Command::new(me);
        c.args(["keep", id, name]).args(how).stdin(Stdio::null()).stdout(Stdio::null()).stderr(f).current_dir("/").env_remove("AFK_ID").env_remove("AFK_SESSION");
        unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }); }
        c.spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Done when this process is asked to end, as it is when the machine goes down.
pub fn on_quit(f: impl FnOnce() + Send + 'static) {
    static TO: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
    extern "C" fn asked(_: i32) { unsafe { libc::write(TO.load(Ordering::Relaxed), b"x".as_ptr().cast(), 1); } }
    let mut p = [0; 2];
    unsafe {
        if libc::pipe(p.as_mut_ptr()) != 0 { return }
        for f in p { libc::fcntl(f, libc::F_SETFD, libc::FD_CLOEXEC); }
        TO.store(p[1], Ordering::Relaxed);
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = asked as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
    }
    let mut r = unsafe { File::from_raw_fd(p[0]) };
    std::thread::spawn(move || { if r.read_exact(&mut [0]).is_ok() { f() } });
}

/// Claude Code's login is a file in its folder, looked at again with every request. On a Mac it's in the Keychain, under
/// the folder's name.
pub const LOGIN_IN_FOLDER: bool = cfg!(target_os = "linux");

/// A link that leads elsewhere from now on, with no moment without one.
pub fn relink(to: &Path, at: &Path) -> io::Result<()> {
    let new = at.with_extension(format!("new{}", std::process::id()));
    let _ = fs::remove_file(&new);
    link(to, &new)?;
    fs::rename(&new, at)
}

/// Which start of the machine this is.
pub fn boot() -> String {
    if cfg!(target_os = "linux") { return fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().into() }
    Command::new("/usr/sbin/sysctl").args(["-n", "kern.bootsessionuuid"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}
pub fn same_boot(a: &str, b: &str) -> bool { a.trim() == b.trim() }

fn units() -> [PathBuf; 2] {
    if cfg!(target_os = "linux") { ["afk-restore.service", "afk-web.service"].map(|n| home().join(".config/systemd/user").join(n)) } else { ["afk.restore.plist", "afk.web.plist"].map(|n| home().join("Library/LaunchAgents").join(n)) }
}
pub fn is_at_boot() -> bool { units()[0].exists() }

/// Sessions brought back when the machine starts (on a Mac, when you log in), and the web page if it's given an
/// address; or neither any more. What there is to say about it.
pub fn at_boot(on: bool, serve: Option<&str>) -> Res<Vec<String>> {
    let me = me()?.display().to_string();
    let [restore, web] = units();
    let put = |p: &Path, s: String| fs::create_dir_all(p.parent().unwrap()).and_then(|_| fs::write(p, s)).map_err(|e| format!("{}: {e}", p.display()));
    if let Some(a) = serve {
        crate::serve::can(a)?;
    }
    let mut say = vec![];
    if cfg!(target_os = "linux") {
        let ctl = |a: &[&str]| systemctl("systemctl").args(a).output().map_err(|e| format!("systemctl: {e}")).and_then(|o| if o.status.success() { Ok(()) } else { Err(format!("systemctl {}: {}", a.join(" "), String::from_utf8_lossy(&o.stderr).trim())) });
        if !on {
            for (u, p) in [("afk-restore.service", &restore), ("afk-web.service", &web)] { if p.exists() { let _ = ctl(&["disable", "--now", u]); fs::remove_file(p).map_err(|e| e.to_string())?; } }
            ctl(&["daemon-reload"])?;
            return Ok(vec!["Sessions don't come back by themselves any more, but when you first run `afk` after a restart.".into()])
        }
        let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%"));
        put(&restore, format!("[Unit]\nDescription=afk: sessions back after a restart\n\n[Service]\nType=oneshot\nRemainAfterExit=yes\nExecStart={} restore --boot\n\n[Install]\nWantedBy=default.target\n", quote(&me)))?;
        if let Some(a) = serve {
            // One started by hand makes room.
            let _ = ctl(&["stop", "afk-web.service"]);
            put(&web, format!("[Unit]\nDescription=afk in a browser\nAfter=afk-restore.service\nStartLimitIntervalSec=0\n\n[Service]\nExecStart={} serve --addr {a}\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n", quote(&me)))?;
        }
        ctl(&["daemon-reload"])?;
        ctl(&["enable", "afk-restore.service"])?;
        if serve.is_some() { ctl(&["enable", "--now", "afk-web.service"])? }
        say.push("Sessions come back when this machine starts.".into());
        let user = std::env::var("USER").unwrap_or_default();
        let lingers = || Command::new("loginctl").args(["show-user", &user, "-p", "Linger", "--value"]).output().is_ok_and(|o| o.stdout.starts_with(b"yes"));
        if !lingers() {
            let _ = Command::new("loginctl").arg("enable-linger").stdin(Stdio::null()).output();
            if !lingers() { say.push(format!("But only once you log in, and they end when you log out, until you run: sudo loginctl enable-linger {user}")) }
        }
    } else {
        let gui = format!("gui/{}", unsafe { libc::getuid() });
        let ctl = |a: &[&str]| Command::new("/bin/launchctl").args(a).output();
        let off = |p: &Path| { let _ = ctl(&["bootout", &format!("{gui}/{}", p.file_stem().unwrap().to_string_lossy())]); };
        if !on {
            for p in [&restore, &web] { if p.exists() { off(p); fs::remove_file(p).map_err(|e| e.to_string())?; } }
            return Ok(vec!["Sessions don't come back by themselves any more, but when you first run `afk` after a restart.".into()])
        }
        let plist = |label: &str, args: &[&str], more: &str| {
            let x = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>{label}</string>\n<key>ProgramArguments</key><array>{}</array>\n<key>RunAtLoad</key><true/>\n<key>AbandonProcessGroup</key><true/>\n{more}</dict></plist>\n", args.iter().map(|a| format!("<string>{}</string>", x(a))).collect::<String>())
        };
        let up = |p: &Path| { off(p); ctl(&["bootstrap", &gui, &p.to_string_lossy()]).map_err(|e| e.to_string()).and_then(|o| if o.status.success() { Ok(()) } else { Err(format!("launchctl: {}", String::from_utf8_lossy(&o.stderr).trim())) }) };
        put(&restore, plist("afk.restore", &[&me, "restore", "--boot"], ""))?;
        up(&restore)?;
        if let Some(a) = serve { put(&web, plist("afk.web", &[&me, "serve", "--addr", a], "<key>KeepAlive</key><true/>\n"))?; up(&web)?; }
        say.push("Sessions come back when you log in to this Mac.".into());
    }
    if let Some(a) = serve { say.push(format!("They're served at {} from now on (`afk key` signs a browser in).", crate::wire::url(a))) }
    Ok(say)
}

/// What's left of a session whose keeper is gone, ended.
pub fn end_lost(id: &str) {
    if cfg!(target_os = "linux") {
        let _ = systemctl("systemctl").args(["kill", "--signal=KILL", &unit(id)]).stderr(Stdio::null()).status();
    } else {
        Group::new(id, None).map(|g| g.end(None)).ok();
    }
}

/// What a login shell of yours has in its environment, for a session started over SSH or by the server.
pub fn login_env(env: &mut BTreeMap<String, String>) {
    let sh = env.get("SHELL").cloned().unwrap_or_else(|| "/bin/sh".into());
    let mut c = Command::new(sh);
    c.args(["-lic", "printf 'IC-ENV\\0'; env -0"]).env_clear().envs(env.iter()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }); }
    let Ok(mut ch) = c.spawn() else { return };
    let (pid, mut out) = (ch.id() as i32, ch.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let mut b = vec![]; let _ = out.read_to_end(&mut b); let _ = tx.send(b); });
    let got = rx.recv_timeout(Duration::from_secs(4));
    unsafe { libc::kill(-pid, libc::SIGKILL); }
    let _ = ch.wait();
    let Ok(b) = got else { return };
    let s = String::from_utf8_lossy(&b);
    let Some((_, s)) = s.split_once("IC-ENV\0") else { return };
    for (k, v) in s.split('\0').filter_map(|l| l.split_once('=')) {
        if k == "PATH" {
            let mut p: Vec<&str> = v.split(':').collect();
            let old = env["PATH"].clone();
            for d in old.split(':') { if !p.contains(&d) { p.push(d) } }
            env.insert("PATH".into(), p.join(":"));
        } else if !["SHLVL", "PWD", "OLDPWD", "_"].contains(&k) { env.entry(k.into()).or_insert_with(|| v.into()); }
    }
}

// ---- processes ----

/// The processes of a session: grouped, limited and ended together. On Linux in a cgroup of their own; on macOS, which
/// has nothing like it, found by their parent, their terminal session, and the mark (AFK_ID) in their environment (which macOS
/// hides for its own programs).
#[derive(Clone, Default)]
pub struct Group {
    pub id: String,
    cg: Option<PathBuf>,
    /// The terminal sessions its commands lead, while anything is left in them (without cgroups).
    sids: Arc<Mutex<Vec<(i32, u64)>>>,
}

impl Group {
    /// In the keeper, once: its own unit's cgroup is split in two, the keeper in one half and the work in the other,
    /// so the work can run out of memory or be ended without the keeper.
    pub fn new(id: &str, memory: Option<u64>) -> Result<Group, String> {
        let g = Group { id: id.into(), ..Default::default() };
        if !cfg!(target_os = "linux") { return Ok(g) }
        let own = fs::read_to_string("/proc/self/cgroup").map_err(|e| e.to_string())?;
        let own = own.lines().find_map(|l| l.strip_prefix("0::")).ok_or("no cgroup v2 here")?;
        let unit = PathBuf::from("/sys/fs/cgroup").join(own.trim_start_matches('/'));
        // In its half already: a new version of the keeper, carrying on.
        let unit = if unit.ends_with("keeper") { unit.parent().unwrap().to_path_buf() } else { unit };
        let w = |p: PathBuf, s: &str| fs::write(&p, s).map_err(|e| format!("{}: {e}", p.display()));
        for d in ["keeper", "work"] { fs::create_dir_all(unit.join(d)).map_err(|e| format!("{}: {e}", unit.join(d).display()))? }
        w(unit.join("keeper/cgroup.procs"), "0")?;
        w(unit.join("cgroup.subtree_control"), "+memory")?;
        let work = unit.join("work");
        if let Some(m) = memory {
            w(work.join("memory.max"), &m.to_string())?;
            let _ = fs::write(work.join("memory.swap.max"), "0");
        }
        Ok(Group { cg: Some(work), ..g })
    }

    pub fn leads(&self, pid: i32) { if self.cg.is_none() { self.sids.lock().unwrap().push((pid, born(pid))) } }

    pub fn led(&self) -> Vec<i32> { self.sids.lock().unwrap().iter().map(|s| s.0).collect() }

    pub fn procs_file(&self) -> Option<fs::File> {
        self.cg.as_ref().and_then(|c| fs::OpenOptions::new().write(true).open(c.join("cgroup.procs")).ok())
    }

    pub fn oom_kills(&self) -> u64 {
        self.cg.as_ref().and_then(|c| fs::read_to_string(c.join("memory.events")).ok())
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("oom_kill ")).and_then(|n| n.parse().ok())).unwrap_or(0)
    }

    /// Bytes in use, without the file cache the kernel would give back.
    pub fn memory(&self) -> Option<u64> {
        let c = self.cg.as_ref()?;
        let used: u64 = fs::read_to_string(c.join("memory.current")).ok()?.trim().parse().ok()?;
        let cache = fs::read_to_string(c.join("memory.stat")).ok()?.lines().find_map(|l| l.strip_prefix("inactive_file ")?.parse().ok()).unwrap_or(0);
        Some(used.saturating_sub(cache))
    }

    pub fn pids(&self, root: Option<i32>) -> Vec<i32> {
        match &self.cg {
            Some(c) => under(c),
            None => self.marked(root),
        }
    }

    /// End everything at once; true when nothing is left.
    pub fn end(&self, root: Option<i32>) -> bool {
        if let Some(c) = &self.cg { return end_cgroup(c) }
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            let p = self.marked(root);
            if p.is_empty() { return true }
            // Stopped first, so none starts another while the list is gone through.
            for s in [libc::SIGSTOP, libc::SIGKILL] { for &x in &p { unsafe { libc::kill(x, s); } } }
            if Instant::now() > until { return false }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The first few of the arguments it was started with.
pub fn args(pid: i32) -> Option<Vec<String>> { args_to(pid, 3) }
pub fn args_all(pid: i32) -> Option<Vec<String>> { args_to(pid, 2000).map(|mut a| { while a.last().is_some_and(|l| l.is_empty()) { a.pop(); } a }) }

#[cfg(target_os = "linux")]
fn args_to(pid: i32, most: usize) -> Option<Vec<String>> {
    Some(fs::read(format!("/proc/{pid}/cmdline")).ok()?.split(|b| *b == 0).take(most).map(|b| String::from_utf8_lossy(b).to_string()).collect())
}
#[cfg(target_os = "macos")]
fn args_to(pid: i32, most: usize) -> Option<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut b = vec![0u8; 1 << 20];
    let mut n = b.len();
    if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, b.as_mut_ptr().cast(), &mut n, std::ptr::null_mut(), 0) } != 0 || n < 5 { return None }
    // How many, the file, some zeroes, then the arguments.
    let count = i32::from_ne_bytes(b[..4].try_into().ok()?).max(0) as usize;
    let rest = &b[4..n];
    let at = rest.iter().position(|c| *c == 0)?;
    let at = at + rest[at..].iter().position(|c| *c != 0)?;
    Some(rest[at..].split(|c| *c == 0).take(count.min(most)).map(|b| String::from_utf8_lossy(b).to_string()).collect())
}

fn under(c: &Path) -> Vec<i32> {
    let mut v: Vec<i32> = fs::read_to_string(c.join("cgroup.procs")).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect();
    for d in fs::read_dir(c).into_iter().flatten().flatten() { if d.file_type().is_ok_and(|t| t.is_dir()) { v.extend(under(&d.path())) } }
    v
}

pub fn end_cgroup(c: &Path) -> bool {
    if !c.exists() { return true }
    let _ = fs::OpenOptions::new().write(true).open(c.join("cgroup.kill")).and_then(|mut f| f.write_all(b"1"));
    let until = Instant::now() + Duration::from_secs(5);
    while !under(c).is_empty() {
        if Instant::now() > until { return false }
        std::thread::sleep(Duration::from_micros(500));
    }
    true
}

impl Group {
    /// Without cgroups: the root and everything below it, and whatever carries the session's mark, also when detached.
    fn marked(&self, root: Option<i32>) -> Vec<i32> {
        let run = |a: &[&str]| Command::new("/bin/ps").args(a).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        let me = std::process::id() as i32;
        let mut v: Vec<i32> = root.into_iter().collect();
        let tree: Vec<(i32, i32)> = run(&["-axo", "pid=,ppid=,stat="]).lines().filter_map(|l| {
            let mut w = l.split_whitespace();
            let p = (w.next()?.parse().ok()?, w.next()?.parse().ok()?);
            (!w.next()?.starts_with('Z')).then_some(p)
        }).collect();
        let mut sids = self.sids.lock().unwrap();
        // While anything is left in it, its number isn't given to another; when nothing is, it's no longer ours.
        sids.retain(|(s, at)| { if tree.iter().any(|t| t.0 == *s) && born(*s) != *at { return false } let l = v.len(); v.extend(tree.iter().map(|t| t.0).filter(|p| unsafe { libc::getsid(*p) } == *s)); v.len() > l });
        drop(sids);
        let mark = format!("AFK_ID={}", self.id);
        v.extend(tree.iter().map(|t| t.0).filter(|p| has_env(*p, mark.as_bytes())));
        let mut i = 0;
        while i < v.len() { let p = v[i]; v.extend(tree.iter().filter(|(c, pp)| *pp == p && !v.contains(c)).map(|(c, _)| *c).collect::<Vec<_>>()); i += 1 }
        v.sort();
        v.dedup();
        v.retain(|p| *p != me && tree.iter().any(|(c, _)| c == p));
        v
    }
}

/// When a process started, to tell it from a later one with its number.
#[cfg(target_os = "macos")]
fn born(p: i32) -> u64 {
    unsafe {
        let mut i: libc::proc_bsdinfo = std::mem::zeroed();
        let n = std::mem::size_of_val(&i) as i32;
        if libc::proc_pidinfo(p, libc::PROC_PIDTBSDINFO, 0, (&mut i as *mut libc::proc_bsdinfo).cast(), n) != n { return 0 }
        i.pbi_start_tvsec * 1_000_000 + i.pbi_start_tvusec
    }
}
#[cfg(not(target_os = "macos"))]
fn born(_: i32) -> u64 { 0 }

/// Whether a process was started with this in its environment. Its arguments come before that, and anyone's may hold the same words.
#[cfg(target_os = "macos")]
fn has_env(p: i32, what: &[u8]) -> bool {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, p];
    let mut n: usize = 0;
    unsafe {
        if libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &mut n, std::ptr::null_mut(), 0) != 0 { return false }
        let mut b = vec![0u8; n];
        if libc::sysctl(mib.as_mut_ptr(), 3, b.as_mut_ptr().cast(), &mut n, std::ptr::null_mut(), 0) != 0 || n < 4 { return false }
        b.truncate(n);
        // How many arguments, the program's path, some zeros, the arguments, the environment.
        let args = i32::from_ne_bytes([b[0], b[1], b[2], b[3]]).max(0) as usize;
        let rest = &b[4..];
        let Some(e) = rest.iter().position(|c| *c == 0) else { return false };
        let Some(s) = rest[e..].iter().position(|c| *c != 0) else { return false };
        rest[e + s..].split(|c| *c == 0).skip(args).take_while(|x| !x.is_empty()).any(|x| x == what)
    }
}
#[cfg(not(target_os = "macos"))]
fn has_env(p: i32, what: &[u8]) -> bool { fs::read(format!("/proc/{p}/environ")).is_ok_and(|b| b.split(|c| *c == 0).any(|x| x == what)) }

/// A process can be asked to end, and not only killed.
pub const ASKS: bool = true;
pub fn end(pids: &[i32], force: bool) {
    // Killed ones are stopped first, so none starts another meanwhile; one that's stopped has to go on to hear that it's asked.
    for s in if force { [libc::SIGSTOP, libc::SIGKILL] } else { [libc::SIGTERM, libc::SIGCONT] } { for &p in pids { unsafe { libc::kill(p, s); } } }
}

/// The system's own around a program, of no interest to who looks.
pub fn beside(_: &str) -> bool { false }

/// Who started each of these, when, and what it uses. Those that are gone aren't in it.
#[cfg(target_os = "linux")]
pub fn usage(pids: &[i32]) -> Vec<Use> {
    let (tick, page) = unsafe { (libc::sysconf(libc::_SC_CLK_TCK).max(1) as u64, libc::sysconf(libc::_SC_PAGESIZE).max(1) as u64) };
    let boot: u64 = fs::read_to_string("/proc/stat").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())).unwrap_or(0);
    pids.iter().filter_map(|&pid| {
        let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // Its name comes before these, and may hold anything.
        let w: Vec<&str> = s[s.rfind(')')? + 1..].split_whitespace().collect();
        if w.first() == Some(&"Z") { return None }
        let n = |i: usize| w.get(i).and_then(|x| x.parse::<u64>().ok());
        Some(Use { pid, parent: n(1)? as i32, started: boot * 1000 + n(19)? * 1000 / tick, cpu: Duration::from_millis((n(11)? + n(12)?) * 1000 / tick), memory: n(21)? * page })
    }).collect()
}
#[cfg(target_os = "macos")]
pub fn usage(pids: &[i32]) -> Vec<Use> {
    #[repr(C)]
    struct Base { numer: u32, denom: u32 }
    extern "C" { fn mach_timebase_info(b: *mut Base) -> i32; }
    let mut b = Base { numer: 1, denom: 1 };
    unsafe { mach_timebase_info(&mut b) };
    pids.iter().filter_map(|&pid| unsafe {
        let mut i: libc::proc_taskallinfo = std::mem::zeroed();
        let n = std::mem::size_of_val(&i) as i32;
        if libc::proc_pidinfo(pid, libc::PROC_PIDTASKALLINFO, 0, (&mut i as *mut libc::proc_taskallinfo).cast(), n) != n { return None }
        let t = (i.ptinfo.pti_total_user + i.ptinfo.pti_total_system) as u128 * b.numer as u128 / b.denom.max(1) as u128;
        Some(Use { pid, parent: i.pbsd.pbi_ppid as i32, started: i.pbsd.pbi_start_tvsec * 1000 + i.pbsd.pbi_start_tvusec / 1000, cpu: Duration::from_nanos(t as u64), memory: i.ptinfo.pti_resident_size })
    }).collect()
}

/// The TCP ports these listen on.
#[cfg(target_os = "linux")]
pub fn ports(pids: &[i32]) -> Vec<(i32, u16)> {
    let mut by = BTreeMap::new();
    for f in ["/proc/self/net/tcp", "/proc/self/net/tcp6"] {
        for l in fs::read_to_string(f).unwrap_or_default().lines().skip(1) {
            let w: Vec<&str> = l.split_whitespace().collect();
            if let (Some(at), Some(&"0A"), Some(inode)) = (w.get(1), w.get(3), w.get(9)) { if let Some(p) = at.rsplit(':').next().and_then(|p| u16::from_str_radix(p, 16).ok()) { by.insert(format!("socket:[{inode}]"), p); } }
        }
    }
    if by.is_empty() { return vec![] }
    pids.iter().flat_map(|p| open_files(&[*p], Path::new("")).into_iter().filter_map(|f| by.get(f.to_str()?).map(|n| (*p, *n))).collect::<Vec<_>>()).collect()
}
#[cfg(not(target_os = "linux"))]
pub fn ports(pids: &[i32]) -> Vec<(i32, u16)> {
    let list = pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",");
    if list.is_empty() { return vec![] }
    let out = Command::new("/usr/sbin/lsof").args(["-nP", "-a", "-iTCP", "-sTCP:LISTEN", "-Fn", "-p", &list]).stderr(Stdio::null()).output();
    let (mut v, mut at) = (vec![], 0);
    for l in out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default().lines() {
        if let Some(p) = l.strip_prefix('p') { at = p.parse().unwrap_or(0) }
        else if let Some(n) = l.strip_prefix('n').and_then(|n| n.rsplit(':').next()?.parse().ok()) { v.push((at, n)) }
    }
    v
}

/// The folder a process is in.
#[cfg(target_os = "linux")]
pub fn cwd(p: i32) -> Option<PathBuf> { fs::read_link(format!("/proc/{p}/cwd")).ok() }
#[cfg(target_os = "macos")]
pub fn cwd(p: i32) -> Option<PathBuf> {
    unsafe {
        let mut i: libc::proc_vnodepathinfo = std::mem::zeroed();
        let n = std::mem::size_of_val(&i) as i32;
        if libc::proc_pidinfo(p, libc::PROC_PIDVNODEPATHINFO, 0, (&mut i as *mut libc::proc_vnodepathinfo).cast(), n) != n { return None }
        let b: &[u8] = std::slice::from_raw_parts(i.pvi_cdir.vip_path.as_ptr().cast(), std::mem::size_of_val(&i.pvi_cdir.vip_path));
        Some(PathBuf::from(String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0)?]).to_string()))
    }
}

/// The files these processes have open.
#[cfg(target_os = "linux")]
pub fn open_files(pids: &[i32], _logs: &Path) -> Vec<PathBuf> {
    pids.iter().filter_map(|p| fs::read_dir(format!("/proc/{p}/fd")).ok()).flatten().flatten().filter_map(|e| fs::read_link(e.path()).ok()).collect()
}
#[cfg(not(target_os = "linux"))]
pub fn open_files(pids: &[i32], _logs: &Path) -> Vec<PathBuf> {
    let list = pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",");
    if list.is_empty() { return vec![] }
    let out = Command::new("/usr/sbin/lsof").args(["-Fn", "-p", &list]).stderr(Stdio::null()).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.strip_prefix('n')).map(PathBuf::from).collect()).unwrap_or_default()
}
