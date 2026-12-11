# Self-hosting Prio

Prio syncs through a server you run. One small Docker Compose stack serves
everything on one domain:

- **Caddy** gets and renews the HTTPS certificate and routes requests;
- **prio-web** serves the web app (static files, no data);
- **taskchampion-sync-server** stores your devices' changes. They are encrypted
  on your devices with your sync key before they are sent, so the server only
  ever holds ciphertext.

```
                                         +-- /sync/*  --> sync server --> sync-data volume
phone, browser, CLI -- HTTPS --> Caddy --+
                                         +-- the rest --> prio-web
```

There are no accounts. Your devices share a **sync key**, which holds an id and
the encryption secret. Each device also stores the **server address** it syncs
with, so pairing a device takes the address and the key.

## 1. Requirements

- A machine with [Docker](https://docs.docker.com/engine/install/) and the
  Compose plugin (`docker compose version` works).
- A domain or subdomain, for example `tasks.example.com`, whose DNS points at
  that machine.
- Ports **80** and **443** reachable from the internet, so Caddy can get a
  certificate from Let's Encrypt.

HTTPS is required: the Android app only talks to HTTPS servers.

## 2. Install

In an empty folder:

```sh
curl -fsSL -O https://raw.githubusercontent.com/ROODAY/prio/main/deploy/docker-compose.yml \
           -O https://raw.githubusercontent.com/ROODAY/prio/main/deploy/Caddyfile
echo "PRIO_DOMAIN=tasks.example.com" > .env
docker compose up -d
```

Use your own domain in the second line. [`deploy/.env.example`](../deploy/.env.example)
lists every setting.

After a few seconds, `https://tasks.example.com` shows the Prio welcome screen.
If it doesn't, see [Troubleshooting](#8-troubleshooting).

## 3. Create your key and add devices

1. Open `https://<your domain>` and choose **Create new key**.
2. **Save the key in your password manager.** It is the only credential and it
   decrypts your tasks. Anyone who has it can read and change your tasks; if
   you lose it and every device, your tasks can't be recovered. Tick "I've
   saved it" and continue.
3. Add your other devices with the same server address and key:
   - **Android:** install the APK from
     [Releases](https://github.com/ROODAY/prio/releases), choose **Join with
     existing key**, then **Scan QR code**. On the web app, open
     **Settings → Show key** to display the QR code.
   - **Another browser:** open your domain and choose **Join with existing
     key**, then paste the key. The server field is filled in for you.
   - **Command line:** build the CLI (see the [README](../README.md#command-line)),
     then set the server and read the key from stdin so it stays out of your
     shell history:
     ```sh
     prio server https://tasks.example.com/sync
     prio key-set -      # paste the key, then Ctrl-D (Ctrl-Z, Enter on Windows)
     prio sync
     ```
     If that device already has tasks, use `prio join -` instead. It asks
     before mixing two sets of tasks; `--merge`, `--keep-local` and
     `--keep-server` choose an answer.

## 4. Lock the server to your key

Out of the box, the sync server accepts any new key. Nobody can read your
tasks without your key, but anyone who finds the server could store their own
(encrypted) data on it. Once **every device you use has synced at least
once**, turn off new keys.

In `.env`, add:

```sh
PRIO_CREATE_CLIENTS=false
```

and apply it:

```sh
docker compose up -d
```

Your devices keep syncing. A new key is refused: in the web app and the CLI it
fails with an error ending in `add-version/<id> responded with 404 Not Found`.

To start over with a new key later, set `PRIO_CREATE_CLIENTS=true`, run
`docker compose up -d`, sync the new key once, then set it back to `false`.

## 5. Backups

Everything worth keeping is in the `sync-data` volume (named `prio_sync-data`
by Docker). The web app holds no data, and Caddy can always get a new
certificate.

Back up, from the folder with `docker-compose.yml`:

```sh
docker compose stop sync
docker run --rm -v prio_sync-data:/data:ro -v "$PWD":/backup alpine \
  tar czf /backup/prio-sync-backup.tar.gz -C /data .
docker compose start sync
```

Restore:

```sh
docker compose stop sync
docker run --rm -v prio_sync-data:/data -v "$PWD":/backup alpine \
  sh -c 'rm -rf /data/* && tar xzf /backup/prio-sync-backup.tar.gz -C /data'
docker compose start sync
```

A restore takes the server back to the moment of the backup, so back up
regularly (a nightly cron job is enough). After a restore:

- devices that last synced **before** the backup carry on and upload what they
  have;
- a device that synced **after** the backup can't sync any more (the CLI
  reports `410 Gone`). Set it up again as a new device and join with your key: on the
  CLI use a new data folder (`--data`), in a browser clear the site's data for
  your domain, on Android clear the app's storage. Changes that only that
  device had since the backup are lost, so export them first if you need them
  (web: **Settings → Data → Export**).

The backup still holds only encrypted data. It is useless without your key,
and your key alone is useless without the server's data.

## 6. Upgrades

The compose file pins every image to a version. To upgrade, change the tags in
`docker-compose.yml` (or download the latest file again), then:

```sh
docker compose pull
docker compose up -d
```

- **prio-web:** pick the newest version from
  [Releases](https://github.com/ROODAY/prio/releases).
- **Sync server:** read
  [TaskChampion's release notes](https://github.com/GothenburgBitFactory/taskchampion-sync-server/releases)
  first, and take a backup. Move to a new sync-server version only when Prio's
  compose file does: a change to the sync protocol has to reach the apps first.
- **Caddy:** newer `caddy:2.x` releases are usually drop-in; check
  [Caddy's release notes](https://github.com/caddyserver/caddy/releases).

## 7. Moving your server

To move Prio to a new address (a new domain, or a new machine), the key stays
the same. The data moves, and each device changes its server address.

1. Move the `sync-data` volume to the new machine (see
   [Backups](#5-backups)) and make the new address serve the stack.
2. Make the old address answer **every** request with a `308 Permanent
   Redirect` to the same path on the new address. In Caddy:
   ```
   tasks.example.com {
   	redir https://new.example.com{uri} 308
   }
   ```
   [`deploy/Caddyfile`](../deploy/Caddyfile) has this as a commented example.
   Traefik has an equivalent redirect middleware.
3. Leave the old address doing only that until your devices have moved. Its
   access log shows when nothing hits it any more.
4. Then turn it off.

What the devices do:

- **Android and the CLI** follow the redirect on their own. They check at most
  once a day and after a sync error, then save the new address and say so
  ("Your server moved to <host>. Prio now syncs there."). You do nothing.
- **The web app** can't follow a redirect, and its data belongs to its domain.
  Open the new address and join again with your key. Your tasks are on the
  server, so nothing is lost.
- **A device that was offline** until after you turned the old address off
  keeps showing that it's offline: "Offline · last synced …" on Android,
  "Offline. Changes will sync when you're back online" on the web. Change the
  address by hand: Settings → Sync → Server on Android and the web,
  `prio server <url>` on the CLI.

### Moving to an empty server

If the new server doesn't have your data (you didn't copy the volume), keep
one device that has your tasks and:

1. On that device, choose **Settings → Sync → Server → Change**, enter the new
   address and **Check**. It reports "No Prio data for your account at this
   address." and offers **Upload this device's tasks to this server**. On the
   CLI: `prio server <url> --upload`. This is allowed only when the server has
   no data for your account. If the upload stops part way, that device syncs
   only with the new address until the upload finishes: its next sync there
   retries it.
2. On every other device, change the server the same way. Each one's history
   no longer matches the server's, so it offers **Use the server's tasks** (it
   asks first, then replaces this device's tasks) or **Merge**.

The web app can sync only with a server at its own address, so in step 1 use
the web app served from the new domain.

**Check** sends this device's account id (the client id in your key, not its
secret) to the address you typed, so only check addresses you trust.

## 8. Troubleshooting

**The site doesn't load, or the browser warns about the certificate.**
Caddy couldn't get a certificate. Check that the domain's DNS points at this
machine and that ports 80 and 443 are open, then read Caddy's log:

```sh
docker compose logs caddy
```

**Is the web app up?** `https://<your domain>/healthz` returns `ok`. Inside the
stack, `docker compose ps` shows `web` as `healthy`.

**The web app's sync button says "Offline" or stays on "Not synced yet".**
The app can't sync with `https://<your domain>/sync`. Check that
`docker compose ps` shows `sync` running and look at
`docker compose logs sync`. Check the device's server address too (web and
Android: **Settings → Sync → Server**; CLI: `prio server`).

**An error ending in `404 Not Found`** (the web app shows "Offline"). The
server doesn't know this key: either it is a new key and the server is locked
([step 4](#4-lock-the-server-to-your-key)), or the server's data was lost and
needs restoring from a backup.

**An error ending in `410 Gone`.** The server was restored from a backup older
than this device's last sync. See [Backups](#5-backups).

## Using another reverse proxy

The stack only needs two routes on one origin, so any proxy works:

- `/sync/*` → the sync server on port 8080, **with the `/sync` prefix
  stripped**;
- everything else → prio-web on port 8080.

Keep both on the same domain: **the web app can only sync with a server at its
own address** (`<the web app's origin>/sync`), because its Content Security
Policy allows connections to itself only and the sync server sends no CORS
headers. Android and the CLI can use any server address. [`deploy/web/README.md`](../deploy/web/README.md) describes the
web image.
