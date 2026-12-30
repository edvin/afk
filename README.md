# afk

**Go to lunch. Your agents won't.**

afk keeps terminal sessions running for your shells and coding agents, like a tmux made for Claude Code and Codex. Leave, and they carry on. Come back from the terminal or a browser.

<picture><source media="(prefers-color-scheme: dark)" srcset="site/img/dark-hero.webp"><img src="site/img/light-hero.webp" alt="An agent at work in a terminal, with the other sessions as tabs on a bar under it."></picture>

- Every session is a tab, and its colour tells you which agent is working and which needs you.
- An agent that crashes goes on in the same conversation. After a reboot, your sessions are back.
- Agents can start helpers, each in a session you can open.
- Several accounts, how much of each is used, and moving an agent from one to another.
- A git worktree for each agent, removed only when nothing in it would be lost.
- The same sessions in a browser, also on your phone.

**[See it](https://edvin.github.io/afk/)** · **[Docs](https://edvin.github.io/afk/docs/start.html)** · [Compared to tmux](https://edvin.github.io/afk/docs/tmux.html)

## Install

On Linux (with systemd) or a Mac:

```sh
curl -fsSL https://edvin.github.io/afk/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://edvin.github.io/afk/install.ps1 | iex
```

Then run `afk`. Ctrl+B and `d` leaves, and `afk help` lists the commands. To build it yourself, see [the docs](https://edvin.github.io/afk/docs/start.html).

It's new. It has been tested a lot, but not used by many people yet.

## Working on it

```sh
cargo build --release
cargo test --release
python3 test.py            # runs afk for real, in a folder of its own
python3 site/build.py --serve
```

| | |
| --- | --- |
| `src/keeper.rs` | the process that holds a session: its terminal, its screen, what happens when it ends |
| `src/screen.rs` | the terminal emulator around it, and drawing it again |
| `src/view.rs` | a session in your terminal, with the bar |
| `src/serve.rs`, `web/` | sessions in a browser |
| `src/agents.rs`, `src/accounts.rs` | what afk knows about Claude Code and Codex |
| `src/worktrees.rs`, `src/kept.rs` | git worktrees, and what's kept for after a reboot |
| `src/sys/` | everything that differs between Linux, macOS and Windows |
| `site/` | the website; the docs are Markdown in `site/docs`, and change along with afk |

[How it works](https://edvin.github.io/afk/docs/inside.html) has the thinking behind it, and [WINDOWS.md](WINDOWS.md) what's still to be tried there. For Linux, build with `--target x86_64-unknown-linux-musl` to get one file that runs anywhere.

## Licence

MIT, see [LICENSE](LICENSE). Releases have the licences of what's built in.
