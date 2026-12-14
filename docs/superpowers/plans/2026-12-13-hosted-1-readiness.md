# Hosted service, plan 1: readiness — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make prio-server safe to open to public signup, stop a device's tasks from silently landing in a different account, and ship third-party license notices, before billing (plans 2–3) is built.

**Architecture:** Server changes stay inside `crates/prio-server` (a schema step to version 4, semaphores in the hashing helpers and the sync write path, IPv6 /64 rate-limit keys, sweeper cleanup, per-client write locks with a purge retry table). The account gets a stable `uid`, exposed by the account API and `prio-core`, which each client (CLI, web worker, Android) stores and compares at sign-in. License notices are generated at build time and committed, with a CI check that they're current.

**Tech Stack:** Rust (axum 0.8, tokio, rusqlite), prio-core/wasm/bridge, React + MUI (web), Flutter (Android), GitHub Actions.

**Spec:** [`docs/superpowers/specs/2026-12-13-hosted-billing-design.md`](../specs/2026-12-13-hosted-billing-design.md) → "Plan 1: readiness (T1)" and "Owner decisions". Read both.

## Global Constraints

- Work in the worktree `C:\Users\<you>\Code\worktrees\prio-hosted`, branch `feat/hosted-billing`. Never touch `C:\Users\<you>\Code\Prio-Client`.
- Commits are signed. If signing fails, retry once, then `git -c commit.gpgsign=false commit ...` (owner's standing permission; never change git config, never `--no-verify`). Never push.
- New dependencies allowed in this plan: **`cargo-about`** (a cargo tool, not a crate dependency) and **`rollup-plugin-license`** (web devDependency). Nothing else.
- No personal details in commits or files: use placeholders (`<email>`, `<you>`, `example.com`).
- Tests touch only throwaway data: temp dirs, local servers, fakes.
- While working, run only the focused tests for the task. The full suites run once, in Task 11.
- Schema version 4 is one-way: a 0.5 server refuses a version-4 database (existing `version > SCHEMA_VERSION` check). Say so in the docs and the release notes.
- `me`, `login`, `signup` and `pair/redeem` replies gain `"uid"`; every other field is unchanged (0.4/0.5 clients must keep parsing them).
- Copy, exactly:
  - Cross-account question title: **"This device has tasks from another account"**
  - Body: **"The tasks on this device last synced with {other}. What should happen to them before you sign in to {email}?"** (`{other}` is the stored email of the previous account, or "another account" if none is stored.)
  - Choices: **"Add them to {email}"** / **"Remove them from this device"** / **"Cancel"**
  - About section links: **"Source code"** (→ `https://github.com/ROODAY/prio`), **"Open-source licenses"**.

## Review Focus

1. A **decoy** login/signup (address taken, confirmation on) must answer a random `uid` each time, never the real account's: a stable or real uid would leak that the address exists.
2. A **0.5 server** sends no `uid`: clients must parse its replies (`uid: Option<Uuid>`), and the cross-account check falls back to `lastClientId`, never prompting on a missing uid alone.
3. A **key replacement** within one account changes the client id but not the uid: signing in again after it must not show the cross-account question.
4. A sync write **without `Content-Length`** (chunked) must take the full memory budget's worth of permits (or be refused), never bypass the bound.
5. **IPv4-mapped IPv6** peers (`::ffff:192.0.2.1`) are keyed as their IPv4 address, not as a /64.

Each line's test is in the owning task (1, 1, 6–8, 2, 3).

---

### Task 1: Schema version 4, the account uid, and the 0.5 review leftovers

**Files:**
- Modify: `crates/prio-server/src/accounts/db.rs` (add `SCHEMA_V4`, bump `SCHEMA_VERSION` to 4, `Account.uid`, the upgrade step)
- Modify: `crates/prio-server/src/accounts/api.rs` (`uid` in `me`, `login`, `signup`, `pair/redeem`; decoy answers; document the `KEY_FORMAT` re-export)
- Modify: `crates/prio-server/src/accounts/rotation.rs` (wrap the long doc line)
- Modify: `crates/prio-core/src/account.rs` (`SignedIn.uid`, `Me.uid`: `Option<Uuid>`, `#[serde(default)]`), and whatever exports these types to TypeScript (follow the existing export for `SignedIn`/`Me`)
- Test: in-file tests of `db.rs`, `api.rs`'s integration tests (`crates/prio-server/tests/`), `account.rs`

**Interfaces:**
- Produces: `SCHEMA_V4` = `ALTER TABLE accounts ADD COLUMN uid TEXT` + fill every row with a fresh random UUID + `CREATE UNIQUE INDEX accounts_uid ON accounts (uid)` + `DROP INDEX sessions_decoy` + `CREATE TABLE pending_purges (client_id TEXT PRIMARY KEY, reason TEXT NOT NULL, created_ms INTEGER NOT NULL)` (used by Task 5). New accounts get a random `uid` at creation.
- Produces: JSON `"uid": "<uuid>"` in `me`, `login`, `signup`, `pair/redeem` replies. `prio_core::account::{SignedIn, Me}` gain `pub uid: Option<Uuid>`.

- [ ] **Step 1: Write the failing tests**
  - `db.rs`: `upgrade_from_3_gives_every_account_a_distinct_uid` (open a version-3 database with two accounts, as the existing upgrade tests build one; after `init`, version is 4, both uids are set and differ, `sessions_decoy` is gone, `pending_purges` exists); `new_accounts_get_a_uid`.
  - server integration: `me_and_login_answer_the_accounts_uid` (same uid from `signup`, `login`, `me`, `pair/redeem`; it survives a key rotation's commit while `client_id` changes); `decoy_signups_answer_a_random_uid` (two decoy signups for one taken address answer two different uids, neither equal to the real account's).
  - `account.rs`: `me_without_uid_parses` (a 0.5 `me` body with no `uid` parses to `uid: None`).
- [ ] **Step 2: Run them; they fail** — `cargo test -p prio-server uid` and `cargo test -p prio-core me_without_uid` fail (no column / no field).
- [ ] **Step 3: Implement** the schema step (in the existing upgrade sequence, inside its transaction), `Account.uid`, the replies, and the core fields. A decoy's uid is `Uuid::new_v4()` per answer, not stored. Add a doc line to the `KEY_FORMAT` re-export; wrap `rotation.rs`'s long doc line.
- [ ] **Step 4: Run them; they pass**, plus `cargo test -p prio-server --lib db` and `cargo clippy -p prio-server -p prio-core -- -D warnings`.
- [ ] **Step 5: Commit** — `feat(server): schema 4 gives each account a stable uid`

### Task 2: Bounded memory for hashing and sync writes

**Files:**
- Modify: `crates/prio-server/src/config.rs` (`Limits.hash_concurrency`, `Limits.sync_write_budget_mib`, env `HASH_CONCURRENCY`, `SYNC_WRITE_BUDGET_MIB`)
- Modify: `crates/prio-server/src/lib.rs` (`AppState.hash_permits: tokio::sync::Semaphore`, `AppState.write_budget: tokio::sync::Semaphore`)
- Modify: `crates/prio-server/src/accounts/api.rs` (`hash`, `verify` take a permit)
- Modify: `crates/prio-server/src/sync/api.rs` (`add_version`, `add_snapshot` take budget permits before `read_body`)
- Modify: `deploy/server/README.md`, `docs/self-hosting.md` (the two settings)
- Test: `crates/prio-server/tests/` (new `limits.rs` or the existing file that tests rate limits)

**Interfaces:**
- Produces: `HASH_CONCURRENCY` (default `std::thread::available_parallelism()`, at least 2); `SYNC_WRITE_BUDGET_MIB` (default 256). A write takes `max(1, ceil(content_length / 1 MiB))` permits, capped at the budget; no `Content-Length` takes the whole budget. Waiting longer than 5 s for permits answers `503` with `Retry-After: 5` and `{"error": "busy"}` (account API) or the same status and header with the sync API's plain-text error style.

- [ ] **Step 1: Write the failing tests:** `hashing_waits_for_a_permit_then_answers_503` (with `HASH_CONCURRENCY=1` and a test hook or a slow Argon2 cost, a second concurrent login waits; with the permit held past 5 s by a test-only guard it gets `503` + `Retry-After: 5`); `sync_writes_share_the_memory_budget` (budget 2 MiB: a 3 MiB `add-version` body is capped at the budget and still accepted alone; two concurrent 2 MiB writes run one after the other); `a_chunked_write_takes_the_whole_budget` (Review Focus 4).
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement** with `Semaphore::acquire_many` under `tokio::time::timeout(Duration::from_secs(5), …)`. Make the 5 s wait a `Limits` field (`permit_wait`) so tests can shorten it; keep it out of the env settings.
- [ ] **Step 4: Run them; they pass**, plus the existing `cargo test -p prio-server` account and sync API tests.
- [ ] **Step 5: Commit** — `feat(server): bound memory for password hashing and sync writes`

### Task 3: IPv6 rate-limit keys per /64

**Files:**
- Modify: `crates/prio-server/src/accounts/api.rs` (`client_ip`)
- Test: its in-file test module (next to `client_ip_is_the_peer_unless_forwarding_is_trusted`)

**Interfaces:**
- Produces: `client_ip` returns an IPv4 address as today, an IPv6 address as its /64 prefix in the form `2001:db8:1:2::/64`, and an IPv4-mapped IPv6 address as the IPv4 address.

- [ ] **Step 1: Write the failing tests:** `ipv6_peers_share_a_key_per_64` (`2001:db8:1:2::1` and `2001:db8:1:2:ffff::9` give `2001:db8:1:2::/64`; `2001:db8:1:3::1` differs), for both the socket peer and a trusted `X-Forwarded-For`; `ipv4_mapped_peers_are_keyed_as_ipv4` (Review Focus 5: `::ffff:192.0.2.1` → `192.0.2.1`).
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement** by parsing to `IpAddr`, `to_ipv4_mapped()`, and masking the low 64 bits.
- [ ] **Step 4: Run them; they pass.**
- [ ] **Step 5: Commit** — `feat(server): rate-limit IPv6 clients per /64`

### Task 4: The sweeper removes dead rows; no address in SMTP failure logs

**Files:**
- Modify: `crates/prio-server/src/accounts/db.rs` (`Db::delete_dead_rows(now_ms: i64, keep_used_ms: i64) -> Result<DeadRows, DbError>`)
- Modify: `crates/prio-server/src/lib.rs` (`sweep` calls it and logs counts; `send_mail` redacts the recipient)
- Test: `db.rs` in-file tests; `lib.rs`'s sweep tests (or `crates/prio-server/tests/` where `sweep` is tested today)

**Interfaces:**
- Produces: `DeadRows { sessions: usize, invites: usize, email_tokens: usize, grants: usize }`. Deleted: sessions with `expires_ms < now` (kind `token` or `device`; their registrations go by `ON DELETE CASCADE`); invites, email tokens and pairing grants that expired, or were used more than `keep_used_ms` ago (7 days). Registrations whose session no longer exists are already cascaded; add a test that pins it.
- Produces: a failed send logs `warn!(error = %redacted, subject, "sending email failed")` where `redacted` is the error's text with every occurrence of the recipient address (case-insensitive) replaced by `<recipient>`.

- [ ] **Step 1: Write the failing tests:** `sweep_deletes_expired_tokens_and_used_links` (an expired token with a registration, a live token, an invite used 8 days ago, one used 1 day ago, an expired email token, an expired grant: after the sweep only the live token and the 1-day-old invite remain, and the expired token's registration is gone); `mail_failure_logs_never_include_the_address` (a fake mailer whose error text contains `Ana@Example.com`; the captured log line contains `<recipient>` and not the address — use the tracing capture the tests already use, or a `tracing_subscriber` test writer).
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement.** The redaction is a small pure function `redact_recipient(text: &str, to: &str) -> String` in `lib.rs` with its own unit test.
- [ ] **Step 4: Run them; they pass.**
- [ ] **Step 5: Commit** — `feat(server): sweep expired sessions and used links; keep addresses out of mail logs`

### Task 5: Per-client write locks and retried purges

**Files:**
- Create: `crates/prio-server/src/locks.rs` (`ClientLocks`)
- Modify: `crates/prio-server/src/lib.rs` (`AppState.sync_writes` becomes `ClientLocks`; `sweep` retries `pending_purges`)
- Modify: `crates/prio-server/src/sync/api.rs`, `src/gate.rs`, `src/accounts/api.rs`, `src/accounts/rotation.rs`, `src/admin.rs` (every `sync_writes.read()` / `.write()` use)
- Modify: `crates/prio-server/src/accounts/db.rs` (`add_pending_purge`, `pending_purges`, `remove_pending_purge`)
- Test: `locks.rs` unit tests; integration tests for purge retry

**Interfaces:**
- Consumes: the `pending_purges` table from Task 1.
- Produces: `ClientLocks::write_for(&self, client: Uuid) -> OwnedRwLockReadGuard` (a sync write: shared on its client id) and `ClientLocks::exclusive(&self, clients: &[Uuid]) -> Vec<OwnedRwLockWriteGuard>` (rotation, purge, delete: exclusive on each id, taken in sorted order so two callers never deadlock). Entries are created on demand and dropped when no guard holds them (a `Mutex<HashMap<Uuid, Weak<RwLock<()>>>>` is enough).
- Produces: when a purge fails at account delete, rotation commit/abort, or the unconfirmed-account sweep, the client id goes into `pending_purges` (reason `delete` | `rotation` | `unconfirmed`) and the caller's answer is unchanged from today; each sweep retries every pending purge under `exclusive`, removing the row on success. `admin orphans` still lists what remains.

- [ ] **Step 1: Write the failing tests:** `writes_to_different_clients_run_during_a_purge` (hold `exclusive(&[a])`; a `write_for(b)` completes; a `write_for(a)` waits until the exclusive guard drops); `exclusive_on_two_ids_never_deadlocks` (two tasks taking `[a, b]` and `[b, a]` concurrently both finish, under a timeout); `a_failed_purge_is_retried_by_the_sweeper` (make the sync storage's purge fail once through the test fault the purge-failure path can use — add a test-only fault hook on `SyncStorage` if none exists; delete the account; its client id is in `pending_purges`; after the next sweep the data is gone and the row removed).
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement** and replace every `sync_writes` use. Keep the invariants the existing doc comments state (gate.rs `recheck_write`, rotation.rs header): the write's recheck still happens under its guard.
- [ ] **Step 4: Run them; they pass**, plus all of `cargo test -p prio-server`.
- [ ] **Step 5: Commit** — `feat(server): lock sync writes per client id; retry failed purges`

### Task 6: CLI — ask before adding tasks to a different account

**Files:**
- Modify: `crates/prio-cli/src/account_cmd.rs` (`login` and `join`; the stored account gains `uid` and `email`, wherever the CLI stores `account`/`lastClientId` today)
- Modify: `crates/prio-cli/src/main.rs` (flags on `login` and `join`: `--add-local-tasks` and `--remove-local-tasks`, mutually exclusive)
- Modify: `crates/prio-cli/README.md`
- Test: `crates/prio-cli/tests/` (the sync/login tests against a seeded prio-server)

**Interfaces:**
- Consumes: `SignedIn.uid`, `Me.uid` (Task 1).
- Produces: the rule, used verbatim by Tasks 7 and 8: **ask** when (a) the device has at least one local task or list, and (b) it stored a previous account (`lastUid`, or for a device upgraded from 0.5 with no `lastUid`, its `lastClientId`), and (c) the new account's `uid` differs from `lastUid` (or, without `lastUid`, its `client_id` differs from `lastClientId` **and** its uid is unknown or new). A device in local mode that never synced (no `lastUid`, no `lastClientId`) never asks. "Add" continues the existing sign-in path unchanged; "Remove" clears the replica (`Engine::clear`) and then continues; "Cancel" signs out the new session (as cancel does today) and changes nothing. After a successful sign-in, store `lastUid` and the account's email.

- [ ] **Step 1: Write the failing tests:** `login_to_another_account_asks_before_adding_tasks` (sign in to A, add a task, log out keeping data, log in to empty account B with no flag and no TTY: refused with an error naming both flags, B's server still empty); `add_local_tasks_flag_uploads_them` (B gets the task); `remove_local_tasks_flag_clears_then_signs_in` (B empty, device empty); `same_account_after_key_rotation_does_not_ask` (Review Focus 3: rotate A's key on a second device, log in again on the first: no question); `local_only_device_never_asks` (Review Focus: never-synced device with a task logs in to B: uploaded as today, no prompt); `missing_uid_from_an_old_server_falls_back` (Review Focus 2: a seeded `me` without `uid` — use the test server's switch or a fake — asks only when `client_id` differs from `lastClientId`).
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement** with the TTY prompt using the Global Constraints' copy (choices numbered 1–3; default Cancel).
- [ ] **Step 4: Run them; they pass.**
- [ ] **Step 5: Commit** — `feat(cli): ask before adding a device's tasks to a different account`

### Task 7: Web — the cross-account step

**Files:**
- Modify: `apps/web/src/engine/signin.ts` (a step `other_account` checked first in `mode(p)`; settings keys `lastUid`, `lastEmail`)
- Modify: `apps/web/src/engine/rpc.ts` (the step type and `signInContinue` choices `add_local` / `remove_local`)
- Modify: `apps/web/src/account/SignInFlow.tsx` (an `OtherAccountStep` dialog, modelled on `QuestionStep`)
- Test: `apps/web/src/engine/signin.test.ts` (Vitest, injected deps), `apps/web/e2e/onboarding.spec.ts` (one scenario)

**Interfaces:**
- Consumes: the rule from Task 6; `SignedIn.uid` via the wasm types (Task 1).
- Produces: `SignInStep` variant `{ step: "other_account"; other: string | null }`; `signInContinue` accepts `choice: "add_local" | "remove_local"` at that step (Cancel is the existing back/cancel).

- [ ] **Step 1: Write the failing tests** (Vitest): `asks_when_local_tasks_last_synced_another_account`, `add_local_continues_the_usual_path`, `remove_local_clears_before_joining` (asserts the injected `clear` ran before `join`), `no_question_after_a_key_replacement` (same uid, new client id), `no_question_for_a_never_synced_device`, `missing_uid_falls_back_to_last_client_id`. E2E: `signing in to a second account asks about this device's tasks` (account A with a task, sign out keeping data, sign in to B: the dialog shows the copy; Remove leaves B empty).
- [ ] **Step 2: Run them; they fail** — `npm test -- signin` in `apps/web`.
- [ ] **Step 3: Implement.** "Remove" uses the worker's existing clear (the one sign-out-with-removal uses).
- [ ] **Step 4: Run them; they pass**, and the one e2e: `npx playwright test onboarding.spec.ts -g "second account" --project=chromium`.
- [ ] **Step 5: Commit** — `feat(web): ask before adding this device's tasks to a different account`

### Task 8: Android — the cross-account step

**Files:**
- Modify: `apps/mobile/lib/src/account/signin.dart` (the same step, ported from Task 7)
- Modify: the account prefs (where `lastClientId` lives) for `lastUid`, `lastEmail`
- Modify: the sign-in UI that renders the join question (find it from `signin.dart`'s question step) for the new dialog
- Modify: `apps/mobile/rust` bridge if `SignedIn`/`Me` cross it as structs (add `uid`)
- Test: `apps/mobile/test/` (the existing `signin` unit tests with fakes; one widget test for the dialog)

**Interfaces:**
- Consumes: the rule from Task 6; the step shape and choices from Task 7 (`otherAccount`, `addLocal`, `removeLocal` in Dart naming).

- [ ] **Step 1: Write the failing tests:** the six Vitest cases of Task 7, ported to the Dart state machine's tests; `other_account_dialog_shows_the_copy` (widget test: title, body with both emails, three buttons).
- [ ] **Step 2: Run them; they fail** — `flutter test test/<signin test file>`.
- [ ] **Step 3: Implement.** Regenerate the bridge bindings with the project's existing codegen command if a bridge type changed.
- [ ] **Step 4: Run them; they pass.**
- [ ] **Step 5: Commit** — `feat(mobile): ask before adding this device's tasks to a different account`

### Task 9: License notices and the About section

**Files:**
- Create: `about.toml` (cargo-about config, accepted licenses), `tool/licenses/rust.hbs` (template), `tool/licenses/generate.sh` (regenerates every notice file)
- Create (generated, committed): `apps/web/public/licenses-rust.txt`, `apps/mobile/assets/licenses-rust.txt`
- Modify: `apps/web/package.json` (devDependency `rollup-plugin-license`), `apps/web/vite.config.ts` (writes `licenses-npm.txt` into the build output)
- Modify: `apps/web/src/settings/SettingsDialog.tsx` (an "About" `Section`: version, **Source code**, **Open-source licenses** linking the two text files)
- Modify: `apps/mobile/lib/main.dart` (register `licenses-rust.txt` with `LicenseRegistry.addLicense`), `apps/mobile/pubspec.yaml` (the asset), `apps/mobile/lib/src/ui/settings/settings_screen.dart` (an About section: version, **Source code** opening the browser via `url_launcher`, **Open-source licenses** → `showLicensePage`)
- Modify: `apps/mobile/pubspec.yaml` (dependency `url_launcher`, approved for plan 3; add it here since About needs it)
- Modify: `deploy/server/Dockerfile`, `deploy/web/Dockerfile` (label `org.opencontainers.image.source=https://github.com/ROODAY/prio`), `README.md` ("Licenses": the notices, `mobile_scanner`'s ML Kit, and links to the base images' upstream sources)
- Modify: `.github/workflows/ci.yml` (a step in the `core` job: install `cargo-about` at a pinned version, run `tool/licenses/generate.sh`, `git diff --exit-code`)
- Test: a web Vitest/RTL test for the About links; a Flutter widget test for the About tiles

**Interfaces:**
- Produces: `tool/licenses/generate.sh` (bash, runs in Git Bash and CI), idempotent.

- [ ] **Step 1: Write the failing tests:** web `about_section_links_source_and_licenses` (hrefs `https://github.com/ROODAY/prio` and `/licenses-npm.txt`, `/licenses-rust.txt`); Flutter `about_tiles_show_version_source_and_licenses`.
- [ ] **Step 2: Run them; they fail.**
- [ ] **Step 3: Implement.** Accept only the licenses the workspace's crates actually use (run `cargo about generate` once and list what it reports; if a crate's license isn't permissive or weak-copyleft, stop and report it rather than accepting it).
- [ ] **Step 4: Run them; they pass**, and `bash tool/licenses/generate.sh && git diff --exit-code` is clean; `npm run build` in `apps/web` produces `dist/licenses-npm.txt`.
- [ ] **Step 5: Commit** — `feat: third-party license notices and an About section`

### Task 10: CI timeout, docs and handoff

**Files:**
- Modify: `apps/mobile/tool/ci_emulator_group.sh` (`integration`: `run 900` → `run 1500`), `.github/workflows/ci.yml` (the timing comment: integration 25 min)
- Modify: `docs/self-hosting.md` ("Upgrading from 0.5": schema 4 is one-way, back up first; the two new limits), `deploy/server/README.md`, `docs/testing/manual-regression.md` (a cross-account check per client, the About section)
- Modify: `docs/superpowers/handoff-next.md` (plan 1's state; what's next: plan 2)
- Modify: versions: `crates/prio-server/Cargo.toml` and `crates/prio-cli/Cargo.toml` → `0.6.0`, `apps/mobile/pubspec.yaml` → `0.6.0+5`, `deploy/docker-compose.yml` images → `0.6.0`

- [ ] **Step 1: Make the edits.**
- [ ] **Step 2: Check:** `bash -n apps/mobile/tool/ci_emulator_group.sh`; `cargo build -p prio-server -p prio-cli`; the docs' links resolve (`grep` the anchors).
- [ ] **Step 3: Commit** — `docs: plan 1 of the hosted service; 0.6.0`

### Task 11: Full suites, manual pass, PR (the controller's)

- [ ] **Step 1:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (native and wasm), `cargo test --workspace`; `apps/web`: typecheck, lint, `npm test`, Playwright all browsers; `apps/mobile`: `flutter analyze`, `flutter test`.
- [ ] **Step 2:** Manual pass on throwaway accounts with a local prio-server: Chrome (the cross-account dialog with Add and Remove, the About links, a sign-in after a key replacement asking nothing), the emulator (the same, plus Open-source licenses and Source code), the CLI (the prompt and both flags). Record it in the PR.
- [ ] **Step 3:** Open the PR to `public` (only once every commit is signed; if any are unsigned, stop and report the base and the re-sign command), with release notes for 0.6.0 (schema 4 one-way; `uid` in replies; the two settings; the cross-account question).
