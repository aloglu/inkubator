# Running Inkubator on a Raspberry Pi

A Raspberry Pi makes a good always-on home for Inkubator: it uses little power
and you can reach it from your phone at any time.

## What you need

- A Raspberry Pi 3, 4 or 5 (a Pi 4 or 5 with 2 GB of memory or more is
  comfortable).
- **Raspberry Pi OS (64-bit)**. Inkubator runs on 64-bit ARM (`arm64`); the
  older 32-bit system will not run it. If you are setting up a new card, choose
  "Raspberry Pi OS (64-bit)" in Raspberry Pi Imager. To check an existing
  system, run `uname -m`: it must say `aarch64`.
- The Pi connected to your home network, and a way to type commands on it:
  directly with a keyboard, or over SSH from another computer
  (`ssh your-user@raspberrypi.local`).

## Step 1: Install Docker

```bash
curl -fsSL https://get.docker.com | sh
sudo usermod -aG docker "$USER"
```

Log out and back in (or restart the Pi), then check with `docker compose version`.

## Step 2: Set up Inkubator

```bash
mkdir ~/inkubator
cd ~/inkubator
```

Create `compose.yml`:

```bash
nano compose.yml
```

Paste this, save with **Ctrl+O**, **Enter**, then leave with **Ctrl+X**:

```yaml
services:
  inkubator:
    image: ghcr.io/aloglu/inkubator:latest
    container_name: inkubator
    restart: unless-stopped
    ports:
      - "127.0.0.1:8080:8080"
    environment:
      PUID: ${PUID:-1000}
      PGID: ${PGID:-1000}
    volumes:
      - ./inkubator-data:/data
```

(`127.0.0.1` means only the Pi itself can reach Inkubator directly. Your other
devices use the https address from step 4.)

Check your user's numbers with `id`. If they are not `1000`, create a file
called `.env` the same way (`nano .env`) with `PUID=` and `PGID=` lines and
your numbers.

## Step 3: Start it

```bash
docker compose up -d
docker compose logs inkubator
```

The first command downloads and starts Inkubator, the second shows its
messages. The last line holds a setup code, which you need in step 5.

It starts again by itself whenever the Pi restarts.

## Step 4: Give it an https address

You sign in with a passkey, and browsers allow passkeys only at an `https://`
address. [Giving Inkubator an https address](https-address.md) shows how;
Tailscale is the easiest and works well on a Pi.

## Step 5: Add your passkey

Open the https address on your phone or computer, enter the setup code to add a
**passkey**, and sign in with it: your fingerprint, face or screen lock.

If you lose the code, or your passkey, get a new code with
`docker compose exec inkubator inkubator setup-code`. More in
[Signing in](using-inkubator.md#signing-in).

## Good to know

- **Storage:** photos and backups add up. A good SD card works, but a USB SSD
  is faster and lasts longer. Either way, keep backups somewhere else too (see
  [Backups](backups.md)).
- **Updating:** `cd ~/inkubator && docker compose pull && docker compose up -d`.
  See [Updating](updating.md).
