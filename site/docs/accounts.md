# Accounts

An agent can run on a login of its own. You can have several accounts for Claude Code and Codex on one machine, see how much of each is used, and move agents between them.

![The accounts box in the terminal, with how much of each account is used.](acc)

## Add an account

```sh
afk account add work
afk account add codex team
```

The agent's own sign-in opens, and the account is ready when you've finished it. Without `claude` or `codex`, it's a Claude account. Leave out the name, and afk picks one.

You can do the same with <kbd>Ctrl</kbd> <kbd>B</kbd> <kbd>a</kbd>, or in the browser under **Accounts**: open the link, sign in, and paste the code you get back (Claude) or type in the one that's shown (Codex). That also works from your phone, for a machine you aren't sitting at.

> Your browser may already be signed in as someone else, so check who it says before you agree. afk tells you if you end up with the same account twice.

Your settings, skills, plugins and conversations are shared between accounts. Only the login, and what belongs to it, is separate. API keys in your shell's environment, such as `ANTHROPIC_API_KEY`, aren't passed on to an agent that runs on an account you've added.

To use an API key instead of a login:

```sh
afk account add work-key --key
```

afk asks for the key, tries it, and keeps it in the account's folder, readable only by you.

## See what's used

```sh
afk account
```

This lists the accounts, who's signed in, and how much of each limit is used. The machine's usual login is called `default`. You also see this with <kbd>Ctrl</kbd> <kbd>B</kbd> <kbd>a</kbd>, and under **Accounts** in the browser.

## Start an agent on one

```sh
afk new claude review -a work
```

## Move an agent

```sh
afk move review personal
```

The agent goes on in the same conversation. You can also do it with <kbd>Ctrl</kbd> <kbd>B</kbd> <kbd>a</kbd>, or in the browser. afk first checks that the new account is signed in and can see the conversation.

What happens next depends on the agent:

| Agent | How it moves |
| --- | --- |
| Claude Code on Linux | At once, also in the middle of a job. It isn't restarted, and what it has running carries on. |
| Claude Code on a Mac or Windows, Codex, and any account with an API key | It's restarted in the same conversation. If it's busy, that happens when it's done. |

"Busy" means that it's working, waiting for an answer from you, or has a command running in the background, or that you've opened a shell in its place. If you quit it before it has moved, it stays ended, and is on the new account when you start it again. To move it right away and stop what it's doing, add `--force`. To cancel a move that's waiting, move the agent to the account it's already on.

An agent that has stopped at its limit needs a message from you after the move to carry on.

> Check your provider's terms for how you may use several accounts.

## Move everyone

```sh
afk move --from work personal
afk move --from work --best
```

`--best` picks the account with the most left.

## Sign in again, or remove

```sh
afk account login work
afk account rm work
```

An account that's in use can't be removed. Your conversations stay, whichever account they were had on.

## Where it's kept

Each account is a folder: `~/.claude-accounts/<name>` or `~/.codex-accounts/<name>`. Everything shared is a link to `~/.claude` or `~/.codex`. On a Mac, Claude Code keeps its logins in the Keychain.

On Linux, Claude Code is started with a link to its account's folder, and moving the agent changes where the link leads. For this to work with your usual login too, afk adds a link inside `~/.claude` to your `~/.claude.json`.
