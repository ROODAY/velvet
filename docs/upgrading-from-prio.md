# Upgrading from Prio to Velvet

**Use Velvet 0.14.0 for every step here.** Later versions can't read Prio 0.7's
data: they refuse to open it and leave it as it is. Update past 0.14.0 once
every device shows your tasks.

Prio is now called Velvet. This is the order to move an existing install.
Nothing here needs your encryption key typed anywhere new: devices that already
have it keep it, and new devices get it through a setup code from a device that
is signed in. Never paste the key into a chat, an issue or a script.

The GitHub repository is renamed from `ROODAY/prio` to `ROODAY/velvet` before
the Velvet release tag is pushed. GitHub redirects the old address, so old
links and `git clone` keep working, but CI publishes the images under the new
names, and those only exist from that release on. The names below are for
0.14.0 and newer; 0.8 to 0.13 are at `ghcr.io/rooday/velvet-web` and
`ghcr.io/rooday/velvet-server`.

Your compose stack means the `docker-compose.yml` and `.env` you run the
server from. Run the commands below from its folder.

## 1. Sync, back up and export, while everything is still Prio 0.7

Do all of this before you update anything. The first Velvet command or app
that opens your data migrates it (step 6), and that can already happen in
step 3. After that, these copies are the only way back to Prio 0.7.

1. **Sync every Prio 0.7 device, then stop editing there.**
   - CLI: run `prio sync` on every machine you use it on. Windows and WSL
     count as two.
   - Android: open the Prio app and wait until it shows synced.
   - Web: open each browser tab that has Prio, check that it shows synced,
     then close every Prio tab.
   - Taskwarrior: run `task sync` on every machine whose Taskwarrior replica
     is synced to Prio.

   From here on, make no changes on a Prio 0.7 device. A change that isn't
   synced yet when another device opens Velvet can be overwritten by the
   migration.
2. **Back up the server.** Stop it, copy the data volume, start it again. Keep
   this copy until step 8. Your volume name is `<project>_sync-data`; find it
   with `docker volume ls`. Prio's own file used `name: prio`, so it is
   normally `prio_sync-data`.

   ```sh
   docker compose stop server
   docker run --rm -v prio_sync-data:/data:ro -v "$PWD":/backup alpine \
     tar czf /backup/prio-sync-backup.tar.gz -C /data .
   docker compose start server
   ```

3. **Export your tasks from a Prio 0.7 device.** Use one of these:
   - the old `prio` CLI: `prio export > prio-0.7-export.json`;
   - the Android app: Export, in Settings;
   - the web app: **Settings -> Data -> Export**.

   You compare the migrated data against this file in step 6. If you use
   Taskwarrior, also keep its own export: `task export > taskwarrior-before.json`.
4. **Keep the 24 words somewhere safe,** as always. Without them a backup of
   the server is useless.

## 2. Deploy the new server

1. In your compose stack, change the images to the Velvet ones, at the
   version of the Velvet release:

   ```yaml
   web:
     image: ghcr.io/porplehq/velvet-web:<version>
   server:
     image: ghcr.io/porplehq/velvet-sync:<version>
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
   `-wal` and `-shm` files) to `velvet-server.sqlite3` in the data folder (up to
   0.14.0; later versions refuse to start while only the old file is there). The
   log shows `velvet-server listening`. The root page says
   `Velvet server v<version>`.

Rolling back: restore the backup from step 1 and run the old Prio images
again. The renamed database is not opened by Prio servers.

## 3. Move the CLI

Build and install the new CLI from the renamed repository:

```sh
git clone https://github.com/porplehq/velvet && cd velvet
cargo install --locked --path crates/velvet-cli
```

The first `velvet` command moves your data folder `prio-cli` to `velvet-cli`
by itself (it prints "Moved your data from ... to ..."), session and key
included. Versions after 0.14.0 don't: they leave `prio-cli`, and the old
Taskwarrior line below, as they are.

**If you use Taskwarrior, do this before the first `velvet sync`:**

1. Upgrade Taskwarrior to 3.6 or later, and check with `task --version`.
   After the migration every repeat is a Taskwarrior `iterative` task, and
   older versions fail on `task all` and `task export`.
2. Run `velvet taskwarrior`. Prio 0.7's `prio taskwarrior` put a line
   `include .../prio-cli/taskwarrior.rc`, under the comment
   `# Prio sync (prio taskwarrior)`, in your taskrc. The folder is now
   `velvet-cli`, and Taskwarrior refuses to run while an included file is
   missing. `velvet taskwarrior` replaces that line, and its comment, with
   the new one. It asks first; `--yes` skips the question. It also writes the
   settings that hide Velvet's lists and settings from Taskwarrior's reports.
3. Check the include: `grep include ~/.taskrc` (or your taskrc path) must show
   the one in `velvet-cli`, and `task diag` must run without "Could not read
   include file".

Then open the data. This is the first migrating open, so step 1 must be done:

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

Agent tokens keep working: they talk to the same server and account. The
CLI's environment variables are renamed. Update scripts that set them:

| Prio 0.7          | Velvet              |
|-------------------|---------------------|
| `PRIO_TOKEN`      | `VELVET_TOKEN`      |
| `PRIO_DATA`       | `VELVET_DATA`       |
| `PRIO_SERVER`     | `VELVET_SERVER`     |
| `PRIO_CLIENT_ID`  | `VELVET_CLIENT_ID`  |
| `PRIO_KEY`        | `VELVET_KEY`        |
| `PRIO_KEY_FORMAT` | `VELVET_KEY_FORMAT` |

The old names are not read any more. A script that sets only `PRIO_SERVER`,
for example, gets "no server set".

## 4. Open the web app

The web app is served from the same domain. At its first load in a browser it
copies that browser's Prio data (tasks and sign-in) to Velvet's own names,
checks the copy, and only then deletes the Prio copy. A browser that was
signed in to Prio normally stays signed in. Versions after 0.14.0 don't copy
anything: they leave the Prio data where it is.

If it shows the welcome screen instead, choose **Set up with a code** and use
a setup code from another signed-in device (**Settings -> Account and devices
-> Set up another device**, or `velvet pair`). Check that the lists match what
the other devices show.

## 5. Install and pair the new Android app

The Velvet app has a new application id (`app.velvettasks`), so it installs
next to Prio instead of updating it.

1. Download `velvet-<version>-<abi>.apk` from
   [Releases](https://github.com/porplehq/velvet/releases) (most phones are
   `arm64-v8a`) and install it.
2. On a device that is signed in (the web app or the CLI), show a setup code:
   **Settings -> Account and devices -> Set up another device**, or
   `velvet pair`.
3. In the new app choose **Set up with a code** and scan or paste it. No
   password or key to type.

From now on, don't use the Prio app: it is still a Prio 0.7 device. In it,
list names read "Velvet list: ..." and repeats disappear, and a list renamed
there is never picked up by Velvet. Uninstall it as soon as the Velvet app
shows your tasks.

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

Opening Velvet on a device that still holds Prio 0.7 data migrates it, and
the first sync uploads the result. After that there is no Prio 0.7 copy left
to go back to, except the step 1 backup and export. Commands like
`velvet sync` and `velvet show` open the data too. The order:

1. **Step 1 comes first:** every Prio 0.7 device synced and no longer used,
   the server backed up, the tasks exported.
2. **Update every device** (steps 2, 3 and 5): the server, the web app, the
   CLI and the Android app. A Prio 0.7 device that syncs after the migration
   keeps writing old keys; Velvet fixes them after its next sync, but update
   those devices first.
3. **The first device to open the data migrates it.** Make that the CLI: run
   `velvet sync` and wait for it to finish. Then take a Velvet backup:
   `velvet export > velvet-backup.json` (format `velvet-backup`), and, if you
   use Taskwarrior, `velvet export --taskwarrior > velvet-taskwarrior.json`.
   The web and Android apps have a **Velvet backup** button in Settings.
4. **Then open the other devices,** one at a time. A device whose local copy
   was never migrated migrates it as if it were the oldest, so edits from
   already-migrated devices win when it syncs. The exception is a change it
   made in Prio 0.7 and never synced: that keeps the time it was made. Two
   devices that migrate in
   different time zones still end up with one copy, but one device at a time
   is the order to keep.
5. **Check the migrated data against the Prio 0.7 export:**
   - Lists: names and the number of tasks in each.
   - Repeats: they still repeat, and the next date is right.
   - Dates: compare a handful of tasks (`velvet show` and the app) with the
     export, especially date-only tasks and deadlines.
   - Subtasks sit under the right parent.
   - Starred tasks are still starred.

A device on an older Velvet that meets migrated data shows
`Update Velvet to keep syncing` and stops syncing. Exports still work there.

There is no rollback inside the app. To go back, you return the server **and**
the clients to Prio 0.7: the step 1 copy still holds `prio-server.sqlite3`, from
before the rename, so the Prio 0.7 server images apply to it again.

1. Stop the server and restore the step 1 copy (your volume is normally
   `prio_sync-data`, the file `prio-sync-backup.tar.gz`):

   ```sh
   docker compose stop server
   docker run --rm -v prio_sync-data:/data -v "$PWD":/backup alpine \
     sh -c 'rm -rf /data/* && tar xzf /backup/prio-sync-backup.tar.gz -C /data'
   docker run --rm -v prio_sync-data:/data alpine chown -R 65532:65532 /data
   ```

2. Put the old Prio 0.7 images back in your compose stack (and the old
   `PRIO_*` settings, healthcheck and Caddyfile), then `docker compose up -d`.
3. Reinstall Prio 0.7 on every device and sign in again; delete the Velvet
   copies. Changes made after the backup are lost.

## 7. Check

- `docker compose exec server velvet-server admin list` shows your accounts.
- A change made on one device shows up on the others (web, new Android app,
  `velvet sync && velvet show`).
- If you use Taskwarrior, `task sync` still works.
- Your backup from step 1 is still there.

## 8. Uninstall Prio

Once every device you use has Velvet and the check passed:

- uninstall the Prio app from the phone, if it is still there (its local copy
  is no longer needed; your tasks are on the server and in Velvet);
- remove the old `prio` binary (step 3);
- after a few days without trouble, delete the step 1 backup and, if you want,
  the old `prio-cli` leftovers (`velvet` leaves a `prio-cli` folder alone only
  when a `velvet-cli` folder already existed; it then says so).
