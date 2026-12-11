# prio-server image

`ghcr.io/rooday/prio-server`: prio-server (`crates/prio-server`), Prio's server. It runs the
TaskChampion sync protocol (upstream `taskchampion-sync-server` 0.7.1's, in-process, on the same
SQLite database) behind accounts, serves the account API the apps sign in with, and after each
successful upload sends a content-free "sync now" UnifiedPush message to the account's other
devices. There is no separate sync server. Design:
`docs/superpowers/specs/2026-12-10-accounts-design.md` and
`docs/superpowers/specs/2026-12-07-instant-sync-design.md`.

The image is `gcr.io/distroless/cc-debian12:nonroot` with the one binary: no shell, runs as
`nonroot`.

- **Port:** `8080`.
- **Volume:** `/data` (`DATA_DIR`) holds both databases:
  - `taskchampion-sync-server.sqlite3`: the sync data (encrypted task history), in the stock sync
    server's schema. A data directory the stock server wrote is read as is: mount it here to move
    from `taskchampion-sync-server` to prio-server.
  - `prio-server.sqlite3`: accounts, sessions, invites, email links, pairing grants, pending key
    rotations and push registrations.

  Back up the whole volume: losing it loses the tasks stored on the server and every account. A
  bind mount must be writable by uid `65532` (`nonroot`).
- **If prio-server is down, sync is down** for every device and every Taskwarrior client.

## Environment

| Variable               | Default        | Meaning |
| ---------------------- | -------------- | ------- |
| `WEB_URL`              | (required)     | The web app's `http(s)://` address, e.g. `https://tasks.example.com`. Every emailed or printed link opens it. |
| `SIGNUP`               | `closed`       | Who may create accounts: `closed` (only the operator, `admin create-user`), `invite` (with an invite code), `open` (anyone). |
| `SMTP_URL`             | unset          | SMTP server, e.g. `smtps://user:pass@mail.example.com:465`. Set it with `SMTP_FROM`, or neither: without them no email is sent (no address confirmation, no self-service reset). |
| `SMTP_FROM`            | unset          | Sender, e.g. `Prio <prio@example.com>`. |
| `LISTEN`               | `0.0.0.0:8080` | Address to listen on. |
| `PREFIX`               | empty          | Path the routes are mounted under (see [The prefix](#the-prefix)). |
| `DATA_DIR`             | `/data`        | Directory of the two databases. Outside the image the default is `/var/lib/prio-server`. |
| `TRUST_FORWARDED`      | `false`        | Take the client IP for rate limits from the rightmost `X-Forwarded-For` entry instead of the socket peer. Only behind a proxy that sets it. |
| `ALLOW_HTTP_ENDPOINTS` | `false`        | Accept `http://` push endpoints. Dev only; endpoints must be `https://` otherwise. |
| `ENDPOINT_HOSTS`       | any host       | Comma-separated push endpoint hosts allowed to register (see [Endpoint hosts](#endpoint-hosts)). |
| `ALLOW_ANY_CLIENT`     | `false`        | **Tests only.** Lets any client id that no account owns sync on the plain route, without an account. |
| `LOG_LEVEL`            | `info`         | `error`, `warn`, `info`, `debug` or `trace`. Other crates log at `warn` and above only. |

Booleans take `true`/`false`, `1`/`0`, `yes`/`no` or `on`/`off`. An invalid value is a start-up
error naming the variable.

### Operator settings

Link lifetimes, rate limits, password rules and the Argon2 cost. Each is a positive whole number;
zero or an unparsable value is a start-up error naming the variable.

| Variable                     | Default | Meaning |
| ---------------------------- | ------- | ------- |
| `VERIFY_LINK_DAYS`           | `7`     | Lifetime of an email verification link. |
| `RESET_LINK_HOURS`           | `1`     | Lifetime of a password reset link a user asks for. |
| `ADMIN_RESET_LINK_HOURS`     | `24`    | Lifetime of an `admin reset-link` link. |
| `SET_PASSWORD_LINK_DAYS`     | `7`     | Lifetime of the set-password link `admin create-user` prints. |
| `INVITE_DAYS`                | `7`     | Lifetime of an invite (`admin invite` without `--expires`). |
| `PAIRING_MINUTES`            | `10`    | Lifetime of a pairing code (single use). |
| `UNCONFIRMED_DAYS`           | `7`     | Decoy sessions are deleted after this; with confirmation on, so are accounts whose address is still unconfirmed (unless they hold sync data). |
| `RATE_LOGIN_PER_MIN`         | `10`    | Sign-ins per (IP, email) per minute. |
| `RATE_LOGIN_IP_PER_MIN`      | `30`    | Sign-ins per IP per minute. |
| `RATE_SIGNUP_PER_HOUR`       | `5`     | Signups per IP per hour. |
| `RATE_RESET_PER_HOUR`        | `3`     | Reset emails per address per hour. |
| `RATE_RESEND_PER_HOUR`       | `3`     | Verification resends per session per hour. |
| `RATE_PAIR_PER_MIN`          | `10`    | Pairing-code redemptions per IP per minute. |
| `PASSWORD_MIN_LENGTH`        | `8`     | Minimum password length in characters; can't be set below 8. Passwords are at most 1024 bytes, with no composition rules. |
| `ARGON2_M_KIB`               | `19456` | Argon2id memory cost; can't be set below the default. |
| `ARGON2_T`                   | `2`     | Argon2id iterations; can't be set below the default. |
| `ARGON2_P`                   | `1`     | Argon2id parallelism; can't be set below the default. |
| `REQUIRE_EMAIL_CONFIRMATION` | `true`  | `true`/`false`. Only meaningful with SMTP: an account must confirm its address before it signs in or syncs. |

Raising the Argon2 costs never breaks existing passwords: each hash carries its own parameters.

## Routes

All relative to `PREFIX`, except `/healthz`. Anything else is `404`.

- `GET <PREFIX>/`: `Prio server v<version>`.
- `GET /healthz` (always at the root, outside `PREFIX`): `200 ok`.

### Sync

The TaskChampion protocol, exactly upstream 0.7.1's: `POST v1/client/add-version/<parent>`,
`GET v1/client/get-child-version/<parent>`, `POST v1/client/add-snapshot/<version>` and
`GET v1/client/snapshot`, with the `X-Client-Id` header, bodies up to 100 MiB, and
`Cache-Control: no-store, max-age=0` on every answer. Two routes lead to it:

- **Session route** `<PREFIX>/s/<session token>/v1/client/*`, the one the apps use: their sync
  URL is `https://tasks.example.com/sync/s/<token>`. The token must be a live session of an
  enabled account, and `X-Client-Id` that account's client id (or, during a key rotation, the
  pending id, for the device that began it). Refusals: `401 signed_out` (unknown or revoked
  session), `403 wrong_client` (another id), `403 account_disabled`, `403 email_unconfirmed`,
  `403 missing_scope` (a token without `sync`); while a rotation is pending, writes to the old id
  get `423 rotation_in_progress`. A successful upload pushes the account's other devices (an
  upload to a rotation's pending id pushes nobody).
- **Plain route** `<PREFIX>/v1/client/*`, for Taskwarrior: `X-Client-Id` must be an enabled
  account's with Allow Taskwarrior on, else `401 sign_in_required` (or `403 account_disabled`,
  `403 email_unconfirmed`); while a rotation is pending, writes get `423 rotation_in_progress`.
  A successful upload pushes every device of the account.

A rotation stops blocking writes once the device that began it is signed out (sign-out, a
password change or reset that revoked it): nobody can finish it then. `rotate/abort` from any
device, or a new `rotate/begin`, clears what it left.

### Account API

`<PREFIX>/account/api/*`, JSON in and out, bodies up to 16 KiB. Authenticated calls take
`Authorization: Bearer <session token>`. Errors are `{"error": "<code>", "message": "<text>"}`;
`429 rate_limited` carries `Retry-After`.

| Route                  | Auth              | Does |
| ---------------------- | ----------------- | ---- |
| `GET info`             | none              | `{signup, smtp, email_confirmation, version}`. |
| `POST signup`          | none              | `{email, password, device_name, invite?}` → `201 {token, client_id, key_format}`. `403 signup_closed`, `403 invite_invalid`, `400 name_invalid`. An invite is used up by the signup it creates, or by a decoy; a `409 email_taken` leaves it unused. |
| `POST login`           | none              | `{email, password, device_name}` → `{token, client_id, key_format}`. `401 wrong_credentials`, `400 name_invalid`. |
| `POST logout`          | session           | Revokes the calling session: `204`. |
| `GET me`               | `account:read`    | `{email, email_verified, client_id, key_format, allow_taskwarrior}`. |
| `GET sessions`         | `account:read`    | The account's sessions (devices and tokens). |
| `DELETE sessions/<id>` | session           | Revokes a session: the caller's own, or another with `devices:write`. `204`. |
| `POST tokens`          | `tokens:write`    | `{name, scopes, expires_days?, expires_ms?}` (30 or 90 days, or a time) → `201 {token, id}`: an agent token. `400 name_invalid`. |
| `POST password`        | device + password | `{password, new_password, revoke?}` (session ids) → `204`. |
| `POST password/check`  | device + password | `{password}` → `204`: checks the password, nothing else. |
| `POST taskwarrior`     | `taskwarrior`     | `{on}` → `{allow_taskwarrior}`: the plain route's switch. |
| `POST verify`          | none              | `{token}` from a verification link → `204`. `400 token_invalid`. |
| `POST verify/resend`   | session           | A new verification link if the address is still unconfirmed: `202`. |
| `POST reset/request`   | none              | `{email}` → always `202`; with SMTP, a confirmed address gets a reset link. |
| `POST reset/confirm`   | none              | `{token, new_password}` → `204`: sets the password, confirms the address, revokes every session, and uses up the account's other email links. |
| `POST pair`            | `pair`            | `201 {grant, expires_ms}`: a single-use pairing code. The code gives a full device session that never expires, even from an agent token that does: grant `pair` only to what you'd trust as a device. |
| `POST pair/redeem`     | none              | `{grant, device_name}` → a device session, as `login` gives. `400 grant_invalid`, `400 name_invalid`. |
| `POST rotate/begin`    | device + password | `{password}` → `{pending_client_id}`: starts a key rotation; the old id is write-blocked. |
| `POST rotate/commit`   | device + password | `{password}` → `{client_id, key_format}`, from the device that began it: other sessions are revoked, Allow Taskwarrior is turned off and the old id's data purged. |
| `POST rotate/abort`    | device + password | `{password}` → `204`: drops a pending rotation and what was uploaded for it. |
| `POST delete`          | device + password | `{password}` → `204`: purges the account's sync data, then deletes the account. |

"device + password": a device session (an agent token gets `403 device_required`) and the
account's password (`401 wrong_password`). Names (`device_name`, token `name`) are trimmed and
1 to 100 characters, else `400 name_invalid`. Token scopes: `sync`, `account:read`, `devices:write`,
`tokens:write`, `pair`, `taskwarrior`; a device session has them all.

### Push registration

- `POST <PREFIX>/push/register` with `Authorization: Bearer <session token>` and the body
  `{"transport":"unifiedpush","endpoint":"https://…"}` adds or refreshes the session's
  registration: `204`. `DELETE` removes it: `204`. The session needs `sync`. `400` for bad input,
  `413` for a body over 4 KiB.
- **Pushes:** `POST <endpoint>` with the body `{"t":"sync"}`. At most one per device every 5 s;
  pushes inside the window are merged into one sent when it ends. `404`/`410` from the endpoint
  deletes the registration; other failures are tried 3 times in all (1 s, then 2 s apart) and
  then dropped. Registrations not refreshed for 30 days are deleted; at most 20 per account (the
  least recently registered is dropped). Revoking a session removes its registration.

## Logs

prio-server's own logs never contain session tokens (a `/s/<token>/` path segment is logged as
`/s/<token>/`), client ids (only an 8-hex-digit hash), endpoints or bodies.

**A reverse proxy's access log is another matter.** The session token is part of the sync URL's
path, so a proxy that logs request paths writes tokens to its log. A leaked token gives what a
leaked password gives (the account's encrypted data; revoke it by signing that session out). Keep
access logging off for `/sync/s/*`, or redact that path segment.

## Operator commands

The same binary, run in the container. They work on the databases in `DATA_DIR` directly, so the
server needn't be running, and are safe while it is:

```sh
docker compose exec prio-server prio-server admin <command>
```

| Command | Does |
| ------- | ---- |
| `create-user <email> [--client-id <uuid>] [--allow-taskwarrior]` | Creates an account without a password and prints `Created <email>. Set-password link (valid 7 days): <WEB_URL>/#/reset?token=…`. You never choose or see the password; opening the link also confirms the address. `--client-id` attaches sync data already stored under that id (the account is `key_format = 1`, and its address counts as confirmed, so the builds syncing that id keep syncing); refused if another account owns the id. `--allow-taskwarrior` turns the plain route on. |
| `invite [--expires <days>]` | `SIGNUP=invite`: `Invite link (valid N days): <WEB_URL>/#/signup?invite=…`. `SIGNUP=open`: the plain signup link. `SIGNUP=closed`: an error. |
| `reset-link <email>` | `Reset link for <email> (valid 24 hours): …`, to pass on. |
| `disable <email>`, `enable <email>` | A disabled account can't sign in or sync; its data stays. |
| `delete <email> --yes` | Purges the account's sync data (and a pending rotation's), then deletes the account. Without `--yes` it changes nothing and exits 1 with an error asking for `--yes`. |
| `list` | `EMAIL  VERIFIED  CLIENT ID  SESSIONS  TASKWARRIOR  LAST SYNC`, one row per account. Last sync is the latest use of any of its sessions, in UTC. |
| `orphans` | Client ids in the sync database that no account owns (left from before accounts), one per line, then the count. Deletes nothing. |

Each exits 0, or 1 with the error on stderr.

### Moving from taskchampion-sync-server

No data moves:

1. Run prio-server on the sync server's data volume (mounted at `/data`).
2. `prio-server admin create-user <email> --client-id <existing client id> --allow-taskwarrior`
   (`prio key-info` shows the client id, never the secret). `--allow-taskwarrior` keeps the
   0.3.x builds syncing on the plain route during the move; the address counts as confirmed, so
   they keep syncing with email confirmation on too.
3. Open the printed link and set a password; then sign in on each device.
4. When every device is on the new build, turn Allow Taskwarrior off. To use Taskwarrior, rotate
   the key first (a migrated account's key can't be typed into Taskwarrior, and the rotation
   turns the switch off), then turn it on again.

## The prefix

The reverse proxy routes the sync path (the web app uses `<origin>/sync`) to prio-server. Set
`PREFIX` to match what arrives at prio-server:

- the proxy **strips** `/sync` (Caddy `handle_path /sync/*`, Traefik `StripPrefix`): leave
  `PREFIX` empty;
- the proxy **keeps** it (Caddy `handle /sync/*`, a Traefik router without the middleware): set
  `PREFIX=/sync`.

Either way a device syncs through `https://tasks.example.com/sync/s/<token>`, calls
`https://tasks.example.com/sync/account/api/…` and registers at
`https://tasks.example.com/sync/push/register`.

## Endpoint hosts

By default any `https://` endpoint can be registered by any signed-in device, so prio-server will
POST `{"t":"sync"}` to a URL of a user's choosing. On a public deployment, set `ENDPOINT_HOSTS` to
the distributor your devices use: your ntfy host (`ENDPOINT_HOSTS=ntfy.example.com`) or the public
one (`ENDPOINT_HOSTS=ntfy.sh`).

- Entries are comma-separated and match the endpoint's host exactly, ignoring case (the port isn't
  part of it).
- An entry with a leading dot, `.example.com`, allows any subdomain of `example.com` but not
  `example.com` itself; list both to allow both.
- A registration with any other host is refused with `400`.
- Private and tailnet addresses aren't blocked, so an ntfy on a tailnet works (list its hostname or
  address).

## Health check

The image has no shell or curl; the binary checks itself (`/healthz` on the `LISTEN` port):

```yaml
healthcheck:
  test: ["CMD", "/usr/local/bin/prio-server", "healthcheck"]
```

## Tags

As for prio-web: a release tag `vX.Y.Z` publishes `X.Y.Z`, `X.Y` and `latest`; pushes to `main`
publish `main` and `sha-<short>` only.

Build locally from the repository root: `docker build -f deploy/server/Dockerfile -t prio-server .`
