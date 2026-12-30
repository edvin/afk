//! Git worktrees: made for a session, noticed when a session works in one, listed with what's in them, and removed when
//! nothing would be lost. Who made or used each is kept in ~/.local/state/afk/worktrees, also after the session is gone.

use crate::{spec::*, sys};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, process::{Command, Stdio}};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Note { pub path: String, pub session: String,
    /// Its id and its parent's.
    #[serde(default)]
    pub id: String, pub parent: Option<String>, pub since: u64, /// Made by afk, branch and all.
    pub made: bool }

#[derive(Serialize, Clone, Debug, Default)]
pub struct Tree {
    pub path: String,
    pub repo: String,
    pub branch: String,
    /// The session that made it or worked in it, and whether that session is still here.
    pub session: Option<String>,
    pub here: bool,
    pub changed: usize,
    /// Files git is told to ignore that aren't in the main checkout the same: a .env, say. Ignored folders (node_modules) don't count.
    pub ignored: Vec<String>,
    /// Commits that are on no remote and not in the main checkout's branch either.
    pub unpushed: usize,
    pub committed: u64,
    pub locked: bool,
    /// Its folder is gone; only git still lists it.
    pub gone: bool,
    pub size: Option<u64>,
    /// Nothing would be lost by removing it.
    pub safe: bool,
}

fn dir() -> Res<PathBuf> {
    let d = home().join(".local/state/afk/worktrees");
    fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let _ = sys::make_private(&d);
    Ok(d)
}

fn note_file(path: &str) -> Res<PathBuf> {
    // FNV-1a: a short name for the path.
    let h = path.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    Ok(dir()?.join(format!("{h:016x}.json")))
}

pub fn notes() -> BTreeMap<String, Note> {
    let Ok(d) = dir() else { return BTreeMap::new() };
    fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| serde_json::from_str::<Note>(&fs::read_to_string(e.path()).ok()?).ok()).map(|n| (n.path.clone(), n)).collect()
}

fn note(n: &Note) -> Res<()> {
    let p = note_file(&n.path)?;
    let t = p.with_extension(format!("new{}", std::process::id()));
    sys::private(fs::OpenOptions::new().create(true).truncate(true).write(true)).open(&t).and_then(|mut f| std::io::Write::write_all(&mut f, &serde_json::to_vec_pretty(n).unwrap())).and_then(|_| fs::rename(&t, &p)).map_err(|e| e.to_string())
}

/// The worktree (not the main checkout) that `p` is in, by the .git file at its top.
pub fn linked(p: &Path) -> Option<PathBuf> {
    let top = p.ancestors().find(|d| d.join(".git").exists())?;
    let g = fs::read_to_string(top.join(".git")).ok()?;
    g.trim().strip_prefix("gitdir: ").filter(|d| d.contains("/worktrees/")).map(|_| top.to_path_buf())
}

/// A session was seen working in these folders: worktrees nobody had yet are put on its name.
pub fn seen(s: &Spec, cwds: &[PathBuf], known: &mut std::collections::HashSet<PathBuf>) {
    for t in cwds.iter().filter_map(|c| linked(c)) {
        if !known.insert(t.clone()) { continue }
        let path = t.to_string_lossy().to_string();
        // One that was there before the session is someone else's.
        let made = fs::metadata(t.join(".git")).and_then(|m| m.modified()).ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        if made + 2 < s.created { continue }
        if note_file(&path).is_ok_and(|f| !f.exists()) { let _ = note(&Note { path, session: s.name.clone(), id: s.id.clone(), parent: s.parent.clone(), since: now(), made: false }); }
    }
}

/// What a repo's own settings would have git run while we only look at it, turned off. The repo may be anyone's: a folder someone
/// unpacked, or one inside a clone that looks like a repo itself. By way of the environment, where a name can have any character.
fn quiet(at: &Path) -> Res<Vec<(String, String)>> {
    let mut v: Vec<(String, String)> = [("safe.bareRepository", "explicit"), ("core.fsmonitor", "false"), ("core.hooksPath", "/dev/null"), ("log.showSignature", "false"), ("status.showUntrackedFiles", "normal")].map(|(k, x)| (k.into(), x.into())).into();
    for of in ["--local", "--worktree"] {
        let Ok(l) = run(at, Some(&v), &["config", of, "--includes", "-z", "--name-only", "--get-regexp", r"^filter\..*\.(clean|smudge|process|required)$"]) else { continue };
        // It couldn't be turned off by the name it really has.
        if l.contains('\u{fffd}') { return Err(format!("{} has a filter in its git config whose name isn't text, so it isn't looked at", at.display())) }
        let more: Vec<_> = l.split('\0').filter(|k| !k.is_empty()).map(|k| (k.to_string(), if k.ends_with(".required") { "false" } else { "" }.to_string())).collect();
        v.extend(more);
    }
    Ok(v)
}

/// git, to look at a repo.
pub fn git(at: &Path, a: &[&str]) -> Res<String> { run(at, Some(&quiet(at)?), a) }

/// `set`: only looking, with these settings, and nothing fetched.
fn run(at: &Path, set: Option<&[(String, String)]>, a: &[&str]) -> Res<String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(at).env("GIT_OPTIONAL_LOCKS", "0").env("LC_ALL", "C").stdin(Stdio::null());
    // Run from a hook, say, these would have it be about another repo than the one asked for.
    for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX", "GIT_CONFIG_PARAMETERS"] { c.env_remove(k); }
    if let Some(set) = set {
        c.env("GIT_CONFIG_COUNT", set.len().to_string()).env("GIT_NO_LAZY_FETCH", "1").env("GIT_ALLOW_PROTOCOL", "none").env("GIT_TERMINAL_PROMPT", "0");
        for (i, (k, v)) in set.iter().enumerate() { c.env(format!("GIT_CONFIG_KEY_{i}"), k).env(format!("GIT_CONFIG_VALUE_{i}"), v); }
        // One without a checkout, which has to be named to be looked at. It's only come to by way of a worktree of it.
        if bare(at) && a[0] != "worktree" || bare(at) && a.get(1) != Some(&"list") { c.arg("--git-dir").arg(at); }
    }
    let o = c.args(a).output().map_err(|e| format!("git: {e}"))?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim_end().to_string()) } else { Err(format!("git {}: {}", a[0], String::from_utf8_lossy(&o.stderr).trim())) }
}
fn bare(p: &Path) -> bool { !p.join(".git").exists() && p.join("HEAD").is_file() && p.join("objects").is_dir() && p.join("refs").is_dir() }

/// A new worktree for a session, on a branch of its name, beside the repo: <repo>-wt/<name>.
pub fn make(from: &Path, session: &str, id: &str, parent: Option<String>) -> Res<PathBuf> {
    let common = run(from, None, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).map(sys::native).map_err(|_| format!("{} isn't in a git repo, so there's no worktree to make", from.display()))?;
    // A submodule's is inside the repo it's in; what's beside the submodule itself is meant.
    let main = if sys::native(common.clone()).replace('\\', "/").contains("/.git/modules/") { run(from, None, &["rev-parse", "--show-toplevel"]).map(sys::native)?.into() } else { Path::new(&common).parent().ok_or("no repo folder")?.to_path_buf() };
    let base = main.with_file_name(format!("{}-wt", main.file_name().unwrap_or_default().to_string_lossy()));
    let path = base.join(session);
    if path.exists() { return Err(format!("{} is there already", path.display())) }
    fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    // A checkout as the repo has it, hooks, filters and all: an agent is about to work there.
    run(from, None, &["worktree", "add", "-b", session, &path.to_string_lossy()])?;
    let path = sys::real(&path).map_err(|e| e.to_string())?;
    note(&Note { path: path.to_string_lossy().into(), session: session.into(), id: id.into(), parent, since: now(), made: true })?;
    Ok(path)
}

/// The worktrees of the repos that `from` are in, and of every repo with one on record.
pub fn list(from: &[PathBuf], sizes: bool) -> Vec<Tree> {
    let notes = notes();
    let here = specs().unwrap_or_default();
    let mut repos: BTreeMap<String, Vec<(String, String, String, bool, bool)>> = BTreeMap::new();
    let mut done = std::collections::HashSet::new();
    let places = from.iter().cloned().chain(notes.keys().map(PathBuf::from));
    for p in places {
        // A worktree that's gone may still be listed by its repo: ask from the nearest folder that's left.
        let Some(at) = p.ancestors().find(|d| d.is_dir()) else { continue };
        if !done.insert(at.to_path_buf()) { continue }
        let Ok(out) = git(at, &["worktree", "list", "--porcelain"]) else { continue };
        let mut all = out.split("\n\n").filter(|b| !b.is_empty()).map(|b| {
            let f = |k: &str| b.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").trim().to_string();
            let has = |k: &str| b.lines().any(|l| l == k || l.starts_with(&format!("{k} ")));
            (sys::native(f("worktree ")), f("HEAD "), f("branch refs/heads/"), has("locked"), has("prunable"))
        });
        let Some(main) = all.next() else { continue };
        repos.entry(main.0).or_insert_with(|| all.collect());
    }
    // Notes of worktrees that git doesn't know any more are done with.
    let known: std::collections::HashSet<&String> = repos.values().flatten().map(|t| &t.0).collect();
    for p in notes.keys().filter(|p| !known.contains(p) && !Path::new(p).exists()) { let _ = note_file(p).map(fs::remove_file); }
    let work: Vec<_> = repos.into_iter().flat_map(|(r, ts)| ts.into_iter().map(move |t| (r.clone(), t))).collect();
    let mut out = vec![];
    for some in work.chunks(8) {
        let hs: Vec<_> = some.iter().cloned().map(|(repo, (path, head, branch, locked, gone))| std::thread::spawn(move || look(repo, path, head, branch, locked, gone, sizes))).collect();
        out.extend(hs.into_iter().filter_map(|h| h.join().ok()));
    }
    for t in &mut out {
        if let Some(n) = notes.get(&t.path) { let s = here.iter().find(|s| s.id == n.id); t.here = s.is_some(); t.session = Some(s.map_or(&n.session, |s| &s.name).clone()) }
    }
    out
}

fn look(repo: String, path: String, head: String, branch: String, locked: bool, gone: bool, sizes: bool) -> Tree {
    let p = PathBuf::from(&path);
    let mut t = Tree { repo, branch, locked, gone: gone || !p.is_dir(), path, ..Default::default() };
    let main = git(Path::new(&t.repo), &["rev-parse", "HEAD"]).unwrap_or_default();
    if t.gone {
        // Its branch stays when it goes; commits on no branch would be lost.
        if t.branch.is_empty() {
            let mut a = vec!["rev-list", "--count", &head, "--not", "--branches", "--remotes"];
            if !main.is_empty() { a.push(&main) }
            t.unpushed = git(Path::new(&t.repo), &a).ok().and_then(|s| s.parse().ok()).unwrap_or(1);
        }
        t.safe = !locked && t.unpushed == 0;
        return t
    }
    let st = git(&p, &["status", "--porcelain", "-z", "--untracked-files=normal", "--ignored=matching", "--ignore-submodules=dirty"]);
    // Those git was told not to look at (skip-worktree, assume-unchanged) aren't in that.
    let unseen = git(&p, &["ls-files", "-v", "-z"]);
    let changed = st.as_ref().and_then(|s| Ok((s, unseen.as_ref()?))).map(|(s, u)| {
        let (mut n, mut it) = (0, s.split('\0').filter(|x| !x.is_empty()));
        while let Some(x) = it.next() {
            if let Some(f) = x.strip_prefix("!! ") { if !f.ends_with('/') && !f.ends_with(".DS_Store") && !f.ends_with(".pyc") && !same_file(&p.join(f), &Path::new(&t.repo).join(f)) { t.ignored.push(f.into()) } continue }
            n += 1;
            // A renamed one comes with the name it had.
            if x.starts_with(['R', 'C']) { it.next(); }
        }
        n + u.split('\0').filter_map(|x| x.split_once(' ')).filter(|(tag, f)| (*tag == "S" || tag.starts_with(|c: char| c.is_ascii_lowercase())) && (fs::symlink_metadata(p.join(f)).is_ok() || f.contains('\u{fffd}')) && !same_file(&p.join(f), &Path::new(&t.repo).join(f))).count()
    });
    let mut a = vec!["rev-list", "--count", "HEAD", "--not", "--remotes"];
    if !main.is_empty() { a.push(&main) }
    let unpushed = git(&p, &a).and_then(|s| s.parse::<usize>().map_err(|e| e.to_string()));
    t.committed = git(&p, &["log", "-1", "--format=%ct"]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    // What couldn't be read isn't taken for safe.
    t.safe = matches!((&changed, &unpushed), (Ok(0), Ok(0))) && !locked && t.ignored.is_empty();
    t.changed = changed.unwrap_or(0);
    t.unpushed = unpushed.unwrap_or(0);
    if sizes { t.size = sys::folder_size(&p) }
    t
}

fn same_file(a: &Path, b: &Path) -> bool {
    let size = |p: &Path| fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
    size(a).is_some_and(|n| n < 16 << 20 && size(b) == Some(n)) && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// The sessions with something running in this folder, also those that are yet to be brought back after a reboot.
fn users(path: &str) -> Vec<String> {
    crate::client::list().unwrap_or_default().into_iter().filter(|s| matches!(s.state.as_str(), "running" | "shell") && Path::new(&s.cwd).starts_with(path) || s.cwds.iter().any(|c| Path::new(c).starts_with(path))).map(|s| s.name)
        .chain(crate::kept::waiting().into_iter().filter(|k| k.ended.is_none() && Path::new(&k.spec.cwd).starts_with(path)).map(|k| k.spec.name)).collect()
}

/// A few of these by name.
pub fn some(v: &[String]) -> String { let n = v.len(); format!("{}{}", v[..n.min(4)].join(", "), if n > 4 { format!(" and {} more", n - 4) } else { String::new() }) }

/// Remove a worktree that holds nothing of its own, by its path, the end of its path or the session it belongs to.
pub fn remove(which: &str, from: &[PathBuf]) -> Res<String> {
    if which.is_empty() { return Err("Which worktree? `afk wt` lists them.".into()) }
    let all = list(from, false);
    let real = Path::new(which).is_absolute().then(|| sys::real(which.as_ref()).ok()).flatten();
    // By the session's id too.
    let name = load(which).map(|s| s.name).unwrap_or_else(|_| which.into());
    let hit: Vec<&Tree> = all.iter().filter(|t| t.path == which || real.as_ref().is_some_and(|r| *r == Path::new(&t.path)) || t.session.as_deref() == Some(&name) || Path::new(&t.path).ends_with(which)).collect();
    let t = match hit[..] { [t] => t, [] => return Err(format!("There's no worktree {which} on record here. `afk wt` lists them.")), _ => return Err(format!("{which} is more than one worktree; give its path:\n{}", hit.iter().map(|t| t.path.as_str()).collect::<Vec<_>>().join("\n"))) };
    remove_tree(t)
}

fn remove_tree(t: &Tree) -> Res<String> {
    if t.locked { return Err(format!("{} is locked in git (`git worktree unlock`)", t.path)) }
    if t.changed > 0 { return Err(format!("{} has {} changed or new files that aren't committed; commit or discard them first", t.path, t.changed)) }
    if t.unpushed > 0 { return Err(format!("{} has {} commits that are nowhere else; push or merge {} first", t.path, t.unpushed, if t.branch.is_empty() { "them" } else { &t.branch })) }
    if !t.ignored.is_empty() { return Err(format!("{} has files git ignores that are nowhere else: {}; move or delete them first", t.path, some(&t.ignored))) }
    if !t.safe { return Err(format!("{}: git couldn't say what's in it, so it's left alone", t.path)) }
    let u = if t.gone { vec![] } else { users(&t.path) };
    if !u.is_empty() { return Err(format!("{} is in use by {}", t.path, u.join(", "))) }
    let repo = Path::new(&t.repo);
    // git looks once more itself, and refuses if something changed meanwhile.
    let mut set = quiet(repo)?;
    set.extend(quiet(Path::new(&t.path))?);
    run(repo, Some(&set), &["worktree", "remove", &t.path])?;
    let made = notes().get(&t.path).is_some_and(|n| n.made);
    if made && !t.branch.is_empty() { let _ = git(repo, &["branch", "-d", &t.branch]); }
    let _ = note_file(&t.path).map(fs::remove_file);
    if let Some(d) = Path::new(&t.path).parent().filter(|d| d.to_string_lossy().ends_with("-wt")) { let _ = fs::remove_dir(d); }
    Ok(t.path.clone())
}

/// The folders these processes are in.
pub fn cwds(pids: &[i32]) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = pids.iter().filter_map(|p| sys::cwd(*p)).collect();
    v.sort();
    v.dedup();
    v
}
