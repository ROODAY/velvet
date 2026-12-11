# Accounts: email and password, plus an encryption key

Design, 2026-12-10. Item D of [`handoff-next.md`](../handoff-next.md). Billing comes after D and builds on it; it is not designed here.

## Why

Today an account is a `prio1:` sync key: `{server URL, client id, 32-byte secret}`. The client id is the server's only credential, and the same string both opens the server and decrypts the data. The owner finds this unfriendly, and a hosted service (and later billing) needs real accounts: something to sign in to, reset, and attach a subscription to.

The model is Beeper's (Matrix's): **the password signs you in to a server; a separate encryption key decrypts your data.** The password never touches encryption, so the server can't read tasks even if a password is weak or leaked.

## Decisions (owner, 2026-12-10)

1. **Two separate secrets.** Email + password authenticate to the server (and later billing). The encryption key decrypts. The key is entered as 24 words, as a raw string, or arrives through a QR code / pasted code that sets up the whole device at once.
2. **The username is an email address,** everywhere.
3. **Taskwarrior keeps working,** through a per-account switch that lets the account's client id sync without signing in.
4. **Signup modes are supersets:** `closed` (operator creates accounts) ⊂ `invite` (plus signup through invite links carrying a one-time code) ⊂ `open` (plus public signup; an "invite" in open mode is just the plain signup link). The operator can create accounts in every mode.
5. **Password reset by emailed link** the operator never sees.
6. **A device stays signed in until it signs out.** Changing the password signs out other sessions: the change screen lists every session and token, all selected by default, and the user can untick ones to keep.
7. **Agents get revocable tokens** created from a signed-in device, with GitHub-style scopes (see "Tokens and scopes"). Revoked on password change like any session (subject to 6).
8. **Key rotation** exists: re-encrypt everything under a new key and a new client id, purge the old data from the server, sign everything out. A few minutes is acceptable.
9. **Account deletion, data export, and CLI/agent sign-in** are in D.
16. **Rotation blocks writes.** While a rotation is pending, the server refuses writes to the old client id; other devices show "Sync paused: your encryption key is being replaced."
17. **Accounts everywhere.** New Prio builds sync only through a Prio server and an account; syncing with a stock taskchampion-sync-server or with a bare key is dropped. Local-only use (no server) stays. Taskwarrior keeps its per-account route.
10. **CLI sign-in** in D is `prio login` (typed email, password, key) and `prio join <code>` (a code pasted from another device's Settings). A terminal QR flow is a follow-up.
11. **Strict CSP stays** (`connect-src 'self'`). The web app syncs with the server at its own origin; phones and the CLI can point anywhere.
12. **Hosted web users trust the operator's served code.** That is the hosted trade-off; the code is open source and self-hosting is the alternative.
13. **Architecture: one Prio server** that embeds upstream's sync protocol core as a library (`taskchampion-sync-server-core` 0.7.1), replacing the separate sync server container and prio-push's proxy. *Amended 2026-12-10:* the HTTP layer and the SQLite storage are Prio's own, in axum (prio-push's framework), because upstream's server crate says it is not a public interface ("not meant to be used outside of the binaries, and its interface may change without warning") and upstream's `taskchampion-sync-server-storage-sqlite` 0.7.1 uses rusqlite 0.32, which can't be linked alongside TaskChampion 3.2's rusqlite 0.41 (Cargo's `links = "sqlite3"` conflict, checked). actix-web is not used.
14. **The session token travels in the sync URL path** (`<server>/s/<token>/v1/client/...`) because TaskChampion 3.2's sync client can't send extra headers. A custom-headers option upstream is a follow-up; the server will accept both once it ships.
15. **Purging an account's data** is a delete in Prio's own sync storage (below). A delete endpoint upstream is a follow-up.
18. **Dependencies approved:** `taskchampion-sync-server-core` (=0.7.1), `argon2`, `lettre`, `zxcvbn`. Token hashing uses `ring` (already in the tree through TaskChampion); rate limiting is hand-written.

## Goals

1. Accounts on the Prio server: signup (per mode), sign-in, sessions, tokens, password change and reset, email verification, deletion.
2. Every sync request from a Prio client is authorized by a session; Taskwarrior access is opt-in per account.
3. Clients (CLI, web, Android) sign in, hold a session and the key, and set up new devices by QR or pasted code.
4. Key rotation and account deletion that remove the old data from the server.
5. The owner's devices move to an account with no task loss and no data upload.
6. One container for the whole backend; self-hosting stays one compose file.

## Non-goals

- Billing, quotas, plans: next item.
- Terminal QR pairing for the CLI, browser-approval device flow, passkeys, 2FA: later.
- An admin web UI: operators use the server binary's CLI.
- Rewriting history in place: rotation always uses a new client id.
- iOS (deferred project-wide).

## Anti-goals (failure even if it works)

- The server, or anyone with its database, a log, or a password, can read tasks.
- Any path around the session check to the sync handlers, other than the opt-in Taskwarrior route.
- A migration step that uploads, wipes, or re-encrypts the owner's real tasks.
- Encryption derived from the password.
- The operator seeing or setting a user's password.

## Architecture

### The Prio server (`crates/prio-server`)

`crates/prio-push` becomes `crates/prio-server` (binary `prio-server`, image `ghcr.io/rooday/prio-server`), staying on axum. *(Designer's call: the rename, since it is no longer only a push relay. prio-push's image was never deployed by the owner, so it is retired.)* The streaming proxy (`proxy.rs`) is deleted: sync runs in-process.

- **Sync protocol:** `taskchampion_sync_server_core::Server::new(ServerConfig::default(), storage)` does the protocol logic (versions, conflicts, snapshot urgency). Prio's axum handlers are the HTTP layer, matching upstream 0.7.1's four endpoints exactly: `POST v1/client/add-version/{parent}`, `GET v1/client/get-child-version/{parent}`, `POST v1/client/add-snapshot/{version}`, `GET v1/client/snapshot`, with their content types (`application/vnd.taskchampion.history-segment`, `application/vnd.taskchampion.snapshot`), headers (`X-Client-Id`, `X-Version-Id`, `X-Parent-Version-Id`, `X-Snapshot-Request: urgency=low|high`), the 100 MiB body limit, and status codes (`409` with the expected parent on conflict, `404`/`410` for get-child-version, `404` for no snapshot, `400` for a bad or empty body). Unknown clients are created on first add-version (upstream's `create_clients = true`); the gate (below) decides which client ids get that far. Upstream's handler tests are ported (MIT, credited).
- **Storage:** Prio's own `Storage` implementation on rusqlite 0.41, with upstream 0.7.1's schema exactly (`clients`, `versions`, index `versions_by_parent`; file `taskchampion-sync-server.sqlite3` in `DATA_DIR`), so the owner's data volume is reused unchanged. Upstream's storage tests are ported (MIT, credited). A compatibility test syncs through a stock `taskchampion-sync-server` 0.7.1 binary, then opens its data directory with Prio's storage and syncs on. Accounts, sessions and push registrations live in a separate `prio-server.sqlite3` in the same directory. The purge (`DELETE` from `versions` and `clients` for a client id) is a method of this storage.
- **Pinned:** `taskchampion-sync-server-core = "=0.7.1"`.

### Routes

All under the configured prefix, which is the server URL a device stores (A's `ServerUrl`, e.g. `https://tasks.example.com/sync`):

| Route | What |
|---|---|
| `<prefix>/s/<token>/v1/client/*` | Sync for a session. The gate checks the token, then that `X-Client-Id` is the session account's client id, or its pending rotation id (rotating session only). Otherwise `401`. |
| `<prefix>/v1/client/*` | Sync without a session (Taskwarrior, old builds). Allowed only if `X-Client-Id` belongs to an account with **Allow Taskwarrior** on. Otherwise `401`. |
| `<prefix>/account/api/*` | JSON account API (below). |
| `<prefix>/push/*` | Push registration from B, now authorized by session. |
| `/healthz` | Health, outside the prefix. |

After a `200` from add-version on either route, the server queues pushes for the account's other registered devices (B's logic, now a direct call). The session route identifies the sending device, so B's `/d/<device-id>` path is not needed; the instant-sync spec gets an amendment saying so.

The web app keeps being served by prio-web at `/` on the same origin. Caddy/Traefik route `/sync/*` to prio-server. Billing, later, goes on its own origin so payment-provider scripts never run where the key lives.

### Tokens in paths

Session tokens are 32 random bytes, base64url, stored server-side only as SHA-256 hashes. Because they appear in request paths:
- prio-server's own request logging replaces the token segment with `<token>`;
- `docs/self-hosting.md` warns that reverse-proxy access logs record paths and shows how to keep them off or redact them for `/sync/s/`;
- a leaked token gives what a leaked password gives: encrypted blobs, revocable by signing that session out.

### Data model (`prio-server.sqlite3`)

*(Field-level shape is the builder's; this is what must exist.)*
- **accounts:** id, email (unique, case-folded), email_verified, password hash (Argon2id, PHC string), client_id, key_format (below), allow_taskwarrior, disabled, created.
- **sessions:** id, account, token hash, kind (`device` | `token`), name ("Pixel 8", "claude on desktop"), scopes (tokens only), expires (tokens only, optional), created, last used. Device sessions never expire (decision 6).
- **invites:** code hash, created by, expires, used.
- **email tokens:** purpose (`verify` | `reset`), token hash, account, expires (verify 7 days, reset 1 hour), used.
- **pairing grants:** grant hash, account, created by session, expires (10 minutes), used. Single use.
- **rotations:** account, pending client id, started by session, started.
- **push registrations:** moved from prio-push, keyed by session instead of B's device id.

### Account API

JSON over `<prefix>/account/api/`. All write calls are rate-limited per IP and per email. The reset request answers the same whether or not the email has an account. With email confirmation on (below), signup answers the same too; without it, signup answers `409 email_taken` for an existing address and is rate-limited. *(Owner, 2026-12-10.)*

- `signup {email, password, invite?}` → per mode. Creates the account with a fresh client id and `key_format = 2`, plus a session. If SMTP is configured, sends a verification link.
- `login {email, password, device_name}` → `{token, client_id, key_format}`.
- `logout` (current session).
- `me` → email, verified, allow_taskwarrior, client_id, key_format.
- `sessions` → list; `sessions/<id>` DELETE → revoke.
- `tokens {name, scopes, expires?}` → creates a `token` session, returns it once (see "Tokens and scopes").
- `password {current, new, revoke: [session ids]}`. The client sends every other session by default (decision 6).
- `reset/request {email}`, `reset/confirm {token, new_password}`. Confirm revokes all sessions.
- `verify {token}`.
- `pair` → a pairing grant for the current account; `pair/redeem {grant, device_name}` → a session, like login.
- `taskwarrior {on}`.
- `rotate/begin` → a pending client id; `rotate/commit`; `rotate/abort` (below).
- `delete {password}` → deletes the account, its sessions and registrations, and purges its client data.

### Tokens and scopes

Like GitHub's tokens: each token has a name, a set of scopes chosen at creation, and an optional expiry (none, 30, 90 days, or a date). Device sessions have every scope. *(The scope list is the designer's proposal; the owner asked for GitHub-style permissions.)*

| Scope | Allows |
|---|---|
| `sync` | Sync (the session route) and push registration. Always included. |
| `account:read` | `me`, `sessions` (list). |
| `devices:write` | Revoke other sessions and tokens. |
| `tokens:write` | Create tokens, with at most the creating token's own scopes. |
| `pair` | Create pairing grants (a grant becomes a full device session, so this is as strong as a device). |
| `taskwarrior` | Turn Allow Taskwarrior on or off. |

Never available to a token, whatever its scopes: password change, account deletion, key rotation. These need a device session **and** the current password in the request, like GitHub's sudo mode. Any token can sign itself out. The server checks scopes on every account API call and answers `403 {"missing_scope": ...}`; the CLI with `PRIO_TOKEN` reports the missing scope. Settings → Devices lists tokens with their scopes, last use and expiry.

**Operator settings** *(owner, 2026-12-10)*: every rate limit and link lifetime is an environment variable with the value given here as its default; the minimum password length is configurable but never below 8; Argon2 cost can only be raised. The server README lists them.

Password rules (NIST SP 800-63B, revision 4, as the reference): at least 8 characters, at least 64 accepted, no composition rules. Every client shows a **zxcvbn strength meter** (the Rust `zxcvbn` crate in prio-core, approved by the owner; check what it adds to the wasm download) that warns about weak or common passwords and lets the user decide; the server enforces only the 8-character floor. Argon2id with at least OWASP's minimum parameters. *(Builder's call on exact numbers.)*

### Email

Optional SMTP settings (`SMTP_URL`, `SMTP_FROM`) and `WEB_URL` (the address emailed links point to; links open the web app, which calls the API).
- **With SMTP:** signup sends a verification link; `reset/request` sends a reset link, but only to verified addresses.
- **Confirm before sync** *(owner, 2026-12-10)*: on by default when SMTP is set (`REQUIRE_EMAIL_CONFIRMATION=false` turns it off; without SMTP it can't apply). Prio stays local-first: the app keeps working on the device; only the server waits.
  - Signup returns a session at once, for a new and an existing address alike. For an existing address it is a **decoy** session tied to no account (with a random client id), and the real owner gets "Someone tried to sign up with your address. If it was you, sign in instead." (at most once a day per address).
  - Until the address is confirmed, sync and the account API (except `logout` and `verify/resend`) answer `403 email_unconfirmed`, for real and decoy sessions alike. Clients show "Confirm your email to start syncing. Your tasks are safe on this device." and pick up the confirmation on their next normal sync attempt; no extra polling.
  - Clicking the link confirms the account on the server. Opening a reset or set-password link also confirms the address.
  - Signing in to an unconfirmed account answers like a wrong password; clients word that answer "Couldn't sign in. Check your password, or confirm your email first." when the server reports confirmation is on.
  - Unconfirmed accounts and decoy sessions are deleted after `UNCONFIRMED_DAYS` (7), freeing the address.
- **Without SMTP:** no email is sent; the operator CLI makes reset links (below). The web app hides "Forgot password?" when the server reports no SMTP (`account/api/info`).

### Signup modes and the operator CLI

`SIGNUP=closed|invite|open` (default `closed`). `account/api/info` reports the mode so clients show or hide "Create account".

Operator subcommands of the same binary, run with `docker compose exec prio-server prio-server admin ...`, working on the database directly:
- `create-user <email> [--client-id <uuid>] [--allow-taskwarrior]`: prints a one-time "set your password" link (a reset token), so the operator never chooses or sees the password. `--client-id` attaches existing sync data (migration).
- `invite [--expires 7d]`: an invite link with a code; in `open` mode, prints the plain signup link.
- `reset-link <email>`: a one-time reset link to pass on.
- `disable <email>`, `enable <email>`, `delete <email>` (with purge), `list` (email, verified, client id, sessions, last sync).
- `orphans`: client ids in the sync database that no account owns (left over from before accounts).

## The encryption key

The key is the account's 32-byte secret. It never leaves devices, except inside QR codes and pasted codes the user moves between their own devices.

- **Display forms:**
  - **24 words:** BIP39 English encoding of the 32 bytes (with its checksum). The primary form.
  - **Raw string:** base64url of the 32 bytes, 43 characters.
  - Both are accepted wherever a key is entered; so is a legacy `prio1:` key (its secret is used; its client id must match the account's).
- **How TaskChampion gets it, by `key_format`** (stored per account, not secret, returned at sign-in):
  - **1 (legacy):** the 32 raw bytes, as today. Existing accounts keep this, so migration moves no data.
  - **2 (new accounts and every rotation):** the ASCII bytes of the 43-character raw string. Taskwarrior's `sync.encryption_secret` is a config string, so only this format can be typed into Taskwarrior. *(Inferred from Taskwarrior passing the string's bytes; the builder verifies against Taskwarrior 3 before relying on it.)* A format-1 account that wants Taskwarrior rotates first; the Taskwarrior settings screen says so.
- **Checking a key:** after sign-in, before saving the key, the core fetches the account's first version or snapshot and tries to decrypt it. A failure says "This key doesn't unlock this account's tasks." An account with no data yet accepts any key (the first device of a new account generates it).
- **Storage per device,** next to the session token and the server URL, with the protection each platform already uses for the key: CLI data dir files, web worker's IndexedDB settings, Android `flutter_secure_storage`. `PRIO_KEY` and `PRIO_TOKEN` environment variables for the CLI in containers.

### Pairing code and QR

`prio://pair?server=<url>&grant=<grant>&key=<raw string>`, shown as a QR and as copyable text in Settings → Devices → "Set up another device". It creates a pairing grant (10 minutes, single use). Scanning or pasting it on a new device redeems the grant for a session and stores the key: no typing. Old `prio://join?...&key=prio1:...` links from older builds are accepted as "sign in to this server, then use this key".

## Flows

### First device, new account
Server address (prefilled with the web app's own origin) → Create account (email, password, invite code if needed) → the device generates a key and shows the 24 words with "Save these in your password manager. Without them, nobody can recover your tasks." → the user confirms → the device uploads its tasks (an empty server, so A's upload path applies) and syncs.

### Another device
Either scan/paste a pairing code, or: server address → Sign in → enter the key (words or string) → key check → sync.

### Signing out
On the device: **Sign out** (revokes the session; keeps local tasks and the key, so signing back in needs only the password) or **Sign out and remove this device's data** (also deletes local tasks and the key). *(Builder's call: two options, since the first matches decision 6 and the second is what a shared or lost-and-found device needs.)* A device whose session was revoked remotely gets `401` and shows "Signed out. Sign in again to keep syncing."; its tasks and key stay.

### Password change and reset
Change: current + new password, then the session list with every other session ticked. Reset (email or operator link): sets a new password and revokes every session. Neither touches the key or the data.

### Allow Taskwarrior
Settings → Account → Taskwarrior. Turning it on shows the three Taskwarrior settings: `sync.server.url` (the server URL), `sync.server.client_id`, `sync.encryption_secret` (the raw string; format-2 accounts only). Turning it off cuts every Taskwarrior at once. A leaked client id with the switch on is handled by rotating.

### Key rotation
Settings → Account → Replace encryption key, on a device that has synced:
1. `rotate/begin` reserves a new client id; the gate accepts it for this session only.
2. The device generates a new key (format 2) and uploads all its tasks under the new client id (A's `upload_to_server` path).
3. `rotate/commit`: the account switches to the new client id and `key_format = 2`, the old client's rows are purged, every other session is revoked, Taskwarrior is switched off.
4. The device shows the new 24 words.

While the rotation is pending, the gate refuses `add-version` and `add-snapshot` for the old client id (`423`, which the core maps to "Sync paused: your encryption key is being replaced."); reads still work. A crash or failure before commit leaves the old key working; `rotate/abort` (or a new `begin`) discards the pending client's rows. Rotation protects future data only: anyone who synced with the old key keeps what they have. The UI says so.

**Other devices afterwards.** They are signed out. One that had unsynced changes meets, once signed in with the new key, a history that isn't its own. Measured on 2026-12-10 with throwaway tests against a local sync server, comparing each method with what plain sync (no rotation) produced on the same edits:

| Method | Cases that differ from plain sync |
|---|---|
| A's **Merge** | Reverts newer edits from other devices and revives deleted tasks (it rebuilds the whole replica as new changes). |
| A's **KeepRemote** (server wins) | Loses every unsynced edit. |
| Export, then import by task id | 5 of 8: the device's stale values overwrite newer edits and undo deletes. An import only knows final values, not what the device last saw, so it can't tell its own edits from stale data. |
| Replay unsynced edits on top | Every conflict goes to the replayed edit, even an older one. |
| Re-upload with original edit times | Not possible: a replica's operation log has only its own edits, not the times of edits it received by sync. |
| Catch up on the old history first | 0 of 7, but needs TaskChampion's private history-segment format, or a grace period with writes under the old key. Rejected by the owner (no private formats). |
| **Replay with a conflict check (chosen)** | **1 of 8**, the rare case below. Public APIs only. |

**The chosen method: replay with a conflict check.**
1. Read the device's unsynced operations (`StorageTxn::unsynced_operations`, public). Group them per (task, property): the value the device last saw (the first edit's `old_value`), its final value, and its last edit time. Skip `modified`.
2. Take the new history into a fresh replica.
3. For each edit, look at the server's current value:
   - equal to what the device last saw: nobody else changed it, so apply;
   - equal to the device's final value: nothing to do;
   - otherwise both changed it: the later wins, using the server task's `modified` time against the edit's time.
4. Tasks the device created are created; edits to a task the server no longer has (and the device didn't create) are skipped. Commit, then sync.

Cases tested (all matched plain sync, on both devices, except the last): an older edit losing to a newer one elsewhere; a newer edit beating an older one; an edit on another property of a task deleted elsewhere (both apply); a completion against a later delete (delete wins); an older edit losing to a third device's newer edit that the rotating device had received by sync; an untouched task; a task created offline. **The miss:** another device edited the same property *before* the offline edit and a different property of that task *after* it. `modified` then looks newer, so the other device's value wins where plain sync keeps the offline edit. The result is still a valid state, not corruption.

The old history is purged at commit; no grace period. A device with unsynced edits shows "N changes from this device were added after the key change." once it rejoins.

*(Builder: how the core reaches the storage the `Replica` owns, on SQLite and IndexedDB, for step 1; `modified` has one-second resolution, so a conflict inside the same second goes to the server.)*

**The same flaw exists in A's flows today.** After "moving to an empty server", A offers other devices Merge; a device that was behind would revert newer edits and revive deleted tasks the same way. The conflict-checked replay replaces Merge there too, when both sides share task ids (same tasks, new history). Merge stays for joining a genuinely different account.

### Account deletion
Settings → Account → Delete account, with the password. Purges the sync data and all account rows. Local data stays on the device until the user removes it.

### Data export
Export is client-side: the server can't read tasks. Every client offers it (the CLI's `prio export` exists; the builder adds what web and Android lack). Deletion's confirmation offers export first.

### Changing server (A's flows, under accounts)
A's Change → Check flow becomes: new address → sign in there (or create an account) → the probe runs through the new session. A server moved with its data has the same accounts and client ids, so devices following A's `301`/`308` keep their session token (it moved with the database). Moving to an empty server: create an account there, then A's upload path. The web app at a retired address shows "Prio has moved to <address>" when its server answers with a move, and stops syncing.

## Clients

- **Core (`prio-core`):** the account API client (native: `reqwest`; web: through the worker's fetch, same origin); key encode/decode for words, raw string and legacy `prio1:`; the key check; the sync URL becomes `<server>/s/<token>`; `PrioError::SignedOut` for `401` on a session route; `probe`, the guard and `check_moved` go through the session route. The 24-word list is either the `bip39` crate or the standard English list vendored in the repo (owner OK needed at plan time).
- **CLI:** `prio login [--server] [--email]` (hidden prompts for password and key; `--key-stdin` for scripts), `prio join <code>`, `prio logout [--remove-data]`, `prio account` (show), `prio password`, `prio devices` (list/revoke), `prio token create <name>` / `prio token rm`, `prio key show` (words; requires `--yes-show-key`, since it prints the secret), `prio key rotate`, `prio taskwarrior on|off`, `prio account delete`. `key-generate`, `key-set` and `key-info` are replaced; `key-info`'s replacement prints the client id and never the key.
- **Web and Android:** onboarding (create account / sign in / pair), Settings → Account (email, password, devices and tokens, Taskwarrior, replace key, delete), Settings → Devices → Set up another device (QR + code), "Show encryption key" behind a password prompt, the signed-out state.

## Migration of the owner's devices

No data moves. Never run any of it against the owner's real server until it has been rehearsed on a copy made of throwaway data.

1. Deploy prio-server in place of the sync server, on the same data volume. The sync database is read as is.
2. `prio-server admin create-user <owner email> --client-id <existing client id> --allow-taskwarrior`. The owner gets the client id from `prio key-info`, which never prints the secret. `--allow-taskwarrior` keeps the old 0.3.x builds syncing during the move. The account is `key_format = 1`.
3. The owner opens the printed link and sets a password.
4. Each device updates and signs in. A device that holds a `prio1:` key whose client id matches the account uses it: no key entry.
5. When every device is on the new build, the owner turns Allow Taskwarrior off (or keeps it, to use Taskwarrior after rotating).

## Deployment

- `deploy/docker-compose.yml`: `prio-server` replaces `sync` (the volume keeps its name and mount); Caddy routes `/sync/*` to it. New `.env` settings: `SIGNUP`, `WEB_URL`, optional `SMTP_URL`/`SMTP_FROM`. B's ntfy stays optional.
- `docs/self-hosting.md`: accounts, signup modes, the operator CLI, SMTP, access-log warning, migration from 0.3.x.
- The owner's compose PR (ROODAY/docker-compose) swaps the sync service for prio-server; Traefik routes `/sync` to it. Required variables must have defaults or be set, since the 05:00 auto-deploy fails the host on an unset required variable.

## Security notes

- Password compromise exposes encrypted blobs and metadata, not tasks. The password goes to the server over TLS, which is fine because it protects no data.
- The server sees sync timing, sizes, the client id and the email address. It can withhold or roll back data; it can't read or forge it (TaskChampion's authenticated encryption).
- The web app trusts the code its origin serves (decision 12). The strict CSP protects against injected script, not the operator.
- Session, reset, verify, invite and pairing tokens are random, stored hashed, and the short-lived ones are single use.
- The pairing QR carries the key: it is shown only on request, expires with its grant, and Settings says not to screenshot it.

## Approaches considered

1. **Accounts inside prio-push, in front of the stock sync server.** Smallest step from what's merged. Rejected: two containers, a sync port that a misconfigured deployment exposes around the gate, a streaming proxy that must stay protocol-transparent, and a purge across processes. (Reconsidered once more when the storage conflict below turned up; still rejected for the same reasons.)
2. **A separate accounts service** consulted by prio-push or the reverse proxy. Rejected: two services and databases and a check per request, for a separation nothing needs.
3. **One Prio server embedding upstream's sync protocol core (chosen).** One container, no way around the gate, the purge in-process. First planned on upstream's server crate (actix-web) and its SQLite storage; amended because the server crate disclaims its interface and the storage crate's rusqlite can't coexist with TaskChampion's. Prio owns the HTTP handlers and the storage (both small, both with upstream's tests ported and checked by real TaskChampion syncs); the protocol logic stays upstream's.

For the token: copying TaskChampion's sync client into prio-core to send a header was rejected (we'd own a copy of the crypto and wire format); contributing a headers option upstream is a follow-up.

## Testing

All against local servers with temp data dirs and throwaway keys; never the owner's server, data dir or Pixel app.

- **Test setups move to prio-server** (decision 17): prio-core's sync tests, CI, `apps/mobile/tool/e2e.sh` and `apps/web/e2e/fixtures.ts` run a local prio-server with seeded throwaway accounts instead of a stock sync server.
- **Server:** integration tests (axum, through `tower::ServiceExt` or a bound port) for every API call, token scopes (each endpoint refuses a token without its scope; password/delete/rotate refuse every token), signup modes, rate limits, the gate (session route, Taskwarrior route on/off, wrong client id, revoked session, pending rotation id), push after add-version, the purge, the storage compatibility test against a stock 0.7.1 data directory, operator CLI commands. A run of real `taskchampion` sync (prio-core) and, if available in CI, a stock Taskwarrior 3 against the Taskwarrior route.
- **Core:** key forms (words, raw, legacy), key formats 1 and 2, the key check, `SignedOut` mapping, sync through the session route.
- **CLI:** login, join with a pairing code, logout (both kinds), tokens, password change revoking selected sessions, rotate, delete.
- **Web:** Playwright e2e for onboarding, pairing, Settings → Account, the signed-out state, the moved notice.
- **Android:** widget tests and `tool/e2e.sh` scenarios for onboarding, pairing by QR, signed-out.
- **Migration rehearsal:** a 0.3.1 CLI, web and Android build on a throwaway account and sync database; deploy prio-server on that database; run the migration steps; check every task survives and old builds keep syncing until the switch goes off.

## Follow-ups

- Terminal QR pairing for the CLI (the CLI shows a QR with a one-time public key; the app approves and sends the key encrypted to it).
- Upstream: a custom-headers option in TaskChampion's sync client; then send the token as a header.
- Upstream: a delete-client endpoint in taskchampion-sync-server; then drop the direct purge.
- Releases publish `SHA256SUMS` for APKs, CLI binaries and the web bundle (independent of D).
- Optionally, a way to check served web code against a release's hashes.
- Billing (next item).
- Until D ships, A's Merge offer after a server move has the revert/revive flaw described under Key rotation; worth a note in the handoff.

## Left to the builder

The exact schema and API shapes, Argon2 parameters, rate-limit numbers, the crates (each new dependency needs the owner's OK; the plan lists candidates for Argon2, BIP39 or a vendored word list, SMTP, the rate limiter, and any hashing or QR crates the workspace lacks), UI copy beyond the lines above, and how the plan splits D into reviewable PRs (server, core, CLI, web, Android, deployment and migration are natural seams).
