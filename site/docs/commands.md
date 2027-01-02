# All commands

`afk help` shows these in the terminal. Put `@machine` first to run any of them [on another machine](machines.md).

## Sessions

| Command | |
| --- | --- |
| `afk` | Opens the session you were in last. |
| `afk a [name]` | Opens a session, or the list to pick from. |
| `afk ls [--json]` | Lists the sessions. |
| `afk info <name> [--json]` | All about one: [an agent's model, context, turns and tokens](agents.md#how-an-agent-is-doing) too. |
| `afk ps [name]... [--json]` | [What runs in them](sessions.md#see-what-runs-in-it): each process with its time, processor, memory and ports. |
| `afk kill <process>...` | Ends processes by their number, with what they started. `--force` kills them at once. |
| `afk new shell [name]` | Starts a shell. |
| `afk new claude [name]` | Starts an agent. Also `codex` and `kimi`. [Its options](agents.md#start-an-agent). |
| `afk run <name> -- <command>` | Starts any other program. `--rm` removes the session when the program ends well, and `--boot` starts it again after a reboot. |
| `afk rename [name] <new name>` | Renames a session. |
| `afk rm <name>...` | Ends sessions and everything they started. `--worktrees` also removes their worktrees, if nothing is lost. |
| `afk resume <name>` | Starts a session again after it ended. |
| `afk shell <name>` | Opens a shell where it ended. |

## Agents

| Command | |
| --- | --- |
| `afk restart <name>` | Quits an idle agent and resumes its conversation. `-a <account>` does so on another account, and `--force` also when it's busy. |
| `afk move <name>... <account>` | Moves agents to [another account](accounts.md#move-an-agent). `--force` doesn't wait for them. |
| `afk move --from <account> [<account>]` | Moves everyone on an account. `--best` picks the one with the most left. `--of claude` or `--of codex` if both have an account by that name. |
| `afk helper [claude\|codex] [name] -- <task>` | Starts a [helper](helpers.md). `--wait` waits for its answer. |
| `afk wait <name>` | Waits until an agent is done, and prints its answer. `--timeout <minutes>`. |

## Accounts

| Command | |
| --- | --- |
| `afk account [--json]` | Lists the accounts and how much of each is used. |
| `afk account add [claude\|codex] [name]` | Adds one. `--key` uses an API key. `--json` starts the sign-in for another program ([how](scripts.md#sign-in-to-an-account)). |
| `afk account login [claude\|codex] <name>` | Signs it in again. With `--key`, gives it [another API key](accounts.md#use-an-api-key). |
| `afk account key-link [claude\|codex] [name]` | A link to [add an API key](accounts.md#add-a-key-from-another-device) in a browser. `--again` also lets it change one. |
| `afk account rm [claude\|codex] <name>` | Signs it out and removes it. |

## Scripts

| Command | |
| --- | --- |
| `afk screen <name>` | Prints what a session shows. `--history <lines>`, `--ansi`, `--json`. |
| `afk send <name> [text]` | Types into it. `--enter`, `--key <key>`, `--typed`, `--force`, and `-` for standard input. |

## Worktrees

| Command | |
| --- | --- |
| `afk wt` | Lists the worktrees and what they hold. `--size`, `--json`. |
| `afk wt rm <path or session>...` | Removes those that hold nothing of their own. |

## The machine

| Command | |
| --- | --- |
| `afk serve [--addr <name>:<port>]` | Puts the sessions [in a browser](browser.md), at `127.0.0.1:7420` unless you say otherwise. Anywhere else it's HTTPS, and needs [a certificate](browser.md#get-a-certificate). |
| `afk key [--addr …]` | The link that signs a browser in. `--new` makes a new key. |
| `afk ticket` | A link that works once, within a minute. |
| `afk boot [on\|off]` | Whether sessions [come back](reboots.md) when the machine starts. `--serve <name>:<port>` has the web page start too. |
| `afk restore` | Brings back what's on record and isn't running. |
| `afk upgrade [name]...` | Moves running sessions to a [new version](reboots.md#install-a-new-version-of-afk). |
| `afk version` | The version. |
