# Scripts

What you can do by hand, a script or an agent can do as well.

![A helper is asked to fix typos, then to run the tests. Its answers are printed in the shell.](script)

## Read the screen

```sh
afk screen checkout
afk screen checkout --history 200
```

`--history` adds lines from above the screen. `--ansi` keeps the colours, and `--json` adds the size and the cursor.

## Type into it

```sh
afk send checkout "Run the tests again" --enter
afk send checkout --key ctrl-c
git diff | afk send checkout - --enter
```

Text goes in as a paste, so several lines stay one message. `-` reads it from standard input. With `--typed` it goes in as if you typed it.

Keys: `enter`, `tab`, `shift-tab`, `esc`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`, `ctrl-a` to `ctrl-z`, or a single character. You can use `--key` several times.

If an agent is showing a menu, afk doesn't send a line with `--enter`, because it would pick something from the menu. Look with `afk screen` and answer with `--key`, or add `--force`.

## Wait for an answer

```sh
afk wait checkout --timeout 30
```

This waits until the agent is done with what it was last given, and prints its last message. It works for Claude Code and Codex. If the agent needs an answer in its terminal, that's said on standard error, and afk waits on. The timeout is in minutes; without one it waits as long as it takes.

If the agent ends or is interrupted, or the time runs out, the command fails, so you can use it in a script:

```sh
afk new claude nightly -d --prompt "Update the dependencies and run the tests"
afk wait nightly --timeout 60 && afk rm nightly
```

## List as JSON

```sh
afk ls --json
afk info review --json
afk account --json
afk wt --json
```

Each session has an `id` that never changes, while its name can. Commands take either.

## Inside a session

These are set for everything that runs in a session:

| Variable | |
| --- | --- |
| `AFK_SESSION`, `AFK_ID` | the session's id |

To set more for your agents, see [For other programs](programs.md).
