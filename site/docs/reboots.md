# Reboots and new versions

## After a reboot

Your sessions come back as they were, with the same names and in the same order:

- **Claude Code and Codex** are back in their conversations. They wait for you, and don't carry on by themselves.
- **Shells** are back in their folders, with what was on the screen above the new prompt. What ran in them is gone.
- **Your own commands** are shown as they were, and <kbd>r</kbd> starts them again. To have one start by itself, use `--boot`:

```sh
afk run dev --boot -- npm run dev
```

- **Sessions that had ended** are still there, still ended.

Sessions you removed don't come back.

## When it happens

Without any setup, your sessions come back when you first run `afk` after the restart. The same goes if logging out has ended them. To have them back before that:

```sh
afk boot on
```

On Linux this is when the machine starts. On a Mac or Windows it's when you log in. With `--serve` the [web page](browser.md) starts as well (not on Windows yet):

```sh
afk boot on --serve 127.0.0.1:7420
```

`afk boot` says how it's set, and `afk boot off` turns it off. `afk restore` brings back whatever is on record and isn't running, right now.

## What's written down

For this, afk keeps a small record of each session in `~/.local/state/afk/kept`, readable only by you: what it is, its folder, and up to 500 lines of its screen. The environment isn't saved, because it may hold keys and passwords. It's made again from your login.

> If the machine loses power, up to half a minute of what was on the screen can be missing. The agents' conversations are saved by the agents themselves.

## Install a new version of afk

Run the [install line](start.md#install) again. It fetches the new version and moves your sessions to it. If you build afk yourself, put the new one in the place of the old one, then:

```sh
afk upgrade
```

![afk upgrade moves seven sessions to the new version.](up)

Every session moves to the new version while the programs in it keep running. Open terminals reconnect by themselves. The new version first has to show that it can take a session over; if it can't, the session stays on the one it has.

If you use `afk serve`, restart it too.

On Windows, a session keeps the version it was started with.
