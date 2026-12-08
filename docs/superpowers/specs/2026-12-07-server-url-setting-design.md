# The server URL becomes a per-device setting

Design, 2026-12-07. It replaces the plan in the owner's "change sync server" handoff (items 1–4 and 6), using the direction the owner chose.

## Why

Today a sync key is `prio1:` + base64url(JSON `{u, c, s}`): the server URL `u`, the client id `c`, and the 32-byte secret `s`. Because the URL is inside the key, moving a server (as the owner did today, from `prio.rooday.com` to `prio.ts.rooday.com`) means a new key on every device and in the password manager.

**The owner's decision:** the key holds only the account. The server URL is a setting on each device. When a server moves but the account and data stay the same, each device changes that one setting, and the key is unchanged.

A later project may replace the key with a username and password (or a passkey). This change shouldn't get in its way: the server URL setting carries over to that design as is.

## Goals

1. **Key format `prio2:`** + base64url-no-pad of 48 bytes: the client id (16 bytes) followed by the secret (32 bytes). No URL.
2. **A server URL setting on every client:**
   - core and CLI;
   - web (the default is this origin's `/sync`);
   - Android.
3. **A "change server" flow** on each client:
   - **Check first:** probe the new URL and report what's there.
   - **Then switch:** save the new URL and sync, without asking anything about data (it's the same account).
4. **Join takes a server URL plus a key.** The web app's pairing QR carries both, so scanning it stays one step on the phone.
5. **A distinct error** for "this server doesn't know this account" (a `404` on a client route), instead of today's "Offline".
6. **Migration and compatibility:**
   - **Stored keys:** a stored `prio1:` key is migrated when loaded. Its URL becomes the server setting (unless one is already set) and the key is re-stored as `prio2:`. The owner's devices keep working after the update without re-joining.
   - **Pasted keys:** a pasted `prio1:` key is still accepted, since it's the same decoder; its URL fills in the server field.
   - **No other compatibility** is promised, because the owner is the only user. New keys are always `prio2:`.

## Non-goals

- Username, password, passkey or any accounts: a separate, later project.
- **Uploading a device's history to a server that doesn't have the account** (a real migration without moving the server's data). It gets the clear "this server doesn't know this account" message and nothing more.
- Recovering from `410 Gone`. It's noted, not built.

## Design

### Core (`crates/prio-core`)

- **`SyncKey`** loses `url`:
  - `SyncKey { client_id, secret }`, with `encode()` producing `prio2:`;
  - `decode()` accepts `prio2:` and `prio1:`, returning `(SyncKey, Option<String> /* url from a prio1 key */)`, or an equivalent shape;
  - URL validation moves to a `ServerUrl` newtype (or a validating function): `http(s)://`, a non-empty host, with surrounding whitespace and a trailing slash trimmed.
- **`SyncConfig`** is built from a server URL plus a key. Its fields stay the same.
- **`probe(url, client_id)`** answers, without the secret:
  - **`Ok(Has data)`:** `GET <url>/v1/client/get-child-version/00000000-0000-0000-0000-000000000000` returns `200` with an `X-Version-Id`;
  - **`Ok(Empty or unknown account)`:** `404`. The sync server can't tell these apart (verified in taskchampion-sync-server 0.7.1);
  - **`Refused`:** `403`, meaning an `--allow-client-id` list;
  - **`NotASyncServer`:** a `200` without `X-Version-Id` (for example an HTML fallback page, which is what GitHub Pages serves at the owner's old address today), or anything else unexpected;
  - **`Unreachable`:** network or TLS errors.

  It's used by the change-server and join flows. On native, it uses the HTTP client the crate already depends on through TaskChampion. In wasm, it goes through the existing fetch path. Check which one `prio-wasm` uses before adding anything.
- **Engine:** `set_server(url)` saves the setting. The change-server flow is probe, then `set_server`, then sync. Join takes `(server_url, key)`. The same-account rule is unchanged (`last == Some(client_id)` means a plain sync).
- **Errors:** a new `PrioError::UnknownAccount` (or a `SyncUnreachable` variant carrying a reason) for a `404` on a client route during sync. It maps to "This server doesn't have your account" in the UIs.

### CLI (`crates/prio-cli`)

- `prio server` prints the server URL. `prio server <url>` probes, prints the result, saves the URL, then syncs.
- `key-generate` and `key-set` no longer take or print a URL. `key-generate` needs a server set first, or `--server <url>`.
- **`key-url` is removed:** `prio server` replaces it. `key-info` prints the server URL and the client id (never the secret).
- **Storage:** the server URL goes in the data dir next to `sync.key`, as `server.url`. Migration from a `prio1:` `sync.key` happens on load.

### Web (`apps/web`)

- **Settings → Sync** shows "Server: <url>", with a Change action: an input, the probe result in words, then Save. While turning sync on, the server field defaults to `${location.origin}/sync`.
- The pairing QR and "Show key" carry the server URL and the key. The QR payload is `prio://join?server=<url-encoded>&key=<prio2 key>`. The text "Show key" shows the key alone, with the server URL shown separately.
- **Join:** a key field, plus a server field that's pre-filled. A pasted `prio1:` key fills in the server. A same-account key says "Same account" and just syncs.
- The new "server doesn't know this account" error is shown in the sync status and the indicator.

### Android (`apps/mobile`)

- **Settings → Sync:** the same as the web, with Server and Change.
- **Join:** scanning the `prio://join?...` QR fills in both. When typing, there's a key field and a server field (no default).
- **Migration:** the stored key moves to the new format on first start, and the server URL is saved to settings.
- **Background sync** (`background.dart`) reads the server URL from settings.

### Docs

- **README, `docs/self-hosting.md`, `apps/mobile/README.md`:** pairing is now "server address + key".
- **A "Moving your server" section:** move the data volume, point the new address at it, then change the server on each device (`prio server <url>` on the CLI).

## Testing

- **Core unit tests:**
  - `prio2:` round trip;
  - `prio1:` decode with its URL extracted;
  - bad keys rejected;
  - URL validation.
- **Core sync tests** against a real local sync server reachable at two URLs (`127.0.0.1:<port>` and `localhost:<port>`):
  - changing the server on the same account keeps all data and syncs;
  - the probe answers have-data, unknown account (a fresh client id), unreachable (a closed port) and not-a-sync-server (a tiny local HTTP server returning HTML);
  - a `404` during sync maps to the unknown-account error;
  - a stored `prio1:` key migrates on open.
- **CLI tests:**
  - `prio server` show and set (with a probe failure leaving the setting unchanged);
  - `key-generate` and `key-set` without a URL;
  - migration from a `prio1:` `sync.key`.
- **Web:**
  - unit tests;
  - a Playwright e2e covering change server, join with the `prio://` link, and the unknown-account message, following the existing e2e setup.
- **Android:** widget tests for the server row, the change-server dialog and the join form; a unit test for QR parsing; a migration test for settings.

## Approaches considered

1. **Keep the URL in the key and add "change server" UIs** (the earlier handoff plan). Rejected by the owner: the key and the password-manager entry still change every time a server moves.
2. **Server URL as a setting, with the key holding only the account** (chosen).
3. **Accounts with a username and password now.** Deferred: it needs server-side accounts and key wrapping. It's a larger design, and this change is a step toward it.
