# Accounts 5: deployment, migration and removing the legacy paths: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship accounts as release 0.4.0. That means: a self-host compose file on prio-server, docs, the legacy 0.3.x paths removed, a migration rehearsed end to end on throwaway data, and the owner's compose PR ready to merge.

**Architecture:** There is one PR (`feat/accounts-deploy`) and one release. The deployment files and docs come first. Then a signed tag, `migrate-from-0.3`, marks the last commit that still reads `prio1:` keys. After that the legacy paths go, clients first, then core, then server. The owner migrates by running a CLI built from that tag. It signs in with the CLI's existing `prio1:` key, and `prio pair` then sets up the web app and the Pixel on the released 0.4.0 builds. *(Owner, 2026-12-12: one release; migrate from a pre-removal build.)*

**Tech Stack:** Docker Compose and Caddy 2, Rust (prio-core, prio-cli, prio-server, prio-wasm, the Android bridge), TypeScript/React (web), Flutter/Dart (Android).

**Spec:** [`docs/superpowers/specs/2026-12-10-accounts-design.md`](../specs/2026-12-10-accounts-design.md) (sections "Migration of the owner's devices" and "Deployment"). Context: [`handoff-next.md`](../handoff-next.md) → D, "Left for plan 5" and "Deferred from plan 4". Plan 1's "The five plans" defines this plan's scope.

## Global Constraints

- Worktree `C:\Users\<you>\Code\worktrees\prio-accounts-deploy`, branch `feat/accounts-deploy` from `public/main` (2daf8cb). Never edit `Prio-Client`. Never use Agent `isolation: "worktree"`.
- Never touch the owner's real server, sync data, CLI data dir (`%APPDATA%\prio-cli`), web profile or Pixel. Use throwaway keys, accounts, temp dirs, WSL Docker and the emulator only. Never print, ask for or type the owner's sync key.
- Docker runs only as `wsl -e docker …`. Keep `wsl -e sleep 3600` running in the background during container work.
- Commits are signed (see the fallback in the owner's global instructions). Push only to `public`. In `apps/mobile`, run `bash tool/codegen.sh` before pushing.
- No new dependencies.
- **Key format 1 stays.** The owner's migrated account is `key_format = 1` (the 32 raw bytes). `KeyFormat::Legacy` and every format-1 code path keep working. Only the `prio1:` *text form* of a key goes, along with what reads it.
- **What "legacy paths" means here** (owner, 2026-12-12; remove all of them): the `prio1:` key text (`SyncKey::encode/decode/generate` and `SyncConfig::new`), `parse_key`'s `legacy_client_id`, `PairCode::LegacyJoin` (`prio://join`), the CLI's hidden `key-generate`/`key-set`/`key-info`, its `sync.key` file, `--key`/`PRIO_SYNC_KEY` and `SyncMode::Plain`, the web's `syncKey` setting and legacy-link `password` step, Android's `LegacyKeySecret`/`hasLegacyKey`/`legacyKeyChecked`/`legacyKeyServer`, `tool/e2e.sh`'s `migration_from_0_3`, `apps/web/e2e/migration.spec.ts`, and `ALLOW_ANY_CLIENT` everywhere (server config, gate, harnesses, CI, docs). The server's plain route stays: it is Taskwarrior's.
- **Two prefix checks stay, for errors only.** A pasted `prio1:…` key gets `InvalidInput("Keys from Prio 0.3 can't be used. Enter the 24 words, or set this device up with a code from a signed-in device.")`. A pasted `prio://join…` link gets `InvalidInput("Links from Prio 0.3 can't be used. Get a new setup code from a signed-in device.")`. Every client shows the core's message.
- **The stale 0.3.x secret goes with "remove this device's data".** Sign-out with data removal (CLI `logout --remove-data`, the web's clear, Android `SecretStore.deleteAll`) also deletes the old slot by name: the CLI's `sync.key`, the web's `syncKey` setting, Android's `prioKey` secure-storage key. One named constant per client, with a comment saying it's cleanup only. Nothing reads these slots.
- Release version `0.4.0`: `apps/mobile/pubspec.yaml` `0.4.0+3`, and `version = "0.4.0"` in `crates/prio-server/Cargo.toml` and `crates/prio-cli/Cargo.toml` (this fixes `info`'s and the index page's `0.0.0`).
- Copy follows the repo's existing voice: short, plain sentences, no em dashes in UI strings.
- Testing cadence: during each task, run only the tests named in it. The full suites and the manual pass come in Task 11.

## Review Focus

1. **An existing sync volume owned by the stock image's user.** The stock image's entrypoint chowns its data to its own uid (1092 in the owner's compose comments; Task 7 confirms it). prio-server runs as `nonroot` (65532). Expected: the documented upgrade opens and *writes* the old data. prio-server runs as `nonroot` unless `user:` says otherwise. The owner's bind mount runs as `user: 1000:1000`, the convention of their compose repo, after a one-time `sudo chown -R 1000:1000` of the host dir. The generic named volume gets a one-time `chown` to 65532. Task 7 rehearses both, and also what happens if the chown was skipped: the error has to be clear, not silent data loss.
2. **A migrated format-1 account on post-removal clients.** A web app or phone set up with a `prio pair` code from the migrated CLI decrypts and syncs the existing tasks, with no format-2 assumption anywhere. Pinned by the core test `format1_account_pairs_and_syncs` (Task 5) and by the rehearsal (Task 7).
3. **An upgraded 0.3.x device with local tasks, a stale legacy secret and no account.** It opens to Welcome: no crash, no "signed out" loop, and its local tasks are kept. Pairing it to the same account gives no duplicates and loses nothing. Pinned by the web unit test `stale syncKey reads as welcome` (Task 3), the Dart test `stale prioKey reads as welcome` (Task 4), and the rehearsal.
4. **A pasted `prio1:` key or `prio://join` link** gets the clear message above in every client, not a checksum or "typo" error and not a crash. Pinned in the core (Task 5), plus a client test each (Tasks 3, 4) that shows the core's message unchanged.
5. **Auto-deploy with an unset variable.** `docker compose config` with only `PRIO_DOMAIN` set must succeed. A required value with no default fails the owner's whole host at 05:00. Pinned in Task 1 and in the compose PR's check (Task 8).

---

### Task 1: Compose and Caddyfile on prio-server

**Files:**
- Modify: `deploy/docker-compose.yml`, `deploy/Caddyfile`, `deploy/.env.example`

**Interfaces:**
- Produces: service `server` (image `ghcr.io/rooday/prio-server:0.4.0`) on volume `sync-data` mounted at `/data`; `.env` names `PRIO_DOMAIN` (required), `PRIO_SIGNUP` [`closed`], `PRIO_SMTP_URL`, `PRIO_SMTP_FROM` (optional, empty = off), `PRIO_REQUIRE_EMAIL_CONFIRMATION` [`true`]. Tasks 2, 7 and 8 use these names.

- [ ] **Step 1:** In `docker-compose.yml`, replace the `sync` service with `server`. Use image `ghcr.io/rooday/prio-server:0.4.0`, the volume `sync-data:/data` (same volume name, so an upgrade keeps its data), and these settings: `WEB_URL: https://${PRIO_DOMAIN}`, `SIGNUP: ${PRIO_SIGNUP:-closed}`, `SMTP_URL: ${PRIO_SMTP_URL:-}`, `SMTP_FROM: ${PRIO_SMTP_FROM:-}`, `REQUIRE_EMAIL_CONFIRMATION: ${PRIO_REQUIRE_EMAIL_CONFIRMATION:-true}` and `TRUST_FORWARDED: "true"` (Caddy sets `X-Forwarded-For`). Add the healthcheck `["CMD", "/usr/local/bin/prio-server", "healthcheck"]`. Bump `web` to `ghcr.io/rooday/prio-web:0.4.0`. In caddy's `depends_on`, replace `sync` with `server`. Comments say what each setting does, in the file's existing style. Empty `SMTP_*` counts as unset: `config.rs:286` already treats blank values that way.
- [ ] **Step 2:** In the `Caddyfile`, change `handle_path /sync/*` to `reverse_proxy server:8080` (prefix stripped, so prio-server's `PREFIX` stays empty). Add a comment that Caddy writes no access log unless a `log` directive is added, and that a log would record `/sync/s/<token>/` paths (link `docs/self-hosting.md` → "Access logs").
- [ ] **Step 3:** In `.env.example`, remove `PRIO_CREATE_CLIENTS` and add the new names with one comment each.
- [ ] **Step 4: Verify the config resolves with only the domain set.** In a scratch dir, with `.env` containing just `PRIO_DOMAIN=localhost`: `wsl -e docker compose -f <worktree>/deploy/docker-compose.yml --env-file <scratch>/.env config`. Expected: exit 0 and no warnings about unset variables.
- [ ] **Step 5: Verify a real start.** Build `prio-server:test` (`wsl -e docker build -f deploy/server/Dockerfile -t prio-server:test .`). Add a scratch `compose.override.yml` that sets `server.image: prio-server:test` and `web.image: ghcr.io/rooday/prio-web:0.3.1`, the newest published web image. Then run `up -d` with `PRIO_DOMAIN=localhost`. Expected: `curl -ks https://localhost/sync/` prints `Prio server v…`, `curl -ks https://localhost/sync/account/api/info` returns JSON with `"signup":"closed"`, and `docker compose ps` shows `server` healthy. Afterwards, `down -v`.
- [ ] **Step 6: Commit** `feat(deploy): compose and Caddyfile run prio-server`.

### Task 2: Self-hosting docs, README and the server README

**Files:**
- Modify: `docs/self-hosting.md`, `README.md` (Self-host and web lines), `deploy/server/README.md` ("Moving from taskchampion-sync-server", `ALLOW_ANY_CLIENT` row stays until Task 6), `CONTRIBUTING.md` (only if it mentions the stock sync server or `key-*` commands)

**Interfaces:**
- Consumes: Task 1's `.env` names.
- Produces: the anchors `#access-logs` and `#upgrading-from-03` in `docs/self-hosting.md`. Task 8's PR body links them.

- [ ] **Step 1:** Rewrite `docs/self-hosting.md` for accounts. It covers: first start (compose plus `.env`); creating your account (`docker compose exec server prio-server admin create-user <email>`, then open the printed link); signup modes (`closed`/`invite`/`open`, `admin invite`); SMTP and email confirmation; the operator CLI table (link `deploy/server/README.md` for the full list); setting up devices (web: Create account or Sign in; phone and CLI: a setup code from Settings → Account and devices); **Access logs** (a reverse proxy's access log records `/sync/s/<token>/` paths, a token is as strong as a signed-in device, so keep access logs off or redact that segment; give a Caddy `log` + `format filter` example, with the field and filter names checked against the Caddy 2.11 docs before writing them); backups (the `sync-data` volume holds both databases); "Moving your server" (keep as is, but say the session token moves with the database); Taskwarrior (Settings → Account → Taskwarrior; a format-1 account rotates first); key rotation's known limit (it protects future data only, and the spec's rare-case miss in one sentence). Remove every `key-set`, **Create new key** and `PRIO_CREATE_CLIENTS` instruction.
- [ ] **Step 2:** Add **Upgrading from 0.3** (`#upgrading-from-03`). 0.4 apps can't read a 0.3 key, so one device signs in with a CLI built from the `migrate-from-0.3` tag, and the others are set up from it. Steps:
  1. Sync every device.
  2. Swap the `sync` service for `server` on the same volume, and run the chown one-liner (`docker run --rm -v prio_sync-data:/data alpine chown -R 65532:65532 /data`; Task 7 confirms the volume name and the uid).
  3. `admin create-user <email> --client-id <id> --allow-taskwarrior` (the id is the stock server's `CLIENT_ID` if you set one, or `admin orphans`, or `prio key-info` on the migration CLI).
  4. Set the password from the link.
  5. `cargo install --git https://github.com/ROODAY/prio --tag migrate-from-0.3 prio-cli --locked`, then `prio login` (it uses the stored 0.3 key).
  6. `prio pair` for each other device. Update the app first, then Set up with a code.
  7. `prio taskwarrior off`.
  8. Reinstall the 0.4.0 CLI.
- [ ] **Step 3:** In `README.md`, replace the web's **Create new key** lines with Create account / Sign in / Set up with a code, matching the Android line at `README.md:60`. In `deploy/server/README.md`, change "Moving from taskchampion-sync-server" to point at `docs/self-hosting.md#upgrading-from-03` and add the uid note.
- [ ] **Step 4: Verify** with `git grep -n -E "key-set|key-generate|Create new key|PRIO_CREATE_CLIENTS|CREATE_CLIENTS" -- README.md docs/self-hosting.md deploy CONTRIBUTING.md`. Expected: nothing, except the "Upgrading from 0.3" text if it names `key-info` (allowed there).
- [ ] **Step 5: Commit** `docs: self-hosting on accounts, upgrading from 0.3`.

### Task 2b: Mark the migration build

- [ ] **Step 1:** Check that the branch's tip still builds the CLI with the legacy login: `cargo build -p prio-cli`, then `cargo test -p prio-cli --test account legacy` (the existing tests that sign a `sync.key` device in). Expected: PASS.
- [ ] **Step 2:** Make a signed annotated tag: `git tag -s migrate-from-0.3 -m "Last commit whose CLI signs in with a Prio 0.3 key (docs/self-hosting.md#upgrading-from-03)"`. It doesn't match `v*.*.*`, so CI's release jobs ignore it. Push it with the branch at PR time (Task 11). Record the SHA in the progress file.

### Task 3: Web and prio-wasm drop the legacy paths

**Files:**
- Modify: `crates/prio-wasm/src/account.rs` (`parseKey`'s `legacy_client_id`/`legacy_server`, `parsePairCode`'s `join` kind), `crates/prio-wasm/tests/web.rs`, `apps/web/src/engine/{signin.ts,signin.test.ts,session.ts,session.test.ts,settings.ts,rpc.ts,core.ts}`, `apps/web/src/account/SignInFlow.tsx`, `apps/web/src/settings/SyncPanel.tsx`, `apps/web/e2e/fixtures.ts`
- Delete: `apps/web/e2e/migration.spec.ts`

**Interfaces:**
- Consumes: nothing new. The 0.3 messages come from the core in Task 5. The client only has to show an `invalid_input` from `parseKey`/`parsePairCode` as is, which its tests check with the injected fakes.
- Produces: `parseKey(text) → {key}`. `parsePairCode` returns only the `pair` kind. `SignInDeps` loses `legacyKeyServer`. `KeySource` loses `"legacy"`. The step `password` (legacy link) is gone.

- [ ] **Step 1: Write the failing tests** in `signin.test.ts`: `stale syncKey reads as welcome` (settings hold `syncKey` and local tasks, no `account`; `deviceModeOf` gives `welcome`, and the tasks are untouched), and `invalid_input from parseKey stays on the key step with its message` (a fake `parseKey` throws `invalid_input` with the Global Constraints text; the step stays `key` and shows exactly that text). In `session.test.ts`: `clear removes a stale syncKey`.
- [ ] **Step 2:** Run `npm test -- signin session` in `apps/web`. Expected: FAIL.
- [ ] **Step 3:** Remove the legacy paths listed in Files. `deviceModeOf` counts only an `account`. The clear path deletes `syncKey` by the named constant `STALE_03_KEY = "syncKey"` (comment: cleanup only). The sign-in machine loses rule 1's legacy link and the `legacy` key source. The SyncPanel's `legacy` branch goes. The fixture no longer seeds `prio1:` keys.
- [ ] **Step 4:** Run `npm test` (unit tests only) and `npx tsc --noEmit` in `apps/web`, and `wasm-pack test --node crates/prio-wasm` the way CONTRIBUTING runs it. Expected: PASS.
- [ ] **Step 5: Commit** `refactor(web)!: drop 0.3 keys and join links`.

### Task 4: Android and the bridge drop the legacy paths

**Files:**
- Modify: `apps/mobile/rust/src/api/{account.rs,types.rs}`, `apps/mobile/rust/tests/{account.rs,sync.rs}`, `apps/mobile/lib/src/state/{secret_store.dart,settings.dart}`, `apps/mobile/lib/src/account/{signin.dart,session_sync.dart}`, `apps/mobile/lib/src/core/engine.dart`, `apps/mobile/lib/main.dart`, `apps/mobile/lib/src/background/background.dart`, `apps/mobile/lib/src/ui/account/sign_in_flow.dart`, `apps/mobile/lib/src/ui/settings/settings_screen.dart`, tests under `apps/mobile/test/` that name them, `apps/mobile/integration_test/{sync_test.dart,rig.dart}`, `apps/mobile/tool/e2e.sh` (delete `migration_from_0_3`, the `ALLOW_ANY_CLIENT` header note and `PRIO_LEGACY_*` defines), `.github/workflows/ci.yml` (drop `migration_from_0_3` from the `accounts` group and the comment at line ~616)
- Delete: `apps/mobile/test/account/migration_test.dart`
- Regenerate: `bash tool/codegen.sh` (frb files)

**Interfaces:**
- Produces: `parse_key(key) → ParsedKeyDto { key }`. `PairCodeDto` has only `Pair`. `Engine.legacyKeyServer` is gone. `SecretStore` keeps `deleteAll()`, which also deletes `prioKey` by the constant `_stale03Key`.

- [ ] **Step 1: Write the failing tests:** `settings_test.dart` `stale prioKey reads as welcome` (a `prioKey` in the fake secure storage, no account; mode is `welcome`), `secret_store_test.dart` (or the existing store test) `deleteAll removes a stale prioKey`, `signin_test.dart` `invalid input from parseKey stays on the key step with its message` (the fake engine throws the Global Constraints text).
- [ ] **Step 2:** Run `flutter test test/state test/account`. Expected: FAIL.
- [ ] **Step 3:** Remove the legacy paths listed in Files, then run `bash tool/codegen.sh`.
- [ ] **Step 4:** Run `cargo test -p prio-mobile-bridge` (the package name in `apps/mobile/rust/Cargo.toml`; check it), `flutter analyze` and `flutter test`. Expected: PASS. Goldens are unchanged. If one changes, the change has to be explained.
- [ ] **Step 5: Commit** `refactor(mobile)!: drop 0.3 keys and join links`.

### Task 5: CLI and prio-core drop the `prio1:` form

**Files:**
- Modify: `crates/prio-cli/src/{main.rs,account_cmd.rs,files.rs}`, `crates/prio-cli/tests/{cli.rs,account.rs,common/mod.rs}`, `crates/prio-core/src/{key.rs,pairing.rs,sync.rs,engine.rs,test_support.rs,repeat.rs,record.rs,store/tasks.rs}` (the last three only where tests use `SyncKey`), `crates/prio-core/tests/{server_url.rs,account.rs,session.rs}`

**Interfaces:**
- Produces: `parse_key(&str) -> Result<ParsedKey>` with `ParsedKey { key: EncryptionKey }` (no `legacy_client_id`). `PairCode` has only `Pair`. `SyncConfig::session(..)` is the only constructor. `SyncKey` is gone. `test_support::Account::format1(&PrioServer) -> Account` replaces `Account::legacy` (an operator-made account with `--client-id`, key format 1, signed in through the set-password link). `spawn_prio_server() -> Option<PrioServer>` takes no flag. The CLI's `prio account` still prints `client id:`.

- [ ] **Step 1: Write the failing tests.** In `key.rs`: `prio1_key_gets_the_03_message` (`parse_key("prio1:abc")` is `InvalidInput` with exactly the Global Constraints text). In `pairing.rs`: `join_link_gets_the_03_message` (`PairCode::parse("prio://join?key=x")` and `Prio://JOIN?…` give the link text). In `crates/prio-core/tests/account.rs`: `format1_account_pairs_and_syncs` (a `format1` account with tasks synced from device A; `pair` → `pair/redeem` on device B; B decrypts and lists A's tasks; B adds one; A syncs and sees it). In `crates/prio-cli/tests/account.rs`: `logout_remove_data_removes_stale_sync_key` (a `sync.key` file in the data dir is gone after `logout --remove-data`).
- [ ] **Step 2:** Run `cargo test -p prio-core --lib key pairing` and `cargo test -p prio-cli --test account logout`. Expected: FAIL.
- [ ] **Step 3:** Remove the legacy paths listed in Global Constraints from core and CLI. Rewrite the tests that generated `prio1:` keys to use seeded accounts (`Account::new`, or `Account::format1` where format 1 matters). The test helpers that need a plain-route client use `Account::with_taskwarrior`. `logout --remove-data` deletes `sync.key` through `files::STALE_03_KEY_FILE`. The CLI's `explain` loses `key-generate`/`key-set` hints.
- [ ] **Step 4:** Run `cargo test -p prio-core -p prio-cli`, then `cargo clippy --workspace --all-targets -- -D warnings`, then `cargo clippy -p prio-wasm --target wasm32-unknown-unknown -- -D warnings` (use the wasm env from the memory note). Then `git grep -n -E "prio1|SyncKey|LegacyJoin|legacy_client_id|key-generate|key-set|key-info" -- crates apps`. Expected: PASS, and the grep shows only the two error-prefix checks, their tests and the `STALE_03` cleanup constants.
- [ ] **Step 5: Commit** `refactor(core,cli)!: drop the prio1 key form and 0.3 commands`.

### Task 6: prio-server drops `ALLOW_ANY_CLIENT`

**Files:**
- Modify: `crates/prio-server/src/{config.rs,gate.rs,main.rs,sync/api.rs}`, `crates/prio-server/tests/{common/mod.rs,gate.rs,sync.rs,account_api.rs,admin.rs,email.rs,pairing.rs,rotation.rs}`, `deploy/server/README.md` (the row and the "Tests only" notes), `.github/workflows/ci.yml:352` (smoke test), `docs/testing/manual-regression.md` and `CONTRIBUTING.md` if they still name it

**Interfaces:**
- Produces: `Config` without `allow_any_client`. On the plain route, a client id that no account owns always gets the gate's existing refusal.

- [ ] **Step 1: Write the failing test** in `tests/gate.rs`: `plain_route_refuses_unowned_client_id` (a fresh server and a random `X-Client-Id` on `GET v1/client/get-child-version/<nil>` give the plain route's refusal status and body, the same as an owned id with Taskwarrior off). Also add a config test that `ALLOW_ANY_CLIENT=true` in the environment is ignored, not a start-up error, so an old `.env` doesn't break a deploy.
- [ ] **Step 2:** Run `cargo test -p prio-server --test gate plain_route`. Expected: the new test fails only if a helper still turns the flag on. Run it anyway, and note in the progress file which one it was.
- [ ] **Step 3:** Remove the field, its parsing, the gate's `allow_any_client` branch and every test helper's use of it. Tests that relied on it seed an account (`admin create-user --client-id … --allow-taskwarrior`, through the existing helpers). In CI's smoke test, drop `-e ALLOW_ANY_CLIENT=true`.
- [ ] **Step 4:** Run `cargo test -p prio-server`, then `git grep -n -i "allow_any_client\|ALLOW_ANY_CLIENT"`. Expected: PASS, and the grep finds only the ignored-variable test and its comment.
- [ ] **Step 5: Commit** `refactor(server)!: remove ALLOW_ANY_CLIENT`.

### Task 7: Migration rehearsal on throwaway data

Nothing here touches the owner's systems. Everything runs in WSL Docker, a temp CLI dir, a fresh Chrome tab on `localhost`, and the emulator.

**Files:**
- Create: `docs/testing/migration-0.3-rehearsal.md` (the steps and the recorded result, so the owner's runbook in Task 8 cites a real run)

**Interfaces:**
- Consumes: Task 1's compose, Task 2b's tag, Tasks 3–6's builds.
- Produces: the confirmed stock-image uid/gid, named-volume name and chown command. Task 2's docs and Task 8's compose use them. If a value differs from what Task 2 wrote, fix the docs in this task.

- [ ] **Step 1: Build the 0.3.1 side.**
  - A CLI from tag `v0.3.1`, in a scratch worktree under `Code/worktrees/prio-v031` (`cargo build -p prio-cli`).
  - The `prio-web:0.3.1` image.
  - The `x86_64` APK from the v0.3.1 GitHub release (`gh release download v0.3.1 -R ROODAY/prio -p '*x86_64*'`).
  - The stock `taskchampion-sync-server:0.7.1` image, run the owner's way (bind-mounted host dir in WSL, `CLIENT_ID` set) on `:8080`.
- [ ] **Step 2: Seed throwaway data.**
  - The 0.3.1 CLI makes a throwaway key (`key-generate --server http://127.0.0.1:8080`; this key is throwaway, so seeing it is fine) and adds tasks across two lists, a subtask, a starred task, a dated task and a repeating task.
  - The 0.3.1 web (served by its image on another port, with the Caddyfile routing `/sync`) and the 0.3.1 APK on the emulator join with the same `prio://join` link. Each adds one task. Every device syncs.
  - Record `prio --json list --all` (or the 0.3.1 equivalent) as `before.json`.
  - Run `stat -c '%u:%g'` on the data dir. That's the stock uid/gid.
- [ ] **Step 3: Swap the server, owner-style.** Stop the stock server. Run `sudo chown -R 1000:1000` on the host dir, then start `prio-server:test` (Task 6's build) on it with `user: 1000:1000`, `WEB_URL`, `SIGNUP=closed` and `TRUST_FORWARDED`. Run `admin create-user t@example.test --client-id <CLIENT_ID> --allow-taskwarrior`. Expected: it starts, `admin list` shows the account, and a 0.3.1 CLI `sync` still works on the plain route.
- [ ] **Step 4: Migrate the devices.**
  - Open the set-password link in Chrome and set a password. Fill the fields with a page script, because 1Password blocks the tool.
  - Build the CLI from `migrate-from-0.3` and run `prio login` on a copy of the 0.3.1 CLI's data dir. Feed the password on stdin as `tool/e2e.sh` does. If it waits for a terminal, run it under WSL.
  - Expected: no key prompt, the account syncs, and `sync.key` is gone.
  - `prio pair` gives two codes.
  - Web: serve this branch's web build (`npm run build` plus the Task 1 compose with `prio-web:test`). The old browser profile still holds 0.3.1's IndexedDB with `syncKey`. Choose Set up with a code.
  - Android: install this branch's debug APK over the 0.3.1 app (`adb install -r`; the debug and release signatures differ, so if the install is refused, record that and use the release-signed build path from `apps/mobile/README.md` → "Each release" with the throwaway setup, never the owner's keystore files outside the documented flow), then Set up with a code.
- [ ] **Step 5: Check every task survived.** Run `prio --json list --all` on the migrated CLI and compare it with `before.json` by uuid, title, list, status, due, star, parent and repeat. Expected: identical. Web and emulator show the same lists and counts, with no duplicates. Each device adds one task and all three see all three. Then `prio taskwarrior off`, after which the 0.3.1 CLI's sync is refused and the post-removal clients keep syncing.
- [ ] **Step 5b: Key replacement after the migration** (the last step of the owner's runbook).
  - On the migrated CLI (now built from this branch, not the tag), run `prio key rotate`. Expected: new words, and `prio account` reports key format 2.
  - The web app and the emulator show signed out. Set each one up again with a fresh `prio pair` code.
  - Compare against `before.json` again, plus the three tasks added in Step 5. Expected: identical, no duplicates. `admin orphans` lists nothing, so the old client's rows were purged.
- [ ] **Step 6: The generic named-volume upgrade.**
  - Repeat Steps 1–3 with `deploy/docker-compose.yml` as of `public/main` (stock `sync` service, named volume).
  - Then switch to this branch's compose and run the documented chown one-liner.
  - Expected: `server` is healthy, and `admin orphans` lists the 0.3.1 client id.
  - Without the chown, record the actual failure (the error text). The docs say what happens.
- [ ] **Step 7:** Write `docs/testing/migration-0.3-rehearsal.md`: setup, steps, observed results and the confirmed values. Fix Task 2's docs if a value differs. Clean up the containers, volumes, scratch worktree and emulator app data.
- [ ] **Step 8: Commit** `docs(testing): 0.3 migration rehearsal`.

### Task 8: Release prep and the owner's compose change

**Files:**
- Modify: `apps/mobile/pubspec.yaml` (`0.4.0+3`), `crates/prio-server/Cargo.toml`, `crates/prio-cli/Cargo.toml` (`0.4.0`), `Cargo.lock`, `docs/superpowers/handoff-next.md` (D: plan 5 done, the owner runbook, the follow-ups below)
- Owner's repo, a separate worktree `Code/worktrees/docker-compose-prio-server` from `origin/main` of ROODAY/docker-compose (fetch over HTTPS with `gh`, since SSH signing may be locked): `intimidator/prio.yaml`

**Interfaces:**
- Consumes: Task 7's confirmed chown step.

- [ ] **Step 1:** Bump the versions. Then run `cargo test -p prio-server info` (the `info` and index tests must read `0.4.0` from `CARGO_PKG_VERSION`, not a literal). Expected: PASS.
- [ ] **Step 2: Release notes** go in the handoff and the PR body. They cover:
  - accounts;
  - 0.3 keys are not accepted, see Upgrading from 0.3;
  - prio-push is renamed prio-server, and old push registrations are lost (prio-push was never deployed);
  - `ALLOW_ANY_CLIENT` is gone.
- [ ] **Step 3: The owner's compose change**, committed on branch `prio-server` in the docker-compose worktree:
  - `prio-sync` becomes `prio-server`, image `ghcr.io/rooday/prio-server:0.4.0`, `container_name: prio-server`.
  - Same host dir `${BASE_DOCKER_VOLUME_PATH}/prio-sync` mounted at `/data`, with `user: 1000:1000` (the repo's convention).
  - Environment: `WEB_URL=https://prio.ts.rooday.com`, `SIGNUP=closed`, `TRUST_FORWARDED=true`, `LOG_LEVEL=info`. `CLIENT_ID` is dropped, but its comment says `PRIO_CLIENT_ID` in `.env` is the id for `admin create-user`.
  - Healthcheck `["CMD", "/usr/local/bin/prio-server", "healthcheck"]`.
  - The Traefik labels are renamed `prio-server`; the strip middleware stays and `PREFIX` stays empty.
  - `prio-web` is bumped to `0.4.0`.
  - Check: `docker compose -f intimidator/docker-compose.yaml config` with a scratch `.env` holding placeholder values for every variable that file needs. Expected: exit 0. Then `grep -n PRIO_ ` lists only variables with values or defaults.
- [ ] **Step 4: The owner's runbook**, in the compose PR body and the handoff. Every step is the owner's, run in their own terminal:
  1. sync every device;
  2. on the host, before the deploy, run `sudo chown -R 1000:1000 <BASE_DOCKER_VOLUME_PATH>/prio-sync` (otherwise the 05:00 auto-deploy would start prio-server on a folder it can't write);
  3. merge the compose PR after v0.4.0's images exist (or run the deploy by hand);
  4. `docker exec prio-server prio-server admin create-user <email> --client-id "$PRIO_CLIENT_ID" --allow-taskwarrior`;
  5. open the link and set the password;
  6. `cargo install --git https://github.com/ROODAY/prio --tag migrate-from-0.3 prio-cli --locked`, then `prio login --server https://prio.ts.rooday.com/sync --email <email>`;
  7. update the Pixel to 0.4.0, then Set up with a code from `prio pair`; the web app the same way;
  8. `prio taskwarrior off`;
  9. `cargo install` the 0.4.0 CLI (or build it from `v0.4.0`);
  10. once every device syncs on 0.4.0: `prio key rotate` (owner, 2026-12-12), which moves the account to key format 2 and prints the new words in the owner's terminal. It signs out the web app and the Pixel; on each, Sign in with the password and the new words (a signed-out device offers Sign in, not a setup code; rehearsed 2026-12-12).
- [ ] **Step 5: Commit** `chore: release 0.4.0` in this repo (the compose commit is in its own repo). Don't push the compose branch or open its PR until v0.4.0's images are published (Task 11).

### Task 9: Plan 4's manual-pass follow-ups (owner, 2026-12-12)

**Files:**
- Modify: `crates/prio-core/src/views.rs` (`hidden`, line ~147), the Android task list screen under `apps/mobile/lib/src/ui/` (find the file that builds the list), and `apps/web/src/dialogs/DateTimePicker.tsx` only if Step 5 reproduces the bug
- Test: `views.rs` tests, a widget test next to the task list's existing tests, and the web e2e spec that covers the time picker if Step 5 reproduces it

**Interfaces:**
- Consumes: `SyncController.syncNow({String reason})` (`apps/mobile/lib/src/state/sync_controller.dart:140`).

- [ ] **Step 1: Write the failing tests** in `views.rs`: `successor_of_deleted_predecessor_stays_hidden`, `successor_of_missing_predecessor_stays_hidden` (the predecessor expired out of the index), and `successor_of_open_predecessor_shows`, all with the successor dated after `today`. The existing completed-predecessor test stays.
- [ ] **Step 2:** Run `cargo test -p prio-core --lib views`. Expected: the deleted and missing cases FAIL.
- [ ] **Step 3:** `hidden` holds when `t.prev` is set and the predecessor is not `Open` (`Completed`, `Deleted`, or absent from the index), and the date is after today. Before changing the rule, check what un-completing a predecessor does to its successor (`repeat.rs`), so that the `Open` case still shows the successor.
- [ ] **Step 4:** Run `cargo test -p prio-core`. Expected: PASS.
- [ ] **Step 5: Web time list.** Reproduce with Playwright's `page.mouse.click` on the option's box (a real pointer sequence) and, in the manual pass, with the Chrome tool's click (a CDP mouse event). If either fails to apply the time, debug it with superpowers:systematic-debugging, then fix it, with an e2e test that picks a time by mouse. If both work, the earlier miss was the synthetic `element.click()`. Record that and change nothing.
- [ ] **Step 6: Android pull-to-refresh.** Wrap the task list in a `RefreshIndicator` whose `onRefresh` awaits `syncNow(reason: 'pull')`. Show it only on a synced device, not local-only. The widget test is `pull to refresh syncs` (a drag down calls the fake controller's `syncNow` once; local-only shows no indicator). Then run `flutter test` on that test file.
- [ ] **Step 7: Commit** each fix on its own: `fix(core): a repeat's successor stays hidden after its predecessor is deleted`, `feat(mobile): pull to refresh syncs`, and, if needed, `fix(web): picking a time from the list by mouse`.

### Task 10: Handoff follow-ups

- [ ] **Step 1:** In `handoff-next.md`:
  - mark plan 5 done;
  - drop the "Left for plan 5" and "Deferred from plan 4" items that were done or checked (per the owner, 2026-12-12: `PendingKeyDto` uses `parse_raw`, `copySecret` has no fallback, no flash on Account's pop, the `accounts` CI group runs green);
  - record what Task 9 found and fixed;
  - add a deferred item, **Remove key format 1 and the 0.3 upgrade path, once the owner has replaced their key**: `KeyFormat::Legacy` and its branches in core, server (`key_format` 1 and `admin create-user --client-id`'s format-1 default), wasm and bridge; the two 0.3 error-prefix checks and the `STALE_03` cleanup constants; `docs/self-hosting.md#upgrading-from-03` and the `migrate-from-0.3` tag's mention in the server README. Its precondition: `prio account` on the owner's CLI shows `key format: 2` (`admin list` has no key-format column; the owner checks it);
  - keep plan 1's "before public open signup" items (Argon2/sync semaphore, IPv6 /64 rate keys, the sweeper's expired rows, the SMTP log line, purge orphans, the global `sync_writes` lock).
- [ ] **Step 2: Commit** `docs: handoff after accounts plan 5`.

### Task 11: Wrap-up

- [ ] **Step 1: Full suites:**
  - `cargo test --workspace`; fmt and clippy, native and wasm;
  - web `npm test` and `npm run e2e` (all browsers; not while a container holds `127.0.0.1:8080`);
  - `flutter analyze` and `flutter test`;
  - `tool/e2e.sh` on the emulator, every group.

  Expected: all pass. Record the counts.
- [ ] **Step 2: Manual pass:** `docs/testing/manual-regression.md` in Chrome and on the emulator, every section, recorded in the PR table. Check Chrome and the emulator for hangs every 5 minutes. On Windows, set up a CLI with `prio join <code>`.
- [ ] **Step 3:** Run `bash tool/codegen.sh` in `apps/mobile`, and expect no diff. Push the branch and the `migrate-from-0.3` tag to `public`. Open the PR with the release notes and the manual-pass table. CI must be green.
- [ ] **Step 4: After merge, ask the owner before releasing.** The release is a signed `v0.4.0` tag on `public`, which publishes the images and the APKs. Once the images exist, push the compose branch and open the owner's compose PR with the runbook.
