//! What differs between operating systems, in one place: everything else in afk is the same on Linux, macOS and Windows.
//! Both halves offer the same names. A session needs a terminal to run in (`Term`), its processes kept together
//! (`Group`), a keeper that outlives whoever started it (`keep`), and a private socket to talk to it (`Conn`).

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// How a program ended.
#[derive(Clone, Copy, Debug, Default)]
pub struct Exit { pub code: Option<i32>, #[cfg(unix)] pub signal: Option<i32> }

/// A program to start in a terminal of its own.
pub struct Launch<'a> { pub bin: std::path::PathBuf, pub args: &'a [String], pub env: std::collections::BTreeMap<String, String>, pub cwd: &'a str, pub cols: u16, pub rows: u16 }

/// The name of the program a process runs: an agent's own also when it's run by node, or its file is named by its version.
pub fn program(pid: i32) -> Option<String> { named(&args(pid)?) }

pub fn named(a: &[String]) -> Option<String> {
    #[cfg(windows)]
    let a = &a.iter().map(|s| s.replace('\\', "/").to_lowercase()).collect::<Vec<_>>()[..];
    let base = |s: &str| { let b = s.rsplit('/').next().unwrap_or("").trim_start_matches('-'); if cfg!(windows) { b.trim_end_matches(".exe") } else { b }.to_string() };
    let first = base(a.first()?);
    let shown = ["node", "bun", "python", "python3", "sh", "bash"].contains(&first.as_str()).then(|| a.get(1)).flatten().map(|s| s.to_lowercase()).unwrap_or_default();
    for k in ["claude", "codex", "kimi"] {
        if first == k || first.starts_with(&format!("{k}-")) || base(&shown).split('.').next() == Some(k) || shown.contains(&format!("/{k}-code/")) || (first.starts_with(|c: char| c.is_ascii_digit()) && a[0].contains(&format!("/{k}/"))) { return Some(k.into()) }
    }
    Some(first).filter(|f| !f.is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn programs() {
        let n = |a: &[&str]| super::named(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        assert_eq!(n(&["-zsh"]), "zsh");
        assert_eq!(n(&["claude", "--resume"]), "claude");
        assert_eq!(n(&["/home/x/.local/share/claude/versions/2.1.352"]), "claude");
        assert_eq!(n(&["node", "/opt/homebrew/bin/codex"]), "codex");
        assert_eq!(n(&["node", "/usr/lib/node_modules/@anthropic-ai/claude-code/cli.js"]), "claude");
        assert_eq!(n(&["node", "server.js"]), "node");
        assert_eq!(n(&["vim", "/tmp/claude/x"]), "vim");
        assert_eq!(super::program(std::process::id() as i32).is_some(), true);
    }
    #[cfg(windows)]
    #[test]
    fn programs_here() {
        let n = |a: &[&str]| super::named(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        assert_eq!(n(&[r"C:\Windows\System32\WindowsPowerShell\v1.0\PowerShell.exe"]), "powershell");
        assert_eq!(n(&[r"C:\Program Files\nodejs\node.exe", r"C:\Users\x\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js"]), "claude");
        assert_eq!(n(&[r"C:\Users\x\.local\bin\claude.exe"]), "claude");
    }
}
