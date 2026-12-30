# How it works

You don't need any of this to use afk. It's here for when you're curious, or when something looks odd.

## One keeper for each session

There's no central server. Each session has a small process of its own, its keeper, which holds the terminal and knows what's on the screen. When you open a session, your terminal talks to its keeper. When you leave, the keeper carries on.

So if one session goes wrong, the others aren't affected, and there's nothing to start before you can use afk.

- **On Linux** each keeper is a service of your own systemd, called `afk-<id>`. The program in the session is in a control group of its own. That's how afk knows everything the program started, and how the memory limit works. If the program runs out of memory, the keeper is still there to tell you.
- **On a Mac** the keeper is an ordinary process in the background. afk finds what belongs to a session by its process tree and by a mark in the environment.
- **On Windows** the keeper holds the program in a job object, which ends with it.

## What's on the screen

The keeper reads everything the program writes and keeps track of the screen, using the terminal code from [Alacritty](https://github.com/alacritty/alacritty). When you come back, it draws the screen for you as it is now. The browser shows it with [xterm.js](https://xtermjs.org).

## How it knows what an agent is doing

It reads what the agents write down themselves: Claude Code's state for its session, and Codex's log of the conversation. Nothing is added to the agents, and your code and conversations aren't sent anywhere by afk.

afk itself uses the network for two things: the web page, if you turn it on, and asking Anthropic or OpenAI how much of an account is used, with that account's own login.

## Moving to a new version

On Linux and Mac, `afk upgrade` turns each keeper into the new program in place. The terminal stays open through it, so what runs in the session doesn't notice. A key typed at that very moment can be lost.

## Permissions

A session runs as you, with everything you're allowed to do. afk doesn't put agents in a sandbox. The files it keeps are readable only by you.
