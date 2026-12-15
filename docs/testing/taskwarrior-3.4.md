# Taskwarrior 3.4 over the session route

Throwaway data only: a throwaway account on a local velvet-server in WSL Docker,
a temporary CLI data dir and taskrc, and Taskwarrior in a container. It checks
that a real Taskwarrior 3.x syncs with velvet-server through `<server>/s/<token>/`,
with an agent token that has only `sync`.

- [0.5.0: `velvet taskwarrior`](#050-velvet-taskwarrior) (plan 6, Task 12): the
  current check.
- [The first check](#the-first-check-040) (plan 6, Task 1), against 0.4.0 with
  the settings written by hand. It found the trailing `/`.

## Running the check

`tool/taskwarrior/check.sh` runs every check unattended and exits 0 when they
all pass. Run it in WSL (or on Linux), next to the Docker engine: the
Taskwarrior container mounts the script's temp dir at the same path, so the
`include` line that `velvet taskwarrior` writes works in there. It needs a Linux
`velvet`. In WSL, from the repository on the Windows drive, a separate target
dir keeps it away from the Windows build:

```sh
CARGO_TARGET_DIR=$HOME/velvet-tw-target cargo build -p velvet-cli --locked
docker build -f deploy/server/Dockerfile -t velvet-server:dev .
export VELVET_CHECK_PASSWORD=<throwaway> VELVET_BIN=$HOME/velvet-tw-target/debug/velvet
tool/taskwarrior/check.sh velvet-server:dev                                   # Taskwarrior 3.5 (debian:sid)
TW_IMAGE=velvet-tw-upstream:3.4.2 tool/taskwarrior/check.sh velvet-server:dev   # Taskwarrior 3.4.2
```

A release tag works in place of the image (`check.sh 0.5.0` runs
`ghcr.io/rooday/velvet-server:0.5.0`). Debian has no 3.4.x, so the 3.4.2 image
is built from upstream's Dockerfile. A git-URL build context doesn't work,
because the Dockerfile runs `git clean`:

```sh
git clone --branch v3.4.2 https://github.com/GothenburgBitFactory/taskwarrior.git /tmp/tw-3.4.2
docker build -f /tmp/tw-3.4.2/docker/task.dockerfile -t velvet-tw-upstream:3.4.2 /tmp/tw-3.4.2
docker run --rm velvet-tw-upstream:3.4.2 task --version   # 3.4.2
rm -rf /tmp/tw-3.4.2
```

## 0.5.0: `velvet taskwarrior`

Run on 2026-12-13 (plan 6, Task 12) against this branch's velvet-server image,
built as CI's image job builds it (`docker build -f deploy/server/Dockerfile .`,
`Velvet server v0.5.0`), with this branch's CLI built for Linux in WSL.
`check.sh` exited 0 with both Taskwarrior 3.4.2 and 3.5.0.

| Check | 3.4.2 | 3.5.0 |
|---|---|---|
| `velvet taskwarrior --yes` with `$TASKRC` set: prints ``Taskwarrior is set up. Run `task sync`.`` and adds `include <data dir>/taskwarrior.rc` to that file; the URL ends in `/s/<token>/` | ok | ok |
| `task sync` both ways ("from velvet" in `task list`, "from tw" in `velvet show`) | ok | ok |
| `task rc.sync.server.url=<the URL without its /> sync` | exit 2, `<server>/s/v1/client/… responded with 401 Unauthorized` | `Success!` (3.5 keeps the token) |
| `velvet devices revoke <id>`, then `task sync` | exit 2, `401 Unauthorized` | exit 2, `401 Unauthorized` |
| `velvet --json taskwarrior --yes` again: a new token, the include line not added twice, `task sync` works | ok | ok |
| `velvet key rotate` prints "Taskwarrior was signed out. To set it up again: …" | ok | ok |
| `velvet taskwarrior --yes` after the rotation, then `task sync` with the old replica | exit 2, `410 Gone` | exit 2, `410 Gone` |
| Recovery: move `~/.task/taskchampion.sqlite3` aside, `task sync`: both tasks back, a new task reaches `velvet show` | ok | ok |

So the server's `401` on `<prefix>/s/v1/client/*` does its job: a sync URL
without the trailing `/` now fails loudly on 3.4.2, where 0.4.0 answered `404`
and Taskwarrior printed `Success!`.

## The first check (0.4.0)

Run on 2026-12-13 (plan 6, Task 1), with the three settings written by hand
(`velvet token create`, `velvet account`, `velvet key show --raw --yes-show-key`).
`check.sh` drove this check then; it has since moved to `velvet taskwarrior`.

### Result

Both directions work, the `include` line works, and a revoked token fails
clearly. **The URL must end in `/`:**

```
sync.server.url=<server>/s/<token>/
sync.server.client_id=<the account's client id>
sync.encryption_secret=<the key, 43 characters>
```

Without the trailing `/`, Taskwarrior 3.4.2 drops the last path segment (the
token) when it adds `v1/client/…`, so it asks for `<server>/s/v1/client/…`.
velvet-server 0.4.0 answers that with 404, which Taskwarrior takes as "no new
versions": `task sync` prints `Success!` and syncs nothing, in either
direction. Taskwarrior 3.5.0 keeps the token either way. With the `/`, both
versions reach `<server>/s/<token>/v1/client/…`.

### Builds

| Side | Build |
|---|---|
| Server | `ghcr.io/rooday/velvet-server:0.4.0`, `SIGNUP=open`, `WEB_URL=http://localhost`, a fresh volume |
| CLI | `cargo build -p velvet-cli` on `main` after v0.4.0 (docs-only changes since the tag) |
| Taskwarrior 3.4.2 | upstream's `docker/task.dockerfile` at tag `v3.4.2` (Ubuntu 24.04 base) |
| Taskwarrior 3.5.0 | Debian's `taskwarrior` package, `3.5.0+dfsg-3+b3`, in `debian:sid` |

Debian has no 3.4.x: `trixie` has `2.6.2+dfsg-1+b1`, `sid` has
`3.5.0+dfsg-3+b3`, and `experimental` lists no other version. So 3.4.2
came from upstream's Dockerfile ([the block above](#running-the-check)). The
checks ran on both versions.

### Steps

1. **Account.** The CLI has no signup command, so the account comes from the
   signup API: `POST <server>/account/api/signup` with
   `{"email","password","device_name"}`. Then
   `velvet --data <tmp> login --server <server> --email <email>`, with the
   password and an empty key answer (a new key).
2. `velvet --data <tmp> add "from velvet"`, `velvet --data <tmp> sync`,
   `velvet --data <tmp> token create Taskwarrior` (scope `sync` only), and
   `velvet --data <tmp> key show --raw --yes-show-key`.
3. In the Taskwarrior container, the three settings in `/root/velvet.rc` and only
   `include /root/velvet.rc` in `/root/.taskrc`.

### Checks

**Velvet to Taskwarrior.** `task sync` prints `Success!`, and `task list` shows
"from velvet". The `include` line is enough.

**Taskwarrior to Velvet.** `task add "from tw"`, `task sync`, then
`velvet --data <tmp> sync` and `velvet --data <tmp> show` lists "from tw".

**Taskwarrior's URL.** Its error messages show the URL it used:
`<server>/s/<token>/v1/client/get-child-version/<version>`. So TaskChampion
adds `v1/client/…` after the token, as inferred (with the `/`, see above).

**Revoked token.** `velvet --data <tmp> devices revoke <token id>`, then
`task sync` exits 2 with:

```
Failed to synchronize with server: Server Error: <server>/s/<token>/v1/client/get-child-version/<version> responded with 401 Unauthorized
```

**Key replacement.** `velvet --data <tmp> key rotate` signs out every other
device and **revokes every token**, Taskwarrior's too. With the old settings,
`task sync` fails with the same `401 Unauthorized`. With a new token, the new
client id and the new key in `/root/velvet.rc`, `task sync` exits 2 with:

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
`velvet show`. Changes Taskwarrior made after the rotation and never synced stay
only in the `.old` file.

**taskrc lookup (3.4.2).** `task diag` reports `$TASKRC` first, then
`~/.taskrc`, then `$XDG_CONFIG_HOME/task/taskrc` (default
`~/.config/task/taskrc`). With none of them and its offer to create
`~/.taskrc` declined, it stops with `Cannot proceed without rc file.`

### Notes

- Taskwarrior prints the whole URL, token included, on every sync
  (`Syncing with sync server at <server>/s/<token>/`) and in its errors.
- `check.sh local` uses a server already running on the Docker host, at
  `VELVET_SERVER` (default `http://127.0.0.1:8080`). The Taskwarrior container
  uses the host's network, so it reaches the same URL.
