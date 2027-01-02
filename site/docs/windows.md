# Windows

afk is the same program on Windows. It passes its automatic tests there, but it's new, and hasn't been used day to day yet. Please [report](https://github.com/edvin/afk/issues) what doesn't work.

## Install

In PowerShell:

```powershell
irm https://edvin.github.io/afk/install.ps1 | iex
```

This fetches the latest [release](https://github.com/edvin/afk/releases), checks it, puts it in `.local\bin` in your user folder, and adds that to your `PATH`. Run the same line again to get a newer version. Sessions that are running keep the one they have.

You can [read the script](https://edvin.github.io/afk/install.ps1) first, or download `afk-windows-x86_64.exe` from the [latest release](https://github.com/edvin/afk/releases/latest) yourself. It isn't signed, so Windows may ask if you trust it.

### Build it yourself

You need Git and [Rust](https://rustup.rs):

```powershell
git clone https://github.com/edvin/afk
cd afk
cargo build --release
mkdir -Force $HOME\.local\bin
copy target\release\afk.exe $HOME\.local\bin
```

Then add `%USERPROFILE%\.local\bin` to your `PATH`. A running `afk.exe` can't be overwritten: rename the old file first, then put the new one in its place.

## What's different

- A session keeps the version of afk it was started with.
- The usual shell is PowerShell 7 if you have it, or else Windows PowerShell. For cmd, put `"shell": "cmd"` in the [settings](settings.md#the-shell).
- When a session reaches its memory limit, the program is refused more memory, and nothing is stopped.
- `afk restart` ends the agent at once instead of asking it to quit.
- `afk kill` ends a process at once, with or without `--force`.
- `afk boot on` brings sessions back when you log in. With `--serve` the [web page](browser.md#keep-it-running) starts then too, and right away, without a window to keep open. It isn't a Windows service, as those run without your login.
- Without Developer Mode, an account shares your settings through hard links. A program that replaces a shared file then leaves the account with the old one.
- In Git Bash's own window, `afk` may not be able to open a session. Use Windows Terminal instead.

## WSL

The Linux version should run in WSL 2 with systemd turned on, but we haven't tried it.
