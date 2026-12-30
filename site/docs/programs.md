# For other programs

A program that runs inside your agents, such as a plugin, may want something in their environment: what the agent is called, for example. It can ask for that in a file of its own, `~/.config/afk/env/<program>.json`:

```json
{
  "set":  {"MYTOOL_AGENT": "{name}", "MYTOOL_STARTED_BY": "{parent}"},
  "drop": ["MYTOOL_*"],
  "keep": ["MYTOOL_MODE"]
}
```

| Field | |
| --- | --- |
| `set` | Variables that agents get. `{name}` is what the agent was called when it started; renaming it doesn't change that. `{parent}` is the same for the agent that started it. A variable with `{parent}` isn't set when there's none. |
| `drop` | Variables that a new session doesn't get from the shell or agent it's started from. `NAME_*` is all that start with `NAME_`. |
| `keep` | Exceptions to `drop`. These are also saved, so they're still there [after a reboot](reboots.md). Don't list anything secret. |

The changes count for sessions started from then on.

## The rest of the environment

A session gets the environment of the shell it's started from, without what belongs to that terminal, to an agent running there, or to the SSH login. The usual places for programs, such as `~/.local/bin`, are added to the `PATH` if they're missing.
