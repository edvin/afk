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
afk ps review --json
afk account --json
afk wt --json
```

Each session has an `id` that never changes, while its name can. Commands take either.

In `afk ps --json`, each session has its `processes`, in the order of a tree: `pid`, `parent`, `depth`, `started` (in milliseconds), `cpu` (percent of one core, just now), `memory` (bytes), `command`, `short` (the same with its program by name only), `cwd`, `ports`, `under` (how many are under it) and `main` (the session's own program).

## Add an API key

```sh
printf %s "$KEY" | afk account add claude work --key --json
```

The key goes in on standard input, so it's in no command line. You get `account`, `ends` (its last four characters) and `said` (what came of it). If it isn't accepted, the command fails and nothing is changed. `afk account login claude work --key --json` changes the key of an account you have.

In `afk account --json`, an account on a key has a `key` with `ends`, `added`, `worked` (when it was last seen to work) and `state`: `works`, `refused`, `credit` (an agent was told there's none left) or `unknown` (it couldn't be checked just now). In `afk ls --json`, an agent's `trouble` is `no credit` or `key refused` when that was its last answer.

## Sign in to an account

Another program can sign in to an account too, and show the link and the code its own way:

```sh
afk account add codex team --json --far
afk account sign-in <id>
echo "$CODE" | afk account code <id>
afk account cancel <id>
```

Each answers with where the sign-in is:

| Field | |
| --- | --- |
| `id` | the sign-in, for the other commands |
| `state` | `starting`, `open` (go to the link), `checking`, `done` or `failed` |
| `link` | the page to sign in at |
| `code` | what to type in there (Codex) |
| `asks` | whether the page gives a code to bring back with `afk account code` (Claude) |
| `email`, `plan`, `same` | when it's done: who that is, and the account here that's the same one, if any |
| `said` | what went wrong |

`--far` is for when the browser is on another computer. `afk account login <name> --json` signs an account in again. Ask with `sign-in` every second or two until it's `done` or `failed`.

## Inside a session

These are set for everything that runs in a session:

| Variable | |
| --- | --- |
| `AFK_SESSION`, `AFK_ID` | the session's id |

To set more for your agents, see [For other programs](programs.md).
