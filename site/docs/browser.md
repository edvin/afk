# In the browser

`afk serve` puts your sessions on a web page. They're the real terminals, live, and you can type in them, start agents, and move them between accounts.

![afk in a desktop browser: the sessions on the left, a live terminal on the right.](web)

## Turn it on

```sh
afk serve
```

In another terminal, get the link that signs your browser in:

```sh
afk key
```

Open the link once, and that browser stays signed in at that address.

## From your phone or another computer

By default the page is only for the machine itself. To reach it from elsewhere, give it an address:

```sh
afk serve --addr 10.0.0.5:7420
afk key --addr 10.0.0.5:7420
```

> **Only do this inside a VPN such as WireGuard or Tailscale.** The page is plain HTTP, so nothing is encrypted on the way, and whoever has the key can run anything as you.
>
> **Not on a machine you share with people you don't trust**, not even for localhost: while `afk serve` is stopped, another user there could put a page of their own at its address, and your open tab would give it your key. If it happened, `afk key --new` makes a new one.

To open the page by a name instead of an address, add that name to `hosts` in the [settings](settings.md#other-machines). afk refuses names it doesn't know, so that another website can't pose as it.

## Keep it running

```sh
afk boot on --serve 10.0.0.5:7420
```

The page then starts with the machine, together with [your sessions](reboots.md).

## The key

The key is in `~/.config/afk/key`, readable only by you. A browser that's signed in keeps it in the page's own storage, which pages at other addresses or ports can't read. Make a new one if someone else may have seen it:

```sh
afk key --new
```

Then restart `afk serve`. Every browser has to be signed in again.

For another program that wants to open the page for you, `afk ticket` gives a link that works once, within a minute. With `&open=<name>` after it, the page opens on that session.
