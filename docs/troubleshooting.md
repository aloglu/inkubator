# Troubleshooting

First, look at what Inkubator says. It explains most problems in plain words.

- **Docker Compose:** `docker compose logs inkubator` in the folder with
  `compose.yml`.
- **Unraid / Synology:** the container's **Logs**.
- **Without Docker:** the terminal window Inkubator runs in.

## Inkubator does not start

**"…passkeys.json is damaged"**
Remove that file from the data folder and start Inkubator again. Your
collection is not affected; add your passkeys again with the setup code it
shows.

**"Could not listen on 0.0.0.0:8080" / "port is already allocated"**
Another program uses port 8080. Docker: set another host port
(`INKUBATOR_HOST_PORT=8090` in `.env`). Without Docker: start with
`--port 8090`. Then use that port in the address.

**"PUID and PGID must be numbers" / "Inkubator does not run as root"**
Set `PUID` and `PGID` to a regular user (run `id` to see yours; on Unraid
`99` and `100`). `0` is root and is refused on purpose.

**"Could not open the data folder" / "Permission denied"**
The data folder belongs to another user. With Docker, check `PUID`/`PGID`:
Inkubator gives the folder to that user when it starts. Without Docker, make
sure your user may write to the folder, or choose another with `--data-dir`.

**"…another Inkubator is already using…"**
Only one Inkubator may use a data folder at a time. Stop the other one (an
older container, a second copy of the program, or a test setup pointed at the
same folder) and start again. The same message from `import-v2` means
Inkubator is running: stop it, run the import, then start it.

**macOS: "cannot be opened" / "is damaged"**
See [Without Docker, step 3](without-docker.md#step-3-start-inkubator).

## The page does not open

- **On the same computer:** check that Inkubator is running and that you use
  the right port (`http://localhost:8080`).
- **From your phone or another computer:** use Inkubator's `https://` address,
  not `localhost`. See [Giving Inkubator an https address](https-address.md).
  With Tailscale, it must be on, on both devices.
- **Docker shows the container as "unhealthy":** Inkubator did not answer its
  own check. Look at the logs, then restart it.

## Signing in

**"You can't sign in at this address."**
You sign in with a passkey, and browsers allow those only at `https://`
addresses with a name, and on `localhost`; not at addresses such as
`http://192.168.1.20:8080` or `http://127.0.0.1:8080`. See
[Giving Inkubator an https address](https-address.md).

**Inkubator asks for a setup code, and I have none, or I lost my passkey.**
See [Getting a setup code](using-inkubator.md#getting-a-setup-code). Your
collection is not affected.

**"That setup code is wrong, already used or too old."**
A code works once, for 15 minutes, and only the newest one works. Get a new
one.

**It asks for a setup code although I have a passkey.**
A passkey works only at the address it was added at. `http://localhost:8080`
and `https://pens.example.com` each need their own.

**My user name and password no longer work.**
Inkubator no longer has passwords. See
[Updating from 3.0.2 or earlier](updating.md#updating-from-302-or-earlier-passwords-are-gone).

**"Requests from other sites are not allowed."**
Your browser is on a different address than the one Inkubator receives, which
can happen behind a proxy. Make sure the proxy passes on the original host
name (the `Host` header), or sets `X-Forwarded-Host` to it.

## Visitors see only the sign-in page

Visitors are shut out, which is the default. Let them in with **Settings →
Visitors**. See [Using Inkubator](using-inkubator.md#letting-visitors-see-your-collection).

## "Install app" is missing on my phone

See [Installing it as an app](using-inkubator.md#installing-it-as-an-app).

## Photos

**"The photo is larger than 25 MB."** Use a smaller photo, or one exported at a
lower size.

**Finding a swatch on inkswatch.com or adding a photo from a link fails.**
The server running Inkubator needs internet access for these. Links must be
`https://` addresses of public pictures.

## Still stuck?

Open an issue on [GitHub](https://github.com/aloglu/inkubator/issues) with what
you did, what you expected, and the messages from the logs. Leave out any
setup code.
