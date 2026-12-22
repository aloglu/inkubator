# Giving Inkubator an https address

You sign in to Inkubator with a passkey, and browsers allow passkeys only in
two places:

- `http://localhost:8080`, on the computer Inkubator runs on;
- an `https://` address with a name, from anywhere.

So to use Inkubator from your phone, or when it runs on a server or NAS, it
needs an `https://` address. An address such as `http://192.168.1.20:8080`
will not let you sign in.

Pick one of these three ways. The first is the easiest and the most private.

**Never forward Inkubator's port on your router.** It speaks plain HTTP by
itself; the ways below add the encryption.

## Tailscale: just for you (easiest)

[Tailscale](https://tailscale.com) connects your own devices in a private,
encrypted network. Inkubator stays invisible to everyone else. It is free for
personal use.

1. Install Tailscale on the computer or server running Inkubator and on your
   phone, and sign in to the same account on both. (Unraid and Synology have
   Tailscale apps; on a Raspberry Pi follow
   [Tailscale's Linux instructions](https://tailscale.com/download/linux).)
2. In a terminal on the computer or server running Inkubator, give it an HTTPS
   address:

   ```bash
   tailscale serve --bg 8080
   ```

   On Linux and NAS systems, put `sudo` in front if it says access is denied.
   If you changed Inkubator's port, use that number. The first time, Tailscale
   may show a link for turning on HTTPS; open it, then run the command again.

   Tailscale prints an address like `https://your-server.your-tailnet.ts.net`.
3. Open that address on any of your devices. It works at home and away, as long
   as Tailscale is on.

This keeps Inkubator private: even if you let visitors see your collection,
only your own devices can reach it.

## Cloudflare Tunnel: a public address without opening your router

If you want others to see [your collection](using-inkubator.md#letting-visitors-see-your-collection)
at an address such as `https://pens.example.com`, a Cloudflare Tunnel
publishes Inkubator without opening any port at home. You need a domain name
managed by Cloudflare.

1. In the Cloudflare dashboard, go to **Zero Trust → Networks → Tunnels** and
   create a tunnel. Follow its instructions to install `cloudflared` on the
   machine running Inkubator.
2. Add a **public hostname** (for example `pens.example.com`) pointing to
   `http://localhost:8080`. If `cloudflared` runs in a container, use the
   server's own address instead of `localhost`.
3. Open `https://pens.example.com`.

## Your own reverse proxy

If you already run a web server such as Caddy or nginx with a domain name, put
Inkubator behind it. With [Caddy](https://caddyserver.com), which gets HTTPS
certificates by itself, this is the whole configuration:

```caddyfile
pens.example.com {
  reverse_proxy localhost:8080
}
```

The proxy must pass on the original host name (Caddy does): passkeys depend on
it.

If the proxy runs on another machine, use the address of the one running
Inkubator instead of `localhost`, and let the proxy reach it: with Docker
Compose, put `INKUBATOR_BIND_ADDRESS=0.0.0.0` in a file called `.env` next to
`compose.yml`; without Docker, start Inkubator with `--host 0.0.0.0`.

## Then: add your passkey

Open the new address and add a passkey with a setup code, as in
[Signing in](using-inkubator.md#signing-in). A passkey works only at the address
it was added at, so choose the address first and keep it. One you added on
`localhost` does not work here.
