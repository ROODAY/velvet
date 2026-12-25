# velvet-sync image

`ghcr.io/porplehq/velvet-sync`: velvet-server (`crates/velvet-server`), Velvet's server. It runs the
TaskChampion sync protocol (upstream `taskchampion-sync-server` 0.7.1's, in-process, on the same
SQLite database) behind accounts, serves the account API the apps sign in with, and after each
successful upload sends a content-free "sync now" message (encrypted Web Push, for UnifiedPush) to
the account's other devices and to their open live connections. There is no separate sync server.

The image is `gcr.io/distroless/cc-debian12:nonroot` with the one binary: no shell, runs as
`nonroot`.

- **Port:** `8080`.
- **Volume:** `/data` (`DATA_DIR`) holds both databases:
  - `taskchampion-sync-server.sqlite3`: the sync data (encrypted task history), in the stock sync
    server's schema. A data directory the stock server wrote opens as is, but no account owns its
    data (see [Moving from taskchampion-sync-server](#moving-from-taskchampion-sync-server)).
  - `velvet-server.sqlite3`: accounts, sessions, invites, email links, pairing grants, pending key
    rotations, push registrations (with their keys) and the server's VAPID signing key.

  Back up the whole volume: losing it loses the tasks stored on the server and every account. A
  bind mount must be writable by uid `65532` (`nonroot`).
- **If velvet-server is down, sync is down** for every device, Taskwarrior included.

## Environment

| Variable               | Default        | Meaning |
| ---------------------- | -------------- | ------- |
| `WEB_URL`              | (required)     | The web app's `http(s)://` address, e.g. `https://tasks.example.com`. Every emailed or printed link opens it. |
| `SIGNUP`               | `closed`       | Who may create accounts: `closed` (only the operator, `admin create-user`), `invite` (with an invite code), `open` (anyone). |
| `SMTP_URL`             | unset          | SMTP server, e.g. `smtps://user:pass@mail.example.com:465`. Set it with `SMTP_FROM`, or neither: without them no email is sent (no address confirmation, no self-service reset). |
| `SMTP_FROM`            | unset          | Sender, e.g. `Velvet <velvet@example.com>`. |
| `LISTEN`               | `0.0.0.0:8080` | Address to listen on. |
| `PREFIX`               | empty          | Path the routes are mounted under (see [The prefix](#the-prefix)). |
| `DATA_DIR`             | `/data`        | Directory of the two databases. Outside the image the default is `/var/lib/velvet-server`. |
| `TRUST_FORWARDED`      | `false`        | Take the client IP for rate limits from the rightmost `X-Forwarded-For` entry instead of the socket peer. Only behind a proxy that sets it. |
| `ALLOW_HTTP_ENDPOINTS` | `false`        | Accept `http://` push endpoints. Dev only; endpoints must be `https://` otherwise. |
| `ENDPOINT_HOSTS`       | any host       | Comma-separated push endpoint hosts allowed to register (see [Endpoint hosts](#endpoint-hosts)). Your ntfy's host, or `ntfy.sh`. |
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
| `RATE_LOGIN_IP_PER_MIN`      | `30`    | Sign-ins per IP per minute, and separately as many reset requests. |
| `RATE_SIGNUP_PER_HOUR`       | `5`     | Signups per IP per hour. |
| `RATE_RESET_PER_HOUR`        | `3`     | Reset emails per address per hour. |
| `RATE_RESEND_PER_HOUR`       | `3`     | Verification resends per session per hour. |
| `RATE_PAIR_PER_MIN`          | `10`    | Pairing-code redemptions per IP per minute. |
| `PASSWORD_MIN_LENGTH`        | `8`     | Minimum password length in characters; can't be set below 8. Passwords are at most 1024 bytes, with no composition rules. |
| `ARGON2_M_KIB`               | `19456` | Argon2id memory cost; can't be set below the default. |
| `ARGON2_T`                   | `2`     | Argon2id iterations; can't be set below the default. |
| `ARGON2_P`                   | `1`     | Argon2id parallelism; can't be set below the default. |
| `HASH_CONCURRENCY`           | CPU count, at least `2` | Password hashes running at once; each needs `ARGON2_M_KIB` of memory. A request that waits over 5 seconds for a slot gets `503` with `Retry-After: 5`; sign-in and password changes then show a "busy" message to try again. |
| `SYNC_WRITE_BUDGET_MIB`      | `256`   | Memory, in MiB, that sync uploads (add-version, add-snapshot) may hold at once. An upload takes about its size, or all of it when it declares none; one that waits over 5 seconds gets `503` with `Retry-After: 5`; periodic sync tries again on its own. |
| `REQUIRE_EMAIL_CONFIRMATION` | `true`  | `true`/`false`. Only meaningful with SMTP: an account must confirm its address before it signs in or syncs. |

Instant sync's live connections (`GET push/events`) take three limits; unlike the rest, `0` is
allowed and turns the live channel off (the route then answers `404`; phone pushes are
unaffected). Defaults:

| Variable                        | Default | Meaning |
| ------------------------------- | ------- | ------- |
| `MAX_EVENT_STREAMS_PER_SESSION` | `10`    | Open streams per session; a new one closes the session's oldest. |
| `MAX_EVENT_STREAMS_PER_ACCOUNT` | `200`   | Open streams per account; a new one closes the account's oldest. |
| `MAX_EVENT_STREAMS`             | `10000` | Open streams on the server; past it a new one gets `503 busy` (`Retry-After: 5`). |

Raising the Argon2 costs never breaks existing passwords: each hash carries its own parameters.

## Routes

All relative to `PREFIX`, except `/healthz`. Anything else is `404`.

- `GET <PREFIX>/`: `Velvet server v<version>`.
- `GET /healthz` (always at the root, outside `PREFIX`): `200 ok`.

### Sync

The TaskChampion protocol, exactly upstream 0.7.1's: `POST v1/client/add-version/<parent>`,
`GET v1/client/get-child-version/<parent>`, `POST v1/client/add-snapshot/<version>` and
`GET v1/client/snapshot`, with the `X-Client-Id` header, bodies up to 100 MiB, and
`Cache-Control: no-store, max-age=0` on every answer. One route leads to it:

- **Session route** `<PREFIX>/s/<session token>/v1/client/*`, for the apps and Taskwarrior: their
  sync URL is `https://tasks.example.com/sync/s/<token>/`. The token must be a live session of an
  enabled account, and `X-Client-Id` that account's client id (or, during a key rotation, the
  pending id, for the device that began it). Refusals: `401 signed_out` (unknown or revoked
  session), `403 wrong_client` (another id), `403 account_disabled`, `403 email_unconfirmed`,
  `403 missing_scope` (a token without `sync`); while a rotation is pending, writes to the old id
  get `423 rotation_in_progress`. A successful upload pushes the account's other devices (an
  upload to a rotation's pending id pushes nobody). Taskwarrior syncs here with an agent token
  (`velvet taskwarrior`, or Set up Taskwarrior in the apps).
- `<PREFIX>/s/v1/client/*`, a session URL without its token, gets `401 sign_in_required`.
  Taskwarrior 3.4.2 drops the last path segment of a `sync.server.url` without a trailing slash,
  and would otherwise report success while syncing nothing.

There is no plain route (`<PREFIX>/v1/client/*`) since 0.5: it gets `401 sign_in_required` too,
so a Taskwarrior still set up on it fails instead of reporting success (it reads `404` as "no new
versions").

A rotation stops blocking writes once the device that began it is signed out (sign-out, a
password change or reset that revoked it): nobody can finish it then. `rotate/abort` from any
device, or a new `rotate/begin`, clears what it left.

### Account API

`<PREFIX>/account/api/*`, JSON in and out, bodies up to 16 KiB. Authenticated calls take
`Authorization: Bearer <session token>`. Errors are `{"error": "<code>", "message": "<text>"}`;
`429 rate_limited` carries `Retry-After`.

| Route                  | Auth              | Does |
| ---------------------- | ----------------- | ---- |
| `GET info`             | none              | `{signup, smtp, email_confirmation, version, push, vapid_public_key}`. `push` is always `true` on 0.7; a client that doesn't see it neither registers nor opens the stream. `vapid_public_key` is the server's VAPID public key (base64url, uncompressed P-256 point), which a device hands its push distributor. |
| `POST signup`          | none              | `{email, password, device_name, invite?}` → `201 {token, client_id, key_format}`. `403 signup_closed`, `403 invite_invalid`, `400 name_invalid`, `400 email_invalid` (also for an address over 254 bytes). An invite is used up by the signup it creates, or by a decoy; a `409 email_taken` leaves it unused. |
| `POST login`           | none              | `{email, password, device_name}` → `{token, client_id, key_format}`. `401 wrong_credentials`, `400 name_invalid`. |
| `POST logout`          | session           | Revokes the calling session: `204`. Its live connections are told to sync, then closed (no push: the caller asked for it). |
| `GET me`               | `account:read`    | `{email, email_verified, client_id, key_format, allow_taskwarrior}`. `key_format` is always `2`; `allow_taskwarrior` is always `false`, for 0.4 clients (gone at 1.0). |
| `GET sessions`         | `account:read`    | The account's sessions (devices and tokens). |
| `DELETE sessions/<id>` | session           | Revokes a session: the caller's own, or another with `devices:write`. `204`. |
| `POST tokens`          | `tokens:write`    | `{name, scopes, expires_days?, expires_ms?}` (30 or 90 days, or a time) → `201 {token, id}`: an agent token. `400 name_invalid`. |
| `POST password`        | device + password | `{password, new_password, revoke?}` (session ids) → `204`: sets the password and revokes those sessions, all or nothing. |
| `POST password/check`  | device + password | `{password}` → `204`: checks the password, nothing else. |
| `POST verify`          | none              | `{token}` from a verification link → `204`. `400 token_invalid`. |
| `POST verify/resend`   | session           | A new verification link if the address is still unconfirmed: `202`. |
| `POST reset/request`   | none              | `{email}` → `202`, whether or not the address has an account; with SMTP, a confirmed address gets a reset link. `429 rate_limited` past `RATE_LOGIN_IP_PER_MIN` requests from one IP. |
| `POST reset/confirm`   | none              | `{token, new_password}` → `204`: sets the password, confirms the address, revokes every session, and uses up the account's other email links, all or nothing. The link stays usable after an error such as `503 busy`. |
| `POST pair`            | `pair`            | `201 {grant, expires_ms}`: a single-use pairing code. The code gives a full device session that never expires, even from an agent token that does: grant `pair` only to what you'd trust as a device. |
| `POST pair/redeem`     | none              | `{grant, device_name}` → a device session, as `login` gives. `400 grant_invalid`, `400 name_invalid`. |
| `POST rotate/begin`    | device + password | `{password}` → `{pending_client_id}`: starts a key rotation; the old id is write-blocked. |
| `POST rotate/commit`   | device + password | `{password}` → `{client_id, key_format}`, from the device that began it: other sessions and tokens (Taskwarrior's too) are revoked and the old id's data purged (by the hourly sweep if that fails or the server stops first). |
| `POST rotate/abort`    | device + password | `{password}` → `204`: drops a pending rotation and what was uploaded for it. |
| `POST delete`          | device + password | `{password}` → `204`: purges the account's sync data, then deletes the account. |

"device + password": a device session (an agent token gets `403 device_required`) and the
account's password (`401 wrong_password`). Names (`device_name`, token `name`) are trimmed and
1 to 100 characters, else `400 name_invalid`. Token scopes: `sync`, `account:read`, `devices:write`,
`tokens:write`, `pair`; a device session has them all. (0.5 dropped the `taskwarrior` scope; the
upgrade takes it out of existing tokens.)

### Push registration

- `POST <PREFIX>/push/register` with `Authorization: Bearer <session token>` and the body
  ```json
  {"transport":"unifiedpush","endpoint":"https://…","p256dh":"<base64url>","auth":"<base64url>"}
  ```
  adds or refreshes the session's registration: `204`. `p256dh` is the device's P-256 public key
  (65 bytes, uncompressed) and `auth` its 16-byte auth secret, both from the UnifiedPush
  subscription; both are required. `DELETE` removes it: `204`. The session needs `sync`. `400` for
  bad input (bad keys, an endpoint host outside `ENDPOINT_HOSTS`, `http://` without
  `ALLOW_HTTP_ENDPOINTS`), `413` for a body over 4 KiB.
- **Pushes:** `POST <endpoint>` with the body `{"t":"sync"}` encrypted per RFC 8291
  (`Content-Encoding: aes128gcm`, a fresh key and salt per message, one record), with the headers
  `TTL: 3600`, `Urgency: high` and `Authorization: vapid t=<jwt>, k=<public key>` (RFC 8292, signed
  with the server's VAPID key; the JWT's `aud` is the endpoint's origin). At most one per device
  every 5 s; pushes inside the window are merged into one sent when it ends (so a sign-out notice
  can arrive up to about 5 s after the revoke). `404`/`410` from the endpoint deletes the
  registration; other failures are tried 3 times in all (1 s, then 2 s apart) and then dropped.
  Registrations not refreshed for 30 days are deleted; at most 20 per account (the least recently
  registered is dropped). Revoking a session removes its registration.
- **Notify before revoking:** every revoke in the running server (sign-out, revoking a device or
  token, a password change's `revoke` list, a password reset, a key replacement's commit, account
  deletion) first reads the affected sessions' registrations and open streams, revokes, then sends
  each one a push and a `sync` event and closes the streams. `velvet-server admin` runs in another
  process and doesn't: those devices learn on their next sync.

### Live events

`GET <PREFIX>/push/events` with `Authorization: Bearer <session token>` (scope `sync`) answers
`200 text/event-stream` (`Cache-Control: no-store`, `X-Accel-Buffering: no`). Each message is
`event: sync` with empty data; a comment line is sent every 25 s to keep proxies from closing the
connection. An upload sends `sync` to every open stream of the account except the uploading
session's own, at most one per 5 s per stream. The stream closes when its session is revoked or
expires, and on server shutdown; it lives in memory, so a restart drops it and clients reconnect.
Answers: `401` (unknown or revoked session), `403` (a token without `sync`), `404` when the channel is off
(`MAX_EVENT_STREAMS*` set to `0`), `429 rate_limited` past 20 connects per minute per session,
`503 busy` past `MAX_EVENT_STREAMS`. A reverse proxy must not buffer it or time it out (see
[`docs/self-hosting.md`](../../docs/self-hosting.md#instant-sync)).

## Logs

velvet-server's own logs never contain session tokens (a `/s/<token>/` path segment is logged as
`/s/<token>/`), client ids (only an 8-hex-digit hash), endpoints or bodies.

**A reverse proxy's access log is another matter.** The session token is part of the sync URL's
path, so a proxy that logs request paths writes tokens to its log. A leaked token gives what a
leaked password gives (the account's encrypted data; revoke it by signing that session out). Keep
access logging off for `/sync/s/*`, or redact that path segment.

## Operator commands

The same binary, run in the container. They work on the databases in `DATA_DIR` directly, so the
server needn't be running, and are safe while it is:

```sh
docker compose exec velvet-server velvet-server admin <command>
```

| Command | Does |
| ------- | ---- |
| `create-user <email>` | Creates an account without a password and prints `Created <email>. Set-password link (valid 7 days): <WEB_URL>/#/reset?token=…`. You never choose or see the password; opening the link also confirms the address. |
| `invite [--expires <days>]` | `SIGNUP=invite`: `Invite link (valid N days): <WEB_URL>/#/signup?invite=…`. `SIGNUP=open`: the plain signup link. `SIGNUP=closed`: an error. |
| `reset-link <email>` | `Reset link for <email> (valid 24 hours): …`, to pass on. |
| `disable <email>`, `enable <email>` | A disabled account can't sign in or sync; its data stays. |
| `delete <email> --yes` | Purges the account's sync data (and a pending rotation's), then deletes the account. Without `--yes` it changes nothing and exits 1 with an error asking for `--yes`. |
| `list` | `EMAIL  VERIFIED  CLIENT ID  SESSIONS  LAST SYNC`, one row per account. Last sync is the latest use of any of its sessions, in UTC. |
| `orphans` | Client ids in the sync database that no account owns (left from before accounts), one per line, then the count. Deletes nothing. |

Each exits 0, or 1 with the error on stderr.

### Moving from taskchampion-sync-server

velvet-server opens the stock server's data directory as is (the files must belong to uid `65532`:
run `docker run --rm -v <volume>:/data alpine chown -R 65532:65532 /data` once), but since 0.5 no
account can take over the data stored there: `admin orphans` lists its client id. A Prio 0.3
install upgrades through prio-server 0.4.x first, as described
[in the v0.4.0 guide](https://github.com/porplehq/velvet/blob/v0.4.0/docs/self-hosting.md#upgrading-from-03).

### Upgrading the account database

0.7.0 moves it to schema version 5 (push keys and the VAPID key). After that, 0.6.0 refuses the
database ("the database has schema version 5; this build knows up to 4"), so take a backup first.
Steps: [`docs/self-hosting.md`](../../docs/self-hosting.md#upgrading-from-06).

0.6.0 moves it to schema version 4 (a stable id per account). After that, 0.5.0 refuses the
database ("the database has schema version 4; this build knows up to 3"), so take a backup first.
Steps: [`docs/self-hosting.md`](../../docs/self-hosting.md#upgrading-from-05).

0.5.0 moves `velvet-server.sqlite3` to schema version 3 on its first start. It refuses to start if
an account is still on key format 1 ("the database has accounts on key format 1; upgrade through
prio-server 0.4.x and run `prio key rotate` on each, then start 0.5"), and changes nothing then.
After the upgrade, 0.4.0 refuses the database ("the database has schema version 3; this build
knows up to 2"), so the way back is a backup taken before. Steps:
[`docs/self-hosting.md`](../../docs/self-hosting.md#upgrading-from-04).

## The prefix

The reverse proxy routes the sync path (the web app uses `<origin>/sync`) to velvet-server. Set
`PREFIX` to match what arrives at velvet-server:

- the proxy **strips** `/sync` (Caddy `handle_path /sync/*`, Traefik `StripPrefix`): leave
  `PREFIX` empty;
- the proxy **keeps** it (Caddy `handle /sync/*`, a Traefik router without the middleware): set
  `PREFIX=/sync`.

Either way a device syncs through `https://tasks.example.com/sync/s/<token>/`, calls
`https://tasks.example.com/sync/account/api/…` and registers at
`https://tasks.example.com/sync/push/register` (and opens `…/sync/push/events`).

## Endpoint hosts

By default any `https://` endpoint can be registered by any signed-in device, so velvet-server will
POST an encrypted (`aes128gcm`) "sync now" message to a URL of a user's choosing. On a public deployment, set `ENDPOINT_HOSTS` to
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
  test: ["CMD", "/usr/local/bin/velvet-server", "healthcheck"]
```

## Tags

As for velvet-web: a release tag `vX.Y.Z` publishes `X.Y.Z`, `X.Y` and `latest`; pushes to `main`
publish `main` and `sha-<short>` only.

Build locally from the repository root: `docker build -f deploy/server/Dockerfile -t velvet-server .`
