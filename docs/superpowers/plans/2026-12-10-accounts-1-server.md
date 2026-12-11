# Accounts, plan 1 of 5: the Prio server

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn `crates/prio-push` into `crates/prio-server`: one axum service that runs the TaskChampion sync protocol in-process on its own SQLite storage, gates every sync request by account session (or the per-account Taskwarrior switch), and serves the account API, email, pairing, key rotation, deletion and an operator CLI.

**Architecture:** `taskchampion-sync-server-core` 0.7.1 does the protocol logic; Prio supplies the four HTTP handlers (axum) and a `Storage` implementation on rusqlite 0.41 with upstream 0.7.1's schema, so the owner's existing sync database opens unchanged. Accounts, sessions, tokens and push registrations live in `prio-server.sqlite3` next to it. The push relay (B) stays, now fed directly by the add-version handler and keyed by session.

**Tech Stack:** Rust 2024, axum 0.8, tokio, rusqlite 0.41 (bundled), `taskchampion-sync-server-core =0.7.1`, `argon2`, `ring` (SHA-256 and randomness), `lettre` (SMTP), reqwest (push delivery), prio-core (dev: real syncs in tests).

**Spec:** [`docs/superpowers/specs/2026-12-10-accounts-design.md`](../specs/2026-12-10-accounts-design.md). Read it first; this plan argues from it.

## The five plans

1. **This plan:** the server. Old clients keep working through it (`ALLOW_ANY_CLIENT` for tests, the Taskwarrior switch for real accounts).
2. **Core and CLI:** account API client, key forms (24 words, raw string, legacy `prio1:`), key formats 1/2, key check, session sync URL `<server>/s/<token>`, `PrioError::SignedOut`, conflict-checked rejoin (and its use in A's server-move flow, replacing Merge there), zxcvbn, every CLI command in the spec, the rare-case test that pins option 3's known miss, and moving prio-core's test setups to prio-server with seeded accounts.
3. **Web:** onboarding, pairing, Settings → Account/Devices, strength meter, the signed-out and moved states, the `#/signup`, `#/reset` and `#/verify` routes the server's links point to.
4. **Android:** the same as web, plus QR scanning and `tool/e2e.sh` scenarios.
5. **Deployment and migration:** compose, Caddyfile, `docs/self-hosting.md` (accounts, signup modes, operator CLI, SMTP, access-log warning, the rotation known limit), migration rehearsal on throwaway data, the owner's compose PR, release.

Each plan leaves `main` green and shippable.

## Global Constraints

- Work in the worktree `C:\Users\Rudhra\Code\worktrees\prio-accounts` (branch per plan; this plan: `feat/accounts-server`). Never touch `C:\Users\Rudhra\Code\Prio-Client`; never use Agent `isolation: "worktree"`.
- Never use the owner's real server, data dirs, keys or Pixel. Tests use temp dirs and local servers only.
- Commits are signed; push only to `public`.
- Dependencies (all approved): `taskchampion-sync-server-core = "=0.7.1"`, `argon2`, `lettre`, `ring` (direct; already in the tree), plus `anyhow` and `async-trait` (already in the tree; needed to implement the core's `Storage` trait). Nothing else new.
- Sync protocol, exactly upstream 0.7.1: content types `application/vnd.taskchampion.history-segment` and `application/vnd.taskchampion.snapshot`; headers `X-Client-Id`, `X-Version-Id`, `X-Parent-Version-Id`, `X-Snapshot-Request` (`urgency=low` | `urgency=high`); 100 MiB body limit; `Cache-Control: no-store, max-age=0` on every sync response.
- Sync database file: `taskchampion-sync-server.sqlite3` in `DATA_DIR`, schema byte-for-byte upstream's (below). Prio's own database: `prio-server.sqlite3` in `DATA_DIR`.
- Tokens (session, invite, email, pairing): 32 bytes from `ring::rand::SystemRandom`, base64url without padding; stored only as SHA-256 (hex). Never logged.
- Passwords: at least `PASSWORD_MIN_LENGTH` characters (default 8, start-up error below 8), at most 1024 bytes, no composition rules; Argon2id with `ARGON2_M_KIB`/`ARGON2_T`/`ARGON2_P` (defaults 19456/2/1, the OWASP minimum; start-up error below any default), PHC string. Verification reads the parameters from the stored hash, so raising them never breaks existing passwords.
- Session tokens never appear in logs: any logged path has `/s/<anything>/` replaced with `/s/<token>/`.
- Operator settings (environment, defaults in brackets), all parsed into `Config.limits: Limits` in Task 4 and used by the tasks that own each value: `VERIFY_LINK_DAYS` [7], `RESET_LINK_HOURS` [1], `ADMIN_RESET_LINK_HOURS` [24], `SET_PASSWORD_LINK_DAYS` [7], `INVITE_DAYS` [7], `PAIRING_MINUTES` [10, single use], `UNCONFIRMED_DAYS` [7], `RATE_LOGIN_PER_MIN` [10 per (IP, email)], `RATE_LOGIN_IP_PER_MIN` [30 per IP], `RATE_SIGNUP_PER_HOUR` [5 per IP], `RATE_RESET_PER_HOUR` [3 per email], `RATE_RESEND_PER_HOUR` [3 per session], `RATE_PAIR_PER_MIN` [10 per IP], `PASSWORD_MIN_LENGTH` [8], `ARGON2_M_KIB` [19456], `ARGON2_T` [2], `ARGON2_P` [1], `REQUIRE_EMAIL_CONFIRMATION` [true; only meaningful with SMTP]. Zero or unparsable values are start-up errors naming the variable.
- Errors from the account API are JSON `{"error": "<code>", "message": "<text>"}` with the codes named in each task.

## Review Focus

- **A session token for one account with another account's `X-Client-Id`:** must be `403`, never served. (Task 5 test `session_cannot_reach_another_accounts_client`.)
- **Email case and spaces:** `Ana@Example.com ` and `ana@example.com` are one account at signup, login, reset and in the operator CLI. (Task 4 test `emails_are_case_folded_and_trimmed`.)
- **Two rotations or a rotation racing a delete:** a second `rotate/begin` replaces the first (purging its pending rows); `delete` during a pending rotation purges both client ids. (Task 9 test `second_begin_replaces_the_first`; Task 10 test `delete_during_rotation_purges_both`.)
- **The server restarting mid-rotation:** the pending rotation survives (it is in the database) and the old id stays write-blocked until commit or abort. (Task 9 test `rotation_survives_restart`.)
- **A revoked session's push registration:** revoking a session (sign-out, password change, rotation, reset) removes its push registrations, so a signed-out phone stops getting pushes. (Task 6 test `revoking_a_session_drops_its_push_registration`.)

---

### Task 1: Rename prio-push to prio-server

No behaviour change; the proxy still works after this task.

**Files:**
- Move: `crates/prio-push` → `crates/prio-server` (package and binary `prio-server`, lib `prio_server`); `deploy/push` → `deploy/server`.
- Modify: `Cargo.toml` (workspace members), `.github/workflows/ci.yml` (job `push-image` → `server-image`, `IMAGE: ghcr.io/rooday/prio-server`, build/run names, the "through prio-push" step), `deploy/server/Dockerfile` (paths, binary, labels: title `prio-server`, description "Prio server: accounts, sync and instant-sync pushes"), `deploy/server/README.md` (names only; content rewritten in Task 11).
- Rename in code: `PushService` → `PrioServer`; the log target `prio_push` → `prio_server` in `log_filter`; `DB_FILE` becomes `"prio-server.sqlite3"`.

**Interfaces:**
- Produces: `prio_server::{Config, PrioServer, DEFAULT_LISTEN, DEFAULT_DATA_DIR, DB_FILE, log_filter, short}`; `PrioServer::new(Config) -> Result<PrioServer, String>`, `PrioServer::router(&self) -> axum::Router`.

- [ ] **Step 1:** `git mv` the two directories; update names everywhere listed above (`grep -rn "prio-push\|prio_push\|PushService"` must then match only historical docs under `docs/superpowers/` and the instant-sync spec).
- [ ] **Step 2:** Run `cargo test -p prio-server` and `cargo clippy -p prio-server --all-targets -- -D warnings`. Expected: all existing tests pass.
- [ ] **Step 3:** Commit `refactor(server): rename prio-push to prio-server`.

### Task 2: Sync storage on rusqlite 0.41

**Files:**
- Create: `crates/prio-server/src/sync/mod.rs`, `crates/prio-server/src/sync/storage.rs`
- Modify: `crates/prio-server/Cargo.toml` (add `taskchampion-sync-server-core = "=0.7.1"`, `anyhow`, `async-trait`, `chrono`)

**Interfaces:**
- Produces: `pub struct SyncStorage` implementing `taskchampion_sync_server_core::Storage`; `SyncStorage::open(dir: &Path) -> anyhow::Result<SyncStorage>`; `SyncStorage::purge(&self, client_id: Uuid) -> anyhow::Result<()>` (deletes the client's `versions` rows and its `clients` row in one transaction); `SyncStorage::has_versions(&self, client_id: Uuid) -> anyhow::Result<bool>` (a `clients` row whose `latest_version_id` is not nil).
- Schema, exactly (run with `CREATE ... IF NOT EXISTS`, `PRAGMA journal_mode=WAL` first):

```sql
CREATE TABLE IF NOT EXISTS clients (
    client_id STRING PRIMARY KEY,
    latest_version_id STRING,
    snapshot_version_id STRING,
    versions_since_snapshot INTEGER,
    snapshot_timestamp INTEGER,
    snapshot BLOB);
CREATE TABLE IF NOT EXISTS versions (version_id STRING PRIMARY KEY, client_id STRING, parent_version_id STRING, history_segment BLOB);
CREATE INDEX IF NOT EXISTS versions_by_parent ON versions (parent_version_id);
```

UUIDs are stored as their hyphenated lowercase strings; `snapshot_timestamp` is unix seconds. Each `txn` opens a connection and runs `BEGIN IMMEDIATE`; `commit` commits; dropping without commit rolls back. Port the method bodies' SQL from upstream's `taskchampion-sync-server-storage-sqlite` 0.7.1 `src/lib.rs` (MIT; add a header comment crediting it and its license).

- [ ] **Step 1: Port upstream's storage tests** into `storage.rs` `#[cfg(test)]` (same names: `test_emtpy_dir`, `test_get_client_empty`, `test_client_storage`, `test_gvbp_empty`, `test_add_version_and_get_version`, `test_add_version_exists`, `test_add_version_mismatch`, `test_snapshots`, `test_add_version_no_history`), plus:

```rust
#[tokio::test]
async fn purge_removes_only_that_client() // two clients with versions; purge(a); a: get_client() is None and get_version(v) is None; b untouched
#[tokio::test]
async fn schema_matches_upstream() // sqlite_master sql for clients, versions, versions_by_parent equals the three statements above (whitespace-normalized)
```

- [ ] **Step 2:** `cargo test -p prio-server sync::storage` — FAIL (no `SyncStorage`).
- [ ] **Step 3:** Implement `SyncStorage` and its `StorageTxn`.
- [ ] **Step 4:** `cargo test -p prio-server sync::storage` — PASS.
- [ ] **Step 5:** Commit `feat(server): own SQLite storage for the sync core (upstream 0.7.1 schema)`.

### Task 3: Sync HTTP handlers replace the proxy

**Files:**
- Create: `crates/prio-server/src/sync/api.rs`
- Modify: `crates/prio-server/src/lib.rs` (routing), `src/config.rs` (drop `UPSTREAM`; add `ALLOW_ANY_CLIENT`), `src/push.rs` (called from the handler), `.github/workflows/ci.yml`
- Delete: `crates/prio-server/src/proxy.rs`, the `upstream` client, `check_client` in `register.rs` (registration is reworked in Task 6; until then it accepts any client id)
- Test: `crates/prio-server/tests/sync.rs` (rename of `tests/push.rs` where tests still apply), `crates/prio-server/tests/compat.rs`

**Interfaces:**
- Consumes: `SyncStorage` (Task 2).
- Produces: `sync::api::router() -> Router<Arc<AppState>>` serving, relative to where it is nested, `POST /v1/client/add-version/{parent}`, `GET /v1/client/get-child-version/{parent}`, `POST /v1/client/add-snapshot/{version}`, `GET /v1/client/snapshot`; each reads the client id from a request extension `SyncClient(Uuid)` that the gate (Task 5) inserts. `AppState` gains `sync: taskchampion_sync_server_core::Server` and `sync_storage: SyncStorage` (the same storage, shared via `Arc` inside it). After a `200` add-version the handler calls `state.pusher.upload(client_id, sender)` with `sender: Option<SessionId>` from a request extension (None until Task 6).
- Config: `ALLOW_ANY_CLIENT` (bool, default false). Until Task 5 every request passes; from Task 5 on it means "the plain route accepts any `X-Client-Id`" and the server logs a warning at start: `ALLOW_ANY_CLIENT is on: any client id can sync without an account. For tests only.`

Behaviour per endpoint is upstream 0.7.1's (copy from `taskchampion-sync-server` 0.7.1 `src/api/*.rs`, MIT, credited): wrong content type → `400`; empty body → `400`; over 100 MiB → `400`; add-version `Ok` → `200` + `X-Version-Id` (+ `X-Snapshot-Request` per urgency); `ExpectedParentVersion` → `409` + `X-Parent-Version-Id`; `NoSuchClient` on add-version → `new_client(NIL)`, commit, retry; get-child-version `Success` → `200` with segment, both id headers; `NotFound` or `NoSuchClient` → `404`; `Gone` → `410`; no snapshot → `404`; missing or bad `X-Client-Id` → `400`. `GET <prefix>/` answers `200` `Prio server v<version>`.

- [ ] **Step 1: Port upstream's handler tests** to `tests/sync.rs` against an in-process server (`Config` with `ALLOW_ANY_CLIENT = true`): for add-version (success, conflict, wrong content type, empty body, client created on first add), get-child-version (found, not found, gone, unknown client), add-snapshot and snapshot (found, none). Keep from the old `tests/push.rs`: `upload_pushes_others_not_the_sender` (now via the plain route, sender unknown → every device), `conflicts_and_snapshots_do_not_push`, `pushes_coalesce_within_the_window`, `gone_endpoints_drop_the_registration`, `failing_endpoints_are_retried_three_times_then_dropped`, `at_most_twenty_devices_the_oldest_is_dropped`, `the_prefix_is_enforced`. Delete proxy-only tests (`bodies_and_protocol_headers_pass_through_both_ways`, `an_unreachable_upstream_is_a_502`, `registration_is_refused_for_a_client_the_server_refuses`).
- [ ] **Step 2: Real syncs.** In `tests/sync.rs`:

```rust
#[tokio::test]
async fn two_prio_devices_sync_through_the_server() // two prio_core Engines, one Account (random client id), SyncConfig url = server base; add on A, sync A, sync B; B has the task
```

- [ ] **Step 3: Compatibility with a stock data directory**, `tests/compat.rs` (skips with `eprintln!` when `taskchampion-sync-server` isn't on PATH or in `~/.cargo/bin`; panics under `CI`):

```rust
#[tokio::test]
async fn opens_a_stock_0_7_1_data_directory()
// 1. start the stock binary on a temp DATA_DIR; Engine A adds "from stock" and syncs; stop it
// 2. start PrioServer on the same DATA_DIR (ALLOW_ANY_CLIENT)
// 3. Engine B joins the same key: has "from stock"; B adds "from prio", syncs; A syncs: has both
```

- [ ] **Step 4:** Run `cargo test -p prio-server` — FAIL.
- [ ] **Step 5:** Implement `sync::api`, wire routing under the prefix, delete the proxy.
- [ ] **Step 6:** Run `cargo test -p prio-server` — PASS.
- [ ] **Step 7: CI.** In the core job, replace the "prio-core's tests through prio-push" step: start `target/debug/prio-server` with `LISTEN=127.0.0.1:8081 PREFIX=/sync DATA_DIR="$RUNNER_TEMP/server" ALLOW_ANY_CLIENT=true`, then `cargo test -p prio-core` with `PRIO_SYNC_URL=http://127.0.0.1:8081/sync`. Update the image smoke test: drop `UPSTREAM`; with `ALLOW_ANY_CLIENT=true`, `GET /sync/v1/client/snapshot` with an `X-Client-Id` is `404` (no snapshot) and `GET /v1/client/snapshot` (outside the prefix) is `404`; healthcheck as before. Run `cargo test -p prio-core` locally with that server up and `PRIO_SYNC_URL` set — PASS.
- [ ] **Step 8:** Commit `feat(server): serve the sync protocol in-process; remove the proxy`.

### Task 4: Accounts database, passwords and tokens

**Files:**
- Create: `crates/prio-server/src/accounts/mod.rs`, `accounts/db.rs`, `accounts/secret.rs`
- Modify: `crates/prio-server/src/config.rs` (`Limits`), `crates/prio-server/src/store.rs` (becomes `push_store.rs`; it now opens the shared `prio-server.sqlite3` connection), `Cargo.toml` (`argon2`, `ring`)

**Interfaces:**
- `accounts::secret`: `new_token() -> String` (32 random bytes, base64url, no padding); `hash_token(&str) -> String` (SHA-256 hex); `hash_password(&str) -> anyhow::Result<String>` (Argon2id, parameters from Global Constraints); `verify_password(&str, phc: &str) -> bool`; `check_password_rules(&str, min: usize) -> Result<(), &'static str>` (`"password_too_short"` under `min` chars, `"password_too_long"` over 1024 bytes); `normalize_email(&str) -> Result<String, &'static str>` (trim, lowercase; `"email_invalid"` unless exactly one `@` with non-empty sides and no whitespace).
- `config::Limits` with one field per operator setting in Global Constraints (`Duration`s and `u32`s), `Limits::default()` holding the defaults, parsed in `Config::from_lookup`. Test `limits_have_defaults_and_floors` (unset → defaults; `PASSWORD_MIN_LENGTH=6` → error; `ARGON2_T=1` → error; `RATE_LOGIN_PER_MIN=0` → error).
- `accounts::db::Db` (clone-able, same `spawn_blocking` pattern as the push store) with typed records `Account { id: i64, email, email_verified: bool, password_hash, client_id: Uuid, key_format: u8, allow_taskwarrior: bool, disabled: bool, created_ms: i64 }`, `Session { id: i64, account_id: i64, kind: SessionKind /* Device | Token */, name: String, scopes: Scopes, expires_ms: Option<i64>, created_ms: i64, last_used_ms: i64 }`, and methods used by later tasks:
  `create_account(email, password_hash, client_id, key_format) -> Result<Account, DbError>` (`DbError::EmailTaken` on a duplicate), `account_by_email`, `account_by_id`, `account_by_client_id(Uuid) -> Option<Account>`, `set_password(account_id, hash)`, `set_verified`, `set_allow_taskwarrior`, `set_disabled`, `delete_account`;
  `create_session(account_id, kind, name, scopes, expires_ms) -> (Session, String /* token */)`, `session_by_token(&str) -> Option<(Session, Account)>` (ignores expired), `touch_session(id)` (writes `last_used_ms` at most once a minute), `sessions(account_id)`, `revoke_session(id)`, `revoke_sessions(account_id, except: Option<i64>)`, `revoke_listed(account_id, ids: &[i64], except: i64)`;
  invites, email tokens, pairing grants and rotations: `create_*`/`take_*` pairs where `take_*` checks expiry, marks used and returns the record in one transaction (single use).
- Tables (all in `prio-server.sqlite3`, `PRAGMA foreign_keys=ON`, `ON DELETE CASCADE` from accounts): `accounts` (email `UNIQUE`), `sessions` (`account_id` nullable and a nullable `decoy_client_id`, for Task 7's decoys), `invites`, `email_tokens` (purpose `verify` | `reset`), `pairing_grants`, `rotations` (`account_id PRIMARY KEY`, `pending_client_id`, `session_id`, `started_ms`), `registrations` (Task 6 rekeys it). A `schema_version` table drives migrations; this task creates version 1.

- [ ] **Step 1: Tests** in `accounts/secret.rs` and `accounts/db.rs`:

```rust
fn tokens_are_43_chars_and_distinct()
fn password_roundtrip_and_wrong_password() // verify(hash(p)) true, verify(hash(p), "x") false; hash starts with "$argon2id$v=19$m=19456,t=2,p=1$"
fn password_rules() // "1234567" too short, "12345678" ok, 1025 bytes too long, "aaaaaaaa" ok (no composition rules)
fn emails_are_case_folded_and_trimmed() // normalize(" Ana@Example.COM ") == "ana@example.com"; create_account twice with the two spellings → EmailTaken
fn session_lookup_by_token_only() // create_session returns token; session_by_token(token) finds it; by hash of another token none; the DB holds no column equal to the token
fn expired_token_sessions_are_ignored()
fn single_use_records_are_taken_once() // take_invite twice → Some then None; expired → None
fn deleting_an_account_cascades()
```

- [ ] **Step 2:** `cargo test -p prio-server accounts` — FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p prio-server accounts` — PASS.
- [ ] **Step 5:** Commit `feat(server): accounts database, password hashing and tokens`.

### Task 5: The gate

**Files:**
- Create: `crates/prio-server/src/gate.rs`
- Modify: `crates/prio-server/src/lib.rs` (routes), `src/sync/api.rs` (write block)
- Test: `crates/prio-server/tests/gate.rs`

**Interfaces:**
- Consumes: `Db::session_by_token`, `Db::account_by_client_id`, rotations (Task 4).
- Produces: routes `<prefix>/s/{token}/v1/client/*` and `<prefix>/v1/client/*`, both nesting `sync::api::router()`; the gate inserts `SyncClient(Uuid)` and, on the session route, `SenderSession(i64)`.

Rules:
- **Session route:** unknown, revoked or expired token → `401` `{"error":"signed_out"}`. Disabled account → `403` `account_disabled`. `X-Client-Id` must equal the account's `client_id`, or the account's `rotations.pending_client_id` when the session is the rotation's `session_id`; otherwise `403` `wrong_client`. The token's scopes must include `sync` (always true). `touch_session` on success.
- **Plain route:** `X-Client-Id` owned by an account with `allow_taskwarrior` → pass. Else, with `ALLOW_ANY_CLIENT` → pass. Else `401` `{"error":"sign_in_required"}`.
- **Write block:** while a rotation is pending for the account, `add-version` and `add-snapshot` for the account's current (old) `client_id` → `423` `{"error":"rotation_in_progress"}`; reads pass.
- Request logging (one `debug!` per request): method, path with the token segment redacted, status.

- [ ] **Step 1: Tests** (`tests/gate.rs`; accounts made directly through `Db` in a helper, since the API comes in Task 6):

```rust
async fn session_route_syncs_for_its_account()        // prio_core Engines with url "<base>/s/<token>" sync both ways
async fn unknown_or_revoked_token_is_401_signed_out()
async fn session_cannot_reach_another_accounts_client() // token of account 1, X-Client-Id of account 2 → 403 wrong_client
async fn plain_route_needs_the_taskwarrior_switch()   // off → 401 sign_in_required; on → real Engine sync with url "<base>" works
async fn allow_any_client_opens_the_plain_route_only() // random client id: plain → passes; session route with bad token → still 401
async fn disabled_account_is_403()
async fn pending_rotation_blocks_writes_to_the_old_id() // add-version old id → 423; get-child-version old id → 200/404; pending id from the rotating session → accepted; from another session → 403
async fn logs_never_contain_the_token()               // capture tracing output during a session-route sync; token string absent, "/s/<token>/" present
```

- [ ] **Step 2:** `cargo test -p prio-server --test gate` — FAIL.
- [ ] **Step 3:** Implement `gate.rs` as axum middleware over the two nested routers.
- [ ] **Step 4:** `cargo test -p prio-server` — PASS (Task 3's tests still pass with `ALLOW_ANY_CLIENT`).
- [ ] **Step 5:** Commit `feat(server): gate sync by session or the Taskwarrior switch`.

### Task 6: Account API — sign-up, sign-in, sessions, tokens, password, Taskwarrior; push by session

**Files:**
- Create: `crates/prio-server/src/accounts/api.rs`, `accounts/scopes.rs`, `src/ratelimit.rs`
- Modify: `src/register.rs`, `src/push_store.rs`, `src/push.rs`, `src/config.rs` (`SIGNUP`, `TRUST_FORWARDED`)
- Test: `crates/prio-server/tests/account_api.rs`

**Interfaces:**
- Config: `SIGNUP` = `closed` (default) | `invite` | `open`; `TRUST_FORWARDED` (bool, default false: when true the client IP for rate limits is the rightmost `X-Forwarded-For` entry, else the socket peer).
- `scopes::Scopes` (bitset, serialized as a sorted list of strings): `sync` (always set), `account:read`, `devices:write`, `tokens:write`, `pair`, `taskwarrior`. `Scopes::ALL` for device sessions. `Scopes::parse(&[String]) -> Result<Scopes, String>` (unknown scope → `400 unknown_scope`).
- `ratelimit::RateLimiter::check(&self, key: &str, limit: u32, window: Duration) -> bool` (fixed windows in memory, pruned every 10 minutes). Limits come from `cfg.limits` (login per (IP, email) and per IP, signup per IP, pair/redeem per IP). Over the limit → `429` `rate_limited` with `Retry-After`.
- Auth for the account API: `Authorization: Bearer <session token>`. Missing or invalid → `401 signed_out`. A token session without a needed scope → `403 {"error":"missing_scope","scope":"<name>"}`. Endpoints marked **device + password** refuse token sessions with `403 device_required` and need `"password"` in the body (`401 wrong_password`).
- Routes under `<prefix>/account/api/`, JSON in and out, bodies capped at 16 KiB (`413`):

| Method, path | Auth / scope | Body → response |
|---|---|---|
| `GET info` | none | → `{signup, smtp: bool, version}` |
| `POST signup` | none | `{email, password, invite?, device_name}` → `201 {token, client_id, key_format: 2}`. `closed` → `403 signup_closed`; `invite` without a valid invite → `403 invite_invalid`; duplicate email → `409 email_taken` (Task 7 changes this when confirmation is on); bad email → `400 email_invalid`; password rules → `400 password_too_short`/`password_too_long`. New account: fresh `Uuid::new_v4()` client id, `key_format = 2`, unverified. |
| `POST login` | none | `{email, password, device_name}` → `{token, client_id, key_format}`. Unknown email or wrong password → `401 wrong_credentials` (same answer, and the Argon2 verify still runs on a dummy hash for unknown emails). Disabled → `403 account_disabled`. |
| `POST logout` | any session | → `204`; revokes the calling session. |
| `GET me` | `account:read` | → `{email, email_verified, client_id, key_format, allow_taskwarrior}` |
| `GET sessions` | `account:read` | → `[{id, kind, name, scopes, created_ms, last_used_ms, expires_ms, current: bool}]` |
| `DELETE sessions/{id}` | `devices:write` (or the session itself) | → `204` |
| `POST tokens` | `tokens:write` | `{name, scopes, expires_days?: 30|90, expires_ms?}` → `201 {token, id}`. Scopes beyond the caller's → `403 scope_exceeds_caller`. |
| `POST password` | device + password | `{password, new_password, revoke: [ids]}` → `204`. Revokes the listed sessions of this account except the caller. |
| `POST taskwarrior` | `taskwarrior` | `{on: bool}` → `{allow_taskwarrior}` |

- Push registration moves to the session: `POST`/`DELETE <prefix>/push/register` with `Authorization: Bearer`, body `{transport: "unifiedpush", endpoint}` (no `device`; the session is the device). `registrations` rekeyed to `(account_id, session_id)` (schema version 2; drop old rows). `Pusher::upload(account_id, sender: Option<i64>)`. Revoking a session deletes its registrations.

- [ ] **Step 1: Tests** (`tests/account_api.rs`), each against an in-process server with a temp `DATA_DIR`:

```rust
async fn info_reports_mode_and_smtp()
async fn signup_modes_are_supersets() // closed: 403 signup_closed; invite: 403 without code, 201 with a Db-made invite, code then used; open: 201 without code
async fn signup_then_sync_on_the_session_route() // token from signup; prio_core Engine with "<base>/s/<token>", the returned client_id and a random secret syncs
async fn login_wrong_and_unknown_are_identical() // same status and body for wrong password and unknown email
async fn login_is_rate_limited() // 11th try in a minute → 429 with Retry-After
async fn token_scopes_are_enforced() // token with [sync] → GET me 403 missing_scope account:read; with [account:read] → 200
async fn tokens_cannot_exceed_their_creator() // token with [tokens:write] creating [pair] → 403 scope_exceeds_caller
async fn password_change_needs_a_device_and_the_password() // token → 403 device_required; wrong password → 401; ok → listed sessions revoked, unlisted kept, caller kept
async fn taskwarrior_switch_opens_the_plain_route()
async fn revoking_a_session_drops_its_push_registration()
async fn upload_pushes_other_sessions_not_the_sender() // two sessions registered; upload via session A's route → only B gets a push
```

- [ ] **Step 2:** `cargo test -p prio-server --test account_api` — FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p prio-server` — PASS.
- [ ] **Step 5:** Commit `feat(server): account API, scoped tokens, session-keyed push`.

### Task 7: Email — verification and password reset

**Files:**
- Create: `crates/prio-server/src/mail.rs`
- Modify: `src/accounts/api.rs`, `src/config.rs` (`WEB_URL`, `SMTP_URL`, `SMTP_FROM`), `Cargo.toml` (`lettre` with `tokio1-rustls-tls`, `smtp-transport`, `builder`; no default features)
- Test: `crates/prio-server/tests/email.rs`

**Interfaces:**
- Config: `WEB_URL` (required: the web app's address, used in every link; validated as `http(s)://` with a host, trailing `/` removed). `SMTP_URL` and `SMTP_FROM` optional, together (one without the other is a start-up error); `SMTP_URL` is lettre's URL form, e.g. `smtps://user:pass@mail.example.com:465`.
- `mail::Mailer` trait `send(&self, to: &str, subject: &str, body: &str) -> anyhow::Result<()>`; `SmtpMailer` (lettre) and, for tests, `MemoryMailer` collecting messages (`PrioServer::with_mailer` constructor used by tests).
- Links: `{WEB_URL}/#/verify?token=<t>`, `{WEB_URL}/#/reset?token=<t>`, `{WEB_URL}/#/signup?invite=<code>`.
- Routes: `POST verify {token}` → `204` (or `400 token_invalid`); `POST reset/request {email}` → always `202`, sends only to a verified address and only when SMTP is set, rate-limited 3/hour per email (silently); `POST reset/confirm {token, new_password}` → `204`, sets the password and revokes every session of the account (`400 token_invalid`, password-rule errors). Signup sends a verification mail when SMTP is set. `reset/confirm` also sets `email_verified`.
- **Confirm before sync** (when SMTP is set and `REQUIRE_EMAIL_CONFIRMATION` is true; `info` gains `email_confirmation: bool`):
  - Signup for an existing address returns the same `201 {token, client_id, key_format: 2}` shape: a **decoy** session (a `sessions` row with no account, kind `decoy`, a random client id stored on it) and, at most once a day per address, a mail to the owner: subject "Someone tried to sign up for Prio with your address", body "If it was you, sign in instead. If it wasn't, ignore this email."
  - For an unconfirmed account's sessions and for decoys, the gate's session route and every account route except `logout` and `verify/resend` answer `403 {"error":"email_unconfirmed"}`.
  - `POST verify/resend` (any session, `RATE_RESEND_PER_HOUR`) → `202`; sends a new verify link for a real unconfirmed account, nothing for a decoy or a confirmed account.
  - `login` to an unconfirmed account → `401 wrong_credentials`, exactly as a wrong password.
  - The hourly sweeper deletes unconfirmed accounts and decoys older than `UNCONFIRMED_DAYS`.
- Mail text is plain: subject "Confirm your Prio email address" / "Reset your Prio password"; body one line of purpose, the link, and "If this wasn't you, ignore this email."

- [ ] **Step 1: Tests:**

```rust
async fn signup_sends_a_verification_link_when_smtp_is_set()
async fn unconfirmed_sessions_cannot_sync_until_the_link_is_opened() // signup → session route 403 email_unconfirmed; POST verify with the mailed token; same session now syncs
async fn signup_for_a_taken_address_looks_identical() // status, body shape and timing class match a new signup; the decoy session gets 403 email_unconfirmed forever; the owner gets one notice mail, not two on a second try the same day
async fn login_to_an_unconfirmed_account_looks_like_a_wrong_password()
async fn confirmation_off_or_no_smtp_keeps_409_email_taken()
async fn unconfirmed_accounts_expire_and_free_the_address() // Clock moved UNCONFIRMED_DAYS + 1; sweeper; signup with the same address creates a real account
async fn opening_a_reset_link_confirms_the_address()
async fn no_smtp_sends_nothing_and_info_says_so()
async fn reset_request_is_202_for_unknown_unverified_and_verified() // only the verified one produces a mail
async fn reset_link_works_once_and_revokes_sessions()
async fn reset_link_expires_after_an_hour() // time injected through a Clock in AppState
async fn missing_web_url_or_half_smtp_config_fails_start()
```

- [ ] **Step 2:** `cargo test -p prio-server --test email` — FAIL.
- [ ] **Step 3:** Implement (add a `Clock` (`fn now_ms() -> i64`) to `AppState` so expiry tests can move time; production uses the system clock).
- [ ] **Step 4:** PASS. **Step 5:** Commit `feat(server): verification and password-reset email`.

### Task 8: Pairing grants

**Files:** Modify `src/accounts/api.rs`; Test `tests/pairing.rs`.

**Interfaces:** `POST pair` (scope `pair`) → `201 {grant, expires_ms}`; `POST pair/redeem {grant, device_name}` (no auth, rate-limited) → `{token, client_id, key_format}` as login, creating a device session; used or expired → `400 grant_invalid`.

- [ ] **Step 1: Tests:** `async fn a_grant_signs_in_a_new_device_once()`, `async fn grants_expire_after_ten_minutes()`, `async fn a_token_without_pair_scope_cannot_make_grants()`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. **Step 5:** Commit `feat(server): pairing grants`.

### Task 9: Key rotation

**Files:** Modify `src/accounts/api.rs`, `src/gate.rs`; Test `tests/rotation.rs`.

**Interfaces:** all three are **device + password**.
- `POST rotate/begin {password}` → `{pending_client_id}`. Creates or replaces the account's `rotations` row (a replaced pending id is purged from `SyncStorage`).
- `POST rotate/commit {password}` → `{client_id, key_format: 2}`. `409 rotation_incomplete` if `SyncStorage::has_versions(pending)` is false; `409 no_rotation` if none. Otherwise, in this order: account `client_id = pending`, `key_format = 2`, `allow_taskwarrior = false`; delete the rotation row; revoke every other session (and their registrations); then `SyncStorage::purge(old)`.
- `POST rotate/abort {password}` → `204`; purges the pending id; deletes the row.

- [ ] **Step 1: Tests:**

```rust
async fn rotation_end_to_end() // Engine A on old id; begin; Engine A' uploads to the pending id via the same session (upload_to_server with the new SyncConfig); commit; old id's data gone from SyncStorage; other session → 401; new client syncs; key_format 2; Taskwarrior off
async fn commit_before_upload_is_409()
async fn second_begin_replaces_the_first()
async fn abort_purges_the_pending_data()
async fn rotation_survives_restart() // begin; drop and re-create PrioServer on the same DATA_DIR; old id still 423 on add-version
```

- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. **Step 5:** Commit `feat(server): key rotation with write block and purge`.

### Task 10: Account deletion

**Files:** Modify `src/accounts/api.rs`; Test `tests/account_api.rs`.

**Interfaces:** `POST delete {password}` (**device + password**) → `204`: purge the account's client id and any pending rotation id from `SyncStorage`, then `delete_account` (cascades sessions, tokens, registrations, invites it made, email tokens, grants).

- [ ] **Step 1: Tests** `async fn deleting_removes_data_and_sessions()` — afterwards the old token is `401`, login is `401 wrong_credentials`, the client's versions are gone, the email can sign up again; `async fn delete_during_rotation_purges_both()` — begin a rotation, upload to the pending id, delete: neither id has versions.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. **Step 5:** Commit `feat(server): account deletion with purge`.

### Task 11: Operator CLI, docs and image

**Files:**
- Create: `crates/prio-server/src/admin.rs`
- Modify: `src/main.rs` (`prio-server admin <command>`; `prio-server healthcheck` stays), `deploy/server/README.md` (rewrite: what the image is, every variable — `LISTEN`, `PREFIX`, `DATA_DIR`, `SIGNUP`, `WEB_URL`, `SMTP_URL`, `SMTP_FROM`, `TRUST_FORWARDED`, `ALLOW_ANY_CLIENT` (tests only), `ALLOW_HTTP_ENDPOINTS`, `ENDPOINT_HOSTS`, `LOG_LEVEL` — every route, the operator commands, the access-log warning for `/s/` paths, "if prio-server is down, sync is down"), `deploy/server/Dockerfile` (`DATA_DIR=/data`; the volume now holds both databases), `.github/workflows/ci.yml` smoke test (start with `WEB_URL=http://localhost`, run `docker exec … prio-server admin list`: exit 0, prints the header line)
- Test: `crates/prio-server/tests/admin.rs`

**Interfaces:** `admin::run(args: &[String], cfg: &Config, out: &mut impl Write) -> Result<(), String>` working on the databases in `DATA_DIR` directly (no running server needed; SQLite WAL makes it safe alongside one). Commands and output:
- `create-user <email> [--client-id <uuid>] [--allow-taskwarrior]` → prints `Created <email>. Set-password link (valid 7 days): <WEB_URL>/#/reset?token=…`. With `--client-id` the account is `key_format = 1` and takes that id (error if another account owns it); without, a new id and `key_format = 2`.
- `invite [--expires <days>]` → in `invite` mode `Invite link (valid N days): <WEB_URL>/#/signup?invite=…`; in `open` mode `Signup is open: <WEB_URL>/#/signup`; in `closed` mode an error: `Signup is closed. Set SIGNUP=invite or SIGNUP=open, or use create-user.`
- `reset-link <email>` → `Reset link for <email> (valid 24 hours): …`
- `disable <email>`, `enable <email>`, `delete <email> --yes` (purge as Task 10)
- `list` → header `EMAIL  VERIFIED  CLIENT ID  SESSIONS  TASKWARRIOR`, one row per account
- `orphans` → client ids in the sync database owned by no account, one per line, then `N orphaned client ids` (none deleted)

- [ ] **Step 1: Tests:** `create_user_with_existing_client_id_keeps_its_data` (stock-written data under that id stays readable via a session after the user sets a password through the printed link), `invite_output_follows_the_mode`, `orphans_lists_unowned_clients`, `delete_requires_yes`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement and rewrite the README. **Step 4:** `cargo test -p prio-server`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` — all clean; build the image in WSL (`wsl -e docker build -f deploy/server/Dockerfile -t prio-server:dev .`) and run the smoke commands from CI by hand — they pass.
- [ ] **Step 5:** Commit `feat(server): operator CLI, README and image`.

### Task 12: Branch wrap-up

- [ ] **Step 1:** Full check: `cargo test --workspace` (with `PRIO_SYNC_URL` at a local stock server, as CI does) and the CI step that runs prio-core's tests through prio-server — both PASS.
- [ ] **Step 2:** Update `docs/superpowers/handoff-next.md`: plan 1 done, what's next (plan 2), the `ALLOW_ANY_CLIENT` test flag, and that the deployment is unchanged until plan 5.
- [ ] **Step 3:** Commit, push the branch to `public`, open the PR (ends with the attribution line), wait for CI.
