# Sessions and keys

A session is a terminal that keeps running. It has a name, a folder, and one program in it: a shell, an agent, or any command.

## Start one

```sh
afk new shell
afk new shell notes -C ~/notes
afk run dev -- npm run dev
```

Without a name, a shell is named after its folder. `-C` picks another folder than the one you're in. `-d` starts the session without opening it.

`afk run` is for any other program. When it ends, its last screen stays so you can read it. Add `--rm` if the session should go away once the program has ended well.

A name has up to 40 letters, digits, `-`, `_` and `.`, and no two sessions on a machine have the same one.

## Open and leave

| Command | Opens |
| --- | --- |
| `afk` | the session you were in last, or a first shell |
| `afk a checkout` | that one |
| `afk a` | the list, to pick from |

You can open a session in several terminals and browsers at once. They all show the same thing.

## The bar

![The list of sessions over a terminal, with the bar and its tabs at the bottom.](list)

Every session on the machine is a tab, in the order they were started. The colour of a tab's number tells you how it's doing:

- **Blue:** the agent is working.
- **Yellow:** it needs you, for an answer or a permission.
- **Red:** it has ended.

Click a tab to go there.

## Keys

afk's own keys come after <kbd>Ctrl</kbd> <kbd>B</kbd>. Press it, let go, then press one of these:

| Key | What it does |
| --- | --- |
| <kbd>n</kbd> or <kbd>→</kbd> | next session |
| <kbd>p</kbd> or <kbd>←</kbd> | previous session |
| <kbd>0</kbd>–<kbd>9</kbd> | the session with that number |
| <kbd>Ctrl</kbd> <kbd>B</kbd> again | back to the session before |
| <kbd>s</kbd> | find a session by typing |
| <kbd>c</kbd> | a new shell in this folder |
| <kbd>a</kbd> | [accounts](accounts.md) |
| <kbd>t</kbd> | [what runs in this session](#see-what-runs-in-it) |
| <kbd>r</kbd> | rename this session |
| <kbd>x</kbd> | remove this session (it asks first) |
| <kbd>d</kbd> | leave; everything carries on |
| <kbd>↑</kbd> <kbd>↓</kbd> | scroll back |
| <kbd>b</kbd> | sends Ctrl+B itself to the program |
| <kbd>?</kbd> | shows these keys |

If Ctrl+B is in your way, [pick another key](settings.md#the-key).

## Scroll and copy

Scroll with the mouse wheel. Drag to select, and the text is copied when you let go. A double click takes a word. If the program in the session uses the mouse itself, hold <kbd>Shift</kbd> to select.

## See what runs in it

An agent leaves dev servers and background commands behind. <kbd>t</kbd> shows everything that runs in the session, each under what started it: how much processor and memory it uses, how long it has been running, and the ports it listens on.

Pick one and press <kbd>Enter</kbd> to end it, with what it started:

- **Stop** asks it to end, so that it can finish what it's doing.
- **Kill** ends it at once. Use it for one that doesn't stop.

On Windows there's only Kill. The session's own program can't be ended here: [remove the session](#remove) instead.

The same list is in the [browser](browser.md), and from the outside:

```sh
afk ps checkout
afk kill 41872
afk kill 41872 --force
```

`afk ps` without a name lists what runs in every session. `afk kill` only ends what runs in a session, and never anything else on the machine.

## When something ends

A shell you leave with `exit` closes, and its tab goes away. If you've left something running from it on purpose, with `nohup` for example, the tab stays until that's done. Anything else stays, with its last screen and a line about how it ended. Then:

- <kbd>r</kbd> starts it again. An agent goes on in the same conversation.
- <kbd>s</kbd> opens a shell in its place, in the same folder.
- <kbd>x</kbd> removes it.

The same from outside: `afk resume <name>`, `afk shell <name>` and `afk rm <name>`.

## Rename

```sh
afk rename checkout payment
```

Only the name changes. What runs in the session doesn't notice, and its helpers stay with it.

## Remove

```sh
afk rm checkout
```

This ends the program and everything it started: background jobs, dev servers and [helpers](helpers.md). It doesn't ask first, unlike <kbd>x</kbd> on the bar.

> On a Mac, a program that detaches itself completely and hides its environment can outlive this. On Linux and Windows the system itself keeps a session's processes together.

## Limit the memory

```sh
afk new claude big-import --memory 8G
```

The limit is for everything in the session together. On Linux, if it runs out, the program is stopped and the session says so. Your other sessions aren't affected. A Mac has no such limits.
