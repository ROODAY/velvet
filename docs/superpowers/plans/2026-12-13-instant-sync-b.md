# Instant sync (B): phone, web and faster sign-out — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A change made anywhere reaches the phone within seconds (UnifiedPush, encrypted Web Push) and an open web tab within a second or two (server-sent events); a signed-out device learns it within seconds; Settings → About shows version, build and server. Release 0.7.0.

**Architecture:** prio-server gains a `webpush` module (RFC 8291 encryption and VAPID with `ring`, no new crate), schema 5 (push keys, the VAPID key), an in-memory `events` hub for `GET push/events`, and a "notify, then revoke" step on every revoking path. prio-core/bridge gain push registration calls and `info`'s new fields. The web's shared worker holds one event stream while a tab is visible. Android uses the `unifiedpush` plugin: a `PushService` owns the distributor and registration lifecycle, a push runs the worker's sync-then-replan, and Settings → Sync gets an "Instant sync" row.

**Tech Stack:** Rust (axum 0.8, tokio, rusqlite, ring 0.17), prio-core/wasm/bridge (flutter_rust_bridge 2.13), React + MUI in a SharedWorker (web), Flutter (Android) with `unifiedpush` 6.2.x, Playwright, `tool/e2e.sh` on the emulator, ntfy.

**Spec:** [`docs/superpowers/specs/2026-12-13-instant-sync-b-design.md`](../specs/2026-12-13-instant-sync-b-design.md). Read it whole before your task; where this plan is silent, the spec decides.

## Global Constraints

- Work in the worktree `C:\Users\<you>\Code\worktrees\prio-instant-sync`, branch `feat/instant-sync`. Never touch `C:\Users\<you>\Code\Prio-Client`. Never push.
- Commits are signed. If signing fails, retry once, then `git -c commit.gpgsign=false commit ...` (owner's standing permission; never change git config, never `--no-verify`).
- **Dependencies:** the only new one is the Flutter `unifiedpush` plugin (6.2.x) and what it pulls in. prio-server gets **no new crate**: crypto with `ring`, base64url with the existing helper in `accounts/secret.rs` (add a decoder beside it), the event stream body with `axum::body::Body` over a `tokio::sync::mpsc` receiver (implement axum's re-exported `HttpBody` trait if needed). If a crate turns out unavoidable, stop and report; the controller asks the owner.
- No personal details in commits or files: placeholders (`<email>`, `<you>`, `example.com`).
- Tests touch only throwaway data: temp dirs, local servers, fakes, the emulator. Never the owner's Pixel or server.
- While working, run only the focused tests for the task. The full suites run once, in Task 13.
- Schema 5 is one-way (the existing `version > SCHEMA_VERSION` refusal). Existing `registrations` rows are dropped by the upgrade (no client has registered yet).
- Pushes and events carry no task data; logs never contain tokens, endpoints, push keys or VAPID private keys. Client ids only as the existing short hash.
- Sync never depends on push: every existing trigger (resume, focus, 60 s timer, 15-minute worker) stays.
- Versions: prio-server, prio-cli (and any crate already versioned with them) `0.7.0`; app `0.7.0+6`.
- Copy, exactly (Android, Settings → Sync, row title **"Instant sync"**), subtitles:
  - **"On, through {app}"** (`{app}` = the distributor's app label, e.g. "ntfy")
  - **"Off"**
  - **"Install a push app such as ntfy for instant sync"** (tap opens `https://docs.ntfy.sh/subscribe/phone/`)
  - **"Choose a push app"** (tap opens a picker of installed distributors by label)
  - **"Instant sync isn't available right now. Prio still syncs about every 15 minutes."**
- Copy, exactly (Settings → About, web and Android, above "Source code"): **"Version"** (`0.7.0`; Android `0.7.0 (6)`), **"Build"** (short commit, or `dev`), **"Server"** (server version; row hidden when not signed in).
- Server settings (env, defaults): `MAX_EVENT_STREAMS_PER_SESSION=10`, `MAX_EVENT_STREAMS_PER_ACCOUNT=200`, `MAX_EVENT_STREAMS=10000` (`0` in any turns the live channel off). Push headers: `Content-Encoding: aes128gcm`, `TTL: 3600`, `Urgency: high`, `Authorization: vapid t=<jwt>, k=<base64url public key>`. Event stream: `event: sync\ndata:\n\n`, keep-alive comment `: k\n\n` every 25 s.

## Review Focus

1. **A session revoked while it has a registration and an open stream:** that device gets exactly one push and one `sync` event, then its stream closes; the push goes to the endpoint read before the delete (a lookup after the delete finds nothing). Tests in Task 4.
2. **A stream whose session expires** (token expiry or idle expiry, not revoke) must stop getting events and close within a minute; a stream must never hand events to a dead session. Test in Task 3.
3. **ntfy down, registration refused (`400` endpoint host not allowed), or no distributor:** the phone's sync works as before and the row shows the right state; no retry loop, no prompt. Tests in Task 9.
4. **Several web tabs, some hidden:** one stream per worker, held only while some tab is visible; hiding every tab closes it; showing one reopens it. Test in Task 6.
5. **Server restart or `401` on reconnect:** the web reconnects with backoff (1 s doubling to 60 s, jitter) and never loops tightly; a `401` runs one sync (showing "signed out") and stops reconnecting until the next sign-in. Tests in Task 6.

---

### Task 1: The Web Push primitives (`webpush` module)

**Files:**
- Create: `crates/prio-server/src/webpush.rs` (registered in `lib.rs`)
- Modify: `crates/prio-server/src/accounts/secret.rs` (make `base64url` `pub(crate)`; add `pub(crate) fn base64url_decode(s: &str) -> Option<Vec<u8>>`, no padding, rejects `+/=` and bad chars)

**Interfaces:**
- Produces:
  - `pub(crate) struct VapidKey` with `fn generate() -> VapidKey`, `fn from_pkcs8(der: &[u8]) -> Result<VapidKey, WebPushError>`, `fn pkcs8(&self) -> &[u8]`, `fn public_key_b64(&self) -> String` (65-byte uncompressed point, base64url), `fn jwt(&self, aud: &str, exp_unix: i64, sub: Option<&str>) -> String` (ES256, header `{"typ":"JWT","alg":"ES256"}`, claims `aud`, `exp`, optional `sub`).
  - `pub(crate) struct PushKeys { p256dh: [u8; 65], auth: [u8; 16] }` with `fn parse(p256dh_b64: &str, auth_b64: &str) -> Result<PushKeys, WebPushError>` (decodes, checks lengths and that `p256dh` starts with `0x04`).
  - `pub(crate) fn encrypt(keys: &PushKeys, plaintext: &[u8]) -> Result<Vec<u8>, WebPushError>`: fresh ephemeral P-256 key (`ring::agreement::EphemeralPrivateKey`) and 16-byte salt per call, then `encrypt_with`.
  - `fn encrypt_with(ecdh_secret: &[u8], as_public: &[u8; 65], salt: &[u8; 16], keys: &PushKeys, plaintext: &[u8]) -> Vec<u8>`: RFC 8291 §3.3–3.4 key derivation (HKDF-SHA256: `PRK_key` from `auth`, `key_info = "WebPush: info\0" || ua_public || as_public`, IKM; then RFC 8188 `CEK` 16 bytes with `"Content-Encoding: aes128gcm\0"` and nonce 12 bytes with `"Content-Encoding: nonce\0"`), one record: plaintext `|| 0x02`, AES-128-GCM, header `salt || rs=4096 (u32 BE) || idlen=65 || as_public`.
  - `pub(crate) enum WebPushError` (`BadKey`, `Crypto`), `Display` without key material.

- [ ] **Step 1: Write the failing tests** (in-file `#[cfg(test)]`):
  - `rfc8291_appendix_a_vector`: copy every value from RFC 8291 Appendix A verbatim (https://www.rfc-editor.org/rfc/rfc8291#appendix-A: `ua_public`, `as_public`, `auth_secret`, `salt`, `ecdh_secret`, plaintext "When I grow up, I want to be a watermelon", and the final message body); `encrypt_with(...)` equals the RFC's body byte for byte. (ring can't import a fixed ECDH private key, so the vector enters after the ECDH step.)
  - `round_trip_through_a_receiver`: the test makes a UA key with `EphemeralPrivateKey`, encrypts `{"t":"sync"}` with `encrypt`, parses the header, agrees with `agree_ephemeral` on the header's `as_public`, derives as the RFC does and decrypts to the plaintext with padding delimiter `0x02`.
  - `two_messages_differ` (fresh salt and key each time).
  - `push_keys_reject_bad_input`: wrong lengths, not base64url, `p256dh` not starting `0x04`.
  - `vapid_jwt_verifies`: split the JWT, verify the signature with `ring::signature::UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public)`, check claims; `sub` absent when `None`; `from_pkcs8(generate().pkcs8())` keeps the same public key.
  - `base64url_decode` round trip and rejection cases (in `secret.rs`).
- [ ] **Step 2: Run them; they fail** — `cargo test -p prio-server --lib webpush` (module missing).
- [ ] **Step 3: Implement** with `ring::{agreement, hkdf, aead, signature, rand}` only. `hkdf::Prk::expand` with a small `KeyType` wrapper for the output lengths (32, 16, 12).
- [ ] **Step 4: Run them; they pass**, plus `cargo clippy -p prio-server --all-targets -- -D warnings`.
- [ ] **Step 5: Commit** — `feat(server): Web Push encryption (RFC 8291) and VAPID with ring`

### Task 2: Schema 5, keyed registrations, encrypted pushes and `info`

**Files:**
- Modify: `crates/prio-server/src/accounts/db.rs` (`SCHEMA_V5`, `SCHEMA_VERSION = 5`; VAPID key load-or-create)
- Modify: `crates/prio-server/src/push_store.rs` (`Registration` gains `p256dh: Vec<u8>`, `auth: Vec<u8>`; `endpoint()` returns the whole target)
- Modify: `crates/prio-server/src/register.rs` (body `p256dh`, `auth` required)
- Modify: `crates/prio-server/src/push.rs` (encrypt, headers, JWT cache per origin)
- Modify: `crates/prio-server/src/lib.rs` (`AppState.vapid: webpush::VapidKey`), `crates/prio-server/src/accounts/api.rs` (`info`)
- Test: `crates/prio-server/tests/common/mod.rs` (`register` sends keys; the fake `Endpoint` decrypts), `tests/sync.rs`, `tests/account_api.rs`, in-file db tests

**Interfaces:**
- Consumes: Task 1's `VapidKey`, `PushKeys`, `encrypt`.
- Produces:
  - `SCHEMA_V5`: `DELETE FROM registrations; ALTER TABLE registrations ADD COLUMN p256dh BLOB NOT NULL DEFAULT x''; ALTER TABLE registrations ADD COLUMN auth BLOB NOT NULL DEFAULT x''; CREATE TABLE server_keys (name TEXT PRIMARY KEY, value BLOB NOT NULL);`
  - `Db::vapid_key(&self) -> Result<Vec<u8>>`: the PKCS#8 under `name = 'vapid'`, created (and stored) on first call inside one transaction.
  - `push_store::Target { session_id: i64, endpoint: String, p256dh: Vec<u8>, auth: Vec<u8> }`; `Store::target(session, since) -> Result<Option<Target>>` replaces `endpoint()`; `Store::targets_of(sessions: &[i64], since) -> Result<Vec<Target>>` (for Task 4).
  - `Pusher::send(&self, target: Target)` (coalesced as today; `deliver` takes the target read at schedule time when given one, else looks it up).
  - `POST push/register` body: `{"transport":"unifiedpush","endpoint":"…","p256dh":"<b64url>","auth":"<b64url>"}`; missing or bad keys → `400` with `"p256dh and auth must be the push keys"`.
  - `info` adds `"push": true` and `"vapid_public_key": "<b64url>"`.
  - JWT: `aud` = endpoint origin (`scheme://host[:port]`), `exp` = now + 12 h, `sub` = `cfg.web_url` if set; cached per origin, renewed when under 1 h left.

- [ ] **Step 1: Write the failing tests:**
  - db: `upgrade_from_4_adds_push_keys_and_drops_registrations` (a v4 database with one registration → version 5, `registrations` empty, `server_keys` exists); `vapid_key_is_created_once` (two calls, same bytes; survives reopen).
  - `tests/account_api.rs`: `info_offers_push_with_the_vapid_key` (`push == true`, key decodes to 65 bytes starting `0x04`, same across a restart on the same data dir).
  - `tests/sync.rs`: `registration_requires_push_keys` (no keys / bad keys → `400`); `an_upload_pushes_encrypted` (the fake endpoint gets `Content-Encoding: aes128gcm`, `TTL: 3600`, `Urgency: high`, a `vapid t=…, k=…` header whose `k` equals `info`'s key and whose JWT `aud` is the endpoint's origin, and a body that decrypts to `{"t":"sync"}` with the registered test keys). Update the existing push tests to register with keys.
- [ ] **Step 2: Run them; they fail** — `cargo test -p prio-server push` and `cargo test -p prio-server --lib db`.
- [ ] **Step 3: Implement.** The fake `Endpoint` in `tests/common` gets a `decrypt(&Hit) -> Vec<u8>` helper using a test UA key made per endpoint (expose a test-only `webpush` decrypt helper under `#[doc(hidden)] pub mod testing` if the integration tests need it).
- [ ] **Step 4: Run them; they pass**, plus `cargo test -p prio-server` (whole crate; it's this task's area) and clippy.
- [ ] **Step 5: Commit** — `feat(server): schema 5, encrypted VAPID pushes, push keys on registration`

### Task 3: The live channel (`GET push/events`)

**Files:**
- Create: `crates/prio-server/src/events.rs`
- Modify: `crates/prio-server/src/config.rs` (`Limits.event_streams_per_session`, `event_streams_per_account`, `event_streams`, env names above; `keepalive: Duration` default 25 s and `liveness_check: Duration` default 60 s, not env)
- Modify: `crates/prio-server/src/lib.rs` (`AppState.events: events::Hub`; route `GET /push/events` beside `/push/register`, outside any request timeout; close all streams on shutdown), `crates/prio-server/src/sync/api.rs` (an upload calls `state.events.upload(account, sender)` beside `pusher.upload`)
- Test: `crates/prio-server/tests/events.rs` (new)

**Interfaces:**
- Produces:
  - `pub(crate) struct Hub` with `fn open(&self, account: i64, session: i64) -> Result<EventStream, Busy>` (enforces the three caps: past per-session/per-account the oldest stream is closed; past the server-wide cap `Busy` → `503` `{"error":"busy"}` with `Retry-After: 5`), `fn upload(&self, account: i64, sender: i64)` (a `sync` to every stream of the account but the sender's, coalesced per stream with the push window `cfg.coalesce`), `fn kick(&self, sessions: &[i64])` (one `sync`, then close; Task 4), `fn close_all(&self)`.
  - Handler: session bearer with scope `sync` (reuse `register::session`), `200` `text/event-stream`, `Cache-Control: no-store`, `X-Accel-Buffering: no`; body starts with a keep-alive comment so proxies flush headers at once.
  - Logs: `info!(account, session, "event stream opened")` and `"event stream closed"` (Task 6's e2e counts them).
  - Liveness: every `liveness_check`, and before each send, the stream checks `db.session_live(session, now)`; dead → close. Counted against the account API rate limiter only at connect (one token per connect, same limiter class as `me`).
  - `0` in any cap: route answers `404` (live channel off).

- [ ] **Step 1: Write the failing tests** (`tests/events.rs`, reading the body as a byte stream with reqwest):
  - `an_upload_reaches_other_sessions_streams_not_the_senders` (two sessions with streams; an add-version through session A → B gets `event: sync`, A gets nothing within 1 s).
  - `uploads_in_the_window_are_coalesced` (three quick uploads → one event, then one more at window end at most).
  - `keepalive_comments_are_sent` (with `keepalive` 100 ms in the test config).
  - `per_session_cap_closes_the_oldest` and `server_wide_cap_answers_503`.
  - `an_expired_session_stream_closes` (a token session with a 1-minute expiry, `liveness_check` 100 ms, clock moved past expiry → stream ends; an upload after that sends nothing to it). (Review Focus 2.)
  - `zero_turns_the_channel_off` (`404`).
  - `shutdown_closes_streams` (server's shutdown completes within 2 s with a stream open).
- [ ] **Step 2: Run them; they fail** — `cargo test -p prio-server --test events`.
- [ ] **Step 3: Implement.** `Hub` holds `Mutex<HashMap<i64 /*account*/, Vec<StreamEntry { session, id, opened_ms, tx: mpsc::Sender<Frame> }>>>`; a full or closed channel drops the entry. Body: a type implementing axum's `HttpBody` over `mpsc::Receiver<Bytes>` plus a keep-alive `tokio::time::Interval`.
- [ ] **Step 4: Run them; they pass**, plus `cargo test -p prio-server --test sync` and clippy.
- [ ] **Step 5: Commit** — `feat(server): live sync events for open web apps`

### Task 4: Notify, then revoke

**Files:**
- Modify: `crates/prio-server/src/accounts/api.rs` (`logout`, `revoke` (both branches), `password`, `reset_confirm`), `crates/prio-server/src/accounts/rotation.rs` (`commit`, account deletion), `crates/prio-server/src/accounts/db.rs` (helpers that return the ids they revoke)
- Create: `crates/prio-server/src/signout.rs` (one helper all paths call)
- Test: `crates/prio-server/tests/signout.rs` (new)

**Interfaces:**
- Consumes: `Store::targets_of`, `Pusher::send` (Task 2), `Hub::kick` (Task 3).
- Produces: `pub(crate) async fn revoke_and_notify<F, Fut>(state: &AppState, sessions: Vec<i64>, revoke: F) -> Result<…>` (or an equivalent two-step: `prepare(sessions) -> Notice` before the delete, `Notice::send(self)` after). Order: read targets → revoke (the existing db call) → `pusher.send(target)` for each and `events.kick(&sessions)`. `db.revoke_sessions`, `revoke_listed`, `commit_rotation` and `delete_account` return (or are preceded by a query for) the session ids they remove; the caller's own session is never notified.

- [ ] **Step 1: Write the failing tests**, one per path, each with a registered fake endpoint and an open stream on the victim session(s) and on a survivor:
  - `logout_closes_its_own_streams_without_a_push` (the device asked, so no push; its streams, e.g. a browser's other tabs, get `sync` and close), then `revoking_a_device_pushes_it_and_closes_its_stream` (Review Focus 1: exactly one decryptable push to the endpoint registered before the revoke, one `sync` event, stream ends; survivor gets nothing).
  - `password_change_notifies_the_sessions_it_revokes` (only the listed ones).
  - `reset_notifies_every_session`.
  - `rotation_commit_notifies_every_other_session`.
  - `account_deletion_notifies_every_other_session`.
- [ ] **Step 2: Run them; they fail** — `cargo test -p prio-server --test signout`.
- [ ] **Step 3: Implement** through the one helper; no path sends before its revoke commits, and a failed revoke sends nothing.
- [ ] **Step 4: Run them; they pass**, plus `cargo test -p prio-server --test account_api --test rotation` and clippy.
- [ ] **Step 5: Commit** — `feat(server): tell a device to sync before revoking its session`

### Task 5: prio-core, bridge and wasm: push registration and `info`

**Files:**
- Modify: `crates/prio-core/src/account.rs` (`ServerInfo.push: bool` `#[serde(default)]`, `ServerInfo.vapid_public_key: Option<String>` `#[serde(default)]`; `AccountApi::push_register`, `push_unregister`)
- Modify: `apps/mobile/rust/src/api/account.rs` (+ DTOs in `types.rs`), then regenerate the bridge (`flutter_rust_bridge_codegen generate`, as the repo's README says)
- Modify: the TypeScript export of `ServerInfo` (follow the existing ts-rs/export path for `ServerInfo`)
- Test: `crates/prio-core/tests/` sync/account tests against prio-server (follow the existing pattern that starts prio-server)

**Interfaces:**
- Produces:
  - `AccountApi::push_register(&self, session: &Session, endpoint: &str, p256dh: &str, auth: &str) -> Result<()>` (`POST push/register`, transport `unifiedpush`); `AccountApi::push_unregister(&self, session: &Session) -> Result<()>` (`DELETE`).
  - Bridge: `pub async fn push_register(server: String, token: String, endpoint: String, p256dh: String, auth: String) -> BridgeResult<()>`, `pub async fn push_unregister(server: String, token: String) -> BridgeResult<()>`; `ServerInfoDto` gains `push: bool`, `vapid_public_key: Option<String>`.
  - TS `ServerInfo` gains `push: boolean`, `vapid_public_key: string | null`.

- [ ] **Step 1: Write the failing tests:** `info_reports_push` (a 0.7 server → `push: true`, key `Some`); `info_from_an_older_server_parses` (a JSON without the fields → `push: false`, `None`); `push_register_round_trip` (register with keys from a test UA key, then an upload from another session reaches the fake endpoint; unregister, next upload doesn't).
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement**, regenerate the bridge and the TS types.
- [ ] **Step 4: Run them; they pass**, plus `cargo test -p prio-core account`, `cargo clippy --workspace --all-targets -- -D warnings`, the wasm clippy the README lists, and `cargo test` in `apps/mobile/rust`.
- [ ] **Step 5: Commit** — `feat(core): push registration and info's push fields`

### Task 6: Web — the live channel in the shared worker

**Files:**
- Create: `apps/web/src/engine/liveStream.ts`, `apps/web/src/engine/liveStream.test.ts`
- Modify: `apps/web/src/engine/core.ts` (start/stop the stream with visibility and session; run `backgroundSync` on each event)
- Test: `apps/web/e2e/live-sync.spec.ts` (new)

**Interfaces:**
- Consumes: TS `ServerInfo.push` (Task 5); `core.ts`'s `backgroundSync`, `signed()`, port visibility map.
- Produces: `createLiveStream(deps: { fetch: typeof fetch; onSync: () => void; onUnauthorized: () => void; random?: () => number; setTimeout?: typeof setTimeout }): { start(server: string, token: string): void; stop(): void }`. Parses `text/event-stream` lines (`event: sync` + blank line → `onSync`; comments ignored). Backoff 1 s doubling to 60 s with ±20 % jitter, reset after a stream stays up 60 s. `401` → `onUnauthorized()` and no reconnect until the next `start`. `404` (channel off) → no reconnect until next `start`.
- In `core.ts`: start after a successful sync when `info.push` is true, some port is visible and a session exists; stop when no port is visible, on sign-out, on local-only, and on `onUnauthorized` (which calls `backgroundSync` once). Restart on sign-in with the new token.

- [ ] **Step 1: Write the failing tests:**
  - Vitest (`liveStream.test.ts`, fake fetch with a controllable `ReadableStream`): `calls onSync per sync event, ignores comments`; `reconnects with backoff 1s, 2s, 4s… capped at 60s` (fake timers; jitter bounds); `401 calls onUnauthorized once and stops`; `404 stops without reconnecting`; `stop() aborts the fetch and cancels a pending reconnect`.
  - Playwright (`live-sync.spec.ts`, the existing prio-server fixture): `a change from the CLI shows in an open tab within 3 s` (no focus change; doesn't call `testTick`); `a revoked tab shows signed out within 3 s` (revoke its session from another session via the account API); `hiding every tab closes the stream, showing one reopens it` (Review Focus 4: two pages; Playwright can't see SharedWorker requests, so count streams from prio-server's own info log lines `event stream opened` / `event stream closed` (account and session ids only, added in Task 3), read from the fixture's captured server output; add the capture to the fixture if it has none); `after the server restarts the tab reconnects and still gets events` (Review Focus 5).
- [ ] **Step 2: Run them; they fail** — `npx vitest run src/engine/liveStream.test.ts`, `npx playwright test e2e/live-sync.spec.ts --project=chromium`.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them; they pass** (Vitest; Playwright on chromium, firefox and webkit for this spec only), plus `npx tsc --noEmit` and `npx eslint .`.
- [ ] **Step 5: Commit** — `feat(web): live sync events while a tab is open`

### Task 7: Web — version, build and server in About

**Files:**
- Modify: `apps/web/vite.config.ts` (`define: { __PRIO_VERSION__, __PRIO_COMMIT__ }`: the version read from `crates/prio-server/Cargo.toml`'s `version`; the commit from `PRIO_COMMIT` env, else `git rev-parse --short HEAD` when available, else `dev`), `apps/web/src/vite-env.d.ts` (declarations)
- Modify: `apps/web/src/settings/AboutLinks.tsx` (three rows above the links; remove the "no version of its own" comment), `SettingsDialog.tsx` if the server version must be passed in
- Modify: `deploy/web/Dockerfile` and the CI web-image job (pass `PRIO_COMMIT` from `github.sha`)
- Test: `apps/web/src/settings/AboutLinks.test.tsx`, a visual snapshot update

**Interfaces:**
- Produces: `AboutLinks({ serverVersion }: { serverVersion: string | null })` rendering "Version", "Build", "Server" (Server only when `serverVersion` is set; the dialog passes the signed-in server's `info.version`).

- [ ] **Step 1: Write the failing test:** renders `Version 0.7.0` (from the define), `Build` with the commit or `dev`, `Server 0.7.0` when given and no Server row when `null`; and a test that `SettingsDialog` mounts `AboutLinks` (closes plan 1's deferral).
- [ ] **Step 2: Run it; it fails.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run it; it passes**; update the settings visual snapshots (`npx playwright test --update-snapshots` for the settings visual spec only) and check the diff shows only the new rows.
- [ ] **Step 5: Commit** — `feat(web): version, build and server in About`

### Task 8: Android — version, build and server in About

**Files:**
- Create: `apps/mobile/lib/src/platform/platform_info.dart` (a `MethodChannel('app.prio/platform')` wrapper), `apps/mobile/android/app/src/main/kotlin/.../MainActivity.kt` handler (follow the existing activity's package)
- Modify: `apps/mobile/lib/src/ui/settings/settings_screen.dart` (three tiles above "Source code"), `.github/workflows/ci.yml` (`--dart-define=PRIO_COMMIT=${{ github.sha }}` on the release and debug APK builds), `apps/mobile/README.md` (release build command)
- Test: `apps/mobile/test/ui/settings_about_test.dart`, settings goldens

**Interfaces:**
- Produces: `class PlatformInfo { Future<({String name, int code})> version(); Future<String?> appLabel(String package); }` (channel methods `version` → `PackageManager.getPackageInfo` `versionName`/`longVersionCode`; `appLabel` → `getApplicationLabel`, `null` if not installed). Injected through the existing scope so tests fake it. `const prioCommit = String.fromEnvironment('PRIO_COMMIT', defaultValue: 'dev')`, shown shortened to 7 characters.

- [ ] **Step 1: Write the failing widget test:** with a fake `PlatformInfo` (`0.7.0`, `6`) shows `Version` / `0.7.0 (6)`, `Build` / `dev`, `Server` / the session's server version; no Server tile in local-only mode.
- [ ] **Step 2: Run it; it fails** — `flutter test test/ui/settings_about_test.dart`.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run it; it passes**; regenerate the settings goldens (`flutter test --update-goldens --tags golden` for the settings golden file only) and check the diff.
- [ ] **Step 5: Commit** — `feat(android): version, build and server in About`

### Task 9: Android — `PushService` and the Instant sync row

**Files:**
- Modify: `apps/mobile/pubspec.yaml` (`unifiedpush: 6.2.1`, pinned like the other deps), `apps/mobile/android/app/build.gradle.kts` (the plugin readme's Tink fix if the build needs it; check `minSdk 26` is enough)
- Create: `apps/mobile/lib/src/push/push_service.dart`, `apps/mobile/lib/src/push/unified_push_port.dart` (a thin interface over the plugin's static API, so tests fake it), `apps/mobile/lib/src/ui/settings/instant_sync_row.dart`
- Modify: `apps/mobile/lib/src/state/secret_store.dart` (`PushSecret`: endpoint, p256dh, auth as one JSON value under `push`; cleared by `clearAll`), `apps/mobile/lib/src/state/settings.dart` (`instantSync` bool default `true`; `lastPushRegister` int ms), `apps/mobile/lib/src/account/account_service.dart` (`signOut`, `chooseLocalOnly`, remove-data paths call `PushService.disable(unregisterServer: …)`), `settings_screen.dart` (`SyncSection` shows the row), `main.dart` (start `PushService` after the session is known)
- Test: `apps/mobile/test/push/push_service_test.dart`, `apps/mobile/test/ui/instant_sync_row_test.dart`

**Interfaces:**
- Consumes: bridge `push_register`/`push_unregister`, `ServerInfoDto.push`/`vapidPublicKey` (Task 5); `PlatformInfo.appLabel` (Task 8).
- Produces:
  - `enum InstantSyncState { off, noDistributor, choose, on, unavailable, hidden }`.
  - `class PushService extends ChangeNotifier { InstantSyncState get state; String? get distributorLabel; Future<void> start(); Future<void> setEnabled(bool on); Future<void> choose(String package); Future<void> disable({required bool unregisterServer}); Future<void> refreshIfDue(); }`
    - `start()`: in synced mode with `info.push`, `instantSync` on: `tryUseCurrentOrDefaultDistributor()`; else exactly one distributor → `saveDistributor`; several → `choose`; none → `noDistributor`. Then `registerApp(vapid: key)`.
    - `onNewEndpoint(endpoint)`: store `PushSecret`, `push_register(...)`; success → `on` and `lastPushRegister = now`; failure → `unavailable` (no retry until the next `start` or `refreshIfDue`).
    - `onUnregistered` / `onRegistrationFailed` → `unavailable` (or `noDistributor` if none is installed now).
    - `refreshIfDue()`: if `on` and `lastPushRegister` older than 24 h, re-POST the stored `PushSecret` (used by the worker, Task 10).
    - `disable(unregisterServer:)`: `push_unregister` (best effort, only while a session exists), `UnifiedPush.unregister`, delete `PushSecret`.
  - Row: `InstantSyncRow(service)` with the exact copy from Global Constraints, a `Switch` bound to `setEnabled`, the install link and the picker.

- [ ] **Step 1: Write the failing tests** (fake `UnifiedPushPort`, fake engine bridge calls):
  - `push_service_test.dart`: `uses the default distributor and registers with the server`; `one installed distributor is saved without asking`; `several and no default → choose`; `none → noDistributor and no server call`; `a 400 from register → unavailable, sync untouched, no retry loop` (Review Focus 3: assert exactly one register call over several notifies); `server without push → hidden`; `local-only → hidden and nothing registered`; `setEnabled(false) unregisters both and stays off across start()`; `signOut and remove-data unregister and clear PushSecret`; `refreshIfDue re-registers after 24 h only`.
  - `instant_sync_row_test.dart`: each state's exact subtitle; tapping the install line launches `https://docs.ntfy.sh/subscribe/phone/`; the picker lists labels and calls `choose`.
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement**; `flutter pub get`, then `flutter build apk --debug --target-platform android-x64` to prove the plugin builds (apply the readme's Gradle fixes only if the build fails on them).
- [ ] **Step 4: Run them; they pass**, plus `flutter analyze` and the settings goldens (regenerate only the Sync section's if the row changes them).
- [ ] **Step 5: Commit** — `feat(android): instant sync through UnifiedPush`

### Task 10: Android — handling a push, the worker refresh and the resume retry

**Files:**
- Modify: `apps/mobile/lib/main.dart` (`Future<void> main(List<String> args)`: with `--unifiedpush-bg`, initialise UnifiedPush with the handlers and don't `runApp`), `apps/mobile/lib/src/background/background.dart` (`runPushSync()`; a process-wide guard shared with `runSyncTask`; `runSyncTask` calls `PushService.refreshIfDue` through a background-safe path), `apps/mobile/lib/src/push/push_service.dart` (`onMessage` dispatch), `apps/mobile/lib/src/state/sync_controller.dart` (resume retry)
- Test: `apps/mobile/test/background/push_dispatch_test.dart`, `apps/mobile/test/state/sync_controller_test.dart` (existing file)

**Interfaces:**
- Consumes: `PushService` (Task 9), `BackgroundContext` and `runSyncTask` (existing).
- Produces:
  - `Future<void> runPushSync({Future<BackgroundContext> Function() open = BackgroundContext.open})`: `replayPendingActions`, `syncIfSynced`, `replan`, bounded as the worker is; returns at once if another push or worker run is in progress in this process (`_syncGuard`, a shared `Future?`).
  - `onMessage` (content ignored, decrypted or not): app in the foreground (an `AppLifecycleState.resumed` flag the app sets) → `SyncController.syncNow(reason: 'push')`; otherwise `runPushSync()`.
  - `SyncController`: after a `resume` sync ends `unreachable`, one `syncNow(reason: 'resume-retry')` after `resumeRetry` (default 5 s, injectable); never chained.

- [ ] **Step 1: Write the failing tests:** `a push in the foreground syncs through the controller`; `a push in the background runs sync then replan`; `a push while the worker runs doesn't start a second sync`; `the worker refreshes the registration at most daily`; `an unreachable resume sync retries once after 5 s` and `a successful resume sync doesn't retry` (fake_async).
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement.** Check on the emulator that a push with the app swiped away runs `runPushSync` (log line by type only) before moving on; record what the plugin needed (entry point, `@pragma('vm:entry-point')`) in a code comment.
- [ ] **Step 4: Run them; they pass**, plus `flutter analyze` and `flutter test --exclude-tags golden test/background test/state`.
- [ ] **Step 5: Commit** — `feat(android): a push syncs and replans; retry a failed resume sync once`

### Task 11: Emulator scenario with ntfy, and CI

**Files:**
- Modify: `apps/mobile/tool/e2e.sh` (scenario `instant_sync`; header documents the ntfy setup), `apps/mobile/integration_test/` (a test file for it, following the existing scenario files), `.github/workflows/ci.yml` (the scenario in an emulator group; ntfy as a service container; the ntfy APK download pinned by SHA-256)
- Create: `apps/mobile/tool/ntfy/server.yml` (test ntfy config: `base-url`, `listen-http`, `upstream`-less, UnifiedPush topics open)

**Interfaces:**
- Consumes: everything above. prio-server for the test runs with `ALLOW_HTTP_ENDPOINTS=true` and `ENDPOINT_HOSTS=10.0.2.2` (ntfy reached from the emulator at `10.0.2.2`).

- [ ] **Step 1: Write the scenario:** start prio-server and ntfy (`wsl -e docker run … binwiederhier/ntfy:<pinned> serve` locally; the CI service container); install the pinned ntfy APK and point it at `http://10.0.2.2:<port>` (via its settings intent or `adb shell am` as its docs allow; if it can't be scripted, the scenario's header says what the agent does by hand and CI uses the same `adb` steps); sign the app in with a setup code from the CLI; assert the Instant sync row shows "On, through ntfy"; send the app home (`input keyevent HOME`); add a task with the CLI; assert within 10 s that the app synced it (the app's test hook or the notification/replan log by type); revoke the app's session with the CLI; assert within 10 s that the app shows signed out.
- [ ] **Step 2: Run it; it fails before Task 9/10's code is present** (skip if already built; then run it and confirm it fails when ntfy is stopped: the 10 s assertion trips).
- [ ] **Step 3: Make it pass** locally on `Medium_Phone_API_36.0` (`tool/e2e.sh instant_sync`), then on `prio-ci-34` cold-booted with `-wipe-data`.
- [ ] **Step 4: Run it twice more** to check it's not flaky.
- [ ] **Step 5: Commit** — `test(android): instant sync scenario with ntfy on the emulator`

### Task 12: Deployment files, docs and versions

**Files:**
- Modify: `deploy/docker-compose.yml` and `deploy/Caddyfile` (optional `ntfy` service with a pinned image, its own host, `auth-default-access: deny-all` + `up*` write for everyone, `visitor-subscriber-rate-limiting: true`; Caddy passes `push/events` unbuffered; prio-server `ENDPOINT_HOSTS` example)
- Modify: `docs/self-hosting.md` ("Upgrading from 0.6": schema 5 one-way, back up first; "Instant sync": ntfy self-hosted or ntfy.sh, `ENDPOINT_HOSTS`, the phone's ntfy app; the three stream limits; a proxy note that `push/events` must not be buffered or time out)
- Modify: `deploy/server/README.md` (registration body with keys, encrypted pushes and headers, `GET push/events`, notify-before-revoke, the env table rows, `info`'s new fields)
- Modify: versions (`crates/prio-server/Cargo.toml`, `crates/prio-cli/Cargo.toml` and any crate versioned with them, `Cargo.lock`, `apps/mobile/pubspec.yaml` → `0.7.0+6`), `docs/testing/manual-regression.md` (instant sync and About checks for web and Android), `docs/superpowers/handoff-next.md` (B done; what's next), the old spec's header (points to this one)
- Test: `docker compose -f deploy/docker-compose.yml config` validates (in WSL); a Caddy `adapt` check if the repo has one

- [ ] **Step 1: Write the changes.**
- [ ] **Step 2: Validate:** `wsl -e docker compose -f deploy/docker-compose.yml config -q` exits 0; `cargo build -p prio-server -p prio-cli` shows 0.7.0; `prio --version` from the build prints `prio 0.7.0`.
- [ ] **Step 3: Commit** — `docs: instant sync deployment, upgrading from 0.6; release 0.7.0`

### Task 13: Full suites, manual pass, PR (the controller's)

- [ ] **Step 1: Full suites** (one heavy thing at a time; `./gradlew --stop` after builds): `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; wasm clippy; web `npx vitest run`, `tsc`, `eslint`, Playwright on all browsers plus visual; `flutter analyze`, `flutter test` (goldens on Windows); `tool/e2e.sh` scenarios `instant_sync`, `signin_codes_and_signout`, `server_upload_and_switch`, `rotation_with_cli`.
- [ ] **Step 2: Manual pass** per `docs/testing/manual-regression.md` on a local prio-server and local ntfy: Chrome (live sync between two browsers and the CLI; revoke a tab; About rows) and the emulator (Instant sync row states with and without ntfy, background push, revoke, About rows). Record it in the PR body.
- [ ] **Step 3: PR** to `public` with the release notes (schema 5 one-way; `info` fields; registration body change; `GET push/events`; new env settings; ntfy) and the owner's runbook. Ask the owner before tagging and before the compose PR (ntfy on the tailnet, prio-server 0.7.0 with `ENDPOINT_HOSTS`).
- [ ] **Step 4: The owner's Pixel** (only with the owner): install the ntfy app and point it at their ntfy; install 0.7.0; check the spec's "done means" (background web edit within seconds, a reminder set on the web 2 minutes ahead fires on time, revoking the Pixel shows signed out within seconds, an open web tab shows a CLI edit within seconds).
