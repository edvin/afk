# Helpers

An agent can start another agent for a piece of its work. The helper gets a session of its own, so you can open it, see what it's doing, and type to it.

![The session list in the browser. The helpers tests and docs are indented under checkout.](tree)

## How an agent uses them

This is what an agent runs, from inside its own session:

```sh
afk helper -- "Write browser tests for the three checkout steps"
```

It prints the helper's name. When the agent wants the answer:

```sh
afk wait checkout-h1
```

This waits until the helper is done and prints its last message. Or do both at once:

```sh
afk helper --wait -- "Fix the typos in docs/"
```

To give a helper more to do, send it a message and wait again:

```sh
afk send checkout-h1 "Now run the tests" --enter
afk wait checkout-h1
```

## Options

```sh
afk helper codex docs --worktree -- "Update docs/checkout.md for the new steps"
```

You can choose `claude` or `codex` and a name. Otherwise the helper is the same kind as the agent that starts it. `-C`, `-a`, `-m`, `--memory` and `--worktree` work as they do for [any agent](agents.md#start-an-agent).

A helper of the same kind runs on the same account as the agent that started it. It also gets the same permissions: if that agent runs with `--yolo`, so does the helper.

## Tell your agents about it

Agents don't know about helpers by themselves. Add something like this to your `CLAUDE.md` or `AGENTS.md`:

```
You run in an afk session. For a piece of work of more than a few minutes,
start a helper: afk helper [name] -- <task>
Get its answer with: afk wait <name>
Remove it when you're done with it: afk rm <name>
```

## When the agent is removed

Its helpers are removed with it. The same goes for any session started from inside another: it's listed under that one, and ends with it.
