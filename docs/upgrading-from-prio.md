# Upgrading from Prio to Velvet

Prio is now called Velvet. This is the order to move an existing install.
Nothing here needs your encryption key typed anywhere new: devices that already
have it keep it, and new devices get it through a setup code from a device that
is signed in. Never paste the key into a chat, an issue or a script.

The GitHub repository is renamed from `ROODAY/prio` to `ROODAY/velvet` before
the Velvet release tag is pushed. GitHub redirects the old address, so old
links and `git clone` keep working, but CI publishes the images under the new
names (`ghcr.io/rooday/velvet-server`, `ghcr.io/rooday/velvet-web`), and those
only exist from that release on.

Your compose stack means the `docker-compose.yml` and `.env` you run the
server from. Run the commands below from its folder.

## 1. Back up

Stop the server, copy the data volume, start it again. Keep this copy until
step 8. Your volume name is `<project>_sync-data`; find it with
`docker volume ls`. Prio's own file used `name: prio`, so it is normally
`prio_sync-data`.

```sh
docker compose stop server
docker run --rm -v prio_sync-data:/data:ro -v "$PWD":/backup alpine \
  tar czf /backup/prio-sync-backup.tar.gz -C /data .
docker compose start server
```

Also keep the 24 words somewhere safe, as always. Without them a backup of the
server is useless.

## 2. Deploy the new server

1. In your compose stack, change the images to the Velvet ones, at the
   version of the Velvet release:

   ```yaml
   web:
     image: ghcr.io/rooday/velvet-web:<version>
   server:
     image: ghcr.io/rooday/velvet-server:<version>
   ```

2. Change the command in the server's healthcheck to
   `/usr/local/bin/velvet-server`. If you start the server with a custom
   command, the binary is `velvet-server` too.
3. **Keep your volume.** The server reads its data from `/data` inside the
   container, and the image still uses that path, so the volume mount does not
   change. But Docker builds the volume's name from the compose project name.
   If your file says `name: prio` (or you never set one and the folder is
   called `prio`), keep it as it is: renaming the project to `velvet` would
   start with a new, empty `velvet_sync-data` volume and your data would look
   gone (it is still in `prio_sync-data`). The example file in this repository
   says `name: velvet` because new installs have nothing to keep.
4. The `.env` settings are renamed `PRIO_*` to `VELVET_*`: `VELVET_DOMAIN`,
   `VELVET_SIGNUP`, `VELVET_SMTP_URL`, `VELVET_SMTP_FROM`,
   `VELVET_REQUIRE_EMAIL_CONFIRMATION`, `VELVET_ENDPOINT_HOSTS` and
   `VELVET_NTFY_DOMAIN`. If your own compose file maps them (as the example
   does), rename both sides together; if you pass the server's plain names
   (`SIGNUP`, `WEB_URL`, ...) directly, nothing changes.
5. Update the Caddyfile if it uses `{$PRIO_DOMAIN}` or `{$PRIO_NTFY_DOMAIN}`.
6. Pull and start:

   ```sh
   docker compose pull
   docker compose up -d
   docker compose logs server
   ```

   On its first start the server renames `prio-server.sqlite3` (and its
   `-wal` and `-shm` files) to `velvet-server.sqlite3` in the data folder. The
   log shows `velvet-server listening`. The root page says
   `Velvet server v<version>`.

Rolling back: restore the backup from step 1 and run the old Prio images
again. The renamed database is not opened by Prio servers.

## 3. Move the CLI

Build and install the new CLI from the renamed repository:

```sh
git clone https://github.com/ROODAY/velvet && cd velvet
cargo install --locked --path crates/velvet-cli
```

The first `velvet` command moves your data folder `prio-cli` to `velvet-cli`
by itself (it prints "Moved your data from ... to ..."), session and key
included. Check it:

```sh
velvet sync
velvet show
```

Then remove the old binary. It is in `~/.cargo/bin` (`%USERPROFILE%\.cargo\bin`
on Windows):

```sh
cargo uninstall prio-cli
```

If that says the package is not installed, delete `prio` (`prio.exe`) from
that folder by hand. Do not delete the `prio-cli` data folder yourself before
`velvet` has moved it.

Agent tokens and Taskwarrior keep working: they talk to the same server and
account. Only the environment variable of tokens is renamed `PRIO_TOKEN` to
`VELVET_TOKEN`, `PRIO_DATA` to `VELVET_DATA`. Update scripts that set them.

## 4. Sign the web in again

The web app is served from the same domain, but sign in again on each browser
you use: open `https://<your domain>`, choose **Sign in** and use your password
and the 24 words, or **Set up with a code** from another signed-in device
(**Settings -> Account and devices -> Set up another device**). Check that the
lists match what the other devices show.

## 5. Install and pair the new Android app

The Velvet app has a new application id (`app.velvettasks`), so it installs
next to Prio instead of updating it.

1. Download `velvet-<version>-<abi>.apk` from
   [Releases](https://github.com/ROODAY/velvet/releases) (most phones are
   `arm64-v8a`) and install it.
2. On a device that is signed in (the web app or the CLI), show a setup code:
   **Settings -> Account and devices -> Set up another device**, or
   `velvet pair`.
3. In the new app choose **Set up with a code** and scan or paste it. No
   password or key to type.

Leave Prio installed until step 8.

## 6. Let one device run the data migration

Velvet stores tasks in Taskwarrior's data model (Prio's own keys are renamed,
repeats become Taskwarrior iterative tasks, and so on). This happens once, by
itself, on the first device that opens Prio 0.7 data in Velvet. **It has no
undo point:** the last thing you did in Prio 0.7 can't be undone afterwards.
None of these steps needs your sync key (the 24 words); don't type it anywhere.

What the migration changes:

- Prio's dotted `prio.*` keys become `velvet_*` keys. Lists and settings get
  their `velvet_kind` and `velvet_name`, and the descriptions
  `Velvet list: <name>` and `Velvet settings`.
- Tasks with a date but no time move from noon to local midnight. Where an old
  saved day disagrees with the stored date, the saved day wins.
- Deadlines use `due`, at the end of the day.
- Open repeats become Taskwarrior `iterative` tasks. A repeat with no date, or
  a rule Velvet can't read, becomes a one-off task.
- Subtasks gain Taskwarrior's `depends` link to their parent.
- Every other key stays as it is.

Steps:

1. **Back up the server folder again,** the same way as in step 1 (stop the
   server, copy the volume, start it), so the copy has your latest changes.
   This copy is your only way back.
2. **Make a Velvet backup** on one device: `velvet export` on the command line,
   or **Settings -> Velvet backup** in the web app or the Android app. Its
   format is `velvet-backup`. If you use Taskwarrior, also run
   `velvet export --taskwarrior`, which saves Taskwarrior's JSON export. Keep
   these files; you compare against them in the last step below.
3. **Update every device first:** the web app (reload it), the Android app and
   the CLI. Do not open them yet if they still hold Prio 0.7 data. A Prio 0.7
   device that syncs after the migration keeps writing old keys. Velvet fixes
   them again after its next sync, but update those devices first anyway.
4. **Let ONE device migrate and sync.** Open Velvet on it and wait for it to
   finish (the CLI: `velvet sync`). The migration runs when Velvet opens data
   that is still on Prio 0.7's format, and again after every sync.
5. **Then open the other devices,** one at a time. A device that was never
   migrated migrates its copy as if it were the oldest, so edits from
   already-migrated devices win when it syncs. Two devices that migrate in
   different time zones still end up with one copy, but one device at a time
   is the order to keep.
6. **Check against your backup:**
   - Lists: names and the number of tasks in each.
   - Repeats: they still repeat, and the next date is right.
   - Dates: compare a handful of tasks (`velvet show` and the app) with the
     backup, especially date-only tasks and deadlines.
   - Subtasks sit under the right parent.
   - Starred tasks are still starred.

A device on an older Velvet that meets migrated data shows
`Update Velvet to keep syncing` and stops syncing. Exports still work there.

There is no rollback inside the app. If the result is wrong, the way back is:
stop the server, restore the folder backup from the first step of this part (see
[Backups](self-hosting.md#backups) for the commands), and install Prio 0.7
again on every device. Changes made after that backup are lost.

## 7. Check

- `docker compose exec server velvet-server admin list` shows your accounts.
- A change made on one device shows up on the others (web, new Android app,
  `velvet sync && velvet show`).
- If you use Taskwarrior, `task sync` still works.
- Your backup from step 1 is still there.

## 8. Uninstall Prio

Once every device you use has Velvet and the check passed:

- uninstall the Prio app from the phone (its local copy is no longer needed;
  your tasks are on the server and in Velvet);
- remove the old `prio` binary (step 3);
- after a few days without trouble, delete the step 1 backup and, if you want,
  the old `prio-cli` leftovers (`velvet` leaves a `prio-cli` folder alone only
  when a `velvet-cli` folder already existed; it then says so).
