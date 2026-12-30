# Get started

afk keeps terminal sessions running for shells and coding agents. You start something in a session, leave, and come back to it later, from a terminal or a browser.

## Install

afk is one program with nothing to set up. On Linux or a Mac:

```sh
curl -fsSL https://edvin.github.io/afk/install.sh | sh
```

This fetches the latest [release](https://github.com/edvin/afk/releases), checks it, and puts it in `~/.local/bin`, which must be on your `PATH`. If `afk version` answers, you're done. Run the same line again to get a newer version.

On Windows, in PowerShell (see [Windows](windows.md)):

```powershell
irm https://edvin.github.io/afk/install.ps1 | iex
```

You can [read the script](https://edvin.github.io/afk/install.sh) first, or [build afk yourself](#build-it-yourself).

On Linux, afk needs systemd: each session runs as a service of your own user. That's what keeps it going when you log out of SSH, once this is on:

```sh
sudo loginctl enable-linger $USER
```

The agents aren't part of afk. Install [Claude Code](https://code.claude.com) or [Codex](https://github.com/openai/codex) the usual way, and afk finds them on your `PATH`.

## Your first session

```sh
afk
```

This opens a shell, with a bar under it. It's an ordinary shell, so use it as you always do. To leave, press <kbd>Ctrl</kbd> <kbd>B</kbd>, let go, then press <kbd>d</kbd>. The shell keeps running. Run `afk` again and you're back where you were.

## Your first agent

Go to a project and start one:

```sh
cd ~/code/webshop
afk new claude checkout
```

`checkout` is the name you give it. Tell the agent what to do, then leave with <kbd>Ctrl</kbd> <kbd>B</kbd> <kbd>d</kbd>. See how it's doing at any time:

```sh
afk ls
```

Go back to it by name:

```sh
afk a checkout
```

When you're finished with it, remove it. That also ends everything it started:

```sh
afk rm checkout
```

## Build it yourself

You need [Rust](https://rustup.rs), 1.89 or newer:

```sh
git clone https://github.com/edvin/afk
cd afk
cargo build --release
mkdir -p ~/.local/bin
install -m755 target/release/afk ~/.local/bin/afk
```

## Where to go next

- [Sessions and keys](sessions.md): tabs, finding a session, scrolling and copying.
- [Agents](agents.md): models, first tasks, and what happens after a crash.
- [In the browser](browser.md): the same sessions on your phone.
- [Reboots and new versions](reboots.md): have everything come back when the machine restarts.
