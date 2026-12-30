# Other machines

Put `@` and a machine's name first, and any command runs over there, over SSH:

```sh
afk @server ls
afk @server new claude import
afk @server a import
```

afk has to be installed on the other machine, in `~/.local/bin` or elsewhere on the `PATH`. It uses your own `ssh`, so what's in `~/.ssh/config` works here too.

If the connection drops, the session carries on. Open it again and you're back.

## Short names

Give machines short names in `~/.config/afk/config.json`:

```json
{"hosts": {"server": "server.example.com", "nas": "me@192.168.1.20"}}
```

## Sessions that survive logging out

On Linux, everything of yours ends when you log out, unless this is on:

```sh
sudo loginctl enable-linger $USER
```

[`afk boot on`](reboots.md) tries to turn it on for you, and tells you if it couldn't.
