# Accounts, plan 3 of 5: the web client

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The web app signs in to a Prio server with an email and password, holds a session and the encryption key, syncs only through the session route, sets up other devices by pairing code, and offers the whole of Settings → Account: password, devices and tokens, Taskwarrior, show and replace the key, sign out, delete. The server's emailed links (`#/signup`, `#/reset`, `#/verify`) open working pages. A web device that holds a `prio1:` key signs in with no key entry and keeps its tasks.

**Architecture:** prio-wasm gains a `fetch`-based `Http` for prio-core's `AccountApi` and binds the account API, key forms, pairing codes, the strength meter and session-route sync. The worker (`apps/web/src/engine/`) stays the only holder of the token and the key: it keeps them in its settings IndexedDB, runs a sign-in state machine (`signin.ts`, the CLI's `signed_in` decisions), syncs through `<server>/s/<token>`, and maps every refusal to a sync status the UI shows. Key rotation's server sequence moves from the CLI into prio-core (`rotation`), so the web (and plan 4's Android) run the same code the CLI does. Legacy `prio1:` sync stays only until the UI has moved (Task 10 removes it).

**Tech Stack:** Rust 2024 (prio-core, prio-wasm, prio-server), wasm-bindgen + web-sys (new web-sys *features* only), React 19 + MUI 9, Vite, Vitest, Playwright. No new dependencies.

**Spec:** [`docs/superpowers/specs/2026-12-10-accounts-design.md`](../specs/2026-12-10-accounts-design.md) is the authority; read it first. The server's contract is [`deploy/server/README.md`](../../../deploy/server/README.md). The CLI (`crates/prio-cli/src/account_cmd.rs`) is the reference for every sign-in, sync and rotation decision: when this plan says "as the CLI does", read that function.

## The five plans

As in [plan 1](2026-12-10-accounts-1-server.md#the-five-plans). This is plan 3. It also takes the "Plan 3 (clients)" items deferred from plan 1 (Task 2, Task 8, Task 9) and the "For plans 3–4" notes in `handoff-next.md` that concern the web.

## Global Constraints

- Worktree `C:\Users\<you>\Code\worktrees\accounts-web`, branch `feat/accounts-web` from `public/main`. Never touch `Prio-Client` (the owner's checkout). Never use Agent `isolation: "worktree"`.
- Never use the owner's real server, data, keys, browser profile data or Pixel. Tests use local prio-servers with temp data dirs and throwaway accounts. Docker only in WSL (`wsl -e docker`), with a `wsl -e sleep 3600` keepalive running.
- Commits are signed; push only to `public`. Stop any dev server you start, and its `node` children.
- **No new dependencies.** Adding web-sys features to prio-wasm's existing `web-sys` dependency, and turning on prio-core's existing `strength` feature (zxcvbn, owner-approved in spec decision 18) for prio-wasm, are not new dependencies. Anything else: stop and ask.
- **The token and the key stay in the worker.** The page never receives the session token or the key, except: `showKey` (after the password), the words of a generated or rotated key, a pairing code, and a created agent token (shown once). No `console.*` call or thrown message carries a token, a key, a password or a pairing code. URLs in messages go through the core's redaction (`/s/<token>/`).
- **Decision 17:** the web syncs only through a session. Bare-key (plain-route) sync is removed by Task 10. Local-only use stays.
- **Decision 11:** CSP stays `connect-src 'self'`. The web talks only to its own origin's `/sync`.
- The owner prefers clean code to backwards compatibility, as long as no data is lost: delete replaced code instead of keeping it alongside (`KeyPanel`, `JoinFlow`, `joinLink.ts`, the Server → Change row, the `prio1:` ops).
- Server routes and codes come from `deploy/server/README.md`; add the ones Task 2 adds (`POST password/check`, `400 name_invalid`).
- User-facing copy fixed by the spec or the CLI (use these words exactly):
  - `"Save these in your password manager. Without them, nobody can recover your tasks."`
  - `"This key doesn't unlock this account's tasks."`
  - `"Signed out. Sign in again to keep syncing."`
  - `"Confirm your email to start syncing. Your tasks are safe on this device."`
  - `"Sync paused: your encryption key is being replaced."`
  - `"Couldn't sign in. Check your password, or confirm your email first."` (wrong credentials when `info.email_confirmation`; else the server's message)
  - `"N changes from this device were added after the key change."` / `"1 change from this device was added after the key change."`
  - `"Anyone with this code can sign in as you and read your tasks for the next 10 minutes. Don't share it or screenshot it."`
  - `"A token with pair can set up devices, which is as strong as a device."`
  - `"Replacing the encryption key protects future data only: anyone who synced with the old key keeps what they have. Your other devices are signed out, and each needs the new key to sign in again."`
  - `"This account's encryption key was replaced on another device: enter the new one."`
  - `"This account is disabled. Ask the server's operator."`
- Run `bash tool/codegen.sh` in `apps/mobile` before pushing and check `git diff` (core types change in Task 3).

## Decisions this plan makes

- **Orchestration stays in the worker (TypeScript),** next to the scheduler it already has; prio-wasm exposes primitives. The one exception is key rotation's server sequence (sync, bare copy, begin, pull, upload, commit, abort-then-`me`), which moves into prio-core so the CLI, web and Android share it.
- **Sign-in is one state machine in the worker** (`engine/signin.ts`, pure, with injected deps, unit-tested in Vitest). The session it gets is held in memory until every step succeeds; nothing is stored before, and on cancel or failure the session is revoked (as the CLI's `complete`).
- **A new key is generated without asking** when the account has no data (`probe` through the session answers `no_data`) or on signup; the person confirms the 24 words before anything syncs. When the account has data, the key step asks for the words or the 43-character key.
- **Signup with email confirmation on** stores the session, account and generated key at once (the server answers `403 email_unconfirmed` to every check), and leaves `lastClientId` unset. The scheduler's first sync after confirmation is a `join` (no question for an empty account), which uploads the device's tasks. This rule ("`lastClientId` differs from the account's client id → join, not sync") covers every case where an account was stored without a join.
- **The moved notice can't name the new address.** Browsers hide a redirect's `Location` from scripts (`fetch(…, {redirect: "manual"})` gives an opaque response). The worker detects the move (an `opaqueredirect` on `GET <server>/`) after a sync fails as unreachable, shows "Prio's server has moved. Reload this page to follow it.", and stops syncing; Reload lets the browser follow the redirect. This deviates from the spec's "Prio has moved to <address>": say so in the PR.
- **Changing server on the web** is signing out and signing in elsewhere (the server field on the sign-in form, prefilled with `<origin>/sync`). A.'s Server → Change row is removed: under decision 11 the web reaches no other origin anyway.
- **"Show encryption key" behind a password** needs a password check, which the server lacks: Task 2 adds `POST password/check`.
- **Account deletion** leaves the device local-only with its tasks (spec: "Local data stays on the device until the user removes it").
- **e2e accounts** are created through the worker's RPC (`signup`), one per test, on a prio-server with `SIGNUP=open` and raised rate limits. Argon2 in the debug server is made fast with a dev-profile override (Task 5).

## Review Focus

- **A reload or second tab in the middle of sign-in.** The pending session lives only in the worker's memory. Reloading at the words step must store nothing, and signing in again must work (a fresh account still has no data, so a new key is generated). Expected: no key, account or session stored; no half-signed-in state. (Task 6 test `reload during the words step stores nothing`.)
- **The session revoked while the app is open** (another device revokes it, a password change, a rotation elsewhere). Expected: within one sync the status reads "Signed out. Sign in again to keep syncing.", tasks stay, no request loop, and signing in again asks for no key. (Task 7 test `a revoked session signs this device out and signing in needs no key`.)
- **The server unreachable during sign-in or signup.** Expected: "Couldn't reach that address.", nothing stored, the device stays as it was (local or welcome), and a retry works. (Task 6 test `sign-in with the server down stores nothing`.)
- **Keys pasted messily.** Extra spaces, capitals, commas, a newline between words, a pairing code pasted into the key field, a `prio1:` key of another account. Expected: the same key, or the core's message naming only a position, or "this is a pairing code" / "This prio1 key belongs to another account." (Task 6 test `the key step forgives formatting and explains wrong input`.)
- **The token or key leaking to the page or the console.** The `account` op, sync states and errors must never hold them. Expected: no 43-character token or key in any RPC result except the documented ones, and none in console output during the suite's account tests. (Task 5 test `account state carries no secret`; Task 7 asserts console output.)

---

### Task 1: The plan, and the handoff pointer

**Files:** Add this plan. Modify `docs/superpowers/handoff-next.md` (D's item 3 links this plan).

- [ ] **Step 1:** Link this plan from D's item 3 in `handoff-next.md` ("**Web: in progress** ([plan](plans/2026-12-11-accounts-3-web.md))").
- [ ] **Step 2:** Commit `docs(accounts): plan 3 (web)`.

### Task 2: Server: password check, invites, names

Three items deferred to plan 3, plus the route the web's "Show encryption key" needs.

**Files:**
- Modify: `crates/prio-server/src/accounts/api.rs` (routes, `signup`, `login`, `tokens`), `crates/prio-server/src/accounts/pairing.rs` (`redeem`), `crates/prio-server/src/accounts/secret.rs` (name rule)
- Modify: `deploy/server/README.md` (route table, error codes)
- Test: the existing server integration tests (`crates/prio-server/tests/` or the `#[cfg(test)]` modules beside the handlers; follow where `signup` and `tokens` are already tested)

**Interfaces:**
- Produces: `POST <prefix>/account/api/password/check` `{password}` → `204`; device session + password, like `rotate/begin` (`403 device_required` for a token, `401 wrong_password`, the same password-check rate limit as the other device+password routes). `400 name_invalid` from `signup`, `login`, `pair/redeem` (`device_name`) and `tokens` (`name`).

- [ ] **Step 1: Write the failing tests**
  - `password_check_answers_204_for_the_right_password_and_401_otherwise`: a device session; right password → 204; wrong → 401 `wrong_password`.
  - `password_check_refuses_an_agent_token`: a token with every scope → 403 `device_required`.
  - `password_check_is_rate_limited`: as the existing password-check limit test for `rotate/begin`, now on `password/check`.
  - `an_invite_survives_a_signup_refused_as_email_taken`: `SIGNUP=invite`, confirmation off; an invite; signup with a taken address → 409 `email_taken`; the same invite then creates a new account (201).
  - `a_decoy_signup_uses_up_the_invite`: `SIGNUP=invite`, confirmation on (SMTP configured as in the existing decoy tests); signup with a taken address → 201 (decoy); the same invite again → 403 `invite_invalid`. (A decoy must look like a real signup, so it uses the invite too.)
  - `names_are_1_to_100_characters_after_trimming`: `device_name` `""`, `"   "` and 101 × `"é"` → 400 `name_invalid` on `signup`, `login`, `pair/redeem`; token `name` the same on `tokens`; `"  Pixel 8  "` is stored as `"Pixel 8"` (check through `GET sessions`); 100 × `"é"` is accepted.
- [ ] **Step 2: Run** `cargo test -p prio-server` → the new tests fail.
- [ ] **Step 3: Implement**
  - `fn check_name(name: &str) -> Result<String, ApiError>` in `secret.rs` (trim; 1–100 `char`s; else `400 name_invalid`); call it in the four handlers before any write.
  - `password/check`: a handler that resolves a device caller and calls the existing `check_password`; no other effect.
  - The invite is marked used in the same transaction that inserts the account (real signup) or the decoy session (decoy); a `409 email_taken` path rolls back or never marks it.
- [ ] **Step 4: Run** `cargo test -p prio-server` and `cargo clippy -p prio-server --all-targets -- -D warnings` → pass.
- [ ] **Step 5:** README: add the `POST password/check` row ("device + password", "`{password}` → `204`: checks the password, nothing else"), `name_invalid` to the signup/login/tokens/redeem rows' errors, and the invite rule ("An invite is used up by the signup it creates, or by a decoy; a `409 email_taken` leaves it unused").
- [ ] **Step 6: Commit** `feat(server): password check; invites survive email_taken; names 1-100 chars`.

### Task 3: Core: password check, serializable account types, clearing a device, rotation

**Files:**
- Modify: `crates/prio-core/src/account.rs`, `crates/prio-core/src/engine.rs`, `crates/prio-core/src/strength.rs`, `crates/prio-core/src/lib.rs`
- Create: `crates/prio-core/src/rotation.rs`
- Modify: `crates/prio-cli/src/account_cmd.rs`, `crates/prio-cli/src/files.rs` (use core's rotation and `PendingKey`)
- Test: `account.rs` and `engine.rs` test modules, `rotation.rs` tests (against a real prio-server with seeded accounts, as the existing account tests do), the CLI's existing rotation tests

**Interfaces:**
- Produces:
  - `AccountApi::check_password(&self, session: &Session, password: &str) -> Result<()>` (`POST password/check`).
  - `ServerInfo`, `Me`, `SessionInfo`, `Grant` (still redacted in `Debug`), `strength::Strength` derive `Serialize`, and `ts_rs::TS` under feature `ts` (`ts(export)`), so `apps/web/src/core/generated/` gets `ServerInfo.ts`, `Me.ts`, `SessionInfo.ts`, `Strength.ts`. `Strength` is exported even when the `strength` feature is off (move the struct out of the gated code if it is gated).
  - `Engine::clear(&self) -> Result<()>`: destroys the storage and reopens it empty (the existing wipe with `keep_data = false`, no longer test-only) and drops the pending-upload marker. Publishes a change.
  - `rotation::PendingKey { client_id: Uuid, old_client_id: Uuid, key: EncryptionKey }` (Debug redacts the key), with `Serialize`/`Deserialize` as `{client_id, old_client_id, key: <raw string>}`.
  - `rotation::prepare<H: Http>(engine: &Engine, api: &AccountApi<H>, session: &Session, password: &str, old: &SyncConfig) -> Result<PendingKey>`: the CLI's `key_rotate` from "sync this device under the old key" through "upload the copy to the pending client id" (a `RotationInProgress` on the first sync aborts with the password and syncs again; the bare in-memory copy pulls once before `rotate/begin` and once after with snapshots avoided; a failure after `begin` aborts, best effort, and returns the error).
  - `rotation::Committed { Done(KeyFormat), Dropped(PrioError), Unknown(PrioError) }` and `rotation::commit<H: Http>(api: &AccountApi<H>, session: &Session, password: &str, pending: &PendingKey) -> Committed`: `rotate/commit`; `Ok` with the pending id → `Done`; `Ok` with another id → `Unknown`; an error → abort, then `me`, then [`pending_outcome`] decides `Done` (format from `me`), `Dropped` or `Unknown`.
  - `rotation::PendingOutcome { Adopt, Drop, Keep }` and `rotation::pending_outcome(pending: Uuid, old: Uuid, aborted: bool, now: Option<Uuid>) -> PendingOutcome`, moved from the CLI unchanged.

- [ ] **Step 1: Write the failing tests**
  - `check_password_accepts_the_right_password` / `check_password_wrong_is_an_account_error` (status 401, code `wrong_password`), against prio-server.
  - `account_types_serialize_for_the_web`: `serde_json::to_value(Me {...})` has keys `email, email_verified, client_id, key_format, allow_taskwarrior`; `SessionInfo` keeps its field names; `Strength` serializes `{score, warning, suggestions}`.
  - `clear_empties_the_replica_and_the_pending_upload` (engine, SQLite and in-memory): add tasks, start an upload to an unreachable server so the marker is set, `clear()` → no tasks, `pending_upload()` is `None`, revision bumped.
  - `prepare_then_commit_replaces_the_key` (rotation, prio-server): an account with tasks synced from two engines; `prepare` → `pending.client_id != old`; `commit` → `Done(KeyFormat::Raw)`; a fresh engine with the new key and the new client id pulls every task; the second engine's session is now signed out.
  - `prepare_aborts_when_the_upload_fails`: a `#[cfg(test)]` `prepare_failing_at(…, at: "upload")` (the pattern of `Engine::join_failing_at`) fails after `rotate/begin`; then `me` shows the old client id, the old key still syncs, and a new `rotate/begin` succeeds.
  - `prepare_with_a_wrong_password_begins_nothing`: `Account { code: "wrong_password" }`, and the account syncs as before.
  - `commit_after_a_lost_reply_is_done`: drive `commit` with a transport that forwards the commit but returns an error (wrap the `Http` in a test double that fails the first `rotate/commit` response after sending it) → `Done`.
  - `pending_outcome` tests move from the CLI with it.
- [ ] **Step 2: Run** `cargo test -p prio-core` → the new tests fail to compile or fail.
- [ ] **Step 3: Implement** the items under Interfaces. `prepare` builds the new upload config with `SyncConfig::session(&api.server, session, pending_id, &new_key, KeyFormat::Raw, false)`.
- [ ] **Step 4: Move the CLI onto it.** `key_rotate` calls `rotation::prepare`, writes the pending key file, shows the words, calls `rotation::commit`, and keeps its own prompts, messages and `adopt_key` / rejoin. `files::PendingKey` becomes `prio_core::rotation::PendingKey` (same file format: check the existing file round-trip test still passes). `pending_outcome` and `PendingOutcome` are imported from core.
- [ ] **Step 5: Run** `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, and `cargo test -p prio-core --features ts export_bindings` (then check the new files in `apps/web/src/core/generated/`) → pass.
- [ ] **Step 6: Commit** `feat(core): password check, web-ready account types, Engine::clear, rotation shared with the CLI`.

### Task 4: prio-wasm: fetch transport and the account bindings

**Files:**
- Modify: `crates/prio-wasm/Cargo.toml` (web-sys features `Headers`, `Request`, `RequestInit`, `RequestRedirect`, `Response`, `WorkerGlobalScope`; prio-core features `["web", "strength"]`)
- Create: `crates/prio-wasm/src/http.rs` (`FetchHttp`), `crates/prio-wasm/src/account.rs` (the static account and key bindings)
- Modify: `crates/prio-wasm/src/lib.rs`, `apps/web/src/engine/core.ts` (renamed legacy calls only)
- Test: `crates/prio-wasm` `wasm-bindgen-test`s for the pure bindings; the fetch path is covered by Task 5's Playwright tests

**Interfaces:**
- Produces (all JSON strings in and out; errors are the existing `{"kind","message"}` `JsError`):
  - `FetchHttp`: `impl prio_core::account::Http`, calling the worker global's `fetch` with `redirect: "manual"`, `cache: "no-store"`, the bearer header and a JSON content type when there's a body; `Retry-After` parsed as seconds; a rejected fetch → `SyncUnreachable` with a redacted message; an `opaqueredirect` response → status 0 (the core then reports `http_0`).
  - A session config JSON, used by every engine binding below: `{"server": "<base>", "token": "<43>", "client_id": "<uuid>", "key": "<43-char raw>", "key_format": 1|2}` → `SyncConfig::session(...)`.
  - `PrioWasm` static functions (`#[wasm_bindgen(js_name = …)]`): `accountInfo(server)` → `ServerInfo`; `signup(server, email, password, deviceName, invite?)`, `login(server, email, password, deviceName)`, `redeem(server, grant, deviceName)` → `{token, client_id, key_format}`; `logout(server, token)`; `me(server, token)` → `Me`; `sessions(server, token)` → `SessionInfo[]`; `revokeSession(server, token, id)`; `createToken(server, token, name, scopesJson, expiryJson)` → `{token, id}` (`expiryJson`: `"never"`, `{"days": 30|90}` or `{"at_ms": n}`); `changePassword(server, token, current, next, revokeJson)`; `checkPassword(server, token, password)`; `setTaskwarrior(server, token, on)` → `bool`; `verifyEmail(server, linkToken)`; `verifyResend(server, token)`; `resetRequest(server, email)`; `resetConfirm(server, linkToken, password)`; `pair(server, token)` → `{grant, expires_ms}`; `rotateCommit(server, token, password, pendingJson)` → `{"outcome": "done", "key_format": n} | {"outcome": "dropped" | "unknown", "error": ErrorBody}`; `rotateAbort(server, token, password)`; `deleteAccount(server, token, password)`; `newKey()` → raw; `keyWords(raw)` → words; `parseKey(text)` → `{key: raw, legacy_client_id: uuid | null}`; `parsePairCode(text)` → `{"kind": "pair", server, grant, key} | {"kind": "join", server: string | null, key: raw, client_id}`; `pairLink(server, grant, key)`; `strength(password, inputsJson)` → `Strength`; `probeSession(cfgJson)` → a `ServerProbe` string; `checkSessionKey(cfgJson)` → `"unlocks" | "no_data"` (throws `wrong_key`).
  - `PrioWasm` methods: `syncSession(cfgJson)` → `{changed}`; `checkJoinSession(cfgJson, lastClientId?)` → `JoinCheck`; `joinSession(cfgJson, lastClientId?, mode?)` → `{changed}` (`mode` adds `"Rejoin"`); `rejoin(cfgJson)` → `{changed, applied}`; `uploadSession(cfgJson)` → `{changed}`; `rotatePrepare(cfgJson, password)` → `PendingKey` JSON; `clear()`.
  - Renamed, removed in Task 10: `generateKey` → `legacyGenerateKey`, `checkKey` → `legacyCheckKey`, `keyClientId` → `legacyKeyClientId`, `sync` → `legacySync`, `checkJoin` → `legacyCheckJoin`, `join` → `legacyJoin`, `uploadToServer` → `legacyUploadToServer`, `probeServer` → `legacyProbeServer`. `normalizeServer`, `pendingUpload` and the non-sync bindings keep their names.

- [ ] **Step 1: Write the failing wasm tests** in `crates/prio-wasm/tests/web.rs` (run as CI does: `wasm-pack test --headless --chrome crates/prio-wasm`, with the LLVM env): `parse_key_forms` (24 words with capitals, commas and a newline; the raw key with a trailing `=`; a `prio1:` key gives its client id; a `prio://pair` code is refused with the pairing-code message); `pair_code_round_trip` (`pairLink` then `parsePairCode`; `PRIO://PAIR?...` is accepted; a legacy `prio://join` gives `kind: "join"` with the client id); `strength_scores` (`"password1"` scores below 3 with a warning; a long random string 3 or more); `session_config_rejects_a_bad_token`.
- [ ] **Step 2: Run** them → fail.
- [ ] **Step 3: Implement.** Keep `lib.rs` for the engine; put the static account and key functions in `account.rs` inside the same `#[wasm_bindgen] impl PrioWasm` pattern (a second `impl` block is fine). Update the renamed calls in `apps/web/src/engine/core.ts` (no behaviour change).
- [ ] **Step 4: Measure the download.** Record `apps/web/pkg/prio_wasm_bg.wasm` size (bytes, and gzip -9 bytes) before and after the `strength` feature; put both in the commit message body and keep them for the PR. If the build for `wasm32-unknown-unknown` fails because of zxcvbn, stop and report: don't swap the crate.
- [ ] **Step 5: Run** the wasm tests, `cargo clippy -p prio-wasm --target wasm32-unknown-unknown -- -D warnings`, `npm run build`, `npm test` and `npm run typecheck` in `apps/web` → pass.
- [ ] **Step 6: Commit** `feat(wasm): fetch transport, account API, key and pairing bindings, strength meter`.

### Task 5: The worker: settings, sign-in, session sync, account operations

The heart of the plan. The UI still uses the old ops after this task; Task 6 onwards switch it over.

**Files:**
- Create: `apps/web/src/engine/settings.ts` (the settings store), `apps/web/src/engine/signin.ts` (the sign-in state machine), `apps/web/src/engine/session.ts` (session sync: one sync attempt, refusal mapping, the pending-key settle, the moved check), `apps/web/src/lib/deviceName.ts`
- Modify: `apps/web/src/engine/core.ts` (uses the three modules; new ops), `apps/web/src/engine/rpc.ts` (ops, statuses, types)
- Modify: `apps/web/e2e/fixtures.ts` (server env), `Cargo.toml` (dev-profile Argon2)
- Test: `apps/web/src/engine/signin.test.ts`, `apps/web/src/engine/session.test.ts`, `apps/web/src/lib/deviceName.test.ts`, `apps/web/e2e/account.spec.ts`

**Interfaces:**
- Consumes: Task 4's bindings.
- Produces:
  - Settings store keys (IndexedDB `prio-settings`/`kv`, as today): `server` (normalized base), `session` (token), `account` (`{email, clientId, keyFormat}`), `encryptionKey` (raw), `lastClientId`, `pendingKey` (`PendingKey` JSON), `mode` (`"local"`), and the legacy `syncKey` (read for migration; deleted after a sign-in that used it). `settings.ts` exports typed `get`/`put`/`del` per key and `clearAll()`.
  - `DeviceMode` unchanged: `"synced"` when `account` or a legacy `syncKey` is stored.
  - `SyncState.status` gains `"signed_out" | "email_unconfirmed" | "rotation_in_progress" | "rotation_unfinished" | "disabled" | "moved"`; `SyncState` gains `applied?: number` (set once, on the state after a sync that rejoined with `applied > 0`).
  - `AccountState = { server: string; email: string; clientId: string; keyFormat: 1 | 2; signedIn: boolean } | null` (never the token or key).
  - `SignInStep` (resolved by every sign-in op):
    `{step: "password"; server: string | null}` · `{step: "key"; rotated: boolean}` · `{step: "words"; words: string}` · `{step: "question"; recommendRejoin: boolean; rejoin: boolean}` · `{step: "upload"}` · `{step: "upload_pending"; server: string}` · `{step: "unconfirmed"}` · `{step: "done"; applied: number}`.
  - New RPC ops (`rpc.ts` `Request`):
    `serverInfo {server}` → `ServerInfo` · `account` → `AccountState` ·
    `signup {server, email, password, invite: string | null}` · `login {server, email, password}` · `redeemCode {code}` · `signInKey {key}` · `signInContinue {choice: "words_saved" | "upload" | JoinMode}` → each `SignInStep` · `signInCancel` →  null ·
    `signOut {removeData: boolean}` · `strength {password, email}` → `Strength` ·
    `me` → `Me` · `sessions` → `SessionInfo[]` · `revokeSession {id}` · `createToken {name, scopes, expiry}` → `{token, id, server, clientId, keyFormat}` · `changePassword {current, next, revoke: number[]}` · `setTaskwarrior {on}` → `boolean` · `verifyResend` · `verifyEmail {token}` · `resetRequest {server, email}` · `resetConfirm {token, password}` · `pairCode` → `{code, expiresMs}` · `showKey {password}` → `{words, raw}` · `rotateKey {password}` → `{outcome: "done"; words: string; applied: number} | {outcome: "unknown"}` · `rotateAbort {password}` · `deleteAccount {password}` · `uploadSession` (to the account's server) · `resolveSession {mode: "KeepRemote" | "Merge" | "Rejoin"}`.
    `JoinMode` gains `"Rejoin"` in the generated type already (it's in core).
  - `webDeviceName(userAgent: string): string` → `"Prio web on <Browser>, <OS>"`, at most 100 characters. Browser: `Edg/` → Edge, `Firefox/` → Firefox, `Chrome/` → Chrome, `Safari/` → Safari, else "a browser". OS: `Windows` → Windows, `Android` → Android (before Linux), `iPhone|iPad` → iOS, `Mac OS X` → macOS, `Linux` → Linux, else "an unknown system".
  - `changesAdded(n: number): string` (the spec's sentence with its plural), exported from `signin.ts` for the UI.

**The sign-in machine** (`signin.ts`; the CLI's `pick_key` and `signed_in`, in the order given; "fail" means revoke the pending session, store nothing, throw):
1. `signup`/`login`/`redeemCode` get a session (login's wrong credentials → `"Couldn't sign in. Check your password, or confirm your email first."` when `info.email_confirmation`, else the server's message; unreachable → `"Couldn't reach that address."`; an answer that isn't a Prio server → `"That address isn't a Prio server."`). A legacy `prio://join` link has no grant: `redeemCode` keeps its key in the worker's memory and resolves `{step: "password", server}`; the UI moves to Sign in with that server, and the next `login` uses the kept key (rule 2). `signInCancel` forgets it.
2. The key, first that applies: the code's or the given key (`parseKey`; a `prio1:` key of another client id fails "This prio1 key belongs to another account."); a `pendingKey` whose `clientId` is the account's; the legacy `syncKey` whose client id is the account's; the stored `encryptionKey` when the stored `account.clientId` is the account's; on signup, a new key; else `probeSession` — `no_data` → a new key, anything else → step `key` with `rotated` = (the stored account has this email and server but another client id).
3. A new key → step `words` (its 24 words). `signInContinue {choice: "words_saved"}` goes on. On signup with `info.email_confirmation`: store everything except `lastClientId`, resolve `{step: "unconfirmed"}`.
4. `checkSessionKey`: a new key that meets data ("unlocks" or `wrong_key`) fails "This account already has tasks: enter its 24 words or its key."; `wrong_key` otherwise stays on step `key` (throw, session kept).
5. An unfinished upload to another server → step `upload_pending` (only `KeepRemote` continues).
6. Mode: `lastClientId` is the account's → `no_data` gives step `upload`, else `joinSession(null)`. The stored account has this email and server and another client id (rotated) → `rejoin`. Else, when (this device synced this server before, `lastClientId` is set and differs, and the key unlocked data) or `checkJoinSession(...).ask` → step `question` with `recommendRejoin` = synced this server before, `rejoin: true`; else `joinSession(null)`.
7. Join errors: the core's other-tasks rejoin refusal → step `question` with `rejoin: false`; no tasks / `unknown_account` → step `upload`; `history_mismatch` → step `question` (`recommendRejoin: true`).
8. Success: store `encryptionKey`, `account`, `lastClientId`, `server`, then `session` last; delete the legacy `syncKey` if it was the key's source; settle a stored `pendingKey` with `pending_outcome(p, old, false, account.clientId)` (`Drop` deletes it only when it is this account's; `Keep` leaves it); resolve `{step: "done", applied}`.

**The scheduler's sync attempt** (`session.ts`, called by `syncOnce`; the CLI's `sync` and `sync_error`):
- No account: a legacy `syncKey` → the legacy sync as today (until Task 10); else `local`.
- An account without a session → `signed_out` (no request).
- A `pendingKey` → `me`: `Adopt` → adopt it (store key, `account.clientId`/`keyFormat` from `me`, `lastClientId`) and `rejoin`; `Drop` → delete it; `Keep` → `rotation_unfinished` (no sync); unreachable → `offline`.
- `lastClientId` differs from the account's → `joinSession(null)` (a "choose how to join" refusal → `history_mismatch`), then store `lastClientId`.
- Else `syncSession`.
- Errors: `signed_out` → delete `session`, `signed_out`. `rotation_in_progress` → that status. `sync_rejected` → `me`: `email_unconfirmed` → that status; code `account_disabled` → `disabled`; a client id other than the stored one → delete `session`, `signed_out`; else `rejected`. `sync_unreachable` → `isMoved(server)` (`fetch(`${server}/`, {redirect: "manual", cache: "no-store"})` resolves with `type === "opaqueredirect"`) → `moved`, else `offline`. The rest as `syncStatusFor` maps them today.
- `moved` and `disabled` keep the 60-second timer but make no sync request until the page reloads or the person acts; `signed_out` makes none at all.

- [ ] **Step 1: Write the failing unit tests** (Vitest, deps faked as in `upload.test.ts`):
  - `signin.test.ts`: one test per numbered rule above, named for it, e.g. `a legacy prio1 key of the same client id is used without asking`, `a stored key of another client id with the same email and server asks with rotated`, `an empty account gets a new key and the words step`, `signup with confirmation stores everything but lastClientId`, `a new key meeting data fails and revokes the session`, `wrong key keeps the session for another try`, `the same account with no data asks to upload`, `a rotated account rejoins`, `a device that synced here before is asked with rejoin recommended`, `a refused rejoin asks again without rejoin`, `success stores the session last`, `a failure stores nothing and revokes the session`, `cancel revokes the session`.
  - `session.test.ts`: `no session is signed out without a request`, `signed_out deletes the session and keeps the key`, `rejected asks me: unconfirmed`, `rejected asks me: disabled`, `rejected asks me: another client id signs out`, `unreachable and an opaque redirect is moved`, `unreachable otherwise is offline`, `a pending key is adopted and rejoined`, `a pending key kept while the old id stands is rotation_unfinished`, `a first sync after signup joins`.
  - `deviceName.test.ts`: Chrome on Windows, Edge on Windows, Firefox on Linux, Safari on macOS, Chrome on Android, Safari on iOS, an empty string.
- [ ] **Step 2: Run** `npm test` → fail.
- [ ] **Step 3: Implement** `settings.ts`, `signin.ts`, `session.ts`, `deviceName.ts`, the new ops in `core.ts` and the types in `rpc.ts`. `syncText` in `app/SyncStatus.tsx` gets a case for each new status, with the copy from Global Constraints and: `rotation_unfinished` → "Your last key replacement didn't finish. Cancel it to keep syncing."; `moved` → "Prio's server has moved. Reload this page to follow it."; `unknown_account` → "This server has no tasks for your account."; `rejected` → "The server refused this device's sync." `syncNeedsAction` is true for all of them except `rotation_in_progress`. `showKey`, `rotateKey`, `deleteAccount` call `checkPassword`/the password routes; `rotateKey` runs: settle a stored pending key; `rotatePrepare`; store `pendingKey`; `rotateCommit`; `done` → adopt + `rejoin` → `{outcome: "done", words, applied}`; `dropped` → delete it, throw the error; `unknown` → keep it, set `rotation_unfinished`, `{outcome: "unknown"}`. `rotateAbort` → abort, then `me`, then `pending_outcome(..., aborted: true, ...)`. `deleteAccount` → clear `session`, `account`, `server`, `encryptionKey`, `pendingKey`; `mode = "local"`. `signOut {removeData}` → best-effort `logout`; delete `session`; with `removeData`, also `prio.clear()` and `clearAll()` (the device returns to the welcome screen). `createToken`'s result adds the server, client id and key format (what an agent needs besides the key, as `prio token create` prints).
- [ ] **Step 4: The e2e server and fixture.** `spawnPrioServer` sets `SIGNUP=open`, `RATE_SIGNUP_PER_HOUR=100000`, `RATE_LOGIN_PER_MIN=100000`, `RATE_LOGIN_IP_PER_MIN=100000`, `RATE_PAIR_PER_MIN=100000` (keep `ALLOW_ANY_CLIENT` until Task 10) and returns `dataDir`; add `signUp(page): Promise<{email, password}>` to `fixtures.ts` (random `t-<uuid>@example.test`, a fixed long password, `signup` then `signInContinue {choice: "words_saved"}` until `done`). Add `[profile.dev.package.argon2] opt-level = 3` and the same for `blake2` to the root `Cargo.toml` (a debug server otherwise spends seconds per signup).
- [ ] **Step 5: Write** `e2e/account.spec.ts` (through `window.__prio`, no UI): `signup then a second browser set up with a code sees the task` (`pairCode` in the first, `redeemCode` in the second: no test reads a key it needn't), `account state carries no secret` (no 43-character base64url run in `JSON.stringify(await call({op: "account"}))` or in the sync state), `sign out keeps tasks and signing in needs no key`, `sign out and remove data returns to welcome with no tasks`, `a revoked session reads signed_out`.
- [ ] **Step 6: Run** `npm test`, `npm run typecheck`, `npm run lint`, `npx playwright test e2e/account.spec.ts --project=chromium` → pass; then the whole suite on chromium (nothing else changed behaviour) → pass.
- [ ] **Step 7: Commit** `feat(web): worker sign-in, session sync and account operations`.

### Task 6: Onboarding, the strength meter, and the emailed links

**Files:**
- Create: `apps/web/src/account/StrengthMeter.tsx`, `apps/web/src/account/SignInFlow.tsx` (sign in, create account, set up with a code; the key, words, question and upload steps), `apps/web/src/account/LinkPage.tsx` (verify, reset, signup), `apps/web/src/app/hashRoute.ts`
- Modify: `apps/web/src/onboarding/Welcome.tsx`, `apps/web/src/app/App.tsx` (`Gate` shows a link page first), `apps/web/e2e/fixtures.ts` (`openApp` signs up), `apps/web/e2e/onboarding.spec.ts` (rewritten)
- Delete: `apps/web/src/onboarding/JoinFlow.tsx` once nothing imports it (`CHOICES` moves to `SignInFlow.tsx`; `SyncPanel` keeps working until Task 7 by using `SignInFlow`)
- Test: `apps/web/src/app/hashRoute.test.ts`, `apps/web/e2e/onboarding.spec.ts`, `apps/web/e2e/links.spec.ts`

**Interfaces:**
- Consumes: Task 5's ops and `SignInStep`.
- Produces:
  - `parseHashRoute(hash: string): {page: "verify" | "reset"; token: string} | {page: "signup"; invite: string | null} | null` (`#/verify?token=…`, `#/reset?token=…`, `#/signup` with an optional `invite`; anything else null). `leaveHashRoute()` replaces the URL without the hash and notifies.
  - `<SignInFlow start="signin" | "create" | "code" server? email? invite? fixedServer? onDone(applied: number) onBack()>`, used by Welcome, Settings (Task 7, signed out: `fixedServer` and `email` from the account) and the signup link page.
  - `<StrengthMeter password email />`: a 4-segment bar and a label (0–1 "Weak", 2 "Fair", 3 "Good", 4 "Strong"), the warning and suggestions under it; it never blocks submit. Under 8 characters it shows "At least 8 characters." and the form's submit is disabled. Asks the worker's `strength` op, debounced 150 ms; ignores answers for a password that has since changed.

**Screens** (MUI, the existing Welcome card):
- Welcome: "Welcome to Prio", one line ("Sign in to sync your tasks across devices, or use Prio on this device only."), buttons Create account (hidden when the server's `signup` is `closed` and there's no invite), Sign in, Set up with a code, Use on this device only. A `serverInfo` failure shows "Couldn't reach the Prio server. You can still use Prio on this device only." with Retry.
- Create account: server (prefilled `<origin>/sync`, the existing foreign-address warning), email, password with the meter, invite code (shown when `signup` is `invite`; prefilled from the link). Then the words step.
- Sign in: server, email, password, "Forgot password?" (only when `info.smtp`: email → `resetRequest` → "If that address has an account, we sent it a link."). Then the steps.
- Set up with a code: a multiline field ("Paste the code from Settings → Devices on your other device"); a legacy `prio://join` link moves to Sign in with its server and key kept.
- Key step: "Enter your encryption key: the 24 words, or the 43-character key." (`rotated` adds the rotated sentence from Global Constraints), a multiline monospace field, Continue.
- Words step: the words in a numbered 4×6 grid, Copy, the save-these sentence, a checkbox "I've saved them", Continue.
- Question step: the radio dialog from today's `JoinFlow`, plus, first when `rejoin`, "Add this device's changes" — "This device's changes since it last synced are added to the account's tasks. Use this when they're the same tasks under a new key." — marked "(recommended)" when `recommendRejoin`. Keep this device's tasks keeps its second confirmation.
- Upload step: "This server has no tasks for your account." with "Upload this device's tasks". Upload-pending step: "This device's upload to <host> hasn't finished." with "Use the server's tasks" (destructive confirmation as today).
- Unconfirmed step: the confirm-your-email sentence; Continue opens the board.
- Done with `applied > 0`: the snackbar shows `changesAdded(applied)`.
- Cancel/Back anywhere after a session exists calls `signInCancel`.
- Link pages (outside the board and the welcome screen): verify calls `verifyEmail` once on mount → "Your email is confirmed." or, for `token_invalid`, "This link is invalid or has expired."; then Continue (leaves the hash, asks for a sync). Reset: new password with the meter → `resetConfirm` → "Your password is set. Sign in with it on each device." Signup: the device has a mode already → "This device is already set up." with Continue; else Create account with the invite.

- [ ] **Step 1: Write the failing tests.** `hashRoute.test.ts` (each form, a missing token is null, `#/` is null, extra parameters ignored). `onboarding.spec.ts`: `welcome offers create, sign in, code and local only`, `create account shows the words and needs the checkbox`, `the strength meter warns about a weak password and still allows it`, `under 8 characters can't submit`, `sign in on a second browser with the words syncs the tasks`, `the key step forgives formatting and explains wrong input` (words with capitals, commas and a newline; a changed word → the checksum message; a pairing code → the pairing-code message; another account's key → "This key doesn't unlock this account's tasks."), `set up with a code from another browser`, `a used code is refused`, `sign-in with the server down stores nothing` (stop the fixture's server for this test: run it on its own spawned server, not the shared one), `reload during the words step stores nothing`, `use on this device only opens the board`. `links.spec.ts`: `reset link sets a password` (`prio-server admin reset-link <email>` run with the spawned server's `DATA_DIR`; skip when `PRIO_SYNC_TARGET` is set), `an invalid verify link says so`, `signup link prefills the invite` (a server spawned with `SIGNUP=invite` and an `admin invite` code), and `verify link confirms the address` (a server spawned with SMTP pointed at a minimal SMTP sink written in `e2e/smtpSink.ts` with `node:net`: it answers `220`/`250`/`354`/`221` and keeps each message; the test reads the `#/verify?token=` link out of the message; `SMTP_URL=smtp://127.0.0.1:<port>`, `SMTP_FROM=Prio <prio@example.test>`).
- [ ] **Step 2: Run** them → fail.
- [ ] **Step 3: Implement** the screens. `openApp` (fixtures) now calls `signUp(page)` instead of storing a generated key; `paired: false` is unchanged.
- [ ] **Step 4: Run** `npm test`, `npm run typecheck`, `npm run lint`, and the full Playwright suite on chromium, then firefox and webkit → pass. Update the visual baselines that changed (welcome, settings synced) on Windows with `--update-snapshots --project=visual` and look at each new image before committing it.
- [ ] **Step 5: Commit** `feat(web): account onboarding, strength meter, and the emailed link pages`.

### Task 7: Settings: sync states, the account dialog, signing out, deleting

**Files:**
- Create: `apps/web/src/account/AccountDialog.tsx`, `apps/web/src/account/PasswordPrompt.tsx`, `apps/web/src/account/ChangePassword.tsx`
- Modify: `apps/web/src/settings/SettingsDialog.tsx`, `apps/web/src/settings/SyncPanel.tsx` (the `MismatchOffer` for session states; the local panel's "Turn on sync" opens `SignInFlow`), `apps/web/src/app/SyncStatus.tsx`
- Delete: `ServerSetting` (in `SyncPanel.tsx`), `apps/web/src/settings/KeyPanel.tsx` (`KeyDisplay` is replaced by Task 6's words grid and Task 9's key view)
- Test: `apps/web/e2e/account-settings.spec.ts`; update `apps/web/e2e/settings.spec.ts`

**Interfaces:**
- Consumes: Task 5's ops; Task 6's `SignInFlow`, `StrengthMeter`.
- Produces: `<PasswordPrompt open title confirmLabel destructive? onSubmit(password): Promise<void> onClose>` (shows `wrong_password` as "That password isn't right."; Task 9 reuses it). `<AccountDialog open onClose>` with sections Account, Devices (Task 8 fills it), Encryption key (Task 9 fills it), Taskwarrior (Task 9).

**Contents:**
- Settings → Sync (synced): the status line and Sync now (as today); "Signed in as <email> on <host>" (or, signed out, the status and a Sign in button opening `SignInFlow` with the account's server fixed and its email); "Account and devices" opens `AccountDialog`. Offers by status: `history_mismatch` → Use the server's tasks / Merge / Add this device's changes (`resolveSession`); `upload_pending` → as today on the session ops; `unknown_account` → Upload this device's tasks (`uploadSession`); `email_unconfirmed` → Resend the email (`verifyResend` → "We sent a new link to <email>."); `rotation_in_progress` → nothing to do here (Task 9 adds Cancel the key replacement); `moved` → Reload (`location.reload()`) and "Tasks on this device that haven't synced stay only here: export them first if you need them." with the Export button.
- AccountDialog → Account: email, "(not confirmed)" with Resend when `!me.email_verified && info.email_confirmation`; Change password (current, new with meter, then the session list from `sessions`: every other session ticked, with names and last use; Change → `changePassword` → "Password changed. N other devices and tokens were signed out."); Sign out (confirm "Sign out of this device? Your tasks and key stay here, so signing back in needs only your password.") and Sign out and remove this device's data (destructive confirm "Remove this device's tasks and key? Tasks that haven't synced are lost.", offering Export first); Delete account (`PasswordPrompt`, destructive, its message says the server's copy of every task is deleted and this device keeps its tasks, with Export first).
- The top-bar indicator shows the needs-action icon for the new statuses; clicking it while signed out opens Settings instead of syncing.

- [ ] **Step 1: Write the failing tests** (`account-settings.spec.ts`): `settings shows who is signed in`, `change password signs out the ticked sessions only` (three contexts: A changes, unticks C; B reads signed out, C keeps syncing), `a revoked session signs this device out and signing in needs no key` (revoke through `revokeSession` from another context; within one `sync` the status text matches; then Sign in with the password only), `sign out keeps the tasks`, `sign out and remove data shows welcome`, `delete account leaves the device local with its tasks`, `email unconfirmed shows and resend answers` (the SMTP-sink server from Task 6), `wrong password in the prompt says so`, and `no secret reaches the console` (collect `page.on("console")` through the tests in this file and fail on a 43-character base64url run). Update `settings.spec.ts`: `rejected key shows error` becomes `a disabled account says so` (`admin disable`, skipped with `PRIO_SYNC_TARGET`); `qr renders` moves to Task 8; `turn off sync…` becomes `sign out keeps the tasks` (drop the duplicate).
- [ ] **Step 2: Run** → fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** unit tests, typecheck, lint, the full Playwright suite on all three browsers → pass; update and inspect the settings visual baselines.
- [ ] **Step 5: Commit** `feat(web): Settings → Account: password, sign out, delete, sync states`.

### Task 8: Devices, tokens and pairing

**Files:**
- Create: `apps/web/src/account/DevicesPanel.tsx`, `apps/web/src/account/PairPanel.tsx`, `apps/web/src/account/TokenDialog.tsx`
- Modify: `apps/web/src/account/AccountDialog.tsx`
- Test: `apps/web/e2e/devices.spec.ts`; move `engine.spec.ts`'s `syncs with the CLI` onto pairing

**Interfaces:**
- Consumes: `sessions`, `revokeSession`, `pairCode`, `createToken`.
- Produces: `cliJoin(page, cli)` in `fixtures.ts`: `pairCode` → `cli(["join", code])`.

**Contents:**
- Devices: each session's name, "This device" for the current one, kind (Device / Token), last used (`relativeTime`), created, for tokens the scopes and expiry ("Never expires" / "Expires <date>"); Revoke on every other row (confirm "Sign <name> out?"); the current row has none (sign out is in Account). Refreshes after each action.
- Set up another device: a button "Show a setup code"; the QR (the existing `qrcode` package, 220 px, error correction M) of the code, the code in a read-only field with Copy, the pairing warning from Global Constraints, and "Expires in N minutes" counting down; when it expires the code is hidden with "This code has expired." and the button comes back. Hidden again on Hide or dialog close.
- Create token: name (1–100 characters), scopes as checkboxes with one line each from the spec's table (`sync` always on and disabled; `pair` shows the pair-scope sentence), expiry (No expiry, 30 days, 90 days, a date), Create → shown once: the token with Copy, then `PRIO_SERVER`, `PRIO_TOKEN`, `PRIO_CLIENT_ID`, `PRIO_KEY_FORMAT` as an env block, and "The agent also needs your encryption key as PRIO_KEY." Closing it says the token can't be shown again (as a line on the result, not a dialog).

- [ ] **Step 1: Write the failing tests** (`devices.spec.ts`): `devices lists this browser and another, and revoke signs the other out`, `setup code renders a QR and a code that sets up another browser`, `the setup code expires` (the countdown runs in the page from `expiresMs`: install `page.clock` before opening, then `fastForward` 10 minutes → "This code has expired."), `a token is shown once with its settings`, `the CLI joins with a setup code and syncs both ways` (replaces the old `syncs with the CLI`: web adds a task, `cli join`, `cli ["show"]` has it; `cli add` and `cli sync`, then web `sync` shows it).
- [ ] **Step 2: Run** → fail. **Step 3: Implement.** **Step 4: Run** the suite on all three browsers → pass.
- [ ] **Step 5: Commit** `feat(web): Settings → Devices: devices, setup codes, agent tokens`.

### Task 9: The encryption key and Taskwarrior

**Files:**
- Create: `apps/web/src/account/KeyPanel.tsx` (the new one: show, replace, cancel), `apps/web/src/account/TaskwarriorPanel.tsx`
- Modify: `apps/web/src/account/AccountDialog.tsx`, `apps/web/src/settings/SettingsDialog.tsx` (Cancel the key replacement on `rotation_in_progress` and `rotation_unfinished`)
- Test: `apps/web/e2e/key.spec.ts`

**Contents:**
- Show encryption key: `PasswordPrompt` → the words grid and the raw key, each with Copy, the save-these sentence; Hide. Never kept in React state after Hide or dialog close.
- Replace encryption key: the rotation sentence from Global Constraints, then `PasswordPrompt` (destructive, "Replace key"); progress "Replacing the key… This can take a minute for a large account."; `done` → the new words (as the words step, with "I've saved them") and `changesAdded(applied)` when above 0, and, when Taskwarrior was on, "Allow Taskwarrior was turned off. Turn it on again for the new settings."; `unknown` → "Couldn't tell whether the key was replaced. Prio keeps the new key on this device and finishes when the server answers."
- Cancel the key replacement (status `rotation_in_progress` or `rotation_unfinished`): `PasswordPrompt` → `rotateAbort`.
- Taskwarrior: a switch (`setTaskwarrior`); when on, `sync.server.url` (the account's server), `sync.server.client_id` (`me.client_id`), and for format 2 "sync.encryption_secret: your encryption key's 43-character form (Show encryption key above)"; for format 1, "This account's key is from an older Prio, which Taskwarrior can't use. Replace the encryption key first." Off cuts every Taskwarrior at once (say so under the switch).

- [ ] **Step 1: Write the failing tests** (`key.spec.ts`): `show key needs the password and shows 24 words`, `replace key: the other browser is signed out, signs in with the new words, and keeps an offline edit` (browser B goes offline with `context.setOffline(true)`, edits a task; A replaces the key; B back online → signed out → sign in with the new words → its edit is on A after a sync, and B showed "1 change from this device was added after the key change."), `an unfinished rotation is cancelled from Settings` (browser B runs `rotateKey` while `context.route` aborts B's `rotate/commit`, `rotate/abort` and `me` requests, so the outcome is unknown and the rotation stays pending on the server: B resolves `{outcome: "unknown"}` and, routes removed, reads "Your last key replacement didn't finish…"; A edits and reads "Sync paused: your encryption key is being replaced.", cancels with the password, and syncs again; B cancels too and syncs under the old key), `taskwarrior on shows the settings and off hides them`.
- [ ] **Step 2: Run** → fail. **Step 3: Implement.** **Step 4: Run** the suite on all three browsers → pass.
- [ ] **Step 5: Commit** `feat(web): show and replace the encryption key; Taskwarrior`.

### Task 10: Remove the bare-key path; the migration test

**Files:**
- Modify: `apps/web/src/engine/core.ts`, `apps/web/src/engine/rpc.ts`, `apps/web/src/engine/session.ts`, `crates/prio-wasm/src/lib.rs`, `apps/web/e2e/fixtures.ts`, `apps/web/e2e/*.spec.ts`, `apps/web/e2e/marketing.capture.ts`
- Delete: `apps/web/src/lib/joinLink.ts` and its test (move `ownSyncUrl` and `foreignKeyWarning` with their tests to `apps/web/src/lib/server.ts`), `apps/web/src/engine/upload.ts` if no session op uses it (else keep it, renamed to the session ops), `apps/web/e2e/join.spec.ts`, `apps/web/e2e/server.spec.ts` (each test there is either covered by Tasks 5–9 or ported to a session test below)
- Test: `apps/web/e2e/migration.spec.ts`

**Interfaces:**
- Removes: the ops `setKey`, `clearKey`, `checkJoin`, `join`, `probeServer`, `setServer`, `uploadToServer`, `resolveMismatch`, `keyInfo`, `generateKey`, `testFailNextJoin`, the old `showKey`/`serverInfo` shapes, and every `legacy*` wasm binding. A legacy `syncKey` with no account now reads `signed_out` without a request; the sign-in still uses it (Task 5's rule 2).

- [ ] **Step 1: Write the failing test** `migration.spec.ts` (skipped with `PRIO_SYNC_TARGET`): `a 0.3.x web device signs in without its key and keeps its tasks`:
  1. `cli(["key-generate", "--server", <the fixture's sync URL as the web sees it>])` (the hidden legacy command, still in the CLI for plan 4's Android harness), read the key with `cli(["key-info", "--json"])` only for its client id;
  2. `prio-server admin create-user t-<uuid>@example.test --client-id <id> --allow-taskwarrior` with the spawned server's `DATA_DIR`; take the set-password link from its output;
  3. the CLI adds "From 0.3" and syncs (plain route, format 1);
  4. in a fresh context, open a static file of the app's origin (e.g. the favicon, so no app script runs) and write what a 0.3.x device stores to `prio-settings`/`kv` with `page.evaluate` (creating the store as `core.ts` does): the `prio1:` key under `syncKey`, its client id under `lastClientId`, and `<origin>/sync` under `server` (and a task created offline after load, to prove unsynced local work survives), open the app → status reads signed out, no `/sync/` request was made (watch `page.on("request")`);
  5. open the link (`#/reset?token=…`), set a password, then Sign in with the email and password → no key step; "From 0.3" and the offline task are both on the board; the CLI sees the offline task after `sync`; `syncKey` is gone from settings.
- [ ] **Step 2: Run** → passes already or fails; either way go on: it must pass after the removal.
- [ ] **Step 3: Remove** the bare-key path and ops; drop `ALLOW_ANY_CLIENT` from `spawnPrioServer`; port the remaining tests that used removed ops (`settings.spec.ts`: `sync status offline then recovers` and `offline shows in the status with the shared engine worker` on a signed-in page; `engine.spec.ts`; `keyboard.spec.ts` and `visual.spec.ts` if they call `generateKey`/`setKey`; `marketing.capture.ts`). Of `join.spec.ts` and `server.spec.ts`, port to the session ops what no other test covers: `local only makes no sync requests`, `join with data on both sides asks, and merge keeps both` (sign in on a browser with local tasks to an account with tasks), `keep the server's tasks`, `keep this device's tasks needs a second confirmation`, `cancel stores nothing`, `a failed join shows the error and a retry succeeds` (use `context.route` to fail one `/sync/s/` request instead of the removed `testFailNextJoin`). Put them in `onboarding.spec.ts`.
- [ ] **Step 4: Run** `grep -rn "legacy\|prio1\|syncKey\|setKey\|generateKey" apps/web/src crates/prio-wasm/src` → only the migration read of `syncKey` in `settings.ts`/`signin.ts`/`session.ts` and `prio1` in user-facing copy remain. Then everything: `cargo test --workspace`, clippy (native and `--target wasm32-unknown-unknown`), fmt, `npm test`, typecheck, lint, Playwright on all three browsers, the visual project → pass.
- [ ] **Step 5: Commit** `refactor(web): sessions only; the 0.3.x migration test`.

### Task 11: Load the strength meter only when a password screen needs it

Added 2026-12-11 at the owner's request: zxcvbn is about 667 KB of the 2.15 MB gzipped wasm, and every page load paid for it.

**Files:**
- Create: `crates/prio-strength/` (`Cargo.toml`, `src/lib.rs`): a `cdylib` wasm crate depending on `prio-core` with `default-features = false, features = ["strength"]` (plus whatever `prio-core` needs to build for wasm32; check `prio-wasm`'s dependency line), `wasm-bindgen` and `serde_json` as `prio-wasm` already uses them (same versions, workspace deps if the workspace has them). No new crates in `Cargo.lock`.
- Modify: root `Cargo.toml` (workspace member), `crates/prio-wasm/Cargo.toml` (prio-core features back to `["web"]`), `crates/prio-wasm/src/account.rs` (remove `strength`), `crates/prio-wasm/tests/web.rs` (move `strength_scores` to the new crate's tests), `apps/web/package.json` (`wasm` builds both crates; the strength one to `apps/web/pkg-strength`), `apps/web/.gitignore` if `pkg` is listed there, `apps/web/src/engine/core.ts` (the `strength` op), `.github/workflows/ci.yml` (run `wasm-pack test --headless --chrome crates/prio-strength` next to `prio-wasm`'s).
- Test: `crates/prio-strength/tests/web.rs`; `apps/web/e2e/onboarding.spec.ts`.

**Interfaces:**
- Produces: the wasm export `strength(password: string, inputsJson: string) -> Strength` (same JSON as Task 4's binding). The worker's `strength {password, email}` op keeps its shape; the UI doesn't change.
- The worker loads the strength module on the first `strength` call with a dynamic `import()` of `pkg-strength` and caches the promise (one load per worker; a failed load is retried on the next call). Vite emits it as its own chunk and `.wasm` asset.

- [ ] **Step 1: Write the failing tests.** Move `strength_scores` to `crates/prio-strength/tests/web.rs`. In `onboarding.spec.ts`: `the strength meter loads only on a password screen` — record request URLs on the context (`context.on("request")`, which sees worker requests); open the app to the welcome screen and to the board in local mode → no request for the strength wasm; open Create account and type a password → one request for it, and the meter shows a label. If Playwright can't see the worker's requests in some browser, say so and check it in the browsers where it can.
- [ ] **Step 2: Run** → fail.
- [ ] **Step 3: Implement.** Keep the CSP as is (the chunk and wasm come from `'self'`; check that `script-src` already allows wasm compilation in every browser, as it does for `prio-wasm`).
- [ ] **Step 4: Measure** `apps/web/pkg/prio_wasm_bg.wasm` and the strength wasm (bytes and `gzip -9` bytes) and compare with Task 4's numbers (with strength 7,916,133 / 2,145,082; without 6,181,343 / 1,478,048). The main wasm should be back near the "without" size. Put the numbers in the commit body.
- [ ] **Step 5: Run** the moved wasm test, `npm test`, typecheck, lint, and `onboarding.spec.ts` on chromium, firefox and webkit (the dynamic import inside a SharedWorker differs between them) → pass.
- [ ] **Step 6: Commit** `perf(web): load the strength meter only when a password screen asks for it`.

### Task 12: Docs, the manual pass, the PR

**Files:** `docs/testing/manual-regression.md`, `docs/superpowers/handoff-next.md`, `apps/web/README.md` (if it describes keys or onboarding), `CONTRIBUTING.md` (if it mentions `ALLOW_ANY_CLIENT` for the web)

- [ ] **Step 1: Manual checklist.** Section B becomes accounts: B1 create an account (words shown once, strength meter); B8 becomes "Set up the CLI with a setup code from Settings → Devices, then edit on both sides"; add B12 sign out and back in (no key asked), B13 Settings → Devices (revoke, setup code QR, token), B14 change password (other sessions signed out), B15 show and replace the key (second browser signs in with the new words), B16 `#/reset` link from `admin reset-link`. Setup: the server keeps `ALLOW_ANY_CLIENT=true` and its note now says it is for the Android app only, until plan 4; add `-e RATE_SIGNUP_PER_HOUR=1000`. Section D: web and Android can no longer share an account until plan 4 (D runs CLI and web; Android joins in plan 4).
- [ ] **Step 2: Handoff.** D's item 3 done (what plan 3 built, as plan 2's section does: the worker's settings keys, sign-in machine, statuses, the moved-notice deviation, `password/check`, the rotation module), "For plan 4" (Android needs the same ops: reuse `prio_core::rotation`; the hidden CLI legacy commands stay until `tool/e2e.sh` moves), and the plan 1 deferred items now done.
- [ ] **Step 3: Codegen.** In `apps/mobile`: `bash tool/codegen.sh`; `git diff` → commit what it regenerated (`chore(mobile): regenerate bindings`), or nothing.
- [ ] **Step 4: Full checks:** `cargo test --workspace`, clippy (native and wasm), fmt, `npm test`, typecheck, lint, Playwright on all browsers plus the visual project, `flutter test` in `apps/mobile` (core changed). Record the numbers.
- [ ] **Step 5: Manual pass** (`docs/testing/manual-regression.md`): prio-server image in WSL Docker (with the keepalive), the web in Chrome (a new tab; check it every 5 minutes for hangs), the CLI with temp data dirs. A, B and C in full, and D as far as it runs without Android accounts. C runs on the Android emulator (owner, 2026-12-11: always a manual pass on the emulator too): prio-core changed under it (rotation, `Engine::clear`, token expiry), so it is not skipped. Use the emulator only, never the owner's Pixel; watch for ANRs and hangs every 5 minutes and force-stop or reboot rather than wait. Stop the dev server, its `node` children, and the container afterwards.
- [ ] **Step 6: PR** to `public` (`feat/accounts-web` → `main`) with: summary, the wasm sizes (before the strength meter, with it in the main wasm, and after Task 11 split it out), the moved-notice deviation, the plan 1 deferred items closed, test numbers, the manual pass record. Let CI go green before merging (the owner's standing OK covers a green, locally tested PR; Task 11 adds one `wasm-pack test` line to ci.yml — say so in the PR).

