# Agents

afk knows Claude Code and Codex: when they're working, when they need you, and which conversation they're in. Kimi Code can be started too, with less of this.

## Start an agent

```sh
afk new claude checkout
afk new codex search -C ~/code/api
```

| Option | |
| --- | --- |
| `-C <folder>` | where it works |
| `-a <account>` | which [account](accounts.md) it runs on |
| `-m <model>` | its model, as the agent itself calls it |
| `--prompt <text>` | its first task |
| `--worktree` | gives it a [git worktree](worktrees.md) of its own |
| `--memory 8G` | the most memory it may use (not on a Mac) |
| `--yolo` | it doesn't ask for permission before it does things |
| `--resume <id>` | carries on a conversation you already have |
| `-d` | don't open it |
| `-- <arguments>` | passed on to the agent as they are, each time it's started or resumed. For a first task, use `--prompt`. |

> With `--yolo` an agent can run any command without asking. Use it only where that's all right.

To give every agent the same arguments, put them in the [settings](settings.md#arguments-for-agents).

## What it's doing

`afk ls` shows each session's state:

```
NAME        KIND           STATE       FOR  MODEL          CONTEXT  MEMORY  PROCS  FOLDER
checkout    claude (work)  busy 12m    2h   opus 5.6       272k     0.6G    9      ~/code/webshop
  tests     claude helper  idle        1h   opus 5.6       53k      0.4G    5      ~/code/webshop-wt/tests
search      codex          waiting 1m  3h   gpt-6.3-astra  41%      0.3G    4      ~/code/api
```

`busy` is working, `idle` is done, and `waiting` needs an answer from you. The time after it is how long it has been so.

## How an agent is doing

`afk ls` also shows each agent's model and how much is in its context, and so do the browser and the bar under an open session. For more:

```sh
afk info search
```

```
search        Codex
State         busy 12m
Model         gpt-6.3-astra, medium effort
Context       41%: 106k of 258k tokens
Compacted     2 times
Turns         34, 3h 10m of work
Tokens        1.9M read, 48.2M more from the cache, 310k written
```

Codex says how much room it has, so you see its context in percent, which turns yellow at 70% and red at 85%. Claude Code only says how many tokens there are.

These numbers come from the files the agents keep themselves. What can't be found there is left out. It can take a few seconds for a new agent, or 15 on a Mac, before they show.

## After a crash

If Claude Code or Codex crashes, afk starts it again in the same conversation, up to three times an hour. If you quit the agent yourself, it stays ended until you press <kbd>r</kbd>.

## Restart

```sh
afk restart checkout
```

This quits an idle agent and resumes its conversation, for example after you've updated Claude Code. If the agent is busy, afk refuses, unless you add `--force`.

## Carry on a conversation from elsewhere

If you have a conversation outside afk, end the agent there and give its id:

```sh
afk new claude checkout --resume 7820cf79-304e-4b1c-9a55-0c1f6f1f2a10
```
