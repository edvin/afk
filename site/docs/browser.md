# In the browser

`afk serve` puts your sessions on a web page. They're the real terminals, live, and you can type in them, start agents, see what [runs in a session](sessions.md#see-what-runs-in-it) and stop it, and move them between accounts.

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

By default the page is only for the machine itself. To reach it from elsewhere, afk needs a certificate, and serves the page with HTTPS. It never uses plain HTTP on a network.

You need a name for the machine, and a certificate for that name. Put them here:

| File | |
| --- | --- |
| `~/.config/afk/cert.pem` | the certificate, with the chain (`fullchain.pem` from Let's Encrypt) |
| `~/.config/afk/cert.key` | its private key |

Then serve at that name, which has to lead to an address of this machine:

```sh
afk serve --addr box.example.com:7420
```

`afk key` gives the link that signs a browser in, as before. When the certificate is renewed, put the new files in the same place. afk uses them at once, and open terminals stay open.

> Whoever has the key can run anything as you. So we'd still keep the page inside a VPN such as WireGuard or Tailscale, and not on the open internet.

### Get a certificate

**With Tailscale**, turn on HTTPS for your network, and then:

```sh
tailscale cert --cert-file ~/.config/afk/cert.pem --key-file ~/.config/afk/cert.key box.your-net.ts.net
```

Run it again now and then, as the certificate lasts 90 days.

**With a domain of your own**, Let's Encrypt can check it through DNS, so the machine doesn't have to be reachable from the internet. With Cloudflare, for example:

```sh
sudo certbot certonly --dns-cloudflare --dns-cloudflare-credentials cloudflare.ini -d box.example.com
```

Copy `fullchain.pem` and `privkey.pem` to the two files above, readable by you, and have certbot do it at each renewal with `--deploy-hook`.

**Without either**, let SSH do it. This opens the page of another machine as if it were on yours:

```sh
ssh -L 7420:127.0.0.1:7420 box
```

### On the machine itself

At `127.0.0.1` the page is plain HTTP. It never leaves the machine, and browsers treat it as secure.

> **Not on a machine you share with people you don't trust.** While `afk serve` is stopped, another user there could put a page of their own at that address, and your open tab would give it your key. If it happened, `afk key --new` makes a new one. With a certificate this can't happen.

## Keep it running

```sh
afk boot on --serve box.example.com:7420
```

The page then starts now and with the machine, together with [your sessions](reboots.md). On Windows and a Mac that's when you log in. Without a certificate, use `127.0.0.1:7420`.

On Windows it has no window to keep open. Close an `afk serve` you started by hand, as only one can use the address. After you install a newer afk, run the same command again, so that the page comes from the new one.

## The key

The key is in `~/.config/afk/key`, readable only by you. A browser that's signed in keeps it in the page's own storage, which pages at other addresses or ports can't read. Make a new one if someone else may have seen it:

```sh
afk key --new
```

Then restart `afk serve`. Every browser has to be signed in again.

For another program that wants to open the page for you, `afk ticket` gives a link that works once, within a minute. With `&open=<name>` after it, the page opens on that session.
