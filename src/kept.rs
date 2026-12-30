//! What brings sessions back after a reboot. Beside its place in the private folder, which a reboot clears, each session
//! has a record that lasts: what it is, the folder it was in, whether it had ended, and its last screen. A session that
//! is removed takes its record with it. Its environment isn't written down, as that may hold secrets: it's made anew.

use crate::{agents, client, spec::*, sys};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::{Path, PathBuf}, time::Duration};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Kept { pub spec: Spec,
    /// It had ended, and how.
    pub ended: Option<String> }

/// Lines of what was on the screen.
pub const LINES: usize = 500;

fn dir() -> Res<PathBuf> {
    // A folder of sessions of its own has their records with it.
    let own = std::env::var("AFK_DIR").ok().filter(|d| !d.is_empty()).map(PathBuf::from).filter(|d| *d != usual_dir());
    let d = own.map(|d| d.join("kept")).unwrap_or_else(|| home().join(".local/state/afk/kept"));
    fs::create_dir_all(&d).and_then(|_| sys::make_private(&d)).map_err(|e| format!("{}: {e}", d.display()))?;
    Ok(d)
}

fn write(p: &Path, b: &[u8]) -> Res<()> {
    let t = p.with_extension(format!("new{}", std::process::id()));
    sys::private(fs::OpenOptions::new().write(true).create(true).truncate(true)).open(&t).and_then(|mut f| { f.write_all(b)?; if p.extension().is_some_and(|x| x == "json") { f.sync_data()? } Ok(()) }).and_then(|_| fs::rename(&t, p)).map_err(|e| format!("{}: {e}", p.display()))
}

/// Where the sockets are, which on Linux goes when you log out, and with it (without lingering) every session.
fn mark() -> Res<()> { let r = run_dir()?; write(&r.join("since"), b"").and_then(|_| write(&dir()?.join("where"), r.to_string_lossy().as_bytes())) }

/// One of them is running, with its socket in another folder than ours: they're not for us to bring back. That folder is
/// the one they were last in, or one that afk uses when it's started in another way (`su`, a terminal in a snap).
fn elsewhere() -> bool {
    let (Ok(d), Ok(here)) = (dir(), run_dir()) else { return false };
    if std::env::var("AFK_DIR").is_ok_and(|d| !d.is_empty()) { return false }
    let mut at: Vec<PathBuf> = fs::read_to_string(d.join("where")).ok().map(PathBuf::from).into_iter().collect();
    at.extend(std::env::var("XDG_RUNTIME_DIR").ok().map(|x| Path::new(&x).join("afk")));
    at.push(home().join(".local/state/afk/run"));
    at.retain(|p| *p != here && p.is_dir());
    !at.is_empty() && on_record(&d).iter().any(|k| at.iter().any(|p| sys::connect(&p.join(format!("{}.sock", k.spec.id))).is_ok()))
}

/// Its keeper isn't there. That it can't be asked (in a sandbox, by too long a path, or with too much open) says nothing of the kind.
pub fn is_gone(id: &str) -> bool {
    use std::io::ErrorKind::*;
    sock_path(id).is_ok_and(|p| sys::connect(&p).is_err_and(|e| !matches!(e.kind(), PermissionDenied | InvalidInput | WouldBlock | TimedOut | Interrupted) && !sys::too_many(&e)))
}

/// Before a session is begun, which would answer from then on: that the others are gone is noted, for the next `afk`.
pub fn notice() {
    let Ok(d) = dir() else { return };
    if all_gone(&d) { let _ = run_dir().map(|r| fs::remove_file(r.join("since"))); }
}

/// None of them answers, on a system where the folder of sockets outlives a logout and doesn't tell. Looked at twice, as one
/// may be about to go.
fn all_gone(d: &Path) -> bool {
    let gone = || { let l = on_record(d); !l.is_empty() && l.iter().all(|k| is_gone(&k.spec.id)) };
    sys::RUN_DIR_STAYS && gone() && { std::thread::sleep(Duration::from_millis(300)); gone() }
}

/// Those on record that aren't here now: yet to be brought back.
pub fn waiting() -> Vec<Kept> {
    let Ok(d) = dir() else { return vec![] };
    on_record(&d).into_iter().filter(|k| is_gone(&k.spec.id)).collect()
}
fn on_record(d: &Path) -> Vec<Kept> {
    fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).filter_map(|p| serde_json::from_str(&fs::read_to_string(p).ok()?).ok()).collect()
}

pub fn put(s: &Spec, ended: Option<String>) -> Res<()> {
    let d = dir()?;
    // From here on it's known which start of the machine these are from.
    if !d.join("booted").exists() { write(&d.join("booted"), sys::boot().as_bytes())?; mark()? }
    let mut spec = s.clone();
    // But what a program asked for by name.
    let own = tools();
    spec.env.retain(|k, _| own.iter().any(|(_, t)| t.keep.iter().any(|x| fits(x, k))));
    // Never sent again: a conversation has it, or it was never begun with.
    spec.prompt = None;
    write(&d.join(format!("{}.json", s.id)), &serde_json::to_vec_pretty(&Kept { spec, ended }).unwrap())
}

pub fn put_screen(id: &str, text: &str) -> Res<()> { write(&dir()?.join(format!("{id}.screen")), till_last(text).as_bytes()) }

/// Without the empty lines under it, which have colours set back in them.
fn till_last(t: &str) -> &str {
    let mut t = t;
    while let Some((up, l)) = t.rsplit_once('\n') { if l.split('\x1b').enumerate().all(|(i, p)| (if i == 0 { p } else { p.split_once('m').map_or(p, |x| x.1) }).trim().is_empty()) { t = up } else { break } }
    t
}

pub fn get(id: &str) -> Option<Kept> { serde_json::from_str(&fs::read_to_string(dir().ok()?.join(format!("{id}.json"))).ok()?).ok() }
pub fn screen(id: &str) -> Option<String> { fs::read_to_string(dir().ok()?.join(format!("{id}.screen"))).ok().filter(|s| !s.trim().is_empty()) }
pub fn forget(id: &str) {
    crate::accounts::unlink(id);
    if let Ok(d) = dir() { for x in ["json", "screen"] { let _ = fs::remove_file(d.join(format!("{id}.{x}"))); } } }

/// Sessions on record that aren't running are brought back; each with how that went. `after_boot`: only when the machine
/// was started since the last time.
pub fn restore(after_boot: bool) -> Res<Vec<(String, Res<()>)>> {
    let d = dir()?;
    let booted = d.join("booted");
    let now = sys::boot();
    let since = run_dir()?.join("since");
    let new = || fs::read_to_string(&booted).is_ok_and(|b| !sys::same_boot(&b, &now) || !since.exists() || all_gone(&d));
    if after_boot && !new() || elsewhere() { return Ok(vec![]) }
    let l = sys::private(fs::OpenOptions::new().create(true).truncate(false).write(true)).open(d.join("lock")).map_err(|e| e.to_string())?;
    l.lock().map_err(|e| e.to_string())?;
    // Someone else did it meanwhile.
    if after_boot && !new() { return Ok(vec![]) }
    // From here on some of them answer again.
    if all_gone(&d) { let _ = fs::remove_file(&since); }
    // Said when all are back, so that what's cut short is gone on with the next time.
    let done = || write(&booted, now.as_bytes()).and_then(|_| mark());
    let mut all = on_record(&d);
    all.retain(|k: &Kept| is_gone(&k.spec.id));
    if all.is_empty() { done()?; return Ok(vec![]) }
    all.sort_by_key(|k| k.spec.created);
    let mut env = environment();
    sys::login_env(&mut env);
    let mut out = vec![];
    let mut removed = vec![];
    for (i, Kept { spec: mut s, ended }) in all.into_iter().enumerate() {
        // Not a crowd of agents all starting in the same second.
        if i > 0 && ended.is_none() && agents::is_agent(&s.kind) { std::thread::sleep(Duration::from_millis(400)) }
        let was = s.name.clone();
        let r = (|| {
            let _names = naming()?;
            // Removed while the others came back.
            if get(&s.id).is_none() { removed.push(s.id.clone()); return Ok(()) }
            if name_free(&s.name, &s.id).is_err() { s.name = free_name(&was.chars().take(36).collect::<String>(), "-", 2)? }
            if s.kind == "shell" && !Path::new(&s.cwd).is_dir() { s.cwd = home().to_string_lossy().into() }
            let carried = std::mem::replace(&mut s.env, env.clone());
            s.env.extend(carried);
            sys::end_lost(&s.id);
            for p in [sock_path(&s.id)?, moved_path(&s.id)?] { let _ = fs::remove_file(p); }
            save(&s)?;
            drop(_names);
            client::launch(&s, &["--restored"])
        })();
        if removed.last() != Some(&s.id) { out.push((s.name, r)) }
    }
    done()?;
    Ok(out)
}

/// Said to whoever is at the terminal.
pub fn restore_and_say(after_boot: bool) {
    match restore(after_boot) {
        Ok(v) => for (n, r) in v { match r { Ok(()) => eprintln!("{n} is back."), Err(e) => eprintln!("{n} couldn't be brought back: {e}") } },
        Err(e) => eprintln!("afk: sessions from before couldn't be looked for: {e}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_lines_go() {
        assert_eq!(super::till_last("\x1b[0ma\x1b[0m\n\x1b[0m\n\x1b[1;2m  \n"), "\x1b[0ma\x1b[0m");
        assert_eq!(super::till_last("a\n\nb"), "a\n\nb");
    }
}
