# Server URL as a per-device setting: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:**
- Each device stores its own server URL and can change it after checking the new address.
- A server that has moved tells devices where it went, and they follow on their own.
- No device can ever upload a partial history to a server that lacks the account.

**Architecture:**
- `prio-core::sync` owns `ServerUrl` validation, `probe` and the move check.
- Every client (CLI, web worker, Flutter) stores the server URL next to its key and builds a `SyncConfig` from both.
- The thin wrappers (`prio-wasm`, `apps/mobile/rust`) mirror the core API.
- The UIs gain a Server row with Change, a server field on join, and the recovery offers. The QR becomes `prio://join?server=…&key=…`.

**Tech stack:** Rust (TaskChampion 3.2.0, pinned), wasm-bindgen, flutter_rust_bridge, React + Vite + Playwright, Flutter.

**Spec:** `docs/superpowers/specs/2026-12-07-server-url-setting-design.md`. The decisions below override its Goal 1 (key format), its Goal 6 (migration) and its `set_server` placement. Task 7 updates the spec.

**Starting point:** branch `feat/server-url` in `C:\Users\<you>\Code\worktrees\prio-server-url`, rebased onto `public/main` on 2026-12-10. It has uncommitted core work in `crates/prio-core`.
- **Kept:**
  - `ServerUrl::parse` and `as_str`;
  - `SyncKey::config(&ServerUrl, bool)` and `SyncConfig::new`;
  - `PrioError::UnknownAccount` and its `404`-on-a-client-route mapping;
  - `ServerProbe`;
  - `test_support::Account`;
  - the error-mapping tests.
- **Dropped:** the `prio2:` format and `migrate_stored`. `SyncKey` goes back to holding the `url`, which now only means "the server this key was created on" (see Decision 1).
- **Changed:** the internals of `probe`.

A backup of the WIP diff is in the session scratchpad.

## Decisions made with the owner (2026-12-10)

1. **No new key format in A.** Username/password (item D) comes next and replaces the key with a 1Password-style Secret Key, possibly 12 words. Changing the format now would be thrown away. The owner will hold their own move until D is done, so there's a single account move.
   - Keys stay `prio1:`.
   - A key's URL is used **only to fill in the server field** when joining or setting a key. After that, the device's server setting is the only URL that counts.
   - New keys carry the server they were created on, for that fill-in.
2. **The server URL is stored by each client next to its key.** The Engine stores no key today, so it doesn't get `set_server`.
3. **No join progress bar.** TaskChampion 3.2.0's `Replica::sync` is one call with no progress hook, and the replay happens inside it.
4. **"This server has moved" (added by the owner):** a moved server tells devices its new address, and they switch on their own. See "Server moves" below.

## Server moves

**On the operator's side:**
1. Move the data volume to the new address.
2. Make the old address answer **every** request with `308 Permanent Redirect` to the same path on the new base. In Caddy that's `redir https://new.example.com{uri} 308`; Traefik has an equivalent redirect middleware.
3. Leave the old address doing only that until devices have moved. Its access log shows when nothing hits it any more.
4. Then turn it off.

The old address runs no sync server and holds no data while it redirects.

**On the devices' side:**
- **Native clients (CLI, Android).** TaskChampion's `reqwest` follows the `308` on its own, so syncing keeps working during the overlap. The stored URL still has to be updated.
  - prio-core's `check_moved(&ServerUrl) -> Result<Option<ServerUrl>>` makes one request: `GET <url>/v1/client/get-child-version/00000000-0000-0000-0000-000000000000`, with redirects turned off.
  - On a `301` or `308` whose `Location` ends with that same route, the new base is `Location` minus the route.
  - The new base is accepted only if the scheme doesn't downgrade (`https` → `http` is refused), and only if `probe(new, client_id)` reports `HasData`.
  - Clients run it at app start, at most once a day (the last check time is stored with the server URL), and right after any sync error. When it finds a move, the client saves the new URL, says so once ("Your server moved to <host>. Prio now syncs there."), and syncs.
  - This needs **`reqwest` as a direct dependency of `prio-core`'s `native` feature**. It's already in the tree at 0.12.28 through TaskChampion, so it's the same version. **It needs the owner's OK before Task 1.**
- **The web app.** Browser `fetch` with `redirect: "manual"` hides the `Location`, so the worker can't read it, and the web app's data is tied to its domain anyway. On a domain move, the old site's own `308` sends the browser to the new site. The web app there has an empty local copy, so the user joins again: the data is on the server, and nothing is lost. The web app shows no move notice; the docs say so.
- **A device that stays offline past the overlap** sees "Couldn't reach the server", and changes the address by hand in Settings → Sync → Server.

## Servers without the account (first-time setup and moving to an empty server)

**Measured on 2026-12-10 against taskchampion-sync-server 0.7.1** (Task 1's tests pin it).

- An unknown account's first `add-version` creates the client and accepts any parent. The server then asks for a snapshot, and TaskChampion uploads one.
- **A Prio replica is never empty,** because the store writes its settings record when it opens. A fresh Prio device therefore replays history from the nil version instead of loading a snapshot.
- So when a device that synced before (base X) syncs to an empty server, the server's history starts at an unknown parent. Every fresh device then gets `410` for the nil version: plain sync, join and `KeepRemote` all fail.
- `upload_to_server` can't repair it either: its nil-parent upload conflicts. **The account on that server is stuck.**

**The guard (Task 1):**
- prio-core wraps the `Server` it syncs through;
- before an `add_version` with a non-nil parent, it checks `get_child_version(nil)`, once per sync;
- NoSuchVersion (`404`: the server holds no versions for the account) stops the sync with `PrioError::UnknownAccount`, before anything is uploaded;
- `async-trait` becomes a normal dependency, to implement TaskChampion's `Server` trait. It's already in `Cargo.lock`.

**A related limit, outside this plan:** a fresh Prio device can't join an account whose history can't be replayed from nil (only from a snapshot). Prio never creates such an account; the guard prevents the one way it could.

What each case looks like:
- **First-time setup:** a plain sync.
- **A server moved with its data:** the redirect, or Change → HasData → save → sync.
- **Moving to an empty server with the same account:**
  1. On the first device, Change → NoData → **"Upload this device's tasks to this server"**. This is `upload_to_server`: the engine's `wipe(keep_data = true)` rebuild, then a sync, which works whether or not there are local changes.
  2. Every other device then changes its server too. Its sync gets `410` for its old base, giving `PrioError::HistoryMismatch`, which offers **"Use the server's tasks"** (join `KeepRemote`) or **"Merge"**.
- `PrioError::UnknownAccount` remains for a `404` on a client route: a server run with `--no-create-clients` that doesn't know the account.

## Global constraints

- **Server URL:** `http://` or `https://`, a non-empty host, with surrounding whitespace and a trailing `/` trimmed (`ServerUrl::parse`).
- **Probe:** `get_child_version(nil)` on TaskChampion's `Server` (`GET <url>/v1/client/get-child-version/00000000-0000-0000-0000-000000000000`), with a throwaway secret.
  - A version, or `410 Gone`, means HasData. 0.7.1 answers `410` for the nil parent only when the account has data whose early versions were dropped.
  - `404` (TaskChampion's NoSuchVersion) means NoData.
  - `401` or `403` means Refused; a network or TLS error means Unreachable; anything else means NotASyncServer.
  - taskchampion-sync-server 0.7.1 has **no** `latest-version-id` route (verified 2026-12-10: its API registers only get-child-version, add-version, snapshot and add-snapshot), so `latest_version_id()` can't be used.
- **QR and link payload:** `prio://join?server=<url-encoded>&key=<key>`.
- **Copy:**
  - unknown account: "This server doesn't have your account";
  - history mismatch: "This server's tasks don't match this device's. Choose which to keep.";
  - moved: "Your server moved to <host>. Prio now syncs there.";
  - join: a spinner plus "Downloading your tasks… This can take a few seconds for a large account.";
  - the probe sentences: has_data → "This server has your account's data.", no_data → "No Prio data for your account at this address.", refused → "This server refuses your account.", not_a_sync_server → "That address isn't a Prio sync server.", unreachable → "Couldn't reach that address.".
- **Never print, log or put a key or secret** in errors, Debug output, logs or test failure messages. "Show key" is the only place that shows a key.
- **Dependencies:** none new. `reqwest` as a direct dependency (the same version as `Cargo.lock`) needs the owner's OK first.
- **Personal details:** never commit any. Use `https://tasks.example.com/sync` and `https://new.example.com/sync` in tests and docs.
- **Commits:** signed; never push unsigned ones. Push only to `public`.
- **Tasks:** losing them is never acceptable. Every server switch keeps the device's local data until the new state has synced.

## Review focus

1. **A redirect to a different place than the move check expects.** Examples: a `308` to a login page, `http` from `https`, a `Location` not ending in the route, a `302`. None of these may change the setting. Only a `301`/`308` that matches the route, keeps or upgrades the scheme, and probes HasData counts.
2. **A device that synced before, pointed at an empty server,** gets the upload offer, and other devices get the history-mismatch offer (Tasks 2, 5 and 6). Core's guard stops the upload first (Task 1).
3. **A probe against a page that 404s everywhere** reports NoData, an accepted ambiguity. The test pins it, and the words don't claim it's a sync server.
4. **A pasted key whose URL disagrees with the server field.** The key's URL fills the field only while it's empty or still holds its default. Whitespace and a trailing `/` in the field are trimmed.
5. **An existing device after the update** (no stored server yet) takes its server from the stored key's URL on load, offline, and keeps syncing.

---

### Task 1: Core: probe, move check, recovery calls

**Files:**
- Modify: `crates/prio-core/Cargo.toml` (`reqwest` under `native`; `async-trait` moved from dev-dependencies to normal), `src/sync.rs`, `src/store/mod.rs`, `src/engine.rs`, `src/join.rs`, `src/error.rs`, `src/ts.rs`, `src/lib.rs`, `src/test_support.rs`, `tests/wasm.rs`
- Modify (compile fixes only, keeping today's behaviour by parsing the key's `url` into a `ServerUrl`): `crates/prio-push/tests/*`, `crates/prio-cli/src/main.rs`, `crates/prio-wasm/src/lib.rs`, `apps/mobile/rust/src/api/*.rs`. Later tasks replace these.
- Test: unit tests in `sync.rs`; `crates/prio-core/tests/server_url.rs` (new)

**Interfaces (produced):**
- `SyncKey { url, client_id, secret }`, as on `main`. `SyncKey::generate(url)`, `encode` and `decode` are unchanged. `SyncKey::config(&ServerUrl, bool)` ignores `self.url`.
- `ServerUrl::parse` and `as_str`; `probe(&ServerUrl, Uuid) -> ServerProbe`, where `ServerProbe` is snake_case and exported to TS.
- `#[cfg(feature = "native")] check_moved(&ServerUrl, client_id: Uuid) -> Result<Option<ServerUrl>>`. It applies the rules in "Server moves" and does the HasData probe itself.
- `PrioError::UnknownAccount(String)` (`"unknown_account"`) and `PrioError::HistoryMismatch(String)` (`"history_mismatch"`). `HistoryMismatch` covers `410 Gone` on get-child-version and `OutOfSync`, which used to map to `SyncRejected`.
- `Engine::upload_to_server(cfg: SyncConfig) -> Result<SyncOutcome>`: `wipe(true)`, then a sync.
- `Engine::join(cfg, last, Some(mode))` with `last == Some(cfg.client_id)` now runs `mode`. With `mode == None` it keeps today's plain-sync shortcut.
- `ts::KeyInfo` keeps `{ url }`, documented as "the server this key was created on".
- `test_support::spawn_sync_server() -> Option<SyncServer>`. `SyncServer { url }` kills the process on drop. It runs `taskchampion-sync-server --listen 127.0.0.1:<free port> --data-dir <tempdir>` from `PATH` or `~/.cargo/bin`. It returns `None` locally without the binary, and panics under `CI`.
- `test_support::redirect_server(to: &str) -> String`, a `TcpListener` thread that answers every request with `308` and `Location: <to><path>`. Variants come from a `status` and a `location` closure.

- [ ] **Step 1:** revert the WIP's key format: keep `ServerUrl`, `probe` and `UnknownAccount`, and restore `SyncKey`'s `url`. In `ts.rs`, add the two new kinds to `error_kinds_match_the_ts_union` and export `ServerProbe`. Regenerate `apps/web/src/core/generated`. Run `cargo test -p prio-core --features ts`. Expect PASS.
- [ ] **Step 2:** add unit tests for the error mapping: `410` on get-child-version → `HistoryMismatch`; `OutOfSync` → `HistoryMismatch`; `404` on a client route → `UnknownAccount`.
- [ ] **Step 3:** write `tests/server_url.rs` (native, skipped without `PRIO_SYNC_URL`):
  - `probe_has_data_and_no_data`;
  - `probe_unreachable` (`http://127.0.0.1:1`);
  - `probe_html_200_is_not_a_sync_server`;
  - `probe_404_page_is_no_data` (Review focus 3);
  - `same_account_on_a_second_url_keeps_data` (`127.0.0.1` vs `localhost`);
  - `guard_stops_sync_to_a_server_without_the_account`: a synced device with one local edit syncs to `spawn_sync_server()` through `Engine::sync` and gets `UnknownAccount`; server 2 still probes NoData;
  - `guard_allows_first_sync`: a fresh device with tasks syncs to an empty server and succeeds;
  - `sync_without_local_changes_uploads_nothing`: the same with no local edit; server 2 still probes NoData (why `upload_to_server` exists);
  - `upload_to_empty_server`;
  - `other_device_after_upload`: `HistoryMismatch`, then a same-account `join(..., Some(KeepRemote))` gives the uploader's tasks;
  - `sync_follows_308`: a sync through `redirect_server(PRIO_SYNC_URL)` succeeds. This confirms that TaskChampion's `reqwest` re-sends POST bodies on a `308`. If it doesn't, **stop and report**: the operator steps change;
  - `check_moved_finds_new_base`: `redirect_server` → `Some(PRIO_SYNC_URL)`;
  - `check_moved_rejects` (Review focus 1): a `302`; a `Location` without the route; `https` → `http` (use a redirect server reached as `https`, or unit-test the URL rule separately if TLS is awkward); a new base that probes NoData. Each one gives `None`;
  - `check_moved_on_a_normal_server_is_none`.
- [ ] **Step 4:** implement `GuardedServer` (private, in `sync.rs`), used by every sync path (`engine.rs`, `join.rs`, `store/mod.rs`), plus `HistoryMismatch`, `upload_to_server`, the same-account join mode and `check_moved` (a `reqwest::Client` with `redirect::Policy::none()`). Run `cargo test -p prio-core --features native` with `PRIO_SYNC_URL` set. Expect PASS.
- [ ] **Step 5:** fix the `prio-push` tests and `tests/wasm.rs`. Run `cargo test --workspace --exclude prio-cli`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check`. Expect clean.
- [ ] **Step 6:** commit: `feat(core): server URL, probe, move check, guard against stuck uploads`.

### Task 2: CLI

**Files:** `crates/prio-cli/src/main.rs`, `crates/prio-cli/tests/cli.rs`

**Interfaces:**
- **Data dir:** `server.url`, with two lines: the URL, then the time of the last move check (RFC 3339, may be empty).
- **Commands:**
  - `prio server`: prints the URL, or exits 1 with "no server set: use `prio server <url>`".
  - `prio server <url> [--upload]`: probes with the key's client id (a random one without a key) and prints the probe sentence.
    - refused, not_a_sync_server and unreachable exit 1 and leave the setting unchanged;
    - no_data on a device that has synced before (`last_client_id` present) exits 1 and suggests `--upload`, which saves and runs `upload_to_server`;
    - otherwise it saves, then syncs if there's a key.
  - `prio sync`:
    - first runs `check_moved` if the last check was over a day ago, or right after a failure;
    - on a move, it prints the moved sentence to stderr and saves;
    - errors: `unknown_account` → "run `prio server <url> --upload` to upload this device's tasks"; `history_mismatch` → "run `prio join --keep-server <key>` (or `--merge`)".
  - `prio key-generate [--server <url>]`: uses the saved server, or `--server` (saved). The key's URL is that server.
  - `prio key-set <key|->`: the key's URL fills an empty `server.url`.
  - `prio key-info`: prints `server: …` (the setting) and `client id: …`. JSON: `{"server", "client_id"}`.
  - `prio join [--server <url>] <key|->`: the server is `--server`, else the saved one, else the key's URL.
  - **`key-url` is removed.**
- **Load-time fill:** wherever `sync.key` is read, a missing `server.url` is filled from the key's URL, offline.

- [ ] **Step 1:** write the failing tests:
  - `server_show_and_set`;
  - `server_set_unreachable_leaves_setting`;
  - `server_no_data_needs_upload`;
  - `upload_then_other_device_keep_server`;
  - `existing_device_fills_server_offline` (Review focus 5);
  - `sync_follows_a_move` (with `redirect_server`: after `prio sync`, `server.url` holds the new URL and stderr has the moved sentence);
  - `bad_redirect_changes_nothing`;
  - `key_info_never_shows_key`;
  - `key_url_is_gone`.

  Update the existing tests. Run `cargo test -p prio-cli` and expect FAIL.
- [ ] **Step 2:** implement. Run `cargo test -p prio-cli` with `PRIO_SYNC_URL`, plus clippy and fmt. Expect PASS.
- [ ] **Step 3:** commit: `feat(cli): prio server, move check, recovery commands`.

### Task 3: prio-wasm API

**Files:** `crates/prio-wasm/src/lib.rs`, `crates/prio-wasm/tests/web.rs`

**Interfaces (JS):**
- Instance methods:
  - `sync(server, key)`, `checkJoin(server, key, lastClientId?)`, `join(server, key, lastClientId?, mode?)`;
  - `uploadToServer(server, key)`.
- Static methods:
  - `normalizeServer(url): string`;
  - `probeServer(server, clientId): Promise<string>`;
  - `generateKey(url)`, `checkKey(key)` and `keyClientId(key)` (unchanged).
- No move check on the web (see "Server moves").

- [ ] **Step 1:** in `tests/web.rs`: `normalizeServer(" https://a.b/ ")` gives `"https://a.b"`; `probeServer("http://127.0.0.1:1", id)` gives `"unreachable"`. Update the existing sync call sites.
- [ ] **Step 2:** implement, then run the wasm tests as CI does. Expect PASS.
- [ ] **Step 3:** commit: `feat(wasm): server argument, probe, upload`.

### Task 4: Flutter bridge (`apps/mobile/rust`) and `EngineApi`

**Files:** `apps/mobile/rust/src/api/{keys,engine,types}.rs`, `apps/mobile/rust/tests/sync.rs`, the regenerated `apps/mobile/lib/src/rust/**` (codegen per `apps/mobile/README.md`), `apps/mobile/lib/src/core/engine.dart`, `apps/mobile/test/support/fake_engine.dart`

**Interfaces:**
- Rust:
  - `normalize_server(url) -> BridgeResult<String>`;
  - async `probe_server(server, client_id) -> BridgeResult<ServerProbeDto>`;
  - async `check_moved(server, client_id) -> BridgeResult<Option<String>>`;
  - `sync(server, key)`, `check_join(server, key, last)`, `join(server, key, last, mode)`;
  - async `upload_to_server(server, key)`;
  - `generate_key(url)`, `check_key(key)` and `key_client_id(key)` (unchanged).
- Dart: `EngineApi` gets the same names in camelCase, with `server` first. `FakeEngine` records the server it was given and can script `checkMoved`. The error kinds `unknown_account` and `history_mismatch` reach Dart as `PrioException.kind`.

- [ ] **Step 1:** update the Rust tests and `tests/sync.rs`. Run `cargo test` in `apps/mobile/rust` and expect PASS after implementing.
- [ ] **Step 2:** regenerate the bindings and update `engine.dart` and `fake_engine.dart`. Tasks 4 and 6 are committed and reviewed together.

### Task 5: Web

**Files:**
- Modify: `apps/web/src/engine/core.ts`, `src/engine/client.ts`, `src/settings/SettingsDialog.tsx`, `KeyPanel.tsx`, `SyncPanel.tsx`, `src/app/SyncStatus.tsx`
- Replace: `src/lib/keyUrl.ts` and its test with `src/lib/joinLink.ts` and `joinLink.test.ts`
- Test: update the e2e specs `settings`, `join` and `onboarding`; add `e2e/server.spec.ts`

**Interfaces:**
- **Worker kv:** `SERVER_NAME = "server"`. On start, a missing server is filled from the stored key's URL.
- **Requests:**
  - `serverInfo -> {server: string|null}`;
  - `probeServer {server} -> ServerProbe`;
  - `setServer {server}`, which saves, bumps `keyEpoch` and syncs;
  - `uploadToServer {server}`;
  - `join`, `checkJoin` and `setKey` gain `server`;
  - `generateKey` uses `ownSyncUrl`.
- **Sync status** gains `"unknown_account"` and `"history_mismatch"`, with their copy.
- **`joinLink.ts`:**
  - `buildJoinLink(server, key)`;
  - `parseJoinInput(text) -> {server: string|null, key: string} | null`, which accepts a `prio://join` link or a bare key (whose URL is read for the fill-in);
  - `ownSyncUrl(origin)`.
- **UI:**
  - Settings → Sync shows "Server: <url>" with **Change**: an input, then **Check** (the probe sentence), then **Save**.
  - NoData on a device that has synced before offers **"Upload this device's tasks to this server"**.
  - A `history_mismatch` status offers **"Use the server's tasks"** and **"Merge"**.
  - Join has a key field (it accepts a link) and a server field pre-filled with `ownSyncUrl`, following the fill-in rule of Review focus 4.
  - The QR encodes `buildJoinLink`. "Show key" shows "Server: <url>" beside the key.
  - `foreignKeyWarning` now applies to the server field.

- [ ] **Step 1:** write `joinLink.test.ts`: a round trip with a server URL containing `?` and `&`; a bare key; garbage gives `null`; whitespace inside a pasted key is dropped. Run `npm test -- joinLink` and expect FAIL. Implement. Expect PASS.
- [ ] **Step 2:** the worker, then the UI. Run `npm run typecheck`, `npm run lint` and `npm test`. Expect clean.
- [ ] **Step 3:** write `server.spec.ts`, using the existing e2e sync-server setup:
  - change to the same server under its other spelling, with the data kept;
  - Check on a closed port shows "Couldn't reach that address." and the setting is unchanged;
  - join through a pasted `prio://join` link;
  - an existing device (key stored, no server) syncs after a reload, and `serverInfo` equals the key's URL.

  If the setup can run a second sync server, also cover the upload offer and the history-mismatch offer. Otherwise they stay covered in core and the CLI, and the PR says so. Run `npm run e2e` and expect PASS.
- [ ] **Step 4:** commit: `feat(web): server setting, recovery offers, prio:// join link`.

### Task 6: Android

**Files:**
- Modify:
  - `apps/mobile/lib/src/state/settings.dart`: `serverUrl` and `lastMoveCheck` in SharedPreferences;
  - `lib/main.dart` and `lib/src/background/background.dart`: fill a missing `serverUrl` from the key's URL on load; run `checkMoved` per the rules (at most daily, and after a sync error); then `sync(server, key)`; skip the sync with no server;
  - `lib/src/state/sync_controller.dart`: `SyncStatus.unknownAccount` and `historyMismatch`, plus a one-time `movedTo` notice;
  - `lib/src/ui/onboarding/pairing.dart`: `checkPastedKey` accepts a key or a `prio://join` link and returns `CheckedKey(key, server?)`; drop `defaultServerUrl`;
  - `join_flow.dart` and `create_key_screen.dart`: a server field, no default, checked with `normalizeServer`;
  - `qr_scan_screen.dart`;
  - `key_display.dart`: the QR is the join link;
  - `lib/src/ui/settings/settings_screen.dart`: the Server row and Change dialog, the recovery offers, and the moved notice as a snackbar on the next open.
- Create: `apps/mobile/lib/src/util/join_link.dart` (same rules as the web).
- Test:
  - `test/util/join_link_test.dart`;
  - `test/state/settings_test.dart` (fill from the key, offline; a set server wins);
  - `test/state/sync_controller_test.dart` (a scripted `checkMoved` saves the new server and raises the notice once; a `None` result changes nothing; the check is skipped within a day);
  - `test/ui/settings_test.dart` (Server row; Check words; the upload offer; the history-mismatch offer; unreachable leaves the setting unchanged);
  - `test/ui/onboarding_test.dart` (the server is required; a scanned link fills both fields);
  - update `golden_support.dart`, the affected goldens (list them in the PR) and `integration_test/support.dart`.

- [ ] **Step 1:** write `join_link_test.dart` and the state tests. Run `flutter test test/util test/state` and expect FAIL. Implement. Expect PASS.
- [ ] **Step 2:** the UI, then the widget tests. Run `flutter analyze` and `flutter test`. Expect clean and PASS.
- [ ] **Step 3:** run the emulator group that covers onboarding and sync, as CI does, on `Medium_Phone_API_36.0`. Fail fast on hangs. Expect PASS.
- [ ] **Step 4:** commit Tasks 4 and 6: `feat(android): server setting, move check, recovery offers, prio:// join QR`.

### Task 7: Docs, spec and handoff

**Files:** `README.md`, `docs/self-hosting.md`, `deploy/` (a commented Caddy redirect example), `apps/mobile/README.md`, `docs/superpowers/specs/2026-12-07-server-url-setting-design.md`, `docs/superpowers/handoff-next.md`

- [ ] **Step 1:** describe pairing as "server address + key". Add to `docs/self-hosting.md`:
  - **"Moving your server":** the four operator steps from "Server moves", with the Caddy line. Phones and the CLI follow on their own; web users open the new address and join again; offline devices change the address by hand.
  - **"Moving to an empty server":** upload from one device, then "Use the server's tasks" on the others.

  Remove `key-url`.
- [ ] **Step 2:** update the spec to match "Decisions made with the owner" and the two finding sections.
- [ ] **Step 3:** in the handoff, mark A done, note that B builds `/d/<device-id>` on the stored server URL, and that D (accounts) is next.
- [ ] **Step 4:** commit: `docs: server setting, moving servers`.

### Finish

- [ ] Run a whole-branch review. Open a PR to `public` with the Task 1 findings and test evidence. It merges with the owner's OK, or on the standing OK if it's green and was tested locally.
- [ ] **Owner rollout:** the owner holds their compose update until D is done. When it's deployed, existing devices fill their server from their key and keep syncing with no action.
