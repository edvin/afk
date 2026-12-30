# Compared to tmux

tmux is older, runs almost everywhere, and does far more with plain terminals. If that's what you need, use tmux. afk is made for running many agents at once.

| | afk | tmux |
| --- | --- | --- |
| Sessions carry on when you leave | yes | yes |
| Shows which agent is working and which needs you | yes | no |
| A crashed agent resumes its conversation | yes | no |
| Back after a reboot | yes, agents in their conversations | with plugins |
| Helpers listed under the agent that started them | yes | no |
| Several accounts, and moving agents between them | yes | no |
| Git worktrees for each session | yes | no |
| In a browser and on a phone | yes | with other tools |
| Removing a session ends everything it started | yes | no, what has detached itself stays |
| New version without ending sessions | yes, on Linux and Mac | usually ends them |
| Several panes in one window | no | yes |
| Plugins, and a language for settings | no | yes |
| Years of use by many people | no | yes |

## Coming from tmux

The keys start with <kbd>Ctrl</kbd> <kbd>B</kbd> here too, and several are the same: <kbd>c</kbd>, <kbd>n</kbd>, <kbd>p</kbd>, <kbd>d</kbd> and the numbers. There are no windows or panes: every session is a tab.

| tmux | afk |
| --- | --- |
| `tmux new -s work` | `afk new shell work` |
| `tmux attach -t work` | `afk a work` |
| `tmux ls` | `afk ls` |
| `tmux kill-session -t work` | `afk rm work` |
| `tmux send-keys -t work "ls" Enter` | `afk send work "ls" --enter` |
| `tmux capture-pane -p -t work` | `afk screen work` |

You can run tmux inside an afk session. Press <kbd>Ctrl</kbd> <kbd>B</kbd> <kbd>b</kbd> to send Ctrl+B on to it, or give afk [another key](settings.md#the-key).
