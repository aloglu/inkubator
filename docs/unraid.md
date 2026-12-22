# Running Inkubator on Unraid

Unraid runs Inkubator as a Docker container that you add through its web
interface. No terminal is needed.

## Add the container

1. Make sure the array is started and Docker is enabled (**Settings → Docker**).
2. Open the **Docker** tab and click **Add Container**.
3. Fill in the top of the form:

   | Field | Value |
   | --- | --- |
   | Name | `Inkubator` |
   | Repository | `ghcr.io/aloglu/inkubator:latest` |
   | Network Type | `Bridge` |
   | Privileged | Off |
   | Icon URL | `https://raw.githubusercontent.com/aloglu/inkubator/main/web/public/icons/icon-512.png` |
   | WebUI | `http://[IP]:[PORT:8080]/` |

   **Icon URL** and **WebUI** appear after switching to **Advanced View** (top
   right). The icon is what the Docker tab and the dashboard show for
   Inkubator; WebUI adds an "Open WebUI" entry to the container's menu.

4. Click **Add another Path, Port, Variable, Label or Device** and add a
   **Port**:

   | Field | Value |
   | --- | --- |
   | Name | `Web` |
   | Container Port | `8080` |
   | Host Port | `8080` (or any free port) |
   | Connection Type | `TCP` |

   If 8080 is already used by another container, change only the **Host
   Port**, for example to `8090`.

5. Add a **Path** for your collection:

   | Field | Value |
   | --- | --- |
   | Name | `Data` |
   | Container Path | `/data` |
   | Host Path | `/mnt/user/appdata/inkubator` |
   | Access Mode | `Read/Write` |

   Everything Inkubator keeps (your collection, photos and automatic backups)
   lives in this folder, so it survives updates.

6. Add two **Variables**:

   | Name | Key | Value |
   | --- | --- | --- |
   | User ID | `PUID` | `99` |
   | Group ID | `PGID` | `100` |

   `99` and `100` are Unraid's usual `nobody` user and `users` group, so the
   files stay accessible from your shares. Inkubator never runs as root.

7. Click **Apply**. Unraid downloads Inkubator and starts it. Turn on
   **Autostart** for the container so it starts with the array.

## Give it an https address

You sign in with a passkey, and browsers allow passkeys only at an `https://`
address. [Giving Inkubator an https address](https-address.md) shows how;
Tailscale is the easiest, and has an Unraid plugin under **Apps**.

Then edit the container and put that address in **WebUI**, so the icon opens it.

## Add your passkey

Open the https address. Inkubator asks for a setup code: on the Docker tab,
click the Inkubator icon and choose **Logs**. The line "There is no passkey yet"
ends with the code.

Enter it to add a **passkey**, then sign in with it: your fingerprint, face or
screen lock.

If you lose your passkey, choose **Console** from the same menu and run
`inkubator setup-code` for a new code. More in
[Signing in](using-inkubator.md#signing-in).

The Docker tab shows the container as **healthy** once it is ready; Inkubator
checks itself every 30 seconds. See [Using Inkubator](using-inkubator.md) for
installing it as an app.

## Updating

When a new version is out, the Docker tab shows **update ready** next to
Inkubator. Click it (or **Check for Updates**, then **Apply Update**). Your data
in `/mnt/user/appdata/inkubator` is kept. See [Updating](updating.md).

To stay on one version instead, change **Repository** to a version number, for
example `ghcr.io/aloglu/inkubator:3.0.0`.

## Backups

Inkubator makes its own automatic backups inside the appdata folder (see
[Backups](backups.md)). If you use the Appdata Backup plugin, it also covers
Inkubator's folder.

## Safety

The port is reachable from your home network, but nobody can sign in there, only
at your https address. Do not forward it on your router. Keep **Privileged** off and do not give the
container other folders.

## Problems

- **"denied" while downloading:** Unraid may have old saved credentials for
  GitHub's registry. Open the Unraid terminal, run `docker logout ghcr.io`,
  then click **Apply** again.
- **The container stops right away:** open its **Logs**, which say why.
- **The page does not open:** check that the host port is free and points to
  container port `8080`.

More in [Troubleshooting](troubleshooting.md).
