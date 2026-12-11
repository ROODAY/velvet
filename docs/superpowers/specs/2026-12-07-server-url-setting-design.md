# The server URL becomes a per-device setting

Design, 2026-12-07. It replaces the plan in the owner's "change sync server" handoff (items 1–4 and 6), using the direction the owner chose.

## Why

Today a sync key is `prio1:` + base64url(JSON `{u, c, s}`): the server URL `u`, the client id `c`, and the 32-byte secret `s`. Moving a server means a new key on every device and in the password manager.

**Status:** built on branch `feat/server-url`. The decisions below changed this spec's first version, which had a new `prio2:` key without a URL. The plan [`plans/2026-12-10-server-url-setting.md`](../plans/2026-12-10-server-url-setting.md) holds the task detail.

## Decisions (owner, 2026-12-10)

1. **Keys stay `prio1:`.** No new format in this change. Item D (accounts) replaces the key with a 1Password-style Secret Key, so a new format now would be thrown away. A key's URL is used **only to fill in the server field** when joining or setting a key; after that the device's server setting is the only URL that counts. New keys carry the server they were created on, for that fill-in. There is no stored-key migration.
2. **The server URL is stored by each client next to its key** (CLI: `server.url`; web and Android: their settings). The engine stores no key, so it has no `set_server`.
3. **No join progress bar.** TaskChampion's `Replica::sync` is one call with no progress hook. The join screens show a spinner and "Downloading your tasks… This can take a few seconds for a large account."
4. **Server moves.** A moved server redirects every request with `301`/`308`. Phones and the CLI follow it on their own; the web app can't (see "Server moves").
5. The pairing QR and link is `prio://join?server=<url-encoded>&key=<key>`.

## Goals

1. A server URL setting on every client (CLI, web, Android).
2. A "change server" flow: probe the new address, report what's there, then save only when that is safe.
3. Join takes a server address plus a key.
4. A distinct error for "this server doesn't have your account" instead of "Offline".
5. Servers that moved are followed automatically where the platform allows.
6. No device can strand an account on a server that lacks its data.

## Non-goals

- Username, password, passkey or any accounts: item D.
- A new key format (decision 1).
- Recovering from `410 Gone` outside the history-mismatch offers.
- Joining accounts whose history exists only as a snapshot (see "Known limit").

## Design

### Core (`crates/prio-core`)

- **`ServerUrl`:** `http(s)://`, a non-empty host, surrounding whitespace and a trailing `/` trimmed.
- **`probe(url, client_id)`** uses `get_child_version(nil)` with a throwaway secret: `GET <url>/v1/client/get-child-version/00000000-0000-0000-0000-000000000000`. **There is no latest-version-id route** in taskchampion-sync-server 0.7.1 (its API registers get-child-version, add-version, snapshot and add-snapshot), so neither the probe nor the guard can use one.
  - a version, or `410 Gone`: **HasData**;
  - `404`: **NoData**. The server can't tell an empty account from an unknown one;
  - `401`/`403`: **Refused** (an `--allow-client-id` list);
  - a network or TLS error: **Unreachable**;
  - anything else, such as a `200` without `X-Version-Id` (an HTML fallback page): **NotASyncServer**.
- **The guard.** Measured against 0.7.1: an unknown account's first `add-version` creates the client and accepts any parent. A Prio replica is never empty (the store writes its settings record when it opens), so fresh devices replay from the nil version. If a device with base X syncs to an empty server, the server's history starts at an unknown parent, every fresh device gets `410` for the nil version, and even `upload_to_server` conflicts: the account is stuck. So prio-core wraps the `Server` it syncs through. Before an `add_version` with a non-nil parent it checks `get_child_version(nil)` once per sync. A `404` stops the sync with `PrioError::UnknownAccount` before anything is uploaded. (`async-trait` becomes a normal dependency to implement TaskChampion's `Server` trait.)
- **`upload_to_server`** probes first and **refuses unless the server has no data** (NoData). It then rebuilds the replica (`wipe(keep_data = true)`) and syncs.
- **The move check, `check_moved(&ServerUrl, client_id)`** (native only) makes one request to the same get-child-version route with redirects off. On a `301`/`308` whose `Location` ends with that route, the new base is `Location` minus the route. It is accepted only if the scheme doesn't downgrade (`https` to `http` is refused) and `probe(new, client_id)` reports HasData. `reqwest` is a direct dependency of the `native` feature (the version already in `Cargo.lock`).
- **Errors:** `PrioError::UnknownAccount` ("This server doesn't have your account") for a `404` on a client route; `PrioError::HistoryMismatch` for `410` on this device's base ("This server's tasks don't match this device's. Choose which to keep.").
- **Join** takes a server and a key. A key for the account this device already uses is a plain sync. A mismatch offers **Merge** or **KeepRemote** ("Use the server's tasks").

### Server moves

- **Operator:** move the data volume, make the old address answer every request with `308` to the same path on the new base, leave it that way until devices have moved, then turn it off.
- **Native clients (CLI, Android):** TaskChampion's `reqwest` follows the redirect, so syncing continues. The clients also run `check_moved` at start (at most once a day, with the last check time stored beside the server URL) and right after a sync error, save the new URL, show "Your server moved to <host>. Prio now syncs there." once, and sync. On Android the notice appears the next time Settings opens.
- **Web:** `fetch` with `redirect: "manual"` hides `Location`, and the app's data belongs to its domain. Users open the new address and join again. No notice.
- **An offline device** that misses the overlap changes the address by hand.

### Servers without the account

- **First-time setup:** a plain sync.
- **A server moved with its data:** the redirect, or Change, then HasData, Save, sync.
- **Moving to an empty server:** on the first device, Change, NoData, **"Upload this device's tasks to this server"**. Every other device then changes its server and gets the history-mismatch offer: **"Use the server's tasks"** (it asks first) or **Merge**.
- Save is allowed only when the server has the account's data. With no data, the only offer is the upload.

### CLI (`crates/prio-cli`)

- `prio server [url] [--upload]`: with no URL, shows the saved server. With one, probes, saves and syncs. `--upload` works only when the probe says the server has no Prio data.
- `key-generate [--server]` (the saved server, or `--server`, which is saved), `key-set`, `key-info` (JSON `{server, client_id}`, never the secret) and `join [--server]`.
- **`key-url` is removed.** `prio server` replaces it.
- The server URL is stored in the data dir as `server.url` (the URL, then the last move-check time).

### Web (`apps/web`)

- **Settings → Sync → Server → Change → Check** shows a probe sentence: has data "This server has your account's data."; no data "No Prio data for your account at this address."; refused "This server refuses your account."; not a sync server "That address isn't a Prio sync server."; unreachable "Couldn't reach that address.". Save is allowed only for has data; no data offers only the upload.
- The pairing QR and link: `prio://join?server=<url-encoded>&key=<key>`. A pasted `prio1:` key fills in the server field.
- **The web app can only sync with a server at its own address.** Its CSP has `connect-src 'self'` and the sync server sends no CORS headers. The Change flow warns about a foreign address.

### Android (`apps/mobile`)

- The same Server row, Change flow and recovery offers as the web. Scanning the QR fills in both fields. Background sync reads the stored server URL.

### Docs

README, `docs/self-hosting.md` and `apps/mobile/README.md` describe pairing as "server address + key". `docs/self-hosting.md` has "Moving your server" and "Moving to an empty server", and `deploy/Caddyfile` a commented `redir … 308` example.

## Known limit

A fresh Prio device can't join an account whose history can be replayed only from a snapshot. This predates the change. Prio never creates such an account, and the guard prevents the one way it could.

## Testing

- **Core:** the probe's five answers against a real local sync server (and a tiny HTML server for NotASyncServer); the guard; `upload_to_server` refusing a server with data; `check_moved` (accept, refuse a downgrade, refuse when the new base has no data); the `404`/`410` error mappings; keys and URL validation.
- **CLI:** `server` show, set and `--upload`; a failed probe leaves the setting unchanged; `key-generate --server`; `key-info`; `key-url` is gone.
- **Web:** unit tests and Playwright e2e for the Server row, Change, upload and mismatch offers.
- **Android:** widget and unit tests for the server row, the Change dialog, join and QR parsing; `tool/e2e.sh` scenarios against local sync servers.
- Every test uses local sync servers with temp data dirs and throwaway keys.

## Approaches considered

1. **Keep the URL in the key and add "change server" UIs.** Kept, with the URL demoted to a fill-in hint.
2. **A new `prio2:` key without a URL.** Rejected by the owner on 2026-12-10: item D replaces the key format, so it would be thrown away.
3. **Accounts with a username and password now.** Deferred to item D.
