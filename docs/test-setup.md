# A second Inkubator for trying things out

Want to try a new version, or a big clean-up, without risking your collection?
Run a second Inkubator beside the real one, with its own data folder and its own
port. The two know nothing about each other.

**Never let two Inkubators use the same data folder.** The second one refuses to
start, to protect your collection.

## Step 1: Start the second one

### Docker Compose (also Raspberry Pi and Synology)

Make a new folder beside the real one, not inside it:

```bash
mkdir inkubator-test
cd inkubator-test
```

Create `compose.yml` there. It differs from the real one in the name, the port
and, if you like, the version:

```yaml
services:
  inkubator-test:
    image: ghcr.io/aloglu/inkubator:latest
    container_name: inkubator-test
    ports:
      - "127.0.0.1:8081:8080"
    environment:
      PUID: 1000
      PGID: 1000
    volumes:
      - ./inkubator-data:/data
```

Use the same `PUID` and `PGID` as in your real setup. Then start it and get its
setup code:

```bash
docker compose up -d
docker compose logs inkubator-test
```

### Unraid

**Add Container** again, as in the [Unraid guide](unraid.md), with these
differences: name `inkubator-test`, host port `8081`, and
`/mnt/user/appdata/inkubator-test` as the host path for `/data`.

### Without Docker

```bash
./inkubator --data-dir ~/inkubator-test --port 8081
```

It prints its setup code. Stop it with **Ctrl+C**.

## Step 2: Sign in

On the same computer, open `http://localhost:8081`. On a server, the second
Inkubator needs [an https address](https-address.md) of its own. With Tailscale:

```bash
tailscale serve --bg --https=8443 8081
```

Its address is then the one you already have with `:8443` at the end. (Undo it
later with `tailscale serve --https=8443 off`.)

Add a passkey with the setup code. It belongs to the second Inkubator only.

If both addresses differ only in the number at the end, signing in to one signs
you out of the other. Open the second one in a private window to avoid that.

## Step 3: Fill it with your collection (optional)

1. In the real one: **Settings → Backups → Export backup**.
2. In the second one: **Settings → Backups → Restore…** with that file.

Whatever you change there stays there. If you let visitors see your collection,
the copy does too: turn that off in **Settings → Visitors** if its address is
public.

## Removing it

Check twice that you are in the second one's folder. With Docker, run
`docker compose down` in `inkubator-test`, then delete that folder. Without Docker,
stop it and delete the folder you gave as `--data-dir`.
