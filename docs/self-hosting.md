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

There are no accounts. Your devices share a **sync key**, which holds the
server's address, an id and the encryption secret.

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
If it doesn't, see [Troubleshooting](#7-troubleshooting).

## 3. Create your key and add devices

1. Open `https://<your domain>` and choose **Create new key**.
2. **Save the key in your password manager.** It is the only credential and it
   decrypts your tasks. Anyone who has it can read and change your tasks; if
   you lose it and every device, your tasks can't be recovered. Tick "I've
   saved it" and continue.
3. Add your other devices with the same key:
   - **Android:** install the APK from
     [Releases](https://github.com/ROODAY/prio/releases), choose **Join with
     existing key**, then **Scan QR code**. On the web app, open
     **Settings → Show key** to display the QR code.
   - **Another browser:** open your domain and choose **Join with existing
     key**, then paste the key.
   - **Command line:** build the CLI (see the [README](../README.md#command-line)),
     then read the key from stdin so it stays out of your shell history:
     ```sh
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

## 7. Troubleshooting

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
`docker compose logs sync`. The key embeds the server address it was made for:
a key created on another domain won't sync with this server.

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

The apps always sync with `<the web app's origin>/sync`, so keep both on the
same domain. [`deploy/web/README.md`](../deploy/web/README.md) describes the
web image.
