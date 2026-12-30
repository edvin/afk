# Windows

afk is the same program on Windows. It passes its automatic tests there, but it's new, and hasn't been used day to day yet. Please [report](https://github.com/edvin/afk/issues) what doesn't work.

## Install

Download `afk-windows-x86_64.exe` from the [latest release](https://github.com/edvin/afk/releases/latest), rename it to `afk.exe`, and put it in a folder that's on your `PATH`. It isn't signed, so Windows may ask if you trust it.

To build it yourself, you need Git and [Rust](https://rustup.rs). In PowerShell:

```powershell
git clone https://github.com/edvin/afk
cd afk
cargo build --release
mkdir -Force $HOME\.local\bin
copy target\release\afk.exe $HOME\.local\bin
```

Add `%USERPROFILE%\.local\bin` to your `PATH`.

A running `afk.exe` can't be overwritten. To install a new version, rename the old file first, then put the new one in its place.

## What's different

- A session keeps the version of afk it was started with.
- The usual shell is PowerShell 7 if you have it, or else Windows PowerShell. For cmd, put `"shell": "cmd"` in the [settings](settings.md#the-shell).
- When a session reaches its memory limit, the program is refused more memory, and nothing is stopped.
- `afk restart` ends the agent at once instead of asking it to quit.
- `afk boot on` brings sessions back when you log in. It can't start the web page yet.
- Without Developer Mode, an account shares your settings through hard links. A program that replaces a shared file then leaves the account with the old one.
- In Git Bash's own window, `afk` may not be able to open a session. Use Windows Terminal instead.

## WSL

The Linux version should run in WSL 2 with systemd turned on, but we haven't tried it.
