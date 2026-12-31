# When something's wrong

## It says a session is "lost"

Its keeper is gone, usually because the machine was restarted. `afk restore` brings it back, and `afk rm <name>` removes it.

## Sessions end when I log out of SSH

Linux ends everything of yours when you log out, unless this is on:

```sh
sudo loginctl enable-linger $USER
```

## The bar shows boxes or question marks

Your terminal's font has no icons. Use a [Nerd Font](https://www.nerdfonts.com), or set `"bar": "plain"` in the [settings](settings.md#the-bar).

## "claude isn't installed on this machine"

afk looks for it on the `PATH` of the shell you start it from, and in the usual places. Check that `which claude` finds it in that shell.

## An agent doesn't move to another account

`afk ls` shows if it's waiting to move, as `busy, then to work`. It moves when it's done, and a command that never ends in the background, such as a dev server, keeps it where it is. `afk move <name> <account> --force` moves it now and stops that. Claude Code on Linux doesn't have to wait, except when it was started by an older version of afk: restart it once.

## The browser says I'm not signed in

Open the link from `afk key` again. If `afk serve` isn't running, `afk key` can't know where you serve, so say it: `afk key --addr <name>:<port>`. After `afk key --new`, restart `afk serve`.

## The web page doesn't open by the machine's name

Use its address, or add the name to `hosts` in the [settings](settings.md#other-machines).

## An agent's state isn't shown at once

On a Mac, it can take about 15 seconds after a Codex agent starts before afk knows which conversation it's in.

## Something else

[Open an issue](https://github.com/edvin/afk/issues). Tell us what you did, what happened, your system, and what `afk version` says.
