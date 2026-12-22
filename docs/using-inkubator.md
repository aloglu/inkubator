# Using Inkubator

## Opening it

Open Inkubator's address in any modern browser (Chrome, Edge, Firefox,
Safari):

- on the computer running it: `http://localhost:8080`;
- from anywhere else: its `https://` address. See
  [Giving Inkubator an https address](https-address.md).

The first time, you add a passkey: see [Signing in](#signing-in). You stay signed
in for a week on each device.

## Installing it as an app

Browsers can install Inkubator so it opens in its own window with its own
icon, like an app.

| Where | How |
| --- | --- |
| Chrome or Edge on a computer | Click the install icon at the right end of the address bar, or menu → **Install Inkubator** (Edge: **Apps → Install this site as an app**) |
| Safari on a Mac | **File → Add to Dock** |
| iPhone or iPad | Safari's **Share** button → **Add to Home Screen** |
| Android | Chrome's menu → **Install app** or **Add to Home screen** |

## On your phone

Inkubator adapts to small screens: the tabs along the bottom are the Desk,
Pens, Inks, Swatches and More (which has Stats, Activity and Settings). **Ink a
pen** is at the top of the Desk, and on each pen's page.

## Photos

Photos are made smaller, turned upright and stored without the camera's notes,
such as the place they were taken. **Adjust photo** in an editor crops and turns
them; the stored photo itself does not change.

- **A pen photographed standing up** shows only its middle on the wide card. The
  editor then offers **Rotate photo**.
- **An ink whose color looks wrong** can take it from a photo of its swatch: edit
  the swatch and choose **Take it from the photo**. You see the new color next
  to the old one, and it is kept when you save. Only the part inside the crop
  counts, so crop away anything that is not ink on paper.

## Letting visitors see your collection

Inkubator can also show your collection to people who are not signed in,
read-only. This is **off** until you turn it on:

1. Open **Settings → Visitors** and switch on **Let visitors see the
   collection**.
2. Choose what visitors see: pens, inks, swatches, prices, notes, stats,
   charts and activity, and how each list is sorted.

Visitors who open your address then see the same screens as you, without any
way to change anything, and only what you allowed. They can never see:

- notes you have not marked "Show to visitors" (each pen, ink and swatch has
  its own switch, and **Notes** under Settings → Visitors turns all of them
  off at once),
- prices, purchase dates or where you bought a pen, unless you turn on
  **Prices**, **Purchase dates** or **Where bought**,
- notes on inkings,
- your settings.

While this is off, anyone who is not signed in only sees the sign-in page.

Letting visitors in is mostly useful when Inkubator has an address others can reach;
see [Giving Inkubator an https address](https-address.md).

## Signing in

You sign in with a **passkey**: your fingerprint, face or screen lock, or a
security key. There is no other way in: no password, and no code that signs you
in.

**The first passkey.** Open Inkubator's address, enter a
[setup code](#getting-a-setup-code) and follow your browser's prompt. Then sign
in with the passkey you just made.

**On another device.** Many passkeys are shared between your devices by
themselves, through iCloud Keychain, Google Password Manager or another password
manager. If yours is not, choose your phone in the browser's passkey prompt and
scan the code it shows. Once signed in, **Settings → Signing in → Add a passkey**
gives the device its own.

**Lost a device?** Remove its passkey under **Settings → Signing in**. That also
signs out other devices that used it.

**Where it works.** Browsers allow passkeys at `https://` addresses with a name,
and at `http://localhost:8080` on the computer running Inkubator. Nowhere else
can you sign in. A passkey also works only at the address it was added at: if
your address changes, add a new one with a setup code.

### Getting a setup code

A setup code lets a browser add a passkey. It comes only from the server, so
nobody else can get one.

| Where | How |
| --- | --- |
| The first time | In Inkubator's log or window, when it starts without a passkey |
| Docker Compose | `docker compose exec inkubator inkubator setup-code` |
| Docker without Compose | `docker exec inkubator inkubator setup-code` |
| Unraid | Click the Inkubator icon, **Console**, then `inkubator setup-code` |
| Without Docker | `./inkubator setup-code` in a second terminal (Windows: `.\inkubator.exe setup-code`) |

A code works once, for 15 minutes, and a new one replaces the one before. The one
shown at the start works until it is used or Inkubator restarts.

Everyone who was signed in has to sign in again after a restart.
