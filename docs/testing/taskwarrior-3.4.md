# Taskwarrior 3.4 over the session route

Run on 2026-12-13 (plan 6, Task 1), on throwaway data only: a throwaway account
on a local prio-server in WSL Docker, a temporary CLI data dir, and Taskwarrior
in a container. It checks that a real Taskwarrior 3.x syncs with prio-server
through `<server>/s/<token>`, with an agent token that has only `sync`.

`tool/taskwarrior/check.sh` repeats every check below unattended and exits 0
when they all pass:

```sh
PRIO_CHECK_PASSWORD=<throwaway> tool/taskwarrior/check.sh 0.4.0
PRIO_CHECK_PASSWORD=<throwaway> TW_IMAGE=<taskwarrior 3.4 image> tool/taskwarrior/check.sh 0.4.0
```

## Result

Both directions work, the `include` line works, and a revoked token fails
clearly. **The URL must end in `/`:**

```
sync.server.url=<server>/s/<token>/
sync.server.client_id=<the account's client id>
sync.encryption_secret=<the key, 43 characters>
```

Without the trailing `/`, Taskwarrior 3.4.2 drops the last path segment (the
token) when it adds `v1/client/…`, so it asks for `<server>/s/v1/client/…`.
prio-server 0.4.0 answers that with 404, which Taskwarrior takes as "no new
versions": `task sync` prints `Success!` and syncs nothing, in either
direction. Taskwarrior 3.5.0 keeps the token either way. With the `/`, both
versions reach `<server>/s/<token>/v1/client/…`.

## Builds

| Side | Build |
|---|---|
| Server | `ghcr.io/rooday/prio-server:0.4.0`, `SIGNUP=open`, `WEB_URL=http://localhost`, a fresh volume |
| CLI | `cargo build -p prio-cli` on `main` after v0.4.0 (docs-only changes since the tag) |
| Taskwarrior 3.4.2 | upstream's `docker/task.dockerfile` at tag `v3.4.2` (Ubuntu 24.04 base) |
| Taskwarrior 3.5.0 | Debian's `taskwarrior` package, `3.5.0+dfsg-3+b3`, in `debian:sid` |

Debian has no 3.4.x: `trixie` has `2.6.2+dfsg-1+b1`, `sid` has
`3.5.0+dfsg-3+b3`, and `experimental` lists no other version. So 3.4.2
came from upstream's Dockerfile (a plain `git clone --branch v3.4.2`, then
`docker build -f docker/task.dockerfile .`; a git-URL build context fails,
because the Dockerfile runs `git clean`). The checks ran on both versions.

## Steps

1. **Account.** The CLI has no signup command, so the account comes from the
   signup API: `POST <server>/account/api/signup` with
   `{"email","password","device_name"}`. Then
   `prio --data <tmp> login --server <server> --email <email>`, with the
   password and an empty key answer (a new key).
2. `prio --data <tmp> add "from prio"`, `prio --data <tmp> sync`,
   `prio --data <tmp> token create Taskwarrior` (scope `sync` only), and
   `prio --data <tmp> key show --raw --yes-show-key`.
3. In the Taskwarrior container, the three settings in `/root/prio.rc` and only
   `include /root/prio.rc` in `/root/.taskrc`.

## Checks

**Prio to Taskwarrior.** `task sync` prints `Success!`, and `task list` shows
"from prio". The `include` line is enough.

**Taskwarrior to Prio.** `task add "from tw"`, `task sync`, then
`prio --data <tmp> sync` and `prio --data <tmp> show` lists "from tw".

**Taskwarrior's URL.** Its error messages show the URL it used:
`<server>/s/<token>/v1/client/get-child-version/<version>`. So TaskChampion
adds `v1/client/…` after the token, as inferred (with the `/`, see above).

**Revoked token.** `prio --data <tmp> devices revoke <token id>`, then
`task sync` exits 2 with:

```
Failed to synchronize with server: Server Error: <server>/s/<token>/v1/client/get-child-version/<version> responded with 401 Unauthorized
```

**Key replacement.** `prio --data <tmp> key rotate` signs out every other
device and **revokes every token**, Taskwarrior's too. With the old settings,
`task sync` fails with the same `401 Unauthorized`. With a new token, the new
client id and the new key in `/root/prio.rc`, `task sync` exits 2 with:

```
Failed to synchronize with server: Server Error: <server>/s/<token>/v1/client/get-child-version/<version> responded with 410 Gone
```

Recovery, after writing the new settings:

```sh
mv ~/.task/taskchampion.sqlite3 ~/.task/taskchampion.sqlite3.old
task sync
task list
```

Both tasks come back, and a task added in Taskwarrior afterwards reaches
`prio show`. Changes Taskwarrior made after the rotation and never synced stay
only in the `.old` file.

**taskrc lookup (3.4.2).** `task diag` reports `$TASKRC` first, then
`~/.taskrc`, then `$XDG_CONFIG_HOME/task/taskrc` (default
`~/.config/task/taskrc`). With none of them and its offer to create
`~/.taskrc` declined, it stops with `Cannot proceed without rc file.`

## Notes

- Taskwarrior prints the whole URL, token included, on every sync
  (`Syncing with sync server at <server>/s/<token>/`) and in its errors.
- `check.sh local` uses a server already running on the Docker host:
  `PRIO_SERVER` is the server as the CLI sees it and `TW_SERVER` as the
  container sees it (default `http://host.docker.internal:8080`).
