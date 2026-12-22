# Running Inkubator with Docker

This guide sets Inkubator up with Docker on any computer or server: Windows,
macOS or Linux, on a regular PC (amd64) or an ARM machine such as a Raspberry
Pi or an Apple Silicon Mac. If you use Unraid or Synology, their own guides
([Unraid](unraid.md), [Synology](synology.md)) are easier.

## What you will end up with

- Inkubator running in the background, starting again by itself after a
  restart.
- A folder called `inkubator-data` that holds your whole collection: the list
  of pens, inks and swatches, the photos, and the automatic backups. As long as
  you keep this folder, you keep your collection.
- Inkubator open in your browser at `http://localhost:8080`.

## Step 1: Install Docker

- **Windows or macOS:** install [Docker Desktop](https://www.docker.com/products/docker-desktop/)
  and start it. Wait until it says Docker is running.
- **Linux:** follow Docker's guide for your distribution
  ([docs.docker.com/engine/install](https://docs.docker.com/engine/install/)).
  On Debian, Ubuntu and Raspberry Pi OS, the short way is:

  ```bash
  curl -fsSL https://get.docker.com | sh
  sudo usermod -aG docker "$USER"
  ```

  Then log out and back in, so your account may use Docker without `sudo`.

Check that it works. Open a terminal (on Windows: PowerShell; on macOS: the
Terminal app) and run:

```bash
docker compose version
```

You should see a version number. If you see "command not found", Docker is
not installed or not running yet.

## Step 2: Make a folder for Inkubator

Make a folder that will hold Inkubator's settings and data, for example
`inkubator` in your home folder, and open a terminal in it:

```bash
mkdir inkubator
cd inkubator
```

## Step 3: Describe the setup

Create a file called `compose.yml` in that folder with this content (or copy
[`docker-compose.example.yml`](../docker-compose.example.yml) from this
repository):

```yaml
services:
  inkubator:
    image: ghcr.io/aloglu/inkubator:latest
    container_name: inkubator
    restart: unless-stopped
    ports:
      - "${INKUBATOR_BIND_ADDRESS:-127.0.0.1}:${INKUBATOR_HOST_PORT:-8080}:8080"
    environment:
      PUID: ${PUID:-1000}
      PGID: ${PGID:-1000}
    volumes:
      - ./inkubator-data:/data
```

**What these lines mean**

- `image` is the Inkubator program Docker downloads.
- `ports` decides who can open Inkubator. `127.0.0.1` means only this computer.
  Your other devices use an [https address](https-address.md) instead.
- `PUID` and `PGID` are the user that owns your data folder. On most Linux
  systems your own user is `1000`; run `id` to check. Inkubator never runs as
  the administrator (root).
- `./inkubator-data:/data` is your collection. Docker creates the folder the
  first time.

## Step 4: Start Inkubator and sign in

In the same folder, run:

```bash
docker compose up -d
```

The first time, Docker downloads Inkubator, which takes a moment. When it
finishes, ask for its messages:

```bash
docker compose logs inkubator
```

The last line holds a setup code:

```text
There is no passkey yet. Add yours with this setup code: 7K2M-QX9D-4HTB
```

**If you will only use Inkubator on this computer,** open
**http://localhost:8080**, enter the code to add a **passkey**, and sign in with
it: your fingerprint, face or screen lock. More about this in
[Signing in](using-inkubator.md#signing-in).

**If this is a server, or you want to use Inkubator from your phone too,** first
[give it an https address](https-address.md), then do the same at that address.
Browsers do not allow passkeys anywhere else.

Docker also checks on Inkubator every 30 seconds: `docker compose ps` shows it
as `(healthy)` when all is well.

## Everyday commands

Run these in the folder with `compose.yml`:

| To | Run |
| --- | --- |
| Stop Inkubator | `docker compose stop` |
| Start it again | `docker compose start` |
| See its messages | `docker compose logs inkubator` |
| Get a setup code for adding a passkey | `docker compose exec inkubator inkubator setup-code` |
| Update to a new version | See [Updating](updating.md) |

## If port 8080 is taken

If another program already uses port 8080, Docker says "port is already
allocated". Choose another port in a file called `.env` next to `compose.yml`:

```dotenv
INKUBATOR_HOST_PORT=8090
```

Run `docker compose up -d` and open `http://localhost:8090` instead. (Only the
first number changes; Inkubator itself keeps using 8080 inside its box.)

## Without Compose

If you prefer a single command, this starts the same setup:

```bash
docker run -d --name inkubator --restart unless-stopped \
  -p 127.0.0.1:8080:8080 \
  -e PUID=1000 -e PGID=1000 \
  -v "$PWD/inkubator-data:/data" \
  ghcr.io/aloglu/inkubator:latest
```

Get the setup code with `docker logs inkubator`.

On Windows PowerShell, put the whole command on one line and use
`${PWD}/inkubator-data` for the folder.

## All settings

| Setting | Default | What it does |
| --- | --- | --- |
| `PUID`, `PGID` | `1000`, `1000` | The user that owns the data folder (Unraid: `99`, `100`). `0` (root) is refused |
| `PORT` | `8080` | The port inside the container. Leave it; change the host port instead |
| `INKUBATOR_DATA_DIR` | `/data` | The folder inside the container. Leave it |

Images are published for regular PCs and servers (`amd64`) and ARM machines
(`arm64`); Docker picks the right one by itself. `latest` is always the newest
release; to stay on one version, use its number instead, such as
`ghcr.io/aloglu/inkubator:3.0.0`.

## Safety

- Inkubator speaks plain HTTP, so only this computer can reach it directly. Never
  forward its port on your router; use an [https address](https-address.md).
- Back up the `inkubator-data` folder (see [Backups](backups.md)).
- Anyone who can run commands on this computer or read the container's messages
  can get a setup code, and with it add a passkey of their own.
- The container needs nothing special: no privileged mode and no access to
  Docker itself.
