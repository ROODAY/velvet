# Phase 1 follow-ups

These are deferred minor findings from the phase-1 reviews, kept so the work isn't lost when the review workspace is deleted. The final whole-branch review triaged all of them as safe to defer.

**Status (deferred-items pass, 2026-12-04):** every entry below is marked **done** (with the short SHA of the commit that did it), **won't do**, **phase 4**, or **out of scope**. "Already fixed" means a commit before the pass did it; the SHA is given. The pass's commits are `0b8b05e` to `70261a3` on branch `deferred-pass`; the plan is `2026-12-04-deferred-pass.md`.

## Resolved in phase 2

Settled by phase-2 spec §6 and implemented in the core (`8e14c2a`, `e074b6b`), with core unit tests and e2e coverage in `apps/web/e2e/tasks.spec.ts`:
- Uncompleting a repeating task's predecessor now deletes its open successor, so one instance stays open.
- Uncompleting a subtask under a completed parent reopens it and promotes it to the top level.
- A repeating subtask's successor showing top-level can no longer happen: the core rejects a repeat rule on a subtask and rejects indenting a repeating task.
- T7: the parent-complete cascade completing a repeating subtask without a successor. The case is gone with the rule above; legacy repeating subtasks from older data get no successor and no duplicate (`e074b6b`).

## Resolved in phase 3

- The web CSP header (above) and the "reminders only fire while a tab is open" gap: the phone now fires reminders in the background (WorkManager plus exact alarms, using the core's `reminders::plan`; `apps/mobile/lib/src/reminders/`, `lib/src/background/`).

## Deferred minors (from the review ledger)
- T4: conflicting or duplicate RRULE parts are accepted silently (last one wins). **Done** `80d4e74`.
- T4: UNTIL accepts trailing garbage; a foreign-written UTC UNTIL can be read one day late. **Done** `80d4e74` (strict forms), `f2a1937` (stored UNTIL read in the record zone).
- T4: next_due's silent None on internal failure needs a doc comment; `all(3)` needs a comment. **Done** `80d4e74`.
- T4: DST gap and ambiguity, yearly Feb 29, daily interval>1, and At with COUNT/UNTIL are untested. **Done** `80d4e74` (the DST-gap test also found and fixed a bug: a timed task in a gap had no next instance).
- T4: the with_ymd_and_hms_helper trait is odd. **Done** `80d4e74`.
- T4: the test variable `bad` shadows fn bad. **Done** `80d4e74`.
- T5: order::midpoint recursion is unbounded for very long keys from sync (cap or make iterative). **Done** `0b8b05e`.
- T5: lists() is O(lists x tasks), with norm_key allocations. **Done** `2d204f4`, `099a1ee` (one pass; the My Tasks norm is resolved once).
- T5: "latest Meta" depends on HashMap order (needs a comment). **Done** `0b8b05e`.
- T5: a list record named "My Tasks" duplicates My Tasks. CARRY TO T6: uniqueness must treat the current My Tasks display name as taken. **Done** `0b8b05e` (views), `2d204f4` (`resolve_list`).
- T5: test gaps: parent cycle A<->B, Date ties, subtasks under non-MyOrder lists, the Errands key assertion. **Done** `0eca71b`.
- T5: views::task returns None for Deleted tasks (later tasks should know). **Already fixed** (doc comment on `views::task`, before the pass).
- T6: ensure_meta with a non-meta record at META_UUID calls create on an existing uuid. **Done** `0b8b05e`.
- T6: the meta-once test's tempdir cleanup isn't panic-safe (use tempfile). **Done** `0eca71b`.
- T7: the parent-complete cascade completes a repeating subtask without creating its successor, so the series ends silently. **Already fixed** (resolved in phase 2, `e074b6b`: repeating subtasks are refused).
- T7: update_task re-validates the existing rule and due on every patch, so a malformed synced or imported task can't be retitled. **Already fixed** (`update_task` validates only the patched schedule fields).
- T7: complete on an already-completed repeating task returns None instead of the existing successor. **Already fixed** (`tasks.rs`, before the pass).
- T7: test gaps: unchanged-after-error, undo for move/delete/uncomplete, a deleted successor not recreated, the move order backfill. **Done** `0eca71b`.
- T8: OutOfSync maps to SyncRejected (maybe should be retriable). **Won't do**: it stays Rejected, and `0b8b05e` documents why in a comment.
- T8: the concurrent same-name test doesn't check that the lowest uuid supplies order and sort. **Done** `0eca71b`.
- T8: decode accepts "http://" with no host. **Done** `0b8b05e`.
- T8: 404/429 map to Storage (should probably be Unreachable). **Done** `0b8b05e`.
- T8: the stale-index test's count uses "+1 for meta". **Done** `0eca71b` (the count was right; a comment says why).
- T8: pin taskchampion to "=3.2.0", since the error mapping depends on its exact strings. **Already fixed** `2bd4dcc`.
- T9: no-op Ok commands publish. Cheap fix: skip publish when the index is unchanged (Index is PartialEq). **Done** `2d204f4`.
- T9: cfg gating should use feature="native", not just not(wasm32). Declare tokio's time and net features explicitly. **Already fixed** `2bd4dcc` (tokio features); the test-only gating uses `feature = "native"`.
- T9: test-only fields in Shared; HTTP_PROXY could break the slow-sync test; gaps: failed open, sync after stop, sync-changed publish. **Done** `0eca71b` (the slow-sync test skips under a proxy; the three gaps have tests). The test-only fields stay, behind cfg(test).
- T9: full Index clone per publish, O(n). Revisit in perf (T12). **Done** `2d204f4` (the store owns an `Arc<Index>`; publishing shares it).
- T10: clip_name may leave trailing whitespace (trim_end after the clip). **Done** `53dc12c`.
- T10: test gaps: non-Google fields survive re-import; starred/completed fallbacks on re-import; API fixture re-import idempotence; a bad task after valid ones. **Done** `0eca71b`.
- T11: resolve_list should error on an ambiguous case-insensitive duplicate. **Done** `53dc12c`.
- T11: the sync half of cli_roundtrip doesn't check starred, open state, stderr free of the key, or the --key and PRIO_SYNC_KEY paths. **Done** `53dc12c`.
- T11: add --parent falls back silently; %m and %d are lenient. **Done** `53dc12c` (unknown parent is an error; dates are strict `YYYY-MM-DD`).
- T11: the data dir 0700 applies only via key commands. Call create_data_dir before Engine::open_sqlite for all commands. **Already fixed** `2bd4dcc`.
- T12: assert the dataset distribution; fail the perf job if 0 tests ran; repeat share 4.3% vs 5%; print a note in debug. **Done** `0eca71b`.

## Deferred in phase 2 (from the phase-2 review ledger)

Core
- Reminders hide a successor by its from-date; the web re-plans hourly, so a successor's reminder can be up to an hour late. **Done** `bd59ce2` (a successor reminds on time; the policy is in the core).
- `push_successor` reopening an old successor overwrites edits made to it. **Done** `80d4e74` (only a successor the core itself deleted is reopened, and only its status, date and link change).
- The convergence test for two devices completing the same repeating task checks counts, not ids. **Already fixed** (the test checks ids, before the pass).
- No test covers undo of a cascaded completion. **Done** `0eca71b`.
- `deadline_never_reminds` is a weak test; a rejected update's resulting state is not asserted; `(DUE, None)` clears a foreign `due` by ruling. **Done** `0eca71b` (the first two); the ruling on `(DUE, None)` **won't do** (settled).
- No test that clearing a date leaves the deadline alone; schema-1 test calls `ensure_meta` directly; stale test name `malformed_due_is_ignored`; `keys::DUE` doc comment is out of date. **Done** `0eca71b` (the first two); the test name and the doc comment were **already fixed** before the pass.

Wasm and generated types
- ts-rs emits `T | null | null` for tri-state patch fields; serde-attribute warnings appear under `--features ts`; `Weekday` is typed as a string. **Done** `7159d7f`.
- `onChange` swallows exceptions thrown by JS listeners. **Done** `53dc12c` (they are logged to the console).

Web: engine, worker and sync
- The meta CSP does not govern the worker: send a CSP header at deploy time. **Done in phase 3** (`deploy/web/security-headers.conf`, served by the web image; see `deploy/web/README.md`). The public profile must keep it when Caddy fronts the app.
- The time zone is fixed when the worker starts. **Done** `2d204f4`, `099a1ee` (the worker follows zone changes; e2e `time zone change applies without reload`, `96f324a`).
- `toErrorBody` does not check `kind`; the context value is not memoised. **Done** `1c4f54b`.
- A revived port is marked visible; the epoch bumps before the IndexedDB write; the fixture timer is not cleared. **Done** `1c4f54b` (the first two), `96f324a` (the fixture timer).
- The sync icon does not distinguish idle-never-synced; the offline e2e uses only the fallback worker. **Done** `1c4f54b` (icon), `96f324a` (an offline e2e on the SharedWorker path; the key points at a server that refuses connections, because Playwright cannot route a SharedWorker).
- No back/forward navigation e2e; no count `aria` on cards; no `h1`. **Done** `96f324a` (back/forward), `1c4f54b` (count, `h1`).
- The Material Symbols font is 756 KB (subset it). **Done** `1c4f54b` (7.9 KB subset; `scripts/subset-icons.py`).

Web: tasks, editing and dialogs
- The Starred card is flat (`subtasks: []`), which affects its count. **Done** `1c4f54b` (flat by design in the phase-2 design; the count is the number of top-level starred tasks shown, and a comment says so).
- Global Undo semantics are not specified beyond the snackbar. **Done** in the docs commit that closes the pass `6e735a8` (a "Global undo" paragraph in `specs/2026-12-03-phase2-web-design.md`).
- No e2e that a quick double add does not duplicate. **Done** `96f324a`.
- The repeat dialog reports errors after it has closed. **Done** `adbb7c4`, `313b510` (the dialogs validate through the core's `check_schedule` before closing).
- Print uses `display` rather than visibility rules. **Already fixed** (print uses visibility, before the pass).
- No test for the spring-forward gap in the date picker; the calendar's today ring uses `dayjs()` now, not the engine clock. **Done** `96f324a` (spring-forward e2e), `1c4f54b` (the ring uses the app's today).
- "Move to top" works on display order, not My order. **Done** `1c4f54b` (offered only in My order).

Web: drag and drop, keyboard
- No touch dragging. **Out of scope.**
- `ListCard` size is not covered by a test. **Done** `96f324a`.
- More ignore-while-typing keyboard tests are wanted. **Done** `96f324a` (notes and the picker's time field).

From the final phase-2 review
- SharedWorker version skew: after a deploy, an old engine keeps serving new tabs until every tab closes. **Phase 4**, with the deploy story (phase 3 ships the web image but did not address skew).
- `navigator.storage.persist()` is never requested, so the browser may evict the local replica under storage pressure. **Done** `1c4f54b` (requested once at startup).
- Time-zone helpers are duplicated between the engine and the date labels. **Done** `2d204f4` (the engine reuses `dateLabels.zonedParts`).
- The reminder policy (5-minute late label, 1-hour late window, 48 h prune of `prio.shown`) lives in TypeScript; the phone will need it too, so move it to the core. **Done** `bd59ce2`.
- Pairing the CLI with a key generated on the web needs the key copied by hand (documented in the README). **Won't do** (documented; `prio join` since `53dc12c` makes the paste easier).

## Deferred from the deferred pass

Known, deliberate leftovers from this pass's reviews. None blocks phase 3.
- A timed repeat created inside a DST gap stays at the shifted time afterwards (each successor is computed from the previous instance, which is already shifted). The fix needs a stored wall time, which conflicts with the spirit of v1 §7.4.
- The calendar-today e2e (`calendar today follows engine clock`) cannot separate the page clock from the engine clock, because there is no worker `today` op and `page.clock` moves both. It guards the ring and the month only.
- The has-subtasks repeat refusal still surfaces at save (as a snackbar), not in the repeat dialog: the editor's `checkRepeat` does not know the task has subtasks.
- The account-switch rebuild with unsynced edits uploads trashed (deleted) records too. **Done** `0a596c0` (the rebuild imports live records only).
- The "no sync requests in local mode" e2e waits 65 s (past the worker's 60 s timer), which adds a minute to every run (`apps/web/e2e/join.spec.ts`).
- The `testTz` e2e hook replaces what the worker reads as the machine's zone, so it does not cover the browser's own zone lookup (`Intl`), only the worker's follow-up.

## Deferred in phase 3

Minor findings from the phase-3 reviews, none blocking. Each line gives where to look. Grouped by area. Items a later task fixed are left out. Differences from Google that are deliberate are in `phase3-differences.md`, not here. Paths are under `apps/mobile/` unless noted.

Rust bridge (`rust/`)
- `watch_changes` wiring, the `BridgeResult` alias versus frb's own, a lingering `spawn_watch` thread, reverse DTO conversions that only tests use (could be `cfg(test)`), and the uuid `v4` feature: small cleanups from Task 1 (`rust/src/`).
- `debug_open_count()` is always compiled, not behind `debug_assertions` as briefed (a deliberate deviation so the integration tests can read it in profile builds).
- A retried boot after a partial `_start` adds a second lifecycle listener, settings listener and tz channel handler (`lib/main.dart`, `lib/src/boot_guard.dart`).
- `watch_changes` forwarding threads end only at the first revision after the listener is gone (`rust/src/engine.rs`); `generate_key` uses `expect` on OS randomness (acceptable, frb turns it into an exception).

Mobile UI
- Dart-side list-name trim is missing (the core rejects it, the message is generic) (`lib/src/ui/lists/new_list_screen.dart`).
- `new_list_screen._done` catches only `PrioException`; other errors leave `_busy` true.
- Add sheet: pressing back during `_busy` discards the draft while `AddTask` may still land (`lib/src/ui/task/add_task_sheet.dart`). The detail page's draft is not merged with changes that synced in meanwhile (stale base) (`task_detail_screen.dart`).
- No accessibility move actions for reordering (`keyMove` is unused) and no cross-list drag; a one-frame snap-back flicker on drop (`reorderable_tasks.dart`, `lib/src/util/moves.dart`; its cross-list branch is untested).
- Lazy-list drag: `_builtRows` assumes a contiguous built range; per-move O(n) `computeDrop` allocations are unbenchmarked; no test for primary-pointer cancel.
- The tab indicator follows the pager only on settle, and a same-count list replace may flicker for one frame (`lib/src/ui/home/home_screen.dart`).
- The draft hash built from `repeatSummary` is lossy (`task_detail_screen.dart`); the `_complete` failure text is generic.
- `mounted` checks after awaits in the drag handlers are thin (`reorderable_tasks.dart`).
- Large text scale: fixed 40 dp calendar rows clip, and the date dialog's time row (`date_time_picker.dart:186`) overflows by about 50 px at 2x.
- Dialog buttons: Prio-own dialogs use `FilledButton` to confirm, Google-parity ones two `TextButton`s (not in `phase3-differences.md`). Two date/time label paths remain (`date_labels.dart` 12 h versus `MaterialLocalizations`, and the Repeats "Starts" label and pickers). The list menu sheet uses 56 dp plain rows. Weekday circles (40 dp) and calendar cells are under 48 dp.
- Accessibility: task rows say "Mark complete" without the title and the star tooltip reads as state; tasks have no TalkBack reorder; the Repeats error and Create-key "Setting up sync" are not live regions; the date and key dialogs have no `semanticLabel`.
- Reorder: a drag target can be stale after a sync lands mid-drag (recompute post-frame in `didUpdateWidget`), `_primary` is not reset when a drag is cleared, and the row `GlobalKey`s lack `findChildIndexCallback` (`reorderable_tasks.dart`).
- Missing `mounted` checks in `_pickStart`/`_pickEnd`/`_pickTime` (`repeat_dialog.dart`) and `_grant` (`permissions_screen.dart`); tab label "1 active tasks" plural; the Starred tab is a non-lazy list; the detail bottom bar rides above the keyboard; `_onBar` captures a controller that may be replaced (`home_screen.dart`).
- `SettingsTile` lives in `settings_screen.dart` and `permissions_screen.dart` imports it; some import orders are off.
- `delete_all_completed_confirms` in `test/ui/lists_test.dart` is misnamed (the ledger flagged the name).
- Thin tests: FAB size, tab and chip weight, `deadlineIcon` and no-star-on-completed are only pinned by the goldens; no keyboard test on the detail page; no test that tapping the Repeats "After" field focuses it; `presetLabel`/`repeatLabel` untested; `dark_theme_builds` is thin.
- The deadline icon is `Icons.ads_click`, the nearest stock icon to Google's (parity note, not a bug).
- The app is English-only: `lib/src/util/date_labels.dart` hard-codes English. A localisation pass is needed before any non-English release.

Reminders and background (`lib/src/reminders/`, `lib/src/background/`)
- The midnight timer is not re-armed on a live zone change, only on the next refresh, and that is untested (`reminder_scheduler.dart`). `DeviceTz.apply` has no overlap guard and an unhandled `setTz` failure; a failed `apply()` on resume is swallowed silently (`lib/src/state/device_tz.dart`).
- Posted notifications older than 48 h are not cleaned up.
- A reminder due while the phone was off is posted late at the next replan or periodic run only if the OS still holds its timer (the plugin's boot receiver otherwise re-fires it at once without the "Late:" prefix); a reminder whose exact-alarm permission was revoked is dropped by the plugin at boot.
- Sync controller: the 60 s tick and resume set `_pending` during a hung sync (back-to-back syncs, status flaps `syncing`/`offline`); an abandoned run that later succeeds never updates `lastSynced`, and `bounded` logs "boot: sync timed out" for it (`sync_controller.dart`, `bounded.dart`).
- `AppSettings.reload` and `saveShown` notify on every call (string lists never compare equal), so each replan rebuilds the root `MaterialApp`; a `changes()` stream error has no `onError`; `cancelAll()` then `schedule()` in a replan is not atomic (`settings.dart`, `engine.dart`, `reminder_scheduler.dart`).
- `saveShown` read-modify-write is not atomic across the UI and background isolates (no cross-isolate lock); armed timers are last-writer-wins and can drop entries. The re-fire window is small (`reminder_scheduler.dart`).
- `Workmanager.initialize` failure is only logged and leaves no listener (`background.dart`).
- Mark completed from a notification: a replay can re-complete after the user uncompleted in the app (narrow window), and an `exec` failure after open drops the action (`pending_actions.dart`).
- `permission_handler` is pinned to 12.0.1 because 13.x fails on AGP 8.11.1; revisit when AGP is bumped.
- `_ready` waits 10 s while init allows 20 s (`lib/src/reminders/notifier.dart`, `lib/main.dart`).
- Test fragility: `tap_opens_task` depends on order through shared prefs; `worker_tap` is uiautomator-sensitive; `FakePolicy` uses a 60 s late threshold against the core's 5 minutes.

Sync and onboarding
- `storeKey` has a retry gap if `lastClientId` is written after the key and fails in between (`lib/src/state/settings.dart`, `sync_controller.dart`); duplicate catch branches in the settings flow.
- Tests assert `backend.value` rather than `KeyStore.write`; settings tests do not prove persistence (singleton prefs); `join_holds_syncs` uses real delays; untested: missing key gives an error, a queued re-sync, a malformed key at backfill.
- `holdForJoin` skips pending work when the body throws; settings setters write behind.
- QR scan, import and create-against-server were not verified on the emulator (the camera is not scriptable); verify on the Pixel.
- `nextHalfHour`, `civilToIso` and `weekdayOf` were not ported from the web; port them with the web test cases if the UI needs them.

Performance
- Raster and jank bounds are enforced only on physical devices (the emulator's software renderer sets a floor above them), so they are printed, not asserted, on emulators. The owner's Pixel run is pending (`integration_test/perf_test.dart`).
- Lazy lists keep drag with an accepted deviation: drop math uses flat row data (no estimated extents) plus a nearest-built-row guard.

Web image and CI (`deploy/web/`, `.github/workflows/ci.yml`)
- The nginx 1.27 pin ages (Renovate should bump it); `wasm-pack` is installed with `cargo install` in the image build, which is slow; the push step is a second build (rely on the cache); IPv4 only; errors before the first `location` lack the security headers.
- The image build was verified only in CI at deploy time (Task 14), not locally (no Docker on the dev machine).
- A debug-signing warning prints on every Gradle configure when `key.properties` is absent, and a release then signs with the debug key silently; consider failing when an opt-in flag is set (`android/app/build.gradle*`).
- No clickjacking protection: the CSP has no `frame-ancestors` (the CI check needs header == meta); add `X-Frame-Options: DENY` with its own assertion (`deploy/web/security-headers.conf`).
- The CI jobs `web-image`, `mobile`, `android-emulator` and `ios` have never run on GitHub; push a throwaway PR first. `cargo install flutter_rust_bridge_codegen` is uncached. GHCR package visibility is an owner step. Image bases are unpinned (`rust:1-bookworm`, NodeSource setup script).
- ~~Whether a scheduled reminder fires from the R8-minified release APK is unverified.~~ Checked on a Pixel 10a on 2026-12-07. It didn't: resource shrinking dropped `ic_stat_prio`. Fixed in #15 (`res/raw/keep.xml`), and the reminder and Mark completed now work from the signed APK. iOS has no `BGTaskSchedulerPermittedIdentifiers`, so background work is Android-only.

Docs and tests
- Goldens are Windows-only (`test/goldens`); CI excludes the `golden` tag, so a rendering regression in CI is not caught.
- `tool/e2e.sh` hardcodes `10.0.2.2:9` for the unreachable-server scenario; the offline test comment overstates what it proves; `kill_runner` on Linux is untested; `dart format` churn in a few generated-adjacent files.

Measured on the owner's Pixel 10a (2026-12-07; 120 Hz, profile build)
- Scroll smoothness misses its budget. `scroll_smooth` allows at most 5% of frames over 16 ms; three runs had 30, 37 and 39 of about 560 (5.4–6.9%). Average build was 3.5–3.8 ms and raster 2.2–2.5 ms, and the worst build was 18–28 ms, so the misses are occasional spikes, likely rows built mid-scroll. Profile it with DevTools before changing the list. Open-list time passes: the median is 39 ms against a 100 ms budget.
- `tool/e2e.sh perf` on a phone uninstalls an installed release build (different signature) and clears its data, so the phone has to join again afterwards. Use a spare device, or reinstall the release APK and join again.
