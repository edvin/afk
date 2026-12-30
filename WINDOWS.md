# afk on Windows

The same program and the same code as on Linux and macOS. What differs is in `src/sys/windows.rs`, beside `src/sys/unix.rs`, under the same names; nothing outside `src/sys` should need to know which system it's on.

## Build and test

Needs Git, Rust (rustup), Python 3.12 or later and Node, all on the PATH.

    cargo test --release
    cargo build --release
    python test_windows.py target\release\afk.exe

`test_windows.py` uses a home folder and session folder of its own. GitHub runs all three on every push to `main` or `try` (`.github/workflows/build.yml`; on `try` the run stays green when something fails, so read its log).

Installing: put `afk.exe` in `%USERPROFILE%\.local\bin` and that folder on the PATH. A running `afk.exe` can't be overwritten, but it can be renamed: move the old one aside, then put the new one in its place.

## How it differs

- A session keeps the version of afk it was started with; `afk upgrade` says so.
- `afk restart` ends the agent at once instead of asking it to quit.
- At a memory limit, a program is refused more memory and nothing is killed.
- The usual shell is PowerShell 7 if it's there, else Windows PowerShell. `"shell": "cmd"` in `%USERPROFILE%\.config\afk\config.json` picks another.
- Without Developer Mode an account shares folders through junctions and files through hard links. A program that replaces a shared file (such as `settings.json`) then leaves the account with the old one.

## To try by hand

GitHub's machine passes everything in `test_windows.py`. It's an administrator with no screen, so this is still unseen:

1. `afk` in Windows Terminal, in a plain PowerShell window and in a plain cmd window: colours, the bar with and without a Nerd Font (`"bar": "plain"`), Ctrl+B and its keys, arrows, Esc on its own, æøå and emoji, pasting several lines.
2. The mouse: clicking a tab, dragging to select, the wheel; and that a copy lands in the clipboard.
3. Making the window smaller and larger while something is on the screen, also with a full-screen program (vim, or Claude Code).
4. Closing the window with its X: the sessions carry on, and `afk` in a new one finds them. The same after an SSH login ends, if there's an SSH server.
5. The real Claude Code and Codex, installed by npm and by their own installers: start, answer, `afk restart`, the state of their tabs, and whether `afk ls --json` has Codex's `session`.
6. `afk account add claude <name>`, with a login, by someone who can sign in; and on a machine without Developer Mode.
7. An API key: `afk account add --key`. Claude Code then asks `afk account-key` for it, in whichever shell it uses.
8. Git Bash: in its own window (mintty) `afk` may say it isn't a Windows console. `afk ls`, `new -d` and `send` should still work there.
9. The Linux version in WSL 2 with systemd on: does it run, and do sessions survive closing the last WSL window (`instanceIdleTimeout=-1` under `[general]` in `.wslconfig`)?
10. `afk boot on`, then restarting the machine: the sessions are back at login, and no window stays open. The last screen is saved every half minute; is it also saved at a normal shutdown?
11. Whether Defender or SmartScreen has something against an unsigned `afk.exe`.
