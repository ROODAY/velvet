# Accounts, plan 2 of 5: core and CLI

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** prio-core and the `prio` CLI sign in to a Prio server, hold a session and an encryption key, sync through the session route, set up devices by pairing code, and replay a device's unsynced edits with a conflict check after a key change. Every prio-core and CLI test runs against a real prio-server with seeded accounts.

**Architecture:** prio-core gains four small modules: `key` (key forms and formats), `pairing` (codes), `account` (the account API client over an `Http` trait, with reqwest on native) and `rejoin` (the conflict-checked replay), plus session-aware sync URLs and errors in `sync`. A storage wrapper inside `Store` reads the replica's unsynced operations through TaskChampion's public `StorageTxn`. The CLI moves its sync onto sessions. The plain-route commands stay, hidden, because the web and Android e2e harnesses still drive the CLI with `prio1:` keys until plans 3 and 4 move them. wasm and the mobile bridge keep compiling unchanged: every core change is additive for them.

**Tech Stack:** Rust 2024, taskchampion 3.2.0 (pinned), reqwest 0.12 (native, already a dependency), `bip39` (owner-approved 2026-12-10), `zxcvbn` (spec decision 18), `rpassword` (CLI only, owner-approved 2026-12-10), Pillow (a local tool for the icon task, not a project dependency).

**Spec:** [`docs/superpowers/specs/2026-12-10-accounts-design.md`](../specs/2026-12-10-accounts-design.md). Read it first. The server's contract is [`deploy/server/README.md`](../../../deploy/server/README.md): build the client against it, not against plan 1's plan.

## The five plans

As in [plan 1](2026-12-10-accounts-1-server.md#the-five-plans). This is plan 2. The owner also asked for two additions to it: the new app icons (Task 11), and the small follow-ups (Task 12).

## Global Constraints

- Worktree `C:\Users\Rudhra\Code\worktrees\prio-accounts-core`, branch `feat/accounts-core` from `public/main`. Never touch `C:\Users\Rudhra\Code\Prio-Client`. Never use Agent `isolation: "worktree"`.
- Never use the owner's real server, CLI data dir (`%APPDATA%\prio-cli`), keys or Pixel. Tests use temp dirs, local prio-servers and throwaway accounts and keys. Docker runs only in WSL (`wsl -e docker`); keep a `wsl -e sleep 3600` running during container work.
- Commits are signed; push only to `public`. Never print or log a real sync key.
- New dependencies, all approved: `bip39` (prio-core), `zxcvbn` (prio-core, optional feature `strength`, enabled by `native`), `rpassword` (prio-cli). Nothing else new. `reqwest` features stay as they are: JSON is (de)serialized with `serde_json` by hand.
- wasm (`crates/prio-wasm`) and the mobile bridge (`apps/mobile/rust`) must build and pass their tests unchanged, apart from test setup (Task 5). Keep `SyncKey`, `probe`, `check_moved`, `upload_to_server`, `JoinMode` and the plain-route `SyncConfig` working as they are. Don't add variants to `ServerProbe` (the mobile DTO matches it exhaustively).
- The session token never appears in an error message, log line or printed output, and is never in a file other than the CLI's `session.token`. Any URL that goes into a message has `/s/<anything>/` replaced with `/s/<token>/`.
- The encryption key never appears in an error message. A parse error names the position ("word 7"), never the text.
- Server error codes come from `deploy/server/README.md`: `signed_out`, `wrong_client`, `account_disabled`, `email_unconfirmed`, `missing_scope` (with `scope`), `rotation_in_progress`, `wrong_credentials`, `device_required`, `wrong_password`, `rate_limited` (with `Retry-After`), `signup_closed`, `invite_invalid`, `email_taken`, `email_invalid`, `password_too_short`, `password_too_long`, `token_invalid`, `grant_invalid`, `scope_exceeds_caller`, `unknown_scope`, `no_rotation`, `rotation_incomplete`.
- User-facing copy fixed by the spec (use these words exactly):
  - `"This key doesn't unlock this account's tasks."`
  - `"Sync paused: your encryption key is being replaced."`
  - `"Signed out. Sign in again to keep syncing."`
  - `"Confirm your email to start syncing. Your tasks are safe on this device."`
  - `"Couldn't sign in. Check your password, or confirm your email first."` (when `info.email_confirmation`)
  - `"Save these in your password manager. Without them, nobody can recover your tasks."`
  - `"N changes from this device were added after the key change."` (`N` with the right plural: "1 change … was added")
- Key format 2 is the ASCII bytes of the 43-character raw string; format 1 is the 32 raw bytes.

## Review Focus

- **A session URL inside an error.** TaskChampion's errors read `"<url> responded with 401 …"`, and the URL holds the token, so a CLI error would print it. Every message built from a sync error is redacted. (Task 3 test `sync_errors_never_carry_the_token`; Task 5 test `real_signed_out_error_has_no_token`.)
- **Upload-pending marker on a session URL.** `upload-pending.json` and `PrioError::UploadPending` hold the server URL, so the marker must store the server base, not `<server>/s/<token>`. A device that signs in again (new token) must still match its marker. (Task 7 test `pending_upload_survives_a_new_session`.)
- **Key typed with mistakes.** Extra spaces, capitals, commas, a newline between words, 23 or 25 words, one misspelled word, a raw string with a trailing `=` or a space: it either parses to the same key or fails naming only the position. A pasted `prio://pair` code in the key prompt is recognized and pointed to `prio join`. (Task 2 tests `word_input_is_forgiving`, `errors_never_echo_the_key`.)
- **A device that held a `prio1:` key signs in (the migration).** Its key's client id matches the account (format 1): no key prompt, the same replica keeps syncing with no rebuild and no upload. (Task 8 test `login_with_a_matching_legacy_key_keeps_the_replica`.)
- **Signing in after another device rotated the key, with unsynced edits.** This device must not Merge, and must not lose those edits silently. It rejoins with the conflict check and reports the count. (Task 8 test `login_after_rotation_rejoins_and_reports`.)

---

### Task 1: Plan and handoff corrections

**Files:** Modify `docs/superpowers/handoff-next.md`. Add this plan.

- [ ] **Step 1:** In `handoff-next.md`:
  - line "Done 2026-12-10, PR #22 (branch `feat/accounts-server`, CI green, not merged yet)" → "Merged 2026-12-10, PR #22";
  - D's item 1, "If #22 isn't merged when plan 2 starts, branch plan 2 from `feat/accounts-server` …" → "Plan 2 branches from `public/main`.";
  - D's item 2 links this plan.
- [ ] **Step 2:** Commit `docs(accounts): plan 2 (core and CLI); handoff: #22 merged`.

### Task 2: Key forms, key formats and pairing codes

**Files:**
- Create: `crates/prio-core/src/key.rs`, `crates/prio-core/src/pairing.rs`
- Modify: `crates/prio-core/src/lib.rs`, `crates/prio-core/Cargo.toml` (`bip39`: latest 2.x, `default-features = false`, `features = ["std"]`; confirm it builds for `wasm32-unknown-unknown` with `cargo check -p prio-core --target wasm32-unknown-unknown --no-default-features --features web`)

**Interfaces:**
- `key::EncryptionKey([u8; 32])`. Debug prints `EncryptionKey(<redacted>)`. No `Display`.
  - `generate() -> EncryptionKey` (getrandom, as `SyncKey::generate`)
  - `to_words(&self) -> String` (24 lowercase words, single spaces)
  - `to_raw(&self) -> String` (base64url, no padding, 43 chars)
  - `secret(&self, format: KeyFormat) -> Vec<u8>` (format 1: the bytes; format 2: `to_raw().into_bytes()`)
- `key::KeyFormat { Legacy = 1, Raw = 2 }`, with `from_u8(u8) -> Result<KeyFormat>`; anything other than 1 or 2 is `InvalidInput("unknown key format")`.
- `key::ParsedKey { key: EncryptionKey, legacy_client_id: Option<Uuid> }`.
- `key::parse_key(input: &str) -> Result<ParsedKey>` accepts:
  1. a `prio1:` key (through `SyncKey::decode`), which also sets `legacy_client_id`;
  2. exactly 43 base64url characters, after trimming and dropping trailing `=`;
  3. words: lowercased, split on whitespace and commas. 24 is the only count allowed; the error otherwise is `"expected 24 words, got N"`. An unknown word is `"word N isn't in the word list"`, a bad checksum `"these words have a typo: the checksum doesn't match"`.

  Anything else is `InvalidInput("not a key: enter the 24 words or the 43-character key")`. Input starting `prio://` is `InvalidInput("this is a pairing code: use it to set up the device, not as a key")`. All errors are `InvalidInput` and say "invalid key: …".
- `pairing::PairCode`:
  - `Pair { server: ServerUrl, grant: String, key: EncryptionKey }`;
  - `LegacyJoin { server: Option<ServerUrl>, key: SyncKey }`.

  `PairCode::parse(&str) -> Result<PairCode>`. `PairCode::pair_link(server, grant, key) -> String` gives `prio://pair?server=<encodeURIComponent(server)>&grant=<grant>&key=<raw>`. A hand-written percent-decoder is compatible with JS `encodeURIComponent`. Query order doesn't matter, and an unknown parameter is ignored. A missing `server`, `grant` or `key` on `pair` is an error naming the parameter. The legacy form is `prio://join?server=…&key=prio1:…` (the web's `joinLink.ts`), with `server` optional.

- [ ] **Step 1: Tests** in `key.rs`:

```rust
#[test] fn bip39_vectors() // entropy [0x00;32] → "abandon "×23 + "art"; [0x7f;32] → "legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth title"; [0x80;32] → "letter advice cage absurd amount doctor acoustic avoid letter advice cage absurd amount doctor acoustic avoid letter advice cage absurd amount doctor acoustic bless"; [0xff;32] → "zoo "×23 + "vote"; each also parses back
#[test] fn words_raw_and_legacy_round_trip() // generate; parse(to_words) == parse(to_raw) == key; parse(SyncKey{secret}.encode()) gives the key and Some(client_id)
#[test] fn word_input_is_forgiving() // "  ZOO, zoo\nzoo …  " parses; 23 and 25 words → "expected 24 words, got 23/25"; one bad word at position 7 → "word 7 isn't in the word list"; swapped words → checksum error; raw with "=" or surrounding spaces parses
#[test] fn errors_never_echo_the_key() // for every bad input above, the error string contains no word or substring (len ≥ 4) of the input
#[test] fn formats() // secret(Legacy) == bytes; secret(Raw) == to_raw().as_bytes(), 43 long; from_u8(3) is an error
#[test] fn debug_is_redacted()
#[test] fn pairing_code_in_key_prompt_is_explained()
```

in `pairing.rs`: `pair_link_round_trips` (a server with a path, port and `?`-free query; the encoding matches `encodeURIComponent`: `https%3A%2F%2Ftasks.example.com%2Fsync`), `legacy_join_links_parse` (the cases in `apps/web/src/lib/joinLink.test.ts`), `missing_parameters_are_named`, `other_schemes_are_refused`.
- [ ] **Step 2:** `cargo test -p prio-core key:: pairing::`: FAIL.
- [ ] **Step 3:** Implement. Check that format 2 matches Taskwarrior. In Taskwarrior 3's source (GitHub `GothenburgBitFactory/taskwarrior`, tag v3.x: `src/commands/CmdSync.cpp` and `src/taskchampion-cpp/src/lib.rs`), confirm that `sync.encryption_secret` reaches TaskChampion as the config string's bytes. Write what you found, with file and tag, as a doc comment on `KeyFormat::Raw`. If it's not the string's bytes, stop and report: the spec's format 2 rests on it.
- [ ] **Step 4:** Same command: PASS. `cargo check` for wasm as above: PASS.
- [ ] **Step 5:** Commit `feat(core): key forms (24 words, raw, prio1), key formats and pairing codes`.

### Task 3: Session sync URLs, new errors, token redaction

**Files:** Modify `crates/prio-core/src/sync.rs` and `crates/prio-core/src/error.rs`.

**Interfaces:**
- `sync::Session(String)` (the token). Debug is redacted. `Session::new(token: String) -> Result<Session>` requires 43 base64url characters. `Session::as_str()`.
- `sync::session_url(server: &ServerUrl, session: &Session) -> ServerUrl`, i.e. `<server>/s/<token>`. `sync::server_of(url: &str) -> String` strips a trailing `/s/<token>` (used for markers and messages).
- `SyncConfig::session(server: &ServerUrl, session: &Session, client_id: Uuid, key: &EncryptionKey, format: KeyFormat, avoid_snapshots: bool) -> SyncConfig`. Its `Debug` prints `url` through `redact`.
- `sync::redact(s: &str) -> String` replaces each `/s/<segment>/` and each trailing `/s/<segment>` with `/s/<token>`.
- `PrioError` new variants and their `kind()`:
  - `SignedOut` → `"signed_out"`, Display "Signed out. Sign in again to keep syncing.";
  - `WrongKey` → `"wrong_key"`, "This key doesn't unlock this account's tasks.";
  - `RotationInProgress` → `"rotation_in_progress"`, "Sync paused: your encryption key is being replaced.";
  - `EmailUnconfirmed` → `"email_unconfirmed"`, "Confirm your email to start syncing. Your tasks are safe on this device.";
  - `Account { status: u16, code: String, message: String }` → `"account"`, Display = `message`.
- `map_sync_error` redacts the message it keeps, and maps:
  - `401` on a session route (the URL before `/v1/client/` ends in `/s/<43 chars>`) → `SignedOut`;
  - `423` on any client route → `RotationInProgress`;
  - `403` stays `SyncRejected`, since TaskChampion drops the body and the CLI diagnoses it through the account API in Task 8.

  Everything else is unchanged.
- `sync::check_moved_session(server: &ServerUrl, session: &Session, client_id) -> Result<Option<ServerUrl>>`, the session-route version of `check_moved`. It requests `<server>/s/<token>` + `MOVE_ROUTE`; the `Location` must end with `/s/<token>` + `MOVE_ROUTE`; the new base is what's left; the probe then runs at `session_url(new)`. The token moved with the database (spec, "Changing server"). Refactor `moved_base` to take the suffix; `check_moved` keeps its behaviour.

- [ ] **Step 1: Tests** in `sync.rs`:

```rust
#[test] fn session_url_and_server_of() // "https://h/sync" + token → "https://h/sync/s/<token>"; server_of of that → "https://h/sync"; of "https://h/sync" → itself
#[test] fn redact_replaces_every_token_segment()
#[test] fn sync_errors_never_carry_the_token() // for 401/403/404/410/423/500 and "error sending request for url (http://h/s/<token>/v1/client/…)": format!("{}", map_sync_error(e)) has no token, has "/s/<token>"
#[test] fn status_401_on_a_session_route_is_signed_out() // and on the plain route stays SyncRejected
#[test] fn status_423_is_rotation_in_progress()
#[test] fn session_config_uses_the_format() // secret == key.secret(format); Debug shows no token
#[test] fn moved_base_with_a_session_suffix() // 308 to "<new>/s/<t>/v1/…nil" → new; a Location with another token → None
```

- [ ] **Step 2:** `cargo test -p prio-core sync::`: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS. Also `cargo test -p prio-wasm` builds and `cargo test -p prio-mobile` (apps/mobile/rust) builds.
- [ ] **Step 5:** Commit `feat(core): session sync URLs, SignedOut and friends, token redaction`.

### Task 4: Account API client and a real prio-server for tests

**Files:**
- Create: `crates/prio-core/src/account.rs`, `crates/prio-core/tests/account.rs`
- Modify: `crates/prio-core/src/test_support.rs`, `crates/prio-core/src/lib.rs`

**Interfaces:**
- `account::Http` trait (`#[async_trait(?Send)]`): `async fn call(&self, req: HttpRequest) -> Result<HttpResponse>`, where:
  - `HttpRequest { method: &'static str, url: String, bearer: Option<String>, body: Option<Vec<u8>> }`; JSON content type when there's a body;
  - `HttpResponse { status: u16, body: Vec<u8>, retry_after: Option<u64> }`.

  `account::ReqwestHttp` (feature `native`) has a 10 s connect timeout and a 60 s timeout, and doesn't follow redirects. A transport failure is `SyncUnreachable` with a redacted message.
- `account::AccountApi<H: Http> { server: ServerUrl, http: H }`. The URL is `<server>/account/api/<path>`. It has one method per route in the server README:
  - `info() -> ServerInfo { signup: String, smtp: bool, email_confirmation: bool, version: String }`
  - `signup(email, password, device_name, invite: Option<&str>) -> SignedIn`
  - `login(email, password, device_name) -> SignedIn`
  - `logout(&Session)`
  - `me(&Session) -> Me { email, email_verified, client_id, key_format: u8, allow_taskwarrior }`
  - `sessions(&Session) -> Vec<SessionInfo { id: i64, kind: String, name: String, scopes: Vec<String>, created_ms: i64, last_used_ms: i64, expires_ms: Option<i64>, current: bool }>`
  - `revoke(&Session, id)`
  - `create_token(&Session, name, scopes: &[String], expires: TokenExpiry { Never, Days(u32), At(i64) }) -> NewToken { token: Session, id: i64 }`
  - `change_password(&Session, current, new, revoke: &[i64])`
  - `set_taskwarrior(&Session, on) -> bool`
  - `verify_resend(&Session)`
  - `reset_request(email)`
  - `pair(&Session) -> Grant { grant: String, expires_ms: i64 }`
  - `redeem(grant, device_name) -> SignedIn`
  - `rotate_begin(&Session, password) -> Uuid`
  - `rotate_commit(&Session, password) -> (Uuid, KeyFormat)`
  - `rotate_abort(&Session, password)`
  - `delete_account(&Session, password)`

  `SignedIn { session: Session, client_id: Uuid, key_format: KeyFormat }`.
- Error mapping for every call: network → `SyncUnreachable`; `401 signed_out` → `SignedOut`; `403 email_unconfirmed` → `EmailUnconfirmed`; `423` → `RotationInProgress`; any other non-2xx → `Account { status, code, message }`. For `missing_scope` the message is `"this token lacks the <scope> scope"`; for `429` it is `"too many attempts; try again in N seconds"`. A body that isn't the error JSON gives `code = "http_<status>"`.
- `test_support::PrioServer { pub url: String /* "http://127.0.0.1:<port>/sync" */, … }`, killed and its directory removed on drop. `test_support::spawn_prio_server(allow_any_client: bool) -> Option<PrioServer>`:
  - the binary is `PRIO_SERVER_BIN`, else `<workspace>/target/debug/prio-server[.exe]`; it skips with `eprintln!` when missing, and panics under `CI`;
  - env: `LISTEN`, `PREFIX=/sync`, a temp `DATA_DIR`, `WEB_URL=http://web.test`, `SIGNUP=open`, `RATE_SIGNUP_PER_HOUR`, `RATE_LOGIN_PER_MIN`, `RATE_LOGIN_IP_PER_MIN` and `RATE_PAIR_PER_MIN` all `100000`, `ALLOW_ANY_CLIENT` per argument;
  - it waits for `GET /healthz`.
- `test_support::Account` becomes `{ server: ServerUrl, email: String, password: String, session: Session, client_id: Uuid, key: EncryptionKey, format: KeyFormat }`:
  - `Account::new(&PrioServer).await` signs up `t-<uuid>@example.test` with password `"correct horse battery staple"` and a fresh key;
  - `config(avoid) -> SyncConfig` is the session route;
  - `device(&self).await -> Account` is another login, i.e. a new session (one per test device);
  - `with_taskwarrior(self).await -> Account` turns the switch on;
  - `legacy_key(&self) -> SyncKey` returns a `SyncKey { url, client_id, secret }` for plain-route callers. It needs a format-1 account, so this helper creates the account through `prio-server admin create-user --client-id <id> --allow-taskwarrior`, run against the server's `DATA_DIR`, and sets the password through the printed link (`reset/confirm`).

- [ ] **Step 1: Tests** (`tests/account.rs`, each with its own `spawn_prio_server(false)`):

```rust
async fn info_signup_login_me()
async fn wrong_password_and_unknown_email_are_the_same_error() // Account{status:401, code:"wrong_credentials"} both
async fn logout_then_me_is_signed_out()
async fn tokens_and_scopes() // token [sync] → me → Account{code:"missing_scope"} with message naming account:read; [account:read] → me ok
async fn sessions_list_and_revoke()
async fn pair_and_redeem_once() // second redeem → Account{code:"grant_invalid"}
async fn password_change_revokes_listed_sessions()
async fn taskwarrior_switch_round_trips()
async fn rotation_calls() // begin → pending id; commit before upload → Account{code:"rotation_incomplete"}; abort ok
async fn delete_account_signs_out()
async fn unreachable_server_is_sync_unreachable()
```

- [ ] **Step 2:** `cargo build -p prio-server && cargo test -p prio-core --test account`: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(core): account API client; tests run a real prio-server`.

### Task 5: Key check, and every test setup on prio-server

**Files:**
- Modify:
  - `crates/prio-core/src/sync.rs` (`check_key`);
  - every test using `sync_url()`, `PRIO_SYNC_URL`, `spawn_sync_server` or `Account::new`: `src/join.rs`, `src/engine.rs`, `tests/sync_multi.rs`, `tests/server_url.rs`, `crates/prio-cli/tests/cli.rs` (setup only, since Task 8 rewrites the sync tests), `apps/mobile/rust/src/api/keys.rs`, `apps/mobile/rust/tests/sync.rs`;
  - `.github/workflows/ci.yml`;
  - `CONTRIBUTING.md` (how to run the sync tests).
- Delete: `test_support::sync_url`, `test_support::spawn_sync_server` and `SyncServer`.

**Interfaces:**
- `sync::check_key(cfg: &SyncConfig) -> Result<KeyCheck>`, `KeyCheck { Unlocks, NoData }`. It runs `get_child_version(nil)` through TaskChampion's remote server. A version means `Unlocks`. "error while unsealing" means `WrongKey`. `NoSuchVersion` or `410` falls back to `get_snapshot`: one that decrypts is `Unlocks`, a decrypt failure is `WrongKey`, none is `NoData`. Other errors go through `map_sync_error`. Nothing is uploaded.
- Test setups:
  - Session-route callers (prio-core, CLI) use `Account::new(&server)`.
  - Plain-route callers (mobile bridge tests, the CLI's hidden legacy commands) use `Account::legacy_key()` on a Taskwarrior-on account, so nothing in prio-core, the CLI or the mobile bridge relies on `ALLOW_ANY_CLIENT`.
  - Second-server tests (moves) use a second `spawn_prio_server`.
- CI core job:
  - drop "Start sync server" and the `PRIO_SYNC_URL` env;
  - run `cargo build -p prio-server` before `cargo test --workspace`;
  - delete the "prio-core's tests through prio-server" step, now redundant.

  Keep the taskchampion-sync-server install, because prio-server's `compat.rs` needs it.

- [ ] **Step 1: Tests** (`tests/sync_multi.rs` or a new `tests/session.rs`):

```rust
async fn two_devices_sync_through_sessions() // Account::new + device(); engines sync both ways on the session route
async fn check_key_accepts_the_right_key_and_an_empty_account() // empty → NoData; after a sync → Unlocks
async fn check_key_refuses_another_key() // WrongKey, message exactly the spec's
async fn check_key_after_snapshot_only_history() // force a snapshot (avoid_snapshots=false, many versions) → still Unlocks / WrongKey
async fn real_signed_out_error_has_no_token() // logout, then sync → SignedOut; Display has no token
async fn writes_during_a_rotation_are_paused() // rotate_begin from device A; B's sync with a local change → RotationInProgress
async fn plain_route_still_works_with_the_taskwarrior_switch() // legacy_key() through SyncKey::config
```

- [ ] **Step 2:** `cargo build -p prio-server && cargo test --workspace`: the new tests FAIL; everything else still passes after the setup move.
- [ ] **Step 3:** Implement `check_key`, move every setup and update CI.
- [ ] **Step 4:** `cargo test --workspace`: PASS, with no "skipping" lines in the output (`--nocapture | grep -c skipping` is 0 with the binaries present). `grep -rn "PRIO_SYNC_URL\|spawn_sync_server\|ALLOW_ANY_CLIENT" crates apps/mobile/rust` matches only `crates/prio-server` and `spawn_prio_server`'s argument.
- [ ] **Step 5:** Commit `test: run every core, CLI and bridge sync test against prio-server with seeded accounts`.

### Task 6: Unsynced operations and the conflict-checked replay

**Files:**
- Create: `crates/prio-core/src/store/tap.rs`, `crates/prio-core/src/rejoin.rs`
- Modify: `crates/prio-core/src/store/mod.rs` (`Store` holds `Replica<Tap<S>>`), `crates/prio-core/src/lib.rs`
- Test: `crates/prio-core/tests/rejoin.rs`

**Interfaces:**
- `store::tap::Tap<S: Storage>` wraps any storage. It delegates every `Storage`/`StorageTxn` method. When the shared flag `want: Arc<Mutex<Option<Vec<Operation>>>>` is armed, the wrapped txn's `num_unsynced_operations` also reads `unsynced_operations()` into it. `Store::unsynced_operations(&mut self) -> Result<Vec<Operation>>` arms the flag, calls `replica.num_local_operations()` and takes the vector. This uses public APIs only, and works the same on SQLite, IndexedDB and memory.
- `rejoin::Edits` is built by `rejoin::collect(ops: &[Operation]) -> Edits`:
  - per `(Uuid, property)` it keeps `{ seen: Option<String> /* first old_value */, value: Option<String> /* last */, at: DateTime<Utc> /* last timestamp */ }`, skipping `modified`;
  - it also keeps `created: HashSet<Uuid>` (a `Create`) and `deleted: HashSet<Uuid>` (a `Delete`, which in Prio happens only in join cleanups).
- `rejoin::plan(edits: &Edits, server: &HashMap<Uuid, TaskData-like map>) -> (Operations-to-apply as Vec<Change>, usize /* edits applied */)`. Pure: the spec's rules, applied per edit with the server's current value `s`:
  - task missing and not `created`: skip;
  - missing and `created`: create, and apply every edit;
  - `s == seen`: apply;
  - `s == value`: nothing;
  - otherwise: apply only if `at` > the server task's `modified` (unix seconds); equal goes to the server.

  `deleted` with the task present deletes it. A task that got any applied edit gets `modified = max(server modified, latest applied at)`.
- Test file setup: each case runs twice on a fresh prio-server account. Plain sync is the reference. Rejoin means: the device's ops are collected, its replica is replaced by a fresh pull, `plan` is applied and committed, then it syncs. The case tests compare the resulting task values.

- [ ] **Step 1: Tests.** In `store/tap.rs`: `unsynced_operations_reads_through_the_tap` (memory and SQLite: two edits, sync, one edit → exactly the last edit's ops). In `rejoin.rs`, unit tests over hand-built ops for each rule. In `tests/rejoin.rs`, the spec's cases, each asserting rejoin == plain sync on both devices:

```rust
async fn older_offline_edit_loses_to_newer_elsewhere()
async fn newer_offline_edit_beats_older_elsewhere()
async fn edit_on_another_property_of_a_task_deleted_elsewhere() // both apply
async fn completion_against_a_later_delete() // delete wins
async fn older_edit_loses_to_a_third_devices_newer_edit_received_by_sync()
async fn untouched_task_is_unchanged()
async fn task_created_offline_is_created()
/// The known miss (spec, Key rotation): another device edited the same property
/// before the offline edit, and a different property of that task after it.
/// Plain sync keeps the offline edit; rejoin keeps the other device's value.
/// If this starts matching plain sync, update the spec's table.
async fn known_miss_other_property_edited_later() // asserts rejoin != plain sync, and rejoin's value == the other device's
```

Timestamps: drive edit times with one-second sleeps where order matters (`modified` has one-second resolution), or set them through `TaskData::update` with explicit `timestamp`s if the store exposes that in tests.
- [ ] **Step 2:** `cargo test -p prio-core rejoin tap`: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS. Run the whole of `cargo test -p prio-core`: nothing else changed (the `Tap` is transparent).
- [ ] **Step 5:** Commit `feat(core): conflict-checked replay of unsynced edits (rejoin)`.

### Task 7: Rejoin in the engine and in A's server-move flow

**Files:** Modify `crates/prio-core/src/engine.rs`, `crates/prio-core/src/join.rs` (`JoinMode::Rejoin`), `apps/web/src/core/generated/*` (regenerated), the mobile bridge's `JoinModeDto` mapping only if it fails to compile.

**Interfaces:**
- `JoinMode::Rejoin`: "same tasks, new history: replay this device's unsynced edits with a conflict check". `Engine::join(cfg, last, Some(JoinMode::Rejoin))` runs inside `wipe_store` as a new `Body::Rejoin { cfg, edits }`, after the ops were collected from the old store: it pulls into the fresh store, applies `rejoin::plan`, commits with no undo point, and syncs. Any failure rolls back to the original replica (as `KeepLocal` does). It returns `SyncOutcome` plus the applied count: `Engine::join` keeps its signature, and `Engine::rejoin(cfg) -> Result<RejoinOutcome { changed: bool, applied: usize }>` is the entry point the CLI uses.
- Merge is replaced only where both sides share task ids. After a `HistoryMismatch` on the same account, callers offer `Rejoin` and `KeepRemote` instead of `Merge`; `check_join` and `Merge` are unchanged for another account.
- The pending-upload marker stores `sync::server_of(&cfg.url)`, and `upload_store` compares it the same way. `UploadPending(url)` therefore never holds a token. When a marker URL from before this change carries no `/s/`, it is unchanged.

- [ ] **Step 1: Tests** (engine tests, real prio-server):

```rust
async fn rejoin_after_rotation_keeps_unsynced_edits() // A, B synced; B offline edit; A: rotate_begin, upload_to_server(pending cfg), rotate_commit; B: login, rejoin(new cfg) → B's edit on the server, applied == 1
async fn rejoin_failure_rolls_back() // fail injection after pull (join_failing_at "after_pull"); B's replica and unsynced ops unchanged
async fn history_mismatch_then_rejoin() // A uploads to an empty account on server 2 (A's move flow); B, same account, gets HistoryMismatch; join(Rejoin) keeps B's offline edit and A's newer edits; no revived deletes
async fn pending_upload_survives_a_new_session() // upload fails mid-way; new login (new token); sync to the new session URL is treated as the same pending server; UploadPending message contains no token
```

- [ ] **Step 2:** FAIL. **Step 3:** Implement. Regenerate the TS types (`cargo test -p prio-core --features ts export_bindings`) and commit them. Web code that switches on `JoinMode` must still typecheck (`npm run typecheck` in `apps/web`).
- [ ] **Step 4:** `cargo test --workspace`: PASS. **Step 5:** Commit `feat(core): rejoin mode in the engine; the move flow offers it instead of merge`.

### Task 8: CLI: sign-in, session sync, sign-out

**Files:**
- Modify: `crates/prio-cli/src/main.rs` (split new code into `src/account_cmd.rs`, `src/prompt.rs` and `src/files.rs`; leave the task commands where they are), `crates/prio-cli/Cargo.toml` (`rpassword`), `crates/prio-core/Cargo.toml` (`zxcvbn` behind `strength`)
- Create: `crates/prio-core/src/strength.rs`
- Test: `crates/prio-cli/tests/account.rs`; `crates/prio-cli/tests/cli.rs` (sync tests moved to sessions)

**Interfaces:**
- **Data dir files**, written as `write_key` writes (0600 on unix, a temp file then rename):
  - `session.token`, the token;
  - `account.json`, `{server, email, client_id, key_format}` with no secrets;
  - `encryption.key`, the raw 43-character string.

  The existing `server.url` and `last_client_id` stay. A legacy `sync.key` is read for migration only. After a sign-in that used its secret it is deleted; `encryption.key` now holds the same secret.
- **Env:** `PRIO_TOKEN` (a session or agent token) and `PRIO_KEY` (any key form) override the files. With `PRIO_TOKEN`, the server and account come from `PRIO_SERVER`, `PRIO_CLIENT_ID` and `PRIO_KEY_FORMAT`, else from `account.json`, else from `me`. If `me` fails with `missing_scope`, the error is: `"set PRIO_CLIENT_ID and PRIO_KEY_FORMAT, or give the token the account:read scope"`.
- **Prompts** (`prompt.rs`): `secret(label) -> String`. On a terminal it uses `rpassword`; otherwise it reads the next line of stdin. `confirm(question) -> bool` reads `y`/`yes`; off a terminal it is `false` unless a `--yes` flag was given. Tests feed every answer on stdin, in prompt order.
- `strength::check` (`zxcvbn` behind the `strength` feature, enabled by `native`, not `web`: the wasm download is unchanged here; plan 3 measures what exposing it adds): `strength::check(password: &str, inputs: &[&str]) -> Strength { score: u8 /* 0–4 */, warning: Option<String>, suggestions: Vec<String> }`. The `inputs` are the email and its local part.
- `prio login [--server <url>] [--email <e>] [--key-stdin] [--device-name <n>] [--upload] [--merge|--keep-local|--keep-server]`:
  1. The server is `--server`, else the saved one; the email is `--email`, else a prompt.
  2. Password prompt; then `login`. On `wrong_credentials` it calls `info`, and with `email_confirmation` it prints the spec's wording.
  3. Picks the key:
     - a legacy `sync.key` whose client id equals the account's is used with no prompt;
     - otherwise the key prompt (stdin with `--key-stdin`) reads any form;
     - an empty answer on an account where `check_key` says `NoData` generates a key and prints the 24 words once, under the spec's "Save these…" line;
     - an empty answer elsewhere is an error.
  4. `check_key`: `WrongKey` saves nothing and exits 1 with the spec's sentence.
  5. Joins:
     - same client id as `last_client_id`: a plain sync;
     - `account.json` shows the same server and email with another client id (a rotation elsewhere): `Engine::rejoin`, then the spec's "N changes from this device were added after the key change." when N > 0;
     - `--upload`: `upload_to_server` (A's move to an empty server, now signed in);
     - otherwise `check_join`, asking for `--merge`, `--keep-local` or `--keep-server` when both sides have data, as `join` does today.

     Files are written only after the join succeeds.
  6. Prints `Signed in as <email> on <host>.`
- `prio sync`:
  - with a session, syncs the session route, first checking for a move with `check_moved_session` (same once-a-day rule).
  - Errors:
    - `SignedOut` → "Signed out. Sign in again to keep syncing. Run `prio login`." The session file is deleted; the key and tasks stay.
    - `RotationInProgress` → the spec's sentence, plus "If you started it on this device, run `prio key rotate` again or `prio key rotate --abort`."
    - `SyncRejected` on the session route → `me` to say which: `email_unconfirmed` gives the spec's sentence; `account_disabled` gives "This account is disabled. Ask the server's operator."; a `me` that answers with another `client_id` (a rotation elsewhere) gives "This account's encryption key was replaced. Run `prio login` with the new key."
    - `HistoryMismatch` → "This server's tasks don't match this device's. Run `prio sync --rejoin` (keeps this device's changes) or `prio sync --keep-server`."
  - `prio sync --rejoin|--keep-server` runs `Engine::rejoin` or `join(KeepRemote)`.
  - Without a session but with a legacy `sync.key`, it syncs the plain route as today and prints to stderr "This device isn't signed in; it syncs with a bare key. Run `prio login`."
- `prio logout [--remove-data] [--yes]`: calls `logout` (a `SignedOut` answer still counts as success) and deletes `session.token`. `--remove-data` asks to confirm, then also deletes `encryption.key`, `sync.key`, `account.json`, `last_client_id`, `server.url` and the task database files (the engine's SQLite files and `upload-pending.json`), and prints what it removed.
- `prio server` shows the server. Setting it while signed in is an error: "You're signed in to <host>. To use another server, run `prio login --server <url>` (add `--upload` to upload this device's tasks to an empty account)." Without a session it behaves as today (legacy).
- Hidden (`#[command(hide = true)]`, doc: "Legacy, for the web and Android e2e harnesses until plans 3–4"): `key-generate`, `key-set`, `key-info`. `key-info` prints the client id from `account.json`, else from `sync.key`; never the key.

- [ ] **Step 1: Tests** in `tests/account.rs`. Each runs the `prio` binary against its own `spawn_prio_server(false)`, with accounts made through `prio_core::account`, and every prompt answer on stdin:

```rust
fn login_new_account_generates_and_shows_words_once() // stdout has 24 words and the "Save these…" line; a second login on another dir with those words → check_key Unlocks, sync pulls the task
fn login_with_a_wrong_key_saves_nothing() // exit 1, the spec's sentence; no session.token, no encryption.key
fn login_with_a_matching_legacy_key_keeps_the_replica() // dir with sync.key + last_client_id (format-1 account via admin create-user --client-id); login asks no key; local unsynced edit reaches the server; sync.key gone; encryption.key present
fn login_after_rotation_rejoins_and_reports() // device B with an offline edit; A rotates (core API + upload); B `prio login` with the new words → "1 change from this device was added after the key change."
fn login_unconfirmed_wording_follows_info() // a server with confirmation off: plain wrong-credentials text (no SMTP in tests; unit-test the wording choice)
fn sync_after_remote_sign_out_says_signed_out() // revoke the CLI's session from another session; `prio sync` → exit 1, message, no token in stderr; session.token removed; encryption.key kept
fn logout_keeps_data_and_remove_data_removes_it()
fn server_change_while_signed_in_points_to_login()
fn prio_token_env_syncs_without_files() // token with [sync, account:read]; PRIO_TOKEN + PRIO_KEY + PRIO_SERVER, empty data dir → `prio sync` works
fn no_secret_in_any_output() // across all the above: stdout+stderr never contain the token or raw key, except the words printed by login/key show
```

Move `cli.rs`'s sync tests (server show/set, upload, move, bad redirect, upload pending) onto sessions; keep one test of the hidden legacy path (`key-set` + `sync` against a Taskwarrior-on account).
- [ ] **Step 2:** `cargo build -p prio-server && cargo test -p prio-cli`: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo fmt --check`.
- [ ] **Step 5:** Commit `feat(cli): login, session sync, logout; key commands become legacy`.

### Task 9: CLI: pairing, account, devices, tokens, password, Taskwarrior, key, delete

**Files:** Modify `crates/prio-cli/src/account_cmd.rs`, `main.rs`; Test `crates/prio-cli/tests/account.rs`; Modify `README.md` (the CLI section: the new commands, `PRIO_TOKEN`/`PRIO_KEY`, no `key-generate`).

**Interfaces (all need a session, else "Not signed in. Run `prio login`."; JSON with `--json`):**
- `prio join <code> [--device-name] [--merge|--keep-local|--keep-server]`:
  - `prio://pair` → `redeem`, then `check_key`, then the same join step as login;
  - `prio://join` (legacy link) → "This is an older link: sign in to <host> instead" and runs `prio login --server <its server>` with its key preset;
  - a bare key → "Use `prio login` with a key, or paste a pairing code from another device's Settings."
- `prio pair`: a pairing code for another device. It prints the code and "Anyone with this code can sign in as you and read your tasks for the next 10 minutes. Don't share it or screenshot it." Not in the spec's list, but `join` needs a code, and the CLI is a device that can make one. One small command.
- `prio account [--json]`: server, email, verified, client id, key format, Taskwarrior. It never prints the key; this replaces `key-info`.
- `prio account delete [--yes]`: says "Export your tasks first: `prio export > tasks.json`.", asks for confirmation and the password, calls `delete_account`, deletes `session.token` and `account.json`, and keeps local tasks and the key.
- `prio password [--keep <id>…]`:
  - current and new password (new asked twice);
  - `strength::check`: with a score under 3 it prints the warning and suggestions and asks "Use it anyway?";
  - `change_password` revokes every other session except `--keep` ids (decision 6, defaults all ticked);
  - prints "Signed out N other devices and tokens."
- `prio devices [--json]` lists sessions (kind, name, scopes for tokens, last used, expiry, `*` for this one). `prio devices revoke <id>`.
- `prio token create <name> [--scope <s>]… [--expires 30|90|YYYY-MM-DD]`:
  - the name is 1–100 characters after trimming, else an error;
  - `sync` is always included;
  - asking for `pair` prints "A token with `pair` can set up devices, which is as strong as a device." first;
  - it prints the token once, then `PRIO_SERVER=… PRIO_CLIENT_ID=… PRIO_KEY_FORMAT=…` (no key).

  `prio token rm <id>`.
- `prio key show --yes-show-key [--raw]` prints the words, or the raw string; without the flag it is an error saying why.
- `prio key rotate [--abort] [--yes]`:
  1. explains (protects future data only; other devices sign out) and confirms;
  2. asks for the password and calls `rotate_begin`;
  3. generates a key and runs `upload_to_server` with the session config for the pending id and format 2;
  4. calls `rotate_commit`;
  5. saves the key, client id and format, and prints the new words with the "Save these…" line.

  A failure before commit leaves the old key in use and says "Run `prio key rotate` again or `prio key rotate --abort`." The `423` path in `prio sync` points here. `--abort` calls `rotate_abort`.
- `prio taskwarrior on|off`: on prints `sync.server.url=<server>`, `sync.server.client_id=<id>`, and for format 2 "sync.encryption_secret: run `prio key show --raw --yes-show-key`"; for format 1 "This account's key can't be typed into Taskwarrior: run `prio key rotate` first."
- Device names default to `prio CLI on <COMPUTERNAME|HOSTNAME|"this computer">`, trimmed to 100 characters.

- [ ] **Step 1: Tests:** `pair_code_sets_up_a_second_cli_device`, `legacy_join_link_points_to_login`, `account_shows_no_key`, `password_change_revokes_others_and_keeps_listed`, `weak_password_needs_confirmation` (stdin "n" → nothing changed), `devices_list_and_revoke`, `token_create_prints_once_and_syncs_with_prio_token`, `token_name_is_validated`, `key_show_needs_the_flag`, `key_rotate_end_to_end` (CLI A rotates; CLI B `prio sync` → "This account's encryption key was replaced…"; B `prio login` with the new words → syncs), `key_rotate_abort`, `taskwarrior_on_prints_settings_without_the_key`, `account_delete_keeps_local_tasks`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement; update the README's CLI section. **Step 4:** PASS, plus clippy and fmt. **Step 5:** Commit `feat(cli): pairing, account, devices, tokens, password, Taskwarrior, key show/rotate, delete`.

### Task 10: Web and Android harnesses on prio-server

**Files:** Modify `apps/web/e2e/fixtures.ts`, `apps/web/e2e/server.spec.ts`, `apps/web/e2e/engine.spec.ts` and `onboarding.spec.ts` (only if they name the stock server), `.github/workflows/ci.yml` (web job), `apps/mobile/tool/e2e.sh` (comments and the second server only).

**Interfaces:**
- `fixtures.ts`:
  - `spawnSyncServer(port)` becomes `spawnPrioServer(port)`. It runs `PRIO_SERVER_BIN`, else `target/debug/prio-server[.exe]`, with `LISTEN`, a temp `DATA_DIR`, `WEB_URL=http://web.test` and `ALLOW_ANY_CLIENT=true`. The web app is still on bare keys until plan 3, which moves these suites to accounts. There's no `PREFIX`, so the URL the app stores is unchanged.
  - The worker fixture:
    - if `PRIO_SYNC_TARGET` is set, `GET <target>/` must answer `Prio server v…`; otherwise it throws `PRIO_SYNC_TARGET (<url>) isn't a reachable prio-server`, and it never spawns anything in that case;
    - unset, it spawns its own prio-server, and throws when the binary is missing ("build it: cargo build -p prio-server").

  No stock server is ever started.
- CI web job: replace the taskchampion-sync-server steps with `cargo build -p prio-server`.
- `tool/e2e.sh` keeps using the CLI's hidden `key-generate`/`key-set`. Its second server (scenario at line ~421) starts `target/debug/prio-server` with `ALLOW_ANY_CLIENT=true` instead of the stock binary. Its header says the main server must be a prio-server with `ALLOW_ANY_CLIENT=true` (plan 4 moves it to accounts).

- [ ] **Step 1:** Make the fixture changes. Then check that the fixture refuses: `PRIO_SYNC_TARGET=http://127.0.0.1:9 npx playwright test e2e/engine.spec.ts --project=chromium` must fail with that message.
- [ ] **Step 2:** `npm run e2e -- --project=chromium` (from `apps/web`, with the wasm env from the handoff): PASS. Note any failures and compare them with `main` before calling them flakes.
- [ ] **Step 3:** Commit `test(web,android): harnesses start prio-server, never a stock server`.

### Task 11: New app icons (owner request, 2026-12-10)

**Sources** (in the owner's Downloads; copy them into the repo under `docs/brand/`, dropping the `<metadata>` C2PA block from the SVGs):
- `prio-icon.svg` / `prio-icon-1024.png`: dark rounded tile `#1E1533`, mark in `#A78BFA` and white at 55% opacity;
- `prio-icon-square-1024.png`: the same, unrounded;
- `prio-mark.svg`: the mark alone on 36×36, accent `#7C3AED` and `#17171C` at 40%.

**Files:**
- Create: `docs/brand/` (the four sources plus `README.md`, which says which file is used where), `tool/icons/render_icons.py`. The script draws the mark from the SVG's geometry with Pillow at 4× and downsamples. Geometry, in mark units: circles r=3 at (8,9), (8,18), (8,27); round-capped strokes width 3 from x=15 to 31, 27 and 23 at y=9, 18, 27.
- Android:
  - `res/values/ic_launcher_background.xml` → `#1E1533`;
  - `mipmap-*/ic_launcher_foreground.webp` is the mark (light colours) centred in the adaptive icon's 66 dp safe zone, on transparent; sizes 108 dp × density: 108, 162, 216, 324, 432 px;
  - `mipmap-*/ic_launcher.webp` is the rounded icon at 48 dp × density (48, 72, 96, 144, 192 px).
- Web:
  - `public/icon-192.png`, `icon-512.png` and `favicon.ico` (16, 32, 48) from the rounded icon;
  - `apple-touch-icon.png` (180) from the square one;
  - add `public/icon.svg` (the cleaned rounded SVG) and `<link rel="icon" type="image/svg+xml" href="/icon.svg">` in `index.html`.
- Web `TopBar.tsx` `Logo()`: the mark's geometry. The accent is `currentColor` (the box is `primary.main`); the other two rows are `text.primary` at 40% opacity, so it follows the theme.
- iOS (`AppIcon.appiconset`): regenerate the existing sizes from the square icon. iOS is deferred, but the files are there and cheap to keep consistent.

- [ ] **Step 1:** Write and run the script. Look at every output at 100% and on the emulator launcher. Check the round, squircle and square launcher masks with the emulator's icon-shape setting if it has one, else by eye on the default mask.
- [ ] **Step 2:** `npm test` (web unit tests, including any icon or manifest tests) and `flutter test test/manifest_test.dart` (in `apps/mobile`): PASS.
- [ ] **Step 3:** Commit `feat(brand): new Prio icon and mark on Android, web and iOS`.

### Task 12: Small follow-ups

From the handoff's deferred list. Only those in core and the CLI, plus anything that came up during this plan (record each in `.superpowers/sdd/<this plan>/progress.md` as it comes up). Each gets a test first, unless it's a lint.
- `ServerUrl::parse` refuses `?` and `#` (`invalid server URL: no query or fragment`). Update the existing test that accepts `http://h/x?y#z`.
- `check_moved` and `check_moved_session` return `Ok(None)`, not `Err`, when the old base is unreachable. The CLI already treats an error as "couldn't ask"; keep that behaviour, and test that `prio sync` offline doesn't mark the check done.
- `prio server --json` prints one JSON document.
- A corrupt `server.url` is reported (`the server setting is unreadable: run prio server <url>`), not silently refilled from the key.
- `engine.rs` tests remove their `prio-join-*` temp dirs (`tempfile::TempDir`).
- wasm clippy `collapsible_if` (`cargo clippy -p prio-core --target wasm32-unknown-unknown --no-default-features --features web -- -D warnings`).
- From plan 1's client notes: the CLI validates device and token names (done in Tasks 8 and 9), shows what `pair` means (Task 9), offers abort on `423` (Task 8), and maps a revoked rotation session's `401` to signed out (Task 3). Check each off.

Web and Android minors stay deferred to plans 3 and 4, which rewrite those screens.

- [ ] **Step 1:** Tests, then fixes, one commit per item: `fix(core): …` / `fix(cli): …` / `chore(core): …`.

### Task 13: Wrap-up: full checks, end-to-end on real apps, PR

- [ ] **Step 1: Automated:** `cargo build -p prio-server && cargo test --workspace`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo fmt --check`; the wasm clippy; `npm run typecheck`, `npm test` and `npm run e2e` (all browsers) in `apps/web`; `flutter test` in `apps/mobile`. All PASS, or the failures are written down with evidence.
- [ ] **Step 2: Server in WSL:**
  - `wsl -e docker build -f deploy/server/Dockerfile -t prio-server:plan2 .`;
  - run it with `-e ALLOW_ANY_CLIENT=true -e SIGNUP=open -e WEB_URL=http://localhost:5173 -p 8080:8080` on a throwaway volume;
  - keep `wsl -e sleep 3600` running;
  - check that the Windows host and the emulator (`10.0.2.2:8080`) reach it.
- [ ] **Step 3: Web in Chrome (Claude in Chrome, a new tab).** Run the web dev server against it.
  - Regression pass: create, edit, complete, delete, lists, sync with the CLI via a bare key (the web is still on bare keys).
  - Check the new favicon and top-bar mark in light and dark themes.
  - The CLI on a session and the web on the plain route share one Taskwarrior-on account: edits flow both ways.
- [ ] **Step 4: Android emulator** (`Medium_Phone_API_36.0`):
  - `apps/mobile/tool/e2e.sh` against the WSL server: all scenarios pass;
  - by hand: the new launcher icon, join with a key, sync with the CLI.
  - Watch for ANRs and CPU hangs; force-stop or reboot rather than waiting.
- [ ] **Step 5:** Update `docs/superpowers/handoff-next.md`:
  - plan 2 done, plan 3 next;
  - the hidden legacy CLI commands and `ALLOW_ANY_CLIENT` in the web and Android harnesses, which plans 3 and 4 remove;
  - Taskwarrior format-2 evidence;
  - the deferred items left.
- [ ] **Step 6:** Commit; push `feat/accounts-core` to `public`; open the PR (attribution line at the end); wait for CI.
