# Settings

afk works without any settings. If you want some, they're in `~/.config/afk/config.json`:

```json
{
  "theme": "light",
  "key": "]",
  "bar": "plain",
  "shell": "/opt/homebrew/bin/fish",
  "args": {"claude": ["--model", "opus"]},
  "hosts": {"server": "server.example.com"}
}
```

Leave out what you don't need.

## The theme

`"theme"` is `"dark"` or `"light"`. Both are Catppuccin: Mocha and Latte. It's also what agents are told when they ask for the background colour, so they can match. In the browser, the theme follows your system.

## The key

`"key"` is the letter that together with <kbd>Ctrl</kbd> starts afk's own keys. It's `"b"` unless you change it. With `"]"` it's <kbd>Ctrl</kbd> <kbd>]</kbd>, which is <kbd>Ctrl</kbd> <kbd>Å</kbd> on a Norwegian keyboard.

## The bar

The bar uses icons from a [Nerd Font](https://www.nerdfonts.com). If you see boxes or question marks instead, set `"bar": "plain"`.

## The shell

`"shell"` is the one to start in new sessions. Otherwise it's your usual shell.

## Arguments for agents

`"args"` has arguments that every agent of a kind is started with: `claude`, `codex` or `kimi`.

## Other machines

`"hosts"` gives short names to [other machines](machines.md). The names in it are also the ones the [web page](browser.md) may be opened by.

## Where things are

| | |
| --- | --- |
| `~/.config/afk/config.json` | these settings |
| `~/.config/afk/key` | the key to the web page |
| `~/.config/afk/env/` | what [other programs](programs.md) ask for |
| `~/.claude-accounts/`, `~/.codex-accounts/` | [accounts](accounts.md) |
| `~/.local/state/afk/` | records of sessions and worktrees |

Set `AFK_DIR` to keep a separate set of sessions, in a folder of your choice.
