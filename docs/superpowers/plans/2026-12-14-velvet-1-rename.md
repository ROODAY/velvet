# Velvet plan 1: the rename — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rename everything called Prio to Velvet (code, builds, images, docs, UI), with the old on-disk names moved over where the spec says so.

**Architecture:** The rename is mostly mechanical, done area by area, and each area ends with its own tests green. Three behaviours are new:
- the CLI moves its data folder;
- the server renames its database file;
- setup codes use the `velvettasks://` scheme.

A final task greps the tree against an allowlist.

**Tech Stack:** Rust workspace (cargo), React + Vite + wasm-pack (apps/web), Flutter + flutter_rust_bridge (apps/mobile), Docker, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-14-taskwarrior-data-model-design.md` (Part 1). Plan 2 (`2026-12-14-velvet-2-data-model.md`) builds on this branch afterwards.

## Global Constraints

- Names (spec, "Names"):
  - `velvet` for internal names;
  - `velvettasks` for the Android app id `app.velvettasks` and the URL scheme `velvettasks://`;
  - the app label is `Velvet`, and About and store text say `Velvet Tasks`.
- Crates: `velvet-core`, `velvet-cli`, `velvet-server`, `velvet-wasm`, `velvet-strength`. The mobile bridge crate is `velvet-mobile`. Binaries are `velvet` and `velvet-server`.
- Images: `ghcr.io/rooday/velvet-server` and `ghcr.io/rooday/velvet-web`.
- Environment variables: `PRIO_*` becomes `VELVET_*`, and only the new names are read.
- **Frozen values (must not change):**
  - the UUID values of `PRIO_NAMESPACE` (0x850280c8cbda5db3a354716f3e0ee7d5) and `META_UUID` (0x541ba0fa68a3541e86510ff9a98bcca1); the constant names may change;
  - the statuses `prio-list` and `prio-meta`;
  - every `prio.*` data key (plan 2 migrates them);
  - the key-format and setup-code parsing of old inputs that tests pin as *rejections* (`prio1:`, `prio2:`), which stay rejected.
- History is not renamed: `docs/superpowers/**` (except this plan set and the spec), git history, and `CHANGELOG`-style release notes.
- No new dependencies.
- Testing cadence: run only the tests for the area you changed. Full suites run in Task 6.
- Commits are signed. If signing fails, retry once, then `git -c commit.gpgsign=false commit`. Never use `--no-verify`. Report unsigned commits.
- Never touch the owner's real data (`%APPDATA%\prio-cli`, the Pixel, `Tasks.json`). Tests use temp dirs.

## Review Focus

1. The frozen UUID values are changed by a careless find-and-replace. Expect: `keys.rs` tests pin both values, and `successor_id` still gives the same id for the same input.
2. The CLI data folder move when both `prio-cli` and `velvet-cli` exist. Expect: nothing is moved or deleted, and a one-line notice names both paths.
3. The server finds `prio-server.sqlite3` with `-wal`/`-shm` files beside it. Expect: all three are renamed together before the database opens, and a database with an unflushed WAL opens with its data.
4. A setup code pasted with the old `prio://` scheme. Expect: a clear error ("This setup code is from Prio. Make a new one in Velvet."), not a crash or a silent no-op.
5. Android: the e2e script still launches the old package id. Expect: `tool/e2e.sh` uses `app.velvettasks` throughout, and one scenario passes on the emulator.

---

### Task 1: Rust workspace rename (crates, identifiers, binaries)

**Files:**
- Move: `crates/prio-core` → `crates/velvet-core`, and likewise `prio-cli`, `prio-server`, `prio-wasm` and `prio-strength` (`git mv`)
- Modify: root `Cargo.toml` (members), every crate's `Cargo.toml` (`name`, `[[bin]] name`, path deps), `apps/mobile/rust/Cargo.toml` (`name = "velvet-mobile"`, deps), every `use prio_*` and `prio_*::` path, `about.toml`
- Modify: Rust identifiers containing Prio or PRIO, e.g. `PrioError` → `VelvetError`, `PrioWasm` → `VelvetWasm`, `PRIO_NAMESPACE` → `VELVET_NAMESPACE` (same value). Also user-facing strings and log prefixes (`"prio: …"` → `"velvet: …"`, "Prio server" → "Velvet server").
- Test: existing tests, plus `crates/velvet-core/src/keys.rs` tests for the frozen values

**Interfaces:**
- Produces:
  - crate names `velvet_core`, `velvet_cli` (bin `velvet`), `velvet_server` (bin `velvet-server`), `velvet_wasm`, `velvet_strength`, and `velvet-mobile`;
  - error type `velvet_core::error::VelvetError`;
  - the wasm class `VelvetWasm`.

  Tasks 2–5 use these names.

- [ ] **Step 1: Write the frozen-value test** in `keys.rs` tests:

```rust
#[test]
fn frozen_ids_never_change() {
    assert_eq!(VELVET_NAMESPACE, Uuid::from_u128(0x850280c8cbda5db3a354716f3e0ee7d5));
    assert_eq!(META_UUID, Uuid::from_u128(0x541ba0fa68a3541e86510ff9a98bcca1));
    assert_eq!(STATUS_LIST, "prio-list");
    assert_eq!(STATUS_META, "prio-meta");
}
```

- [ ] **Step 2: Do the moves and renames.** Data keys (`prio.*`), statuses and the namespace values stay. Leave `docs/superpowers` alone.
- [ ] **Step 3: Regenerate generated code.** Run the ts-rs bindings (`cargo test -p velvet-core --features ts export_bindings`), then the flutter_rust_bridge codegen (`flutter_rust_bridge_codegen generate` in `apps/mobile`, the same command the README gives). Commit the generated files that change.
- [ ] **Step 4: Run** `cargo build --workspace --all-targets` and `cargo test -p velvet-core -p velvet-cli -p velvet-server` (focused; CI covers the rest). Expected: all pass, including `frozen_ids_never_change`.
- [ ] **Step 5: Check the binary names.** Run `cargo build -p velvet-cli -p velvet-server` and list `target/debug`. Expected: `velvet(.exe)` and `velvet-server(.exe)`, and no `prio(.exe)` built by this commit.
- [ ] **Step 6: Commit** `refactor: rename the Rust crates and identifiers to Velvet`

### Task 2: Renamed behaviour: environment variables, CLI data folder, server database, setup-code scheme

**Files:**
- Modify: every `PRIO_*` environment read → `VELVET_*`:
  - in `crates/velvet-server/src` (config: `VELVET_DOMAIN`, `VELVET_NTFY_DOMAIN`, `VELVET_ENDPOINT_HOSTS`, `VELVET_SMTP_URL`, `VELVET_SMTP_FROM`, `VELVET_SIGNUP`, `VELVET_REQUIRE_EMAIL_CONFIRMATION`, `VELVET_DATA`, `VELVET_COMMIT`, …);
  - in `crates/velvet-cli/src` (`VELVET_TOKEN`, `VELVET_SERVER`, `VELVET_KEY`, `VELVET_KEY_FORMAT`, `VELVET_CLIENT_ID`).
- Modify: `crates/velvet-cli/src/files.rs`, data folder `velvet-cli`, plus a move-over.
- Modify: `crates/velvet-server/src/accounts/db.rs` (file name `velvet-server.sqlite3`) and the server start-up, plus a rename-over.
- Modify: `crates/velvet-core/src/pairing.rs`, `crates/velvet-cli/src/account_cmd.rs:311`, and wherever setup codes and join links are built or parsed: `velvettasks://pair?…`, `velvettasks://join?…`.
- Test: `crates/velvet-cli/tests/files.rs` (new), `crates/velvet-server/tests/db_rename.rs` (new), and the existing pairing tests.

**Interfaces:**
- Consumes: the crate names from Task 1.
- Produces:
  - `velvet_cli::files::migrate_from_prio(old: &Path, new: &Path) -> std::io::Result<MigrateOutcome>`, where `enum MigrateOutcome { Moved, NothingToMove, BothExist }`;
  - `velvet_server::accounts::db::rename_legacy_db(data_dir: &Path) -> std::io::Result<bool>`;
  - setup codes start with `velvettasks://`.

- [ ] **Step 1: Write the failing tests:**
  - `cli_moves_prio_folder_when_velvet_missing`: a temp `prio-cli` holding `encryption.key` → `Moved`; the file is now under `velvet-cli`, and `prio-cli` is gone.
  - `cli_leaves_both_when_both_exist`: → `BothExist`; both folders unchanged.
  - `cli_nothing_to_move`: → `NothingToMove`.
  - `server_renames_db_and_wal`: `prio-server.sqlite3`, `-wal` and `-shm` in a temp dir → `true`; the three `velvet-server.sqlite3*` files exist and the old ones don't. Then open the database and read an account written before the rename (write it with WAL mode on, without a checkpoint).
  - `server_leaves_new_db_alone`: both names exist → `false`, nothing touched.
  - `pairing_code_uses_velvettasks_scheme`: a generated code starts with `velvettasks://pair?`.
  - `old_prio_code_is_refused_clearly`: parsing `prio://pair?…` fails with the exact message `This setup code is from Prio. Make a new one in Velvet.`
  - Env: one server test sets `VELVET_SIGNUP` and checks it's honoured. One test sets only `PRIO_SIGNUP` and checks it's ignored.
- [ ] **Step 2: Run them** (`cargo test -p velvet-cli --test files`, `cargo test -p velvet-server --test db_rename`, `cargo test -p velvet-core pairing`). Expected: FAIL.
- [ ] **Step 3: Implement.**
  - The CLI calls `migrate_from_prio` once at start, before reading its folder. On `Moved` it prints to stderr `Moved your data from <old> to <new>.`; on `BothExist`, `Found both <old> and <new>; using <new>.`
  - The server calls `rename_legacy_db` before opening the database and logs it at `info` when it renamed something.
  - Use `std::fs::rename` for both; no copying.
- [ ] **Step 4: Run the tests.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: VELVET_ variables, move the Prio CLI folder and server database, velvettasks:// codes`

### Task 3: Web app rename

**Files:**
- Modify:
  - `apps/web/package.json`: `"name": "velvet-web"`, and the `wasm` script paths become `crates/velvet-wasm` and `crates/velvet-strength`;
  - `apps/web/src/engine/core.ts`: import `../../pkg/velvet_wasm.js`, `VelvetWasm`, `DB_NAME = "velvet"`;
  - `apps/web/src/engine/settings.ts`: `SETTINGS_DB = "velvet-settings"`;
  - custom DOM event names (`prio:navigate`, `prio:leave-hash`, `prio:open-task` → `velvet:…`);
  - every user-visible "Prio" in `apps/web/src` → "Velvet" (About shows "Velvet Tasks");
  - `apps/web/index.html` `<title>` and the PWA manifest `name`/`short_name`;
  - the source-code link → `https://github.com/ROODAY/velvet`;
  - the test fixtures `prio.example` → `velvet.example`.
- Test: `apps/web/src/**/*.test.ts(x)` and `apps/web/e2e/*.spec.ts` text assertions

**Interfaces:**
- Consumes: `velvet-wasm`'s `VelvetWasm` (Task 1), and the `velvettasks://` codes (Task 2).

- [ ] **Step 1: Update the tests that assert the app name or scheme** (e.g. `signin.test.ts` uses `velvettasks://pair?x`; About tests expect "Velvet Tasks"). Run `npm test` in `apps/web`. Expected: those tests FAIL.
- [ ] **Step 2: Make the renames.** Rebuild the wasm (`npm run wasm`; local LLVM setup per the handoff's "Local wasm build").
- [ ] **Step 3: Run** `npm run typecheck` (or the project's `tsc` script), `npm test`, and `npx playwright test e2e/onboarding.spec.ts --project=chromium` (one spec as a smoke check). Expected: PASS.
- [ ] **Step 4: Commit** `refactor(web): rename to Velvet`

### Task 4: Android / Flutter rename

**Files:**
- Modify:
  - `apps/mobile/pubspec.yaml` (`name: velvet`; description), and every `package:prio/` import → `package:velvet/`;
  - `apps/mobile/android/app/build.gradle*`: `namespace` and `applicationId` = `app.velvettasks`;
  - move `apps/mobile/android/app/src/main/kotlin/app/prio/` → `kotlin/app/velvettasks/`, and set the `package` lines in `MainActivity.kt` and `PrioPushService.kt` (rename the class to `VelvetPushService` and update the manifest entry);
  - `AndroidManifest.xml`: `android:label="Velvet"`, plus any `app.prio` references;
  - every Dart user-visible "Prio" → "Velvet" (About: "Velvet Tasks");
  - `apps/mobile/tool/e2e.sh` and the helpers under `apps/mobile/tool/`: package id `app.velvettasks`;
  - integration tests' text finders.
- Test: `flutter test`, and one emulator scenario

**Interfaces:**
- Consumes: the `velvet-mobile` bridge crate (Task 1) and `velvettasks://` codes (Task 2).

- [ ] **Step 1: Update the widget tests** that assert the app name. Run `flutter test` in `apps/mobile`. Expected: those FAIL.
- [ ] **Step 2: Make the renames.** Run `flutter clean` once, because the package id changed.
- [ ] **Step 3: Run** `flutter analyze` and `flutter test`. Expected: PASS.
- [ ] **Step 4: Run one emulator scenario.** `apps/mobile/tool/e2e.sh signin_codes_and_signout` on `Medium_Phone_API_36.0`, with the server setup from the script's header. Expected: PASS; `adb shell pm list packages` shows `app.velvettasks`. Watch for ANR or a hang at least every 5 minutes; force-stop or reboot rather than wait.
- [ ] **Step 5: Commit** `refactor(mobile): rename to Velvet (app.velvettasks)`

### Task 5: Deploy, CI, tooling and docs

**Files:**
- Modify:
  - `deploy/server/Dockerfile`, `deploy/web/Dockerfile`: binary and crate paths;
  - `deploy/docker-compose.yml`: image names, `VELVET_*`, service names `velvet-server`/`velvet-web`;
  - `deploy/Caddyfile` (comments and names);
  - `.github/workflows/ci.yml`: crate paths, image names `ghcr.io/rooday/velvet-server`/`velvet-web`, APK artifact names `velvet-*.apk`, job names;
  - `.github/pull_request_template.md` (CLA link → `ROODAY/velvet`);
  - `tool/taskwarrior/check.sh` (`PRIO_*` → `VELVET_*`, binary `velvet`), `tool/licenses`;
  - `README.md`, `docs/self-hosting.md`, `CONTRIBUTING.md`, `CLA.md`, `docs/testing/*.md`;
  - `apps/mobile/README.md` (release steps), `about.toml`.
- Create: `docs/upgrading-from-prio.md`, the owner's runbook. Its order is the spec's "Deployment" list (back up, deploy the new server, move the CLI, sign the web in again, install and pair the new Android app, let one device run the data migration (plan 2), check, uninstall Prio), with the exact commands. It also says the GitHub repo is renamed to `ROODAY/velvet` before the release tag, and that the old `prio` binary in `~/.cargo/bin` can be removed. Plan 2's Task 12 extends this runbook with the data migration steps.
- Test: `docker build -f deploy/server/Dockerfile .` in WSL (`wsl -e docker …`; keep a `wsl -e sleep 600` running in the background), and a YAML lint of `ci.yml` (`npx yaml-lint` is not a dependency; parse it with `python -c "import yaml,sys;yaml.safe_load(open(sys.argv[1]))"`).

- [ ] **Step 1: Make the renames and write the runbook.**
- [ ] **Step 2: Build the server image** in WSL: `wsl -e docker build -f deploy/server/Dockerfile -t velvet-server:dev .`. Expected: success. Then `wsl -e docker run --rm velvet-server:dev velvet-server --version` prints a Velvet version line.
- [ ] **Step 3: Check that `ci.yml` parses** (the python command above). Expected: no error.
- [ ] **Step 4: Commit** `chore: rename deploy, CI, tooling and docs to Velvet`

### Task 6: The no-Prio gate and full suites

**Files:**
- Create: `tool/check-no-prio.sh`. It runs `git grep -n -i 'prio'` excluding the allowlist, and exits 1 on any hit. The allowlist:
  - `docs/superpowers/**` (history), except the 2026-12-14 spec and plans, which may mention Prio as "today's name";
  - `docs/upgrading-from-prio.md`;
  - the frozen values (`prio-list`, `prio-meta`, `prio.` data keys);
  - the legacy-move code and its tests (`migrate_from_prio`, `rename_legacy_db`, `prio-cli`, `prio-server.sqlite3`);
  - the old-code refusal message and its test;
  - the words "priority" and "prioritize" (the grep uses `\bprio\b|prio[-_.:/]|Prio[A-Z]?` rather than a bare substring).
- Modify: `.github/workflows/ci.yml`, adding one step that runs `tool/check-no-prio.sh` in the existing lint job.

- [ ] **Step 1: Write the script and run it.** Expected: it lists the remaining hits. Fix each one, or add it to the allowlist only if it falls under the categories above.
- [ ] **Step 2: Run** `tool/check-no-prio.sh`. Expected: exit 0.
- [ ] **Step 3: Commit** `chore: guard against leftover Prio names`
- [ ] **Step 4:** The full suites, the manual pass and the PR wait until plan 2 is done (one release). Note in the progress file that plan 1 is complete.
