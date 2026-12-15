# Rehearsal: upgrading from 0.3 to 0.4

Run on 2026-12-12 (accounts plan 5, Task 7), on throwaway data only: a throwaway
key, a throwaway account, WSL Docker, temporary CLI data dirs, a fresh Chrome
origin and the emulator. It follows [Upgrading from 0.3](https://github.com/ROODAY/velvet/blob/v0.4.0/docs/self-hosting.md#upgrading-from-03) (as of v0.4.0)
and the owner's runbook in the plan, and records what happened.

## Builds

| Side | Build |
|---|---|
| 0.3.1 CLI | `cargo build -p velvet-cli` at tag `v0.3.1` |
| 0.3.1 web | `ghcr.io/rooday/velvet-web:0.3.1` |
| 0.3.1 Android | debug APK built at tag `v0.3.1` (x86_64), on `Medium_Phone_API_36.0` |
| Stock server | `ghcr.io/gothenburgbitfactory/taskchampion-sync-server:0.7.1` |
| Migration CLI | `cargo build -p velvet-cli` at tag `migrate-from-0.3` |
| 0.4 server, web, Android, CLI | this branch after the legacy removal: `velvet-server:test` and `velvet-web:test` from `deploy/*/Dockerfile`, a debug APK, `cargo build -p velvet-cli` |

A debug APK on both sides keeps the same signing key, so `adb install -r`
upgrades the app with its data, as a release update does on a phone.

## A. The owner's setup: bind mount, `CLIENT_ID`, Traefik-style strip

Caddy on `:8080` stripped `/sync` and routed the rest to the web app. The stock
server ran with `CLIENT_ID` set and its data bind-mounted from a WSL folder.
The emulator reached it with `adb reverse tcp:8080 tcp:8080`.

1. **0.3.1 devices.** The 0.3.1 CLI made a key (`key-generate`) and added two
   lists, a subtask, a starred dated task, a timed task, a deadline, a weekly
   repeat and a completed task. The 0.3.1 web app and the 0.3.1 Android app
   joined with the key and added a task each. All three synced each other's
   tasks.
2. **Folder owner.** The stock image left the data folder as uid:gid
   **`1092:100`**.
3. **Swap without the chown.** velvet-server as `user: "1000:1000"` exited at
   once with `ERROR opening the database failed: unable to open database file:
   /data/velvet-server.sqlite3`. Nothing in the folder changed.
4. **Swap with the chown.** After `chown -R 1000:1000` on the folder it
   started. `admin orphans` listed the 0.3.1 client id, and `admin create-user
   … --client-id <id> --allow-taskwarrior` printed the set-password link. The
   0.3.1 CLI kept syncing on the plain route. It added a task here, and the
   export taken next (13 records) is the "before" snapshot.
5. **Web swap.** The web container moved to the 0.4 image. The set-password
   link opened in the 0.4 web app and set the password. The upgraded browser
   still held 0.3.1's `syncKey` and its tasks, and opened to **Welcome**.
6. **Migration CLI.** `velvet login --server … --email …`, run on a copy of the
   0.3.1 CLI's data dir, read the password from piped stdin on Windows. It
   signed in with **no key prompt**, `sync.key` was gone, and `velvet account`
   showed `key format: 1`.
7. **Web setup.** On Welcome, **Set up with a code** with a `velvet pair` code
   showed every task (7 open in My Tasks, 3 in Work, 1 completed) with no
   duplicates. `syncKey` was gone from its settings store.
8. **Android upgrade.** `adb install -r` of the 0.4 APK over the 0.3.1 app
   opened to **Welcome**. **Set up with a code** showed the same tasks with no
   duplicates. Secure storage held only the session and the encryption key: the
   0.3 `prioKey` was gone.
9. **Check.** Each device added one task, and all three saw all three. The
   export compared with the "before" snapshot by uuid and every property except
   `modified`: 13 of 13 unchanged, 0 missing, 3 new.
10. **`velvet taskwarrior off`.** The 0.3.1 CLI's next sync got
    `401 Unauthorized`. The 0.4 devices kept syncing.
11. **Key replacement**, with the 0.4 CLI: `velvet key rotate --yes`, with the
    password on stdin. It printed new words, `velvet account` showed a new client
    id and `key format: 2`, and `admin orphans` showed none, so the old rows
    were purged. The web app and Android both showed "Signed out. Sign in again
    to keep syncing." with their tasks kept.
    - A signed-out device offers **Sign in** (password, then the new key), not
      a setup code. The docs say so.
    - Both signed in again with the password and the new key. They then
      showed all tasks, and the export compared with "before" was again 13 of
      13 unchanged, plus the 3 new tasks.

## B. The generic compose: named volume

1. **0.3 stack.** `deploy/docker-compose.yml` and `Caddyfile` from before this
   plan ran with `VELVET_DOMAIN=localhost`. A scratch override published the sync
   port so the 0.3.1 CLI could seed it. The volume was `prio_sync-data`.
2. **Swap without the chown.** After `docker compose down` and swapping in the
   new files, `server` restart-looped with the same `unable to open database
   file` error.
3. **Swap with the chown.** After the documented `docker run --rm -v
   prio_sync-data:/data alpine chown -R 65532:65532 /data`, `server` came up.
   `admin orphans` listed the 0.3.1 client id, and
   `https://localhost/sync/` answered through Caddy.

## Notes

- `admin list` has no key-format column. Check a migrated account's format with
  `velvet account`.
- The emulator did not receive the host clipboard in this run, so codes and keys
  were typed with `adb shell input text` (quote the code: it contains `&`).
- Part B seeded the 0.3 server from the 0.3.1 CLI only; the web and Android
  sides were covered in part A. The 65532 owner is shown by the chown working,
  not by a `stat`.
- Only throwaway values were used. The containers, volumes, data folders and
  scratch worktrees were removed afterwards. The emulator app was uninstalled
  before the manual regression pass. The browser storage for
  `localhost:8080` was left in place: nothing serves that origin any more, and
  the manual pass used other origins.
