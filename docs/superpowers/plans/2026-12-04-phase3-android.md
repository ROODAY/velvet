# Phase 3: Android App and First Deployment Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship the Prio Android app (Google Tasks for Android parity on the shared core, real reminders, background sync, QR pairing) as a signed APK. Also deploy the sync server and web app at `https://prio.rooday.com` on intimidator, so phone and web sync for daily use.

**Architecture:**
- **Bridge:** `apps/mobile/rust` (crate `prio-mobile`) wraps `prio_core::engine::Engine` in a typed flutter_rust_bridge 2.13.0 API.
  - It exposes bridge-owned DTO types with plain encodings: dates as `YYYY-MM-DD` strings, instants as `i64` ms UTC, ids as uuid strings.
  - The engine is a process-wide singleton.
- **Flutter app:** `apps/mobile` renders only core view models. It re-fetches them on each change event.
  - Its controllers hold device settings, the sync triggers and the reminder scheduler.
  - WorkManager and notification callbacks run in the same Android process and share the engine.
- **Deployment:** a static nginx image `ghcr.io/prio-app/prio-web` (public), published by CI, and the official `taskchampion-sync-server` image. Both run as services in the owner's intimidator compose, behind `traefik-ts`, at one host with `/sync`.

**Tech Stack:**
- Rust: prio-core, flutter_rust_bridge `=2.13.0`.
- Flutter 3.38.6 (Dart ^3.10), Material 3. Packages, each pinned to an exact version when added:
  - `flutter_rust_bridge 2.13.0`
  - `go_router`
  - `shared_preferences`
  - `flutter_secure_storage`
  - `flutter_local_notifications` (plus `timezone`)
  - `workmanager`
  - `permission_handler`
  - `flutter_timezone`
  - `dynamic_color`
  - `mobile_scanner`
  - `qr_flutter`
  - `file_picker`
  - `share_plus`
  - `path_provider`
  - `integration_test`
- Deploy: Docker (multi-stage: Rust + wasm-pack + Node, then `nginxinc/nginx-unprivileged:alpine`), GitHub Actions, GHCR, Traefik labels.

**Spec:** `docs/superpowers/specs/2026-12-04-phase3-android-design.md` ("the design"). It sits on top of the v1 spec, the phase-2 web design (its §5 and §6 bind the phone) and the local-only design. The handoff `docs/superpowers/handoff-phase3.md` lists rulings the phone must honour. Read the design and the handoff before any task.

## Global Constraints

- **Everything from the earlier plans' Global Constraints still holds**: TaskChampion `=3.2.0`, the `prio.` key prefix, typed errors, no panics on stored data, the `PRIO_SYNC_URL` test helper, and the commit trailer:
  ```
  Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_014Z6uUFE8tqhEmiUs1QwpiV
  ```
- **flutter_rust_bridge `2.13.0` exactly**, in `Cargo.toml` (`=2.13.0`), `pubspec.yaml` (`2.13.0`) and the codegen (`cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked`). The generated files (`apps/mobile/lib/src/rust/**`, `apps/mobile/rust/src/frb_generated.rs`) are committed, and CI checks they are fresh.
- **No business rules in Dart.** No sorting, grouping, recurrence, hiding, ordering or reminder-policy math.
  - The only exceptions are ports of the web's presentation helpers: `apps/web/src/lib/dateLabels.ts` → `lib/src/util/date_labels.dart`, `moves.ts` → `lib/src/util/moves.dart`, `repeat.ts` → `lib/src/util/repeat_presets.dart`.
  - Each port carries the web test cases over verbatim.
- **Application id `app.prio`** (Android `applicationId` and `namespace`; iOS bundle id). `minSdk 26`. No component declares `android:process`.
- **Settings keys** (shared_preferences):
  - `mode`: `welcome` | `local` | `synced`;
  - `lastClientId`: uuid string;
  - `reminderMinutes`: int, minutes after midnight; absent means the default 540 (9:00); `-1` means off;
  - `theme`: `system` | `light` | `dark`;
  - `shownReminders`: JSON map from key to ms;
  - `askedExactAlarm`, `askedBatteryOpt`, `askedNotifications`: bool.
- **Secure storage key:** `prioKey` holds the `prio1:` key. Only `lib/src/state/key_store.dart` touches it. Never pass the key to `print`, `debugPrint`, a logger, an exception message or a notification.
- **Default server URL** for Create on the phone: `https://prio.rooday.com/sync`, editable.
- **Phones sync with `avoid_snapshots = true`.**
- **`sync_unreachable` is never an error to the person** (design §5.6). No dialog, no snackbar, no notification. The sync indicator shows "Offline" and the last synced time. Only `sync_rejected` (key rejected) and `corrupt` show an error state.
- **Local mode makes no network request**, shows no sync UI and no "no key" warning.
- **Google Tasks experiments** happen only on the emulator, in the account <test-account>. Check this (Settings → account, or `adb shell dumpsys account`) before any change. Only the driving session does this; subagents never touch Google Tasks.
- **Reference screenshots** and the checklist live outside the repo in `C:\Users\<you>\Code\prio-reference\android\`. No Google artwork or branding in the app: name "Prio", our own icon and empty-state art.
- **Emulator:**
  - AVD `Medium_Phone_API_36.0`;
  - `adb` at `C:\Users\<you>\AppData\Local\Android\Sdk\platform-tools\adb.exe`;
  - the host's sync server is at `http://10.0.2.2:8080` from the emulator;
  - debug builds allow cleartext to `10.0.2.2` only (`network_security_config` in `src/debug`).
- **Full check** before every commit that touches the area:
  - Rust: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` (with `PRIO_SYNC_URL=http://127.0.0.1:8080` and a sync server running when sync tests matter).
  - Mobile, in `apps/mobile`: `flutter analyze && flutter test`.
  - Integration tests on the emulator: `flutter test integration_test -d emulator-5554 --dart-define=SYNC_URL=http://10.0.2.2:8080`, once Task 2 exists.
  - The web checks, if web files changed.
- **Pushes and shared actions are the owner's**: pushing `main` or any branch, merging the compose PR, DNS, the host `.env` and the release keystore. Subagents never push. If commit signing fails, retry once, then commit with `git -c commit.gpgsign=false commit` (never `--no-verify`), and record the base SHA for the final report.

## Review Focus

1. **Tailscale drops mid-session or is off at app start.** The app keeps working: edits are saved and later synced, there's no error UI, and the indicator says Offline. Tests: Task 3, `unreachable_sync_is_quiet_and_retries`; Task 10, `offline_then_online_syncs_pending_edits`.
2. **The phone reboots or the app updates with reminders pending.** They are re-armed from the core, and a reminder already shown is not shown again. Test: Task 8, `replan_after_restart_does_not_refire_shown`.
3. **WorkManager runs while the UI is open.** It uses the same engine and never opens SQLite a second time. Tests: Task 1, `second_open_returns_same_engine`; Task 9, `manifest_has_no_android_process` and `worker_while_foreground_shares_engine`.
4. **Leaving the detail screen by back gesture mid-edit**, including after clearing the title, saves the other fields and keeps the previous title rather than failing. Test: Task 5, `back_saves_and_empty_title_keeps_previous`.
5. **A scanned QR or pasted text that isn't a valid `prio1:` key** (a URL, whitespace, a truncated key) shows an inline error, stores nothing and starts no network request. Test: Task 7, `join_rejects_bad_keys_and_non_prio_qr`.

---

## File Structure

```
Cargo.toml                                   + member "apps/mobile/rust"
apps/mobile/
  pubspec.yaml, analysis_options.yaml, flutter_rust_bridge.yaml, README.md
  rust/                                      crate prio-mobile (cdylib + staticlib + rlib)
    src/lib.rs, src/frb_generated.rs (generated)
    src/api/mod.rs
    src/api/types.rs                         bridge-owned DTOs + From/TryFrom conversions
    src/api/engine.rs                        singleton + engine functions
    src/api/keys.rs                          generate/check/client id
    src/api/policy.rs                        check_repeat, plan_reminders, prune_shown, reminder_key
  rust_builder/                              cargokit glue (from the spike pattern)
  android/                                   app id app.prio, manifest, signing config, debug network config
  ios/                                       bundle id app.prio
  lib/
    main.dart                                bootstrap, router, theme
    src/rust/                                generated bindings
    src/core/engine.dart                     PrioEngine: open, change stream, typed calls
    src/state/settings.dart                  AppSettings (shared_preferences)
    src/state/key_store.dart                 KeyStore (flutter_secure_storage)
    src/state/views.dart                     ViewsController (lists, current list, starred, today, midnight)
    src/state/sync_controller.dart           SyncController (triggers, debounce, status)
    src/state/device_tz.dart                 device zone → set_tz (start, resume, broadcast)
    src/reminders/reminder_scheduler.dart    plan → OS notifications
    src/reminders/permissions.dart           notifications, exact alarms, battery optimisation
    src/background/background.dart           WorkManager dispatcher, notification-action handler
    src/util/date_labels.dart, moves.dart, repeat_presets.dart   ports of the web helpers
    src/ui/theme.dart
    src/ui/home/                             tabs, list page, task row, completed section, empty state
    src/ui/task/                             add sheet, detail screen, date/time picker, repeat dialog
    src/ui/lists/                            new list, list menu, sort menu
    src/ui/onboarding/                       welcome, create key, join flow, QR scan
    src/ui/settings/                         settings screen
  test/                                      widget + unit tests (fake engine) and core_host_test.dart (real core)
  integration_test/                          emulator tests
deploy/web/Dockerfile, deploy/web/nginx.conf
.github/workflows/ci.yml                     + mobile, android-emulator, ios, web-image jobs
docs/superpowers/phase3-differences.md
```

In the owner's compose repo (`C:\Users\<you>\Code\docker-compose`, separate git repo): `intimidator/prio.yaml`, `intimidator/docker-compose.yaml` (include), `renovate.json`.

---

### Task 0: Google Tasks Android reference capture (driving session only)

- [ ] **Step 1:** Confirm the emulator account is <test-account>. In Google Tasks, seed sample data:
  - 3 lists;
  - tasks with date only, date and time, repeats, subtasks and stars, a deadline if Android has one, and long and unicode titles;
  - completed tasks.
- [ ] **Step 2:** Capture every screen and state of design §7 into `prio-reference/android/`, light and dark (`adb exec-out screencap -p`), and dump layouts with `uiautomator dump` for sizes. Trigger a real notification: set a task 2 minutes out and record its content, actions and what tapping does. Find out whether date-only tasks notify, and when.
- [ ] **Step 3:** Write `prio-reference/android/checklist.md`, one section per screen, each a list of checkable facts (layout, labels, gestures, order, sizes, colours). Record Android behaviour that differs from the web app, especially:
  - deadline support;
  - whether lists can be reordered on Android;
  - the swipe direction and what it does;
  - what drag does.
- [ ] **Step 4:** Check that the emulator reaches the tailnet through the host. With the browser on the emulator, or `adb shell curl -sI https://actual.rooday.com`, look for an HTTP status. Record the result in the checklist. If it fails, Task 14's end-to-end check moves to the owner's phone.
- [ ] **Step 5:** Feed back anything that contradicts the design into the design and into the affected tasks below. Commit the doc change only: `docs: phase 3 Android reference findings`.

### Task 1: The bridge crate `prio-mobile`

**Files:**
- Create: `apps/mobile/rust/{Cargo.toml,src/lib.rs,src/api/mod.rs,src/api/types.rs,src/api/engine.rs,src/api/keys.rs,src/api/policy.rs}`.
- Modify: the workspace `Cargo.toml`, which adds the member `apps/mobile/rust`.

**Interfaces:**
- Consumes:
  - `Engine::{open_sqlite, exec, sync, set_tz, check_join, join, snapshot, revision, subscribe}`;
  - `views::{lists, list_view, starred_view, task, reminders}`;
  - `SyncKey::{generate, encode, decode, config}`;
  - `repeat::check_schedule`;
  - `reminders::{plan, prune_shown, reminder_key}`.
- Produces (`apps/mobile/rust/src/api/types.rs`). These are plain frb-translatable types. Dates are `String` `YYYY-MM-DD`, instants are `i64` ms UTC, ids are `String` uuids.
  - `enum ListKeyDto { MyTasks, Named(String) }`
  - `enum SortModeDto { MyOrder, Date, Deadline, StarredRecently, Title }`
  - `enum WhenDto { AllDay(String), At(i64) }`
  - `enum FreqDto { Daily, Weekly, Monthly, Yearly }`
  - `enum WeekdayDto { Mon, Tue, Wed, Thu, Fri, Sat, Sun }`
  - `enum MonthlyByDto { DayOfMonth(u8), NthWeekday { n: i8, weekday: WeekdayDto } }`
  - `enum RepeatEndDto { Never, On(String), After(u32) }`
  - `struct RepeatRuleDto { freq, interval: u32, weekdays: Vec<WeekdayDto>, monthly: Option<MonthlyByDto>, end: RepeatEndDto }`
  - `struct ListSummaryDto { key, name, sort, open_count: u32 }`
  - `struct TaskItemDto { id, title, details, list, parent: Option<String>, when: Option<WhenDto>, deadline: Option<String>, starred, completed, completed_at: Option<i64>, repeat: Option<RepeatRuleDto>, next: Option<WhenDto> }`
  - `struct TaskNodeDto { task, subtasks: Vec<TaskItemDto> }`
  - `struct ListViewDto { list, open: Vec<TaskNodeDto>, completed: Vec<TaskItemDto> }`
  - `struct ReminderDto { task: String, title, fire_at: i64, all_day: bool }`
  - `struct NewTaskDto { list, parent: Option<String>, title, details, when, deadline, starred, repeat }`
  - Patch fields:
    - `enum PatchWhen { Keep, Clear, Set(WhenDto) }`
    - `enum PatchDate { Keep, Clear, Set(String) }`
    - `enum PatchRepeat { Keep, Clear, Set(RepeatRuleDto) }`
    - `struct TaskPatchDto { title: Option<String>, details: Option<String>, when: PatchWhen, deadline: PatchDate, starred: Option<bool>, repeat: PatchRepeat }`
  - `struct MoveToDto { list, parent: Option<String>, after: Option<String> }`
  - `enum CommandDto`: one variant per `prio_core::engine::Command` variant, same names, with DTO payloads.
  - `enum CommandOutputDto`: same, one-to-one with `CommandOutput`, ids as `String`; `ImportReportDto { lists_created, tasks_created, tasks_updated, skipped: u32 }`.
  - `struct JoinCheckDto { ask, same_account, remote_tasks: u32, local_tasks: u32 }`
  - `enum JoinModeDto { Merge, KeepLocal, KeepRemote }`
  - `struct SyncResultDto { changed: bool }`
  - `struct KeyInfoDto { url: String }`
  - `struct FireNowDto { reminder, key: String, late: bool }`, `struct TimerDto { reminder, in_ms: i64 }`, `struct ReminderPlanDto { fire_now, timers }`
  - `struct BridgeError { kind: String, message: String }`. Every fallible function returns `Result<T, BridgeError>`; `kind` is `PrioError::kind()`. Bad DTO input (unparseable date, uuid or tz) gives `invalid_input`.
- Produces (functions, Dart names in brackets):
  - `engine.rs`:
    - `async fn open_engine(dir: String, tz: String) -> Result<(), BridgeError>` [`openEngine`]. Opens `Engine::open_sqlite(dir)` once per process into a `static ENGINE: OnceCell`. A later call with any `dir` is a no-op returning `Ok`. Concurrent first calls must not open twice: guard with an async mutex.
    - `async fn set_tz(tz: String)`.
    - `async fn exec(cmd: CommandDto) -> CommandOutputDto`.
    - Sync functions (no await, read the snapshot):
      - `fn lists(today: String) -> Vec<ListSummaryDto>`
      - `fn list_view(key: ListKeyDto, today: String) -> ListViewDto`
      - `fn starred(today: String) -> Vec<TaskItemDto>`
      - `fn task(id: String) -> Option<TaskItemDto>`
      - `fn reminders(from_ms: i64, to_ms: i64, all_day_minutes: Option<u32>) -> Vec<ReminderDto>`
      - `fn revision() -> u64`
    - `fn watch_changes(sink: StreamSink<u64>)`: forwards `subscribe()` on a spawned thread or task. Each call adds a subscriber.
    - `async fn sync(key: String) -> SyncResultDto` (uses `config(true)`).
    - `async fn check_join(key: String, last_client_id: Option<String>) -> JoinCheckDto`.
    - `async fn join(key: String, last_client_id: Option<String>, mode: Option<JoinModeDto>) -> SyncResultDto`.
    - Every engine function before `open_engine` fails with `BridgeError { kind: "storage", message: "engine not open" }`.
  - `keys.rs`:
    - `fn generate_key(url: String) -> String`
    - `fn check_key(key: String) -> KeyInfoDto`: never includes the secret.
    - `fn key_client_id(key: String) -> String`
  - `policy.rs`:
    - `fn check_repeat(rule: RepeatRuleDto, when: Option<WhenDto>, deadline: Option<String>) -> Result<(), BridgeError>`
    - `fn plan_reminders(list: Vec<ReminderDto>, now_ms: i64, shown: HashMap<String, i64>) -> ReminderPlanDto`
    - `fn prune_shown(shown: HashMap<String, i64>, now_ms: i64) -> HashMap<String, i64>`
    - `fn reminder_key(r: ReminderDto) -> String`

- [ ] **Step 1: Failing tests** (`#[cfg(test)]` in each module, plain `cargo test -p prio-mobile`):
  - `dto_roundtrip_every_type`: each DTO → core → DTO is equal, for representative values including `NthWeekday { n: -1 }` and `RepeatEnd::On`.
  - `patch_tri_state_maps`: `PatchWhen::Keep` → `None`, `Clear` → `Some(None)`, `Set(w)` → `Some(Some(w))`. Same for `PatchDate` and `PatchRepeat`.
  - `bad_inputs_are_invalid_input`: date `"2026-13-01"`, uuid `"x"`, tz `"Mars/Base"` each give `kind == "invalid_input"`.
  - `second_open_returns_same_engine`: two `open_engine` calls with different dirs, then `exec(AddTask)` and `lists()` see one store. Both calls racing from two threads open SQLite once; assert via a test-only open counter.
  - `calls_before_open_fail_with_storage`. Run in a separate test binary (`tests/before_open.rs`), since the singleton is process-wide.
  - `check_key_hides_secret`: `format!("{:?}", info)` and the url don't contain the secret's base64.
  - `sync_with_cli_roundtrip` (skips without `PRIO_SYNC_URL`): generate a key for the server, `open_engine`, add, `sync`. A second `prio_core` engine with the same key syncs and sees the task.
  - `plan_reminders_matches_core`: the same inputs through the DTO and through `prio_core::reminders::plan` give the same plan.
- [ ] **Step 2:** `cargo test -p prio-mobile`. Expected: FAIL (crate missing).
- [ ] **Step 3:** Implement. `Cargo.toml`:
  - `crate-type = ["cdylib", "staticlib", "rlib"]`;
  - dependencies `flutter_rust_bridge = "=2.13.0"`, `prio-core = { path = "../../../crates/prio-core" }`, `tokio` (rt, sync), `once_cell`;
  - the `[lints.rust] unexpected_cfgs` entry for `frb_expand` from the spike.

  Put the release profile in the workspace root, not the member: `opt-level = "s"`, `lto = true`, `strip = true`, for the `prio-mobile` package via `[profile.release.package.prio-mobile]` where Cargo allows, else the workspace profile.
- [ ] **Step 4:** Run the full Rust check. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(mobile): prio-mobile bridge crate with typed DTOs and engine singleton`.

### Task 2: Flutter scaffold, generated bindings, `PrioEngine`, emulator smoke, CI `mobile` job

**Files:**
- Create: `apps/mobile/**` (`flutter create --org app --project-name prio --platforms android,ios`, then trim), `apps/mobile/flutter_rust_bridge.yaml`, `apps/mobile/rust_builder/**` (copied from the spike, renamed to package `rust_lib_prio`), `lib/src/core/engine.dart`, `test/core_host_test.dart`, `integration_test/smoke_test.dart`, `tool/e2e.sh`.
- Modify: `.github/workflows/ci.yml` (job `mobile`), `.gitignore`.

**Interfaces:**
- Consumes: Task 1's functions (generated Dart: `openEngine`, `exec`, `lists`, …).
- Produces (`lib/src/core/engine.dart`):
  - `abstract class EngineApi` with Dart signatures mirroring Task 1:
    - `Future<void> open(String dir, String tz)`
    - `Future<void> setTz(String tz)`
    - `Future<CommandOutputDto> exec(CommandDto cmd)`
    - `List<ListSummaryDto> lists(String today)`
    - `ListViewDto listView(ListKeyDto key, String today)`
    - `List<TaskItemDto> starred(String today)`
    - `TaskItemDto? task(String id)`
    - `List<ReminderDto> reminders(int fromMs, int toMs, int? allDayMinutes)`
    - `Stream<int> changes()`
    - `Future<SyncResultDto> sync(String key)`
    - `Future<JoinCheckDto> checkJoin(String key, String? lastClientId)`
    - `Future<SyncResultDto> join(String key, String? lastClientId, JoinModeDto? mode)`
  - `class RustEngineApi implements EngineApi`: calls the generated bindings.
  - `class FakeEngineApi implements EngineApi` in `test/support/fake_engine.dart`: holds scripted view models and records calls. It computes nothing.
  - `class PrioException implements Exception { final String kind; final String message; }`. `RustEngineApi` converts `BridgeError` to it.
  - `Future<void> initRust()`: `RustLib.init()` once per isolate.
  - **`apps/mobile/tool/e2e.sh <scenario>`** (bash, runs on the host). An on-device test can't run the CLI or `adb`, so host-side steps live here. For each scenario the script:
    1. generates a fresh key with the CLI for `http://127.0.0.1:8080`, rewritten to `http://10.0.2.2:8080` for the phone;
    2. runs the scenario's CLI and `adb` steps before the test;
    3. runs `flutter test integration_test/<file> -d ${DEVICE:-emulator-5554} --dart-define=PRIO_KEY=<key> --dart-define=SYNC_URL=http://10.0.2.2:8080 --plain-name <test>`;
    4. runs its CLI and `adb` assertions after.

    It exits non-zero on any failure. Task 2 adds the scenario `smoke`. Later tasks add theirs (`late_after_sync`, `worker_syncs`, `both_directions`, `repeat_one_successor`, `force_stop`, `offline_then_online`, `tz_change`). CI calls the same script. The key is passed only through `--dart-define` and never echoed: run with `set +x`, and the script doesn't print it.

- [ ] **Step 1:** Scaffold:
  - set app id and namespace `app.prio`, `minSdk 26` and label "Prio";
  - iOS bundle id `app.prio`;
  - pin frb `2.13.0`;
  - add `rust_builder`;
  - set `flutter_rust_bridge.yaml` to `rust_input: crate::api`, `rust_root: rust/`, `dart_output: lib/src/rust`;
  - run `flutter_rust_bridge_codegen generate` and commit the output;
  - add a debug-only `network_security_config.xml` permitting cleartext to `10.0.2.2`.
- [ ] **Step 2: Failing tests:**
  - `test/core_host_test.dart` → `real_core_add_and_view`. It builds nothing itself: CI and the developer run `cargo build -p prio-mobile` first, and the test loads the host library from `../../target/debug` with `RustLib.init(externalLibrary: ...)`, opens a temp dir, adds a task and sees it in `listView`, and gets `invalid_input` for an empty title as a `PrioException`. Skip with a clear message if the library is missing.
  - `integration_test/smoke_test.dart` → `opens_adds_syncs`: open in the app's support dir, add "From phone", and sync with `PRIO_KEY` if it is defined. Scenario `smoke` in `tool/e2e.sh` first adds "From CLI" and syncs, then after the test runs `prio sync` and asserts "From phone" is listed; the test asserts "From CLI" is in the view.
- [ ] **Step 3:** Run `flutter test` and the emulator integration test. Expected: FAIL.
- [ ] **Step 4:** Implement `engine.dart`. Then `main.dart`: `initRust`, open the engine in `getApplicationSupportDirectory()/prio` with the device zone (`flutter_timezone`), and show a placeholder home.
- [ ] **Step 5:** CI job `mobile` (ubuntu):
  - Rust stable with Android targets, Flutter 3.38.6, Java 17;
  - install frb codegen 2.13.0, run `flutter_rust_bridge_codegen generate`, then `git diff --exit-code apps/mobile`;
  - `cargo build -p prio-mobile`;
  - `flutter analyze`, `flutter test`;
  - `flutter build apk --release --split-per-abi` (unsigned: no `key.properties` in CI).
- [ ] **Step 6:** Run the full check and the smoke test on the emulator, with the sync server on the host. Expected: PASS.
- [ ] **Step 7:** Commit: `feat(mobile): Flutter app scaffold, generated bindings, engine wrapper, CI job`.

### Task 3: App state: settings, key store, views, sync controller, time zone

**Files:** Create `lib/src/state/{settings,key_store,views,sync_controller,device_tz}.dart`, `lib/src/util/date_labels.dart`, and tests in `test/state/*_test.dart` and `test/util/date_labels_test.dart`. Modify `main.dart` and `android/app/src/main/kotlin/app/prio/MainActivity.kt` (time-zone broadcast).

**Interfaces:**
- Consumes: `EngineApi`, `PrioException`.
- Produces:
  - `class AppSettings extends ChangeNotifier`:
    - `static Future<AppSettings> load()`;
    - getters and setters for `mode` (`enum DeviceMode { welcome, local, synced }`), `lastClientId`, `reminderMinutes` (`int?`, null = off, default 540), `theme` (`ThemeChoice`);
    - `Map<String,int> shownReminders` with `saveShown(Map)`;
    - `asked*` flags.
  - `class KeyStore`: `Future<String?> read()`, `Future<void> write(String key)`, `Future<void> clear()`.
  - `class Clock`: `DateTime now()`. Injectable; the tests use a fake.
  - `class ViewsController extends ChangeNotifier`:
    - `ViewsController(EngineApi, Clock)`;
    - `String today` (local `YYYY-MM-DD` from `Clock`);
    - `List<ListSummaryDto> lists`, `List<TaskItemDto> starred`;
    - `ListViewDto viewOf(ListKeyDto)`, cached per revision;
    - `refresh()` runs on every engine change, at local midnight (a timer re-armed each day) and on resume.
  - `enum SyncStatus { local, idle, syncing, offline, rejected, error }`.
  - `class SyncController extends ChangeNotifier`:
    - `SyncController(EngineApi, AppSettings, KeyStore, Clock, {Duration debounce = 2s, Duration interval = 60s})`;
    - `SyncStatus status`, `DateTime? lastSynced`;
    - `Future<void> syncNow({String reason})`;
    - `void onLocalEdit()` (debounced);
    - `void onResume()`, `void onPause()`;
    - `Future<void> holdForJoin(Future<void> Function() body)`: no syncs start while `body` runs, and a sync in flight is awaited first;
    - after each successful sync, sets `lastClientId` from `key_client_id` (handoff);
    - `Stream<void> synced`: emits after any sync with `changed == true`, for Task 8.
  - `class DeviceTz`:
    - `DeviceTz(EngineApi)`;
    - `Future<void> apply()`: reads the IANA zone and calls `setTz` if it changed;
    - called on start, on resume, and from the `MethodChannel('app.prio/tz')` event that `MainActivity` sends on `ACTION_TIMEZONE_CHANGED` while running.
  - `date_labels.dart`: Dart ports of `whenLabel`, `deadlineLabel`, `completedLabel`, `nextLabel`, `todayYmd`, `addDays`, `relativeTime` with the same names in lowerCamel and the same outputs.

- [ ] **Step 1: Failing tests:**
  - `date_labels_test.dart`: every case from `apps/web/src/lib/dateLabels.test.ts`, verbatim.
  - `settings_test.dart`:
    - defaults (`welcome`, 540, `system`);
    - `reminderMinutes` off round-trips as `-1`;
    - `shownReminders` round-trips;
    - an install with a stored key but no `lastClientId` gets it from `keyClientId` on load.
  - `sync_controller_test.dart` (FakeEngineApi, fake clock with `fake_async`):
    - `local_mode_never_syncs`: no `sync` call on resume, edit or interval, and status `local`.
    - `edit_debounces_to_one_sync`: 3 edits within 2 s give one sync.
    - `interval_only_in_foreground`: a sync every 60 s after `onResume`, none after `onPause`.
    - `unreachable_sync_is_quiet_and_retries`: the fake throws `sync_unreachable`. Status becomes `offline`, `lastSynced` is unchanged, nothing else happens, and the next trigger syncs again and goes `idle`.
    - `rejected_is_an_error`: `sync_rejected` gives status `rejected`.
    - `join_holds_syncs`: an edit during `holdForJoin` doesn't sync until it ends.
    - `success_sets_last_client_id`.
  - `views_test.dart`:
    - `refetches_on_change`;
    - `midnight_rolls_today`: the fake clock at 23:59:59 → 00:00:01 refreshes with the new `today`.
- [ ] **Step 2:** `flutter test`. Expected: FAIL.
- [ ] **Step 3:** Implement. Lifecycle wiring in `main.dart` uses `AppLifecycleListener`: on resume, `DeviceTz.apply`, `views.refresh` and `sync.onResume`.
- [ ] **Step 4:** `flutter analyze && flutter test`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(mobile): settings, key store, views and sync controllers, time-zone following`.

### Task 4: Theme and home: tabs per list, list page, rows, chips, completed section, empty states

The exact layout follows `prio-reference/android/checklist.md` (Task 0). The design §5.4 list is the minimum.

**Files:** Create `lib/src/ui/theme.dart`, `lib/src/ui/home/{home_screen,list_page,task_row,chips,completed_section,empty_state,sync_indicator}.dart`, `lib/src/ui/lists/new_list_screen.dart` and widget tests in `test/ui/home_test.dart`. Modify `main.dart` (router: `/` home, `/task/:id` detail, `/settings`, `/welcome`).

**Interfaces:**
- Consumes: `ViewsController`, `SyncController`, `AppSettings.theme`, `date_labels.dart`.
- Produces:
  - `buildTheme(Brightness, ColorScheme? dynamic) -> ThemeData`. Material 3, dynamic colour when available (`DynamicColorBuilder`), else a seed close to Google's.
  - `HomeScreen`: a Starred tab, then one tab per list in synced order, then "+ New list".
  - `ListPage(ListKeyDto)`.
  - `TaskRow(TaskItemDto, {bool isSubtask, bool draggable})`.
  - `CompletedSection`: collapsed by default.
  - `SyncIndicator`: hidden in local mode; "Offline · synced 5 min ago" style when offline.

- [ ] **Step 1: Failing widget tests** (FakeEngineApi with scripted views):
  - `tabs_follow_list_order`;
  - `starred_tab_shows_starred_across_lists`;
  - `chips_render_view_values`: a date, a time, a deadline, a "Next: …" chip on a completed repeating task, and a repeat icon;
  - `completed_collapsed_by_default_and_counts`;
  - `empty_list_shows_empty_state`;
  - `local_mode_has_no_sync_indicator`;
  - `offline_indicator_is_quiet`: status `offline` shows only the indicator, no snackbar or dialog;
  - `long_and_unicode_titles_wrap` (500-char, emoji, RTL);
  - `dark_theme_builds`.
- [ ] **Step 2:** `flutter test`. Expected: FAIL.
- [ ] **Step 3:** Implement to the checklist.
- [ ] **Step 4:** `flutter analyze && flutter test`, then run the app on the emulator against CLI-seeded data and compare with the reference screenshots. Expected: PASS, with the layout recognisably Google's.
- [ ] **Step 5:** Commit: `feat(mobile): home tabs, list page, rows, chips, completed section`.

### Task 5: Task interactions: add sheet, complete and undo, detail screen, pickers, repeat, subtasks, move, delete

**Files:**
- Create: `lib/src/ui/task/{add_task_sheet,task_detail_screen,date_time_picker,repeat_dialog,move_to_list_sheet}.dart`, `lib/src/util/repeat_presets.dart`, `lib/src/ui/common/undo_snackbar.dart`.
- Test: `test/ui/task_test.dart`, `test/util/repeat_presets_test.dart`.

**Interfaces:**
- Consumes:
  - `EngineApi.exec` with `CommandDto::{AddTask, UpdateTask, Complete, Uncomplete, DeleteTask, MoveTask, Undo}`;
  - Task 1's `check_repeat` (generated `checkRepeat`);
  - `SyncController.onLocalEdit` after each successful exec.
- Produces:
  - `showAddTaskSheet(context, ListKeyDto list, {String? parent})`: title, details, date, star, as Google has them.
  - `TaskDetailScreen(id)`. It holds a draft. **Leaving by back gesture, the app-bar back or navigation saves** one `UpdateTask` with only the changed fields (`TaskPatchDto`, unchanged fields `Keep`/`null`). A cleared title is not sent, so the previous title stays (Review Focus 4).
  - `showDateTimePicker(...) -> WhenDto?` and `showRepeatDialog(...) -> RepeatRuleDto?`. The repeat dialog calls `checkRepeat(rule, when, deadline)` before closing and shows its error message inline.
  - `repeat_presets.dart` ports `apps/web/src/lib/repeat.ts`.

- [ ] **Step 1: Failing tests:**
  - `repeat_presets_test.dart`: every case from `apps/web/src/lib/repeat.test.ts`, verbatim.
  - `task_test.dart`:
    - `add_sheet_creates_task_at_top`: sends `AddTask` with the list and fields;
    - `checkbox_completes_with_undo_snackbar`: `Complete`, then Undo sends `Undo`;
    - `sideways_swipe_switches_tabs_not_complete`: a horizontal fling on a row changes the selected tab and sends no `Complete`;
    - `back_saves_and_empty_title_keeps_previous`: edit details and clear the title, then pop by system back. One `UpdateTask` carries `details` set and `title` null.
    - `repeat_dialog_shows_core_refusal`: the fake `checkRepeat` throws `invalid_input` "a repeating task can't have a deadline"; the dialog stays open with that text.
    - `subtask_add_and_no_repeat_on_subtask`: the repeat control is disabled for a subtask, as the checklist and core rules say.
    - `move_to_list_sends_move_task`.
    - `delete_with_undo`.
    - `deadline_field_editable` (design §5.4 and Task 0's finding on where it goes).
- [ ] **Step 2:** `flutter test`. Expected: FAIL.
- [ ] **Step 3:** Implement to the checklist.
- [ ] **Step 4:** `flutter analyze && flutter test`, plus a manual pass on the emulator. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(mobile): add sheet, detail screen, pickers, repeat, subtasks, complete/undo`.

### Task 6: Drag to reorder and indent, list menu, sorts, list management

**Files:** Create `lib/src/ui/home/reorderable_tasks.dart`, `lib/src/ui/lists/{list_menu,sort_menu,rename_list_dialog}.dart`, `lib/src/util/moves.dart`, `test/ui/lists_test.dart` and `test/util/moves_test.dart`.

**Interfaces:**
- Consumes: `exec` with `MoveTask`, `CreateList`, `RenameList`, `DeleteList`, `MoveList`, `SetListSort`, `DeleteCompleted`.
- Produces:
  - `moves.dart` ports `apps/web/src/lib/moves.ts`: a drop position plus an indent intent gives `MoveToDto`. Dart computes no order keys; the core does.
  - Drag is enabled only when the list's sort is `MyOrder` (ruling 6). Moving a parent moves its subtasks (core). Dragging right or left indents or outdents, with the core refusing illegal ones (repeating task) and the UI showing the refusal as a snackbar.

- [ ] **Step 1: Failing tests:**
  - `moves_test.dart`: every case from `apps/web/src/lib/moves.test.ts`, verbatim.
  - `lists_test.dart`:
    - `drag_disabled_outside_my_order`;
    - `drag_reorders_sends_move_task_after`;
    - `drag_right_indents`;
    - `indent_refusal_shows_snackbar`;
    - `rename_list_duplicate_shows_error`: the core gives `duplicate_list_name`;
    - `delete_list_confirms_and_my_tasks_cannot_be_deleted`;
    - `sort_menu_sets_sort`;
    - `delete_all_completed_confirms`;
    - `tab_long_press_opens_reorder_sheet_and_sends_move_list`: the "Reorder lists" sheet (drag handles, "Open list" buttons) sends `MoveList`.
- [ ] **Step 2:** `flutter test`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `flutter analyze && flutter test` and a manual drag check on the emulator. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(mobile): drag reorder and indent, list menu, sorts`.

### Task 7: Onboarding, joining, pairing by QR, settings

**Files:** Create `lib/src/ui/onboarding/{welcome_screen,create_key_screen,join_flow,qr_scan_screen}.dart`, `lib/src/ui/settings/settings_screen.dart` and `test/ui/onboarding_test.dart`, `test/ui/settings_test.dart`. Modify the Android manifest (camera permission) and the iOS `Info.plist` (camera usage string).

**Interfaces:**
- Consumes:
  - `checkKey`, `generateKey`, `keyClientId`;
  - `EngineApi.checkJoin` and `join`;
  - `SyncController.holdForJoin`;
  - `KeyStore`, `AppSettings`;
  - `exec(ImportGoogle | ExportJson)`.
- Produces: the router redirects to `/welcome` while `mode == welcome`.
  - `WelcomeScreen`: "Create new key", "Join with existing key", "Use on this device only" (sets `local`).
  - `CreateKeyScreen`:
    - a server URL field, default `https://prio.rooday.com/sync`;
    - generates the key, shows it with copy and the warning text from the web Create screen;
    - syncs once, then stores the key, sets `synced` and `lastClientId`.
    - Offline here is an inline error with Retry: the key is stored only after the first successful sync, the same as join.
  - `JoinFlow` follows local-only design §5.5 exactly, with the web's dialog texts:
    1. Scan or paste the key, then validate it with `checkKey`.
    2. Show the server URL it is about to use.
    3. `checkJoin` under "Checking your key…". `sync_unreachable` is shown inline and stops.
    4. If `ask`, the three-way dialog plus the destructive confirmation for KeepLocal. Cancel stores nothing.
    5. `join` inside `holdForJoin`.
    6. Then store the key and set `lastClientId` and `synced`, in every mode.
  - `QrScanScreen` returns the scanned string; it is validated like pasted text.
  - `SettingsScreen` sections, per the checklist's settings layout:
    - sync status, last synced and Sync now;
    - Show key: QR via `qr_flutter` and text, behind an explicit tap, with the warning;
    - "Turn on sync" in local mode (Create or Join);
    - "Turn off sync on this device" in synced mode: clears the key, sets `local`, keeps `lastClientId`, and uses the web's confirm text;
    - reminder time for date-only tasks, with off;
    - theme;
    - Import Google Tasks (`file_picker`, `.json`, then `ImportGoogle`, then a report snackbar);
    - Export (`ExportJson`, then a file, then `share_plus`);
    - a Permissions row (filled in by Task 8).

- [ ] **Step 1: Failing tests:**
  - `welcome_three_choices`: local sets `mode=local` and opens home.
  - `join_rejects_bad_keys_and_non_prio_qr`: inputs `"https://example.com"`, `"  "`, a truncated `prio1:` key and a QR payload `"hello"`. Each shows the inline error; `KeyStore.write`, `checkJoin` and `sync` are never called.
  - `join_shows_server_url_before_joining`.
  - `join_offline_inline_and_no_store`: `checkJoin` throws `sync_unreachable`.
  - `join_ask_dialog_modes`: Merge, KeepLocal (needs the second confirm) and KeepRemote each call `join` with that mode, then store the key. Cancel stores nothing.
  - `join_failure_keeps_previous_mode_no_key`, plus `retry_passes_same_mode_and_last_client_id`.
  - `create_offline_stores_nothing`.
  - `turn_off_sync_keeps_tasks_and_last_client_id`.
  - `key_shown_only_on_tap_with_warning`.
  - `key_never_logged`: capture `debugPrint` output (override `debugPrint`) and any `FlutterError` through create, join (success and failure) and settings, and assert the key string never appears.
  - `export_shares_json`; `import_reports_counts`.
- [ ] **Step 2:** `flutter test`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `flutter analyze && flutter test`. Then on the emulator, against the host server:
  - generate a key with the CLI (`prio key-generate --url http://10.0.2.2:8080`), add tasks with the CLI, and sync;
  - join on the emulator by pasting the key: tasks appear;
  - repeat after adding a phone-only task, to see the dialog;
  - scan the QR from the web Settings shown on the host screen, if the emulator camera can see it; otherwise paste.
  - Expected: PASS.
- [ ] **Step 5:** Commit: `feat(mobile): welcome, create and join flows, QR pairing, settings`.

### Task 8: Reminders

**Files:** Create `lib/src/reminders/{reminder_scheduler,permissions}.dart` and `test/reminders/reminder_scheduler_test.dart`. Modify the Android manifest:
- permissions: `POST_NOTIFICATIONS`, `SCHEDULE_EXACT_ALARM`, `RECEIVE_BOOT_COMPLETED`, `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`;
- flutter_local_notifications' boot and scheduled receivers;
- `MY_PACKAGE_REPLACED`.

Modify `settings_screen.dart` (Permissions row) and `main.dart`.

**Interfaces:**
- Consumes:
  - `EngineApi.reminders`;
  - `planReminders`, `pruneShown`, `reminderKey`;
  - `AppSettings.{reminderMinutes, shownReminders}`;
  - `ViewsController` change events, `SyncController.synced`, `DeviceTz`.
- Produces:
  - `abstract class Notifier`: `show(id, title, body, payload)`, `schedule(id, title, body, payload, DateTime atUtc, {bool exact})`, `cancelAll()`, `Future<bool> canExact()`. `LocalNotifier` implements it with flutter_local_notifications (`zonedSchedule` in UTC; `AndroidScheduleMode.exactAllowWhileIdle` when `canExact`, else `inexactAllowWhileIdle`). `FakeNotifier` lives in tests.
  - `class ReminderScheduler`: `ReminderScheduler(EngineApi, AppSettings, Notifier, Clock)` and `Future<void> replan()`. In order:
    1. `prune_shown`;
    2. gather `reminders(now - 1h, now + 7d, reminderMinutes)`;
    3. `plan`;
    4. show each `fireNow`, with the title prefixed by the web's late wording when `late`, and record its key;
    5. save `shown`;
    6. `cancelAll`, then schedule each timer, capped at the first 400, with `payload` = task id and the notification id a stable hash of the reminder key.
  - `replan` runs:
    - on start and resume;
    - after each engine change (debounced 500 ms);
    - after `SyncController.synced`;
    - after `DeviceTz` changes;
    - after the reminder-time setting changes;
    - at local midnight;
    - from WorkManager (Task 9).
  - Notification tap (payload = task id) opens `/task/:id`. A cold start reads `getNotificationAppLaunchDetails`.
  - Notifications show the title only, with two actions: "Mark completed" (runs `Complete` through the background handler in Task 9) and "Reschedule" (opens the app on a chooser sheet: "Later today (5 PM)", "Tomorrow", "Next week", "Custom" → the date/time picker; it sends `UpdateTask` with the new `when`, keeping the time of day for timed tasks; "Later today (5 PM)" sets today 17:00 local). Channel "Timed tasks" for timed reminders and "Tasks due" for date-only ones.
  - `Permissions`:
    - `ensureNotifications()` asks on Android 13+, once, at the first schedule;
    - `ensureExact()` shows an in-app explanation, then opens the exact-alarm settings, once;
    - `ensureBatteryExemption()` shows an in-app explanation, then requests `ignoreBatteryOptimizations`, once;
    - each records its `asked*` flag. Settings shows all three states with buttons to grant.
  - Prompt texts are short and plain.

- [ ] **Step 1: Failing tests** (`reminder_scheduler_test.dart`, FakeEngineApi + FakeNotifier + fake clock; the fake engine returns scripted reminder lists, and the plan comes from the real core via `core_host` where available, otherwise a scripted plan):
  - `schedules_timers_and_fires_due_now`;
  - `late_one_is_marked_late`;
  - `replan_after_restart_does_not_refire_shown`: a new scheduler with the same persisted `shownReminders` shows nothing again;
  - `reminder_time_off_drops_date_only_not_timed` (ruling 4);
  - `inexact_when_no_exact_permission`;
  - `completed_task_cancelled_on_replan`;
  - `cap_400`.
- [ ] **Step 2:** `flutter test`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Add the integration test `integration_test/reminders_test.dart`:
  - `timed_reminder_notifies_in_background`: add a task 70 s out, background the app (`adb shell input keyevent HOME` through a test hook or `binding` API), wait, and assert the notification shows (`adb shell dumpsys notification` from a host-side check, or the plugin's `getActiveNotifications`);
  - `tap_opens_task`;
  - `late_after_sync` (scenario in `tool/e2e.sh`): the CLI adds a task timed 10 min ago and syncs before the test, the phone syncs, and a late notification appears;
  - `complete_elsewhere_cancels`.

  Run on the emulator. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(mobile): reminders from the core plan, permissions, tap to open`.

### Task 9: Background sync and notification actions

**Files:** Create `lib/src/background/background.dart`, `test/manifest_test.dart` and `integration_test/background_test.dart`. Modify `main.dart` and the Android manifest.

**Interfaces:**
- Consumes: `initRust`, `RustEngineApi.open` (idempotent singleton), `KeyStore`, `AppSettings`, `ReminderScheduler.replan`.
- Produces:
  - `@pragma('vm:entry-point') void callbackDispatcher()`. Workmanager task `prio.sync` does the following, then returns success. Unreachable returns success too (retry comes at the next period; no error).
    1. `initRust`;
    2. open the engine (no-op if open);
    3. if `mode == synced`, `sync(key)`;
    4. `replan`.
  - `registerBackgroundSync(AppSettings)`: periodic every 15 min, `NetworkType.connected`, existing policy `keep`, only in synced mode; cancelled when sync is turned off.
  - The notification action handler (`@pragma('vm:entry-point')`) opens the engine the same way, runs `Complete`, syncs if synced, and replans.

- [ ] **Step 1: Failing tests:**
  - `test/manifest_test.dart` → `manifest_has_no_android_process`: parse `android/app/src/main/AndroidManifest.xml` and assert no `android:process` attribute anywhere.
  - `integration_test/background_test.dart`:
    - `worker_syncs_and_replans` (scenario `worker_syncs`): the CLI adds a task before the test, the worker runs through workmanager's debug or test trigger (`Workmanager().registerOneOffTask` with zero delay), and the task appears in the views;
    - `worker_while_foreground_shares_engine`: with the app open, the worker runs, and an edit in the UI at the same moment succeeds. Afterwards `revision()` is consistent and Rust's test-only open counter (exposed in debug builds only, `debug_open_count()`) is 1;
    - `action_mark_completed_completes_and_syncs`;
    - `unreachable_worker_is_silent`: with `SYNC_URL` pointed at a closed port, the worker returns success and no notification is posted.
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement. Add `debug_open_count()` to the bridge behind `#[cfg(debug_assertions)]`, regenerate bindings and commit them.
- [ ] **Step 4:** Full check and the integration tests on the emulator. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(mobile): WorkManager background sync and notification actions`.

### Task 10: Cross-device integration tests, performance, emulator and iOS CI

**Files:** Create `integration_test/{sync_test,perf_test}.dart`. Modify `.github/workflows/ci.yml` (jobs `android-emulator` and `ios`).

- [ ] **Step 1:** Write the tests:
  - `sync_test.dart`, against the host server with the CLI as the second device. Each test is a scenario in `tool/e2e.sh`; the script does the CLI and `adb` parts.
    - `create_join_local_modes`: join with `PRIO_KEY` in each mode, against CLI data seeded before the test.
    - `both_directions_with_cli`.
    - `completed_repeating_one_successor`: the CLI completes a repeating task offline (no sync), the phone completes the same task, both sync, and the CLI lists exactly one open successor.
    - `persists_across_force_stop`: the test adds a task; the script runs `adb shell am force-stop app.prio` and runs a second test that asserts the task is there.
    - `offline_then_online_syncs_pending_edits`: the script stops the server; the test edits and asserts no error UI; the script restarts the server and runs a second test that syncs; the CLI then sees the edit.
    - `tz_change_replans`: the script runs `adb shell cmd alarm set-timezone Asia/Tokyo`; the test resumes and asserts the view's today and the next reminder follow the new zone; the script restores the zone.
  - `perf_test.dart`: import a synthetic 5,000-task Takeout fixture, generated by the test with no real data. Then:
    - `open_list_under_100ms`: time `listView` plus the first frame;
    - `scroll_smooth`: `traceAction` while scrolling, then assert there are no frames over 16 ms on average beyond the emulator's tolerance (record the numbers in the test output).
- [ ] **Step 2:** Run on the emulator. Fix what fails. Expected: PASS, with the perf numbers recorded.
- [ ] **Step 3:** CI:
  - `android-emulator` (ubuntu, KVM): `reactivecircus/android-emulator-runner`, API 34 x86_64, the sync server from the `core` job's cache, and the CLI built. It runs `flutter test integration_test` with `SYNC_URL=http://10.0.2.2:8080`.
  - `ios` (macos-latest): follows the spike's `spike-ios.yml`. The sync server is installed, a simulator is booted, `flutter test integration_test -d $UDID --dart-define=SYNC_URL=http://127.0.0.1:8080` runs, and `flutter build ios --release --no-codesign`. Android-only tests (reminders, background, manifest) skip on iOS with `Platform.isAndroid`.
- [ ] **Step 4:** Commit: `test(mobile): sync, persistence and perf integration tests; emulator and iOS CI`. (CI itself is verified when the owner pushes the branch: Task 14.)

### Task 11: Release signing and the signed APK

**Files:** Modify `android/app/build.gradle(.kts)`, `.gitignore` (adds `apps/mobile/android/key.properties`, `*.jks`), `apps/mobile/README.md`, and `pubspec.yaml` (`version: 0.3.0+1`).

- [ ] **Step 1:** Gradle `signingConfigs.release` reads `key.properties` (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`) when it exists. Otherwise the release build falls back to the debug signing config so CI builds still work, and prints a warning.
- [ ] **Step 2:** Write the README: build (`flutter build apk --release --split-per-abi`), sign, install (`adb install -r build/app/outputs/flutter-apk/app-arm64-v8a-release.apk`), bump `version` per release, back up the keystore, and what happens if it is lost.
- [ ] **Step 3 (owner, gated):** The owner creates the keystore, keeping the passwords in 1Password:
  ```
  keytool -genkeypair -v -keystore %USERPROFILE%\.prio\release.jks -alias prio -keyalg RSA -keysize 4096 -validity 10000
  ```
  The owner also writes `key.properties`. The driver stops here and asks. Until it exists, Steps 4 and 5 use the debug-signed fallback.
- [ ] **Step 4:** Build the release APKs. Install the `x86_64` one on the emulator and run the smoke test against it manually. Expected: the app opens, persists data and syncs with the host server.
- [ ] **Step 5:** Commit: `build(mobile): release signing from key.properties, release docs`.

### Task 12: The web image and its CI job

**Files:** Create `deploy/web/Dockerfile`, `deploy/web/nginx.conf`, `deploy/web/README.md`, `.dockerignore`. Modify `.github/workflows/ci.yml` (job `web-image`).

**Interfaces:**
- Produces image `ghcr.io/prio-app/prio-web`:
  - it listens on port `8080`, unprivileged;
  - `GET /healthz` returns `200 ok`;
  - it serves `apps/web/dist` with SPA fallback to `index.html`;
  - `index.html` is sent with `Cache-Control: no-cache`, and `/assets/*` with `Cache-Control: public, max-age=31536000, immutable`;
  - `.wasm` is served as `application/wasm`;
  - `Content-Security-Policy` matches the meta tag in `apps/web/index.html` exactly (copy it; a CI step compares the two strings);
  - also sent: `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`.
  - Tags: `YYYY.MM.DD-<shortsha>` (UTC date of the commit) and `latest`, on pushes to `main` only. PRs build without pushing. The job sets `permissions: packages: write`.

- [ ] **Step 1:** Dockerfile:
  - stage 1 is `rust` with the `wasm32-unknown-unknown` target, clang and llvm, wasm-pack, and Node LTS;
  - it builds the wasm package and runs `npm ci && npm run build` in `apps/web`;
  - stage 2 is `nginxinc/nginx-unprivileged:alpine` with `nginx.conf` and `dist`.
- [ ] **Step 2:** Add the CI job `web-image`:
  - `docker/setup-buildx-action`, then `docker/build-push-action` with `push: ${{ github.ref == 'refs/heads/main' }}`;
  - after building, `docker run -d -p 8080:8080`, then `curl` checks: `/healthz` is 200; `/` returns HTML with the CSP header equal to the meta CSP; a `/assets/*.wasm` request returns `application/wasm`; `/some/deep/link` returns `index.html`.
- [ ] **Step 3:** Write the README: what the image is, its env (none), its port, and the healthcheck command for compose (`wget -qO /dev/null http://127.0.0.1:8080/healthz`).
- [ ] **Step 4:** Docker isn't installed locally, so verification happens in CI when the owner pushes the branch (Task 14). Check `nginx.conf` locally with a syntax review against the nginx docs only. Commit: `build(deploy): prio-web static image and CI publish job`.

### Task 13: Visual parity pass, golden tests, differences list

The driving session compares; sonnet subagents fix the gaps in batches.

**Files:** Create `test/goldens/*_test.dart` with their golden files, and `docs/superpowers/phase3-differences.md`. Modify UI files as gaps require.

- [ ] **Step 1 (driver):** Seed Prio and Google Tasks with the same sample data from Task 0, through the CLI for Prio. Compare on the emulator screen by screen against `checklist.md`, light and dark, and record every gap with a screenshot pair.
- [ ] **Step 2 (subagents):** Fix gaps in batches by area: home and rows; add sheet and detail; menus and dialogs; pickers; onboarding and settings; notifications. Each batch is a normal implement-then-review cycle with tests kept green.
- [ ] **Step 3 (driver):** Re-compare. Repeat until the only gaps left are deliberate: artwork, branding, out-of-scope features, or library limits not worth the cost.
- [ ] **Step 4:** Golden tests (`matchesGoldenFile`) with a fixed clock and the FakeEngineApi, light and dark, cover:
  - the home with every chip type;
  - the completed section;
  - the add sheet;
  - the detail screen;
  - each dialog;
  - the welcome screen;
  - settings;
  - the empty state.

  Generate and commit the goldens. If they differ between Windows and the Linux CI, tag them `golden` and exclude that tag in CI (`flutter test --exclude-tags golden`), as the web's visual project does.
- [ ] **Step 5:** Write `docs/superpowers/phase3-differences.md`: every remaining difference from Google Tasks for Android, and why.
- [ ] **Step 6:** Full check. Commit: `feat(mobile): visual parity pass, goldens, differences list`.

### Task 14: Deployment on intimidator and end-to-end (driving session with the owner; gated)

Each bullet marked **(owner)** waits for the owner. Nothing here is pushed or merged without them.

- [ ] **Step 1 (owner):** Push the `phase3/android` branch and open a PR. CI must pass: `core`, `wasm`, `perf`, `web`, `mobile`, `android-emulator`, `ios` and `web-image` (build only). Fix failures on the branch.
- [ ] **Step 2 (owner):** Merge to `main` and push. CI publishes `ghcr.io/prio-app/prio-web:<date>-<sha>`. The owner makes the package public (GitHub → Packages → prio-web → visibility), unless an org setting already does.
- [ ] **Step 3 (owner):** Create the real key with the CLI: `prio key-generate --url https://prio.rooday.com/sync`. Save it in the password manager. Its client id comes from `prio` (or Settings later).
- [ ] **Step 4:** In the compose repo, on a branch `prio`:
  - add `intimidator/prio.yaml` with `prio-sync` and `prio-web` (design §6.2: networks `private`, the healthcheck anchor, `autoheal=true`, and pinned tags; sync image `ghcr.io/gothenburgbitfactory/taskchampion-sync-server:<0.7.x tag>`, after verifying the name and how it takes the allowed client id, `PRIO_CLIENT_ID` from `.env`);
  - add the Traefik routers `prio-sync` (`Host(\`prio.rooday.com\`) && PathPrefix(\`/sync\`)` with a `stripprefix` middleware for `/sync`) and `prio-web` (`Host(\`prio.rooday.com\`)`);
  - add the file to `include:` in `docker-compose.yaml`;
  - add both images to `renovate.json` in the tiers the design names;
  - add the sync data dir to duplicacy's backup set if the repo configures paths there;
  - commit, then open a PR **(owner pushes and merges)**.
- [ ] **Step 5 (owner):** Add `PRIO_CLIENT_ID=<client id>` to intimidator's `.env`. Create the DNS record: `prio.rooday.com` A → `<tailnet-ip>`, DNS only, through the Cloudflare CLI on this machine, after checking its exact command with the owner. Deploy with `bash ./intimidator/update-now.sh`.
- [ ] **Step 6:** End-to-end check:
  1. `https://prio.rooday.com` loads over the tailnet; Join with the key.
  2. The phone (the owner's Pixel with the signed APK, or the emulator if Task 0 Step 4 passed) joins by scanning the web Settings QR.
  3. Add, edit and complete on each side and see it on the other.
  4. A timed reminder set on the web fires on the phone.
  5. Turn Tailscale off on the phone, edit, turn it on: the edit syncs and no error appeared.
  6. Import the owner's Takeout on the web if the owner wants to start using it now (the owner's file, the owner's choice).
- [ ] **Step 7:** Record the deployment (URLs, image names, where the data lives, how to update) in `README.md` under "Deployment (owner's server)". Commit: `docs: phase 3 deployment notes`.

### Task 15: Wrap-up

- [ ] **Step 1:** README: how to run the mobile app locally (emulator, sync server, CLI pairing), and the release steps (link to `apps/mobile/README.md`).
- [ ] **Step 2:** Update `docs/superpowers/plans/2026-12-03-phase1-followups.md`: move the items this phase resolved and append new deferred findings under "Deferred in phase 3".
- [ ] **Step 3:** Write `docs/superpowers/handoff-phase4.md` in the style of `handoff-phase3.md`, covering prio-push, ntfy, FCM, the Google Tasks API import and the public profile.
- [ ] **Step 4:** Full check. Commit: `docs: phase 3 wrap-up and phase 4 handoff`.
