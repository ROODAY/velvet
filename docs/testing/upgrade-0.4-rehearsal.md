# Rehearsal: upgrading from 0.4.0 to 0.5.0

Run on 2026-12-13 (plan 6, Task 12), on throwaway data only: a throwaway
account on a local velvet-server in WSL Docker, on a named volume made for the
run, and temporary CLI data dirs. It follows
[Upgrading from 0.4](https://github.com/porplehq/velvet/blob/v0.14.0/docs/self-hosting.md#upgrading-from-04) and records what
happened.

## Builds

| Side | Build |
|---|---|
| 0.4.0 server | `ghcr.io/rooday/velvet-server:0.4.0` |
| 0.4.0 CLI | `cargo install --git https://github.com/ROODAY/velvet --tag v0.4.0 velvet-cli --locked --root <temp dir>` |
| 0.5.0 server | this branch, built as CI's image job builds it: `docker build -f deploy/server/Dockerfile -t velvet-server:0.5.0-rc .` (`GET /` answers `Velvet server v0.5.0`) |
| 0.5.0 CLI | this branch, `cargo build -p velvet-cli` |

Both servers ran with `SIGNUP=open` and `WEB_URL=http://localhost` on
`127.0.0.1:<port>`, with the volume at `/data`.

## Steps

1. **0.4.0, the account.** A signup through the account API, then device A:
   `velvet login` with the 0.4.0 CLI (the password and an empty key answer, so a
   new key). Two tasks from A, synced.
2. **Device B** with the 0.4.0 CLI, from `velvet pair` on A and `velvet join` on
   B. A task from B, synced both ways.
3. **A token and Allow Taskwarrior.** `velvet token create agent --scope
   account:read --scope taskwarrior`, and `velvet taskwarrior on`. An agent
   (`VELVET_TOKEN`, `VELVET_KEY`, `VELVET_SERVER` and its own `VELVET_DATA`) added a
   task and synced. The plain route answered `200` for the account's client id.
   Before the upgrade:
   ```
   ID  KIND    NAME      SCOPES
   1   device  signup    -
   2   device  device-a  -
   3   device  device-b  -
   4   token   agent     account:read,sync,taskwarrior

   EMAIL                   VERIFIED  CLIENT ID      SESSIONS  TASKWARRIOR  LAST SYNC
   rehearsal@example.test  no        <client id>    4         yes          <time>
   ```
4. **Stop and back up.** The 0.4.0 container stopped and removed, then
   `tar czf` of the volume from an `alpine` container (`-v <volume>:/data:ro`),
   as in [Backups](../self-hosting.md#backups).
5. **0.5.0 on the same volume.** It started and answered `Velvet server v0.5.0`.

## Checks

| Check | Result |
|---|---|
| Devices A and B, still on the 0.4.0 CLI, sync (B also uploads a new task) | `synced (no changes)`, `synced (changes sent)` |
| The 0.5.0 CLI on the same data dirs: A adds a task and syncs, B syncs | `synced (changes sent and received)`, `synced (changes received)`. B shows all six tasks: two from A before, one from B before, the agent's, B's from 0.4.0 after the upgrade, and A's after the upgrade. |
| The token (0.5.0 CLI, `VELVET_TOKEN`) | Syncs, and shows the same six tasks. |
| `GET me` with the token | `{"client_id":"<client id>","email":"rehearsal@example.test","email_verified":false,"key_format":2}`: no `allow_taskwarrior`. |
| `velvet devices` | The same four sessions; the token's scopes are now `account:read,sync` (the upgrade took `taskwarrior` out). |
| The plain route, same request as before | `404` (it was `200`): a Taskwarrior set up the 0.4 way stops. See the note below. |
| `admin list` | `EMAIL  VERIFIED  CLIENT ID  SESSIONS  LAST SYNC`, the account with 4 sessions. No TASKWARRIOR column. |
| The server log | Only `INFO velvet-server listening listen=0.0.0.0:8080 prefix=/`: no error, warning or panic. |
| `velvet taskwarrior --print` (0.5.0 CLI, on A) | The three settings. |
| 0.4.0 on a copy of the upgraded volume (`admin list`) | Refused, exit 1: `opening the database failed: the database has schema version 3; this build knows up to 2`. |
| Rollback: the step 4 backup restored to that copy (`chown -R 65532:65532`), then 0.4.0 `admin list` | Works: the account, 4 sessions, TASKWARRIOR `yes`. |

**Note (after the rehearsal):** 0.5.0 now answers the plain route with `401
sign_in_required`, not `404`: Taskwarrior 3.4 reads a `404` as "no new
versions" and prints `Success!`, so a Taskwarrior set up the 0.4 way would have
stopped silently. The rehearsal also showed `GET me` without
`allow_taskwarrior`, which 0.4 clients require; 0.5.0 now sends
`"allow_taskwarrior": false` until 1.0. Both changed after this record and
weren't rehearsed again; the server tests cover them.

Taskwarrior itself against 0.5.0, set up with `velvet taskwarrior`, is in
[taskwarrior-3.4.md](taskwarrior-3.4.md#050-velvet-taskwarrior).

## Not covered

- The web app and Android across the upgrade: their sync goes through the same
  session route the CLIs used, and the controller's manual pass covers them on
  0.5.0.
- An account still on key format 1: the server's tests cover the refusal
  (`the database has accounts on key format 1; …`, and the schema stays at 2).
- A Caddy-fronted stack with a `/sync` prefix: the CI image job's smoke test
  runs the image with `PREFIX=/sync`.

The containers and volumes were removed afterwards.
