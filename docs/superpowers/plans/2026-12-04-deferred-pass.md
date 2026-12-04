# Deferred-Items Pass Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Before phase 3, clear the deferred review findings from phases 1 and 2, and add local-only use, with a join flow that offers merge, keep this device's tasks, or keep the server's tasks.

**Architecture:**
- **Rules in the core:** every rule goes into `prio-core`, so that the phone inherits it. That covers the join modes, the reminder policy, time-zone changes and the stricter parsing.
- **Pass-through layers:** `prio-wasm` and the CLI just expose those rules. The web worker stores the device mode and runs the flows, and React only renders them.

**Tech Stack:**
- Rust: prio-core (TaskChampion `=3.2.0`), prio-wasm (wasm-bindgen, ts-rs), prio-cli (clap).
- Web: React 19, MUI 9, Vite, Vitest, Playwright.

**Spec:**
- **Local-only:** `docs/superpowers/specs/2026-12-04-local-only-design.md` ("the design"). Read it in full before Tasks 5 to 8.
- **Everything else:** `docs/superpowers/handoff-deferred-pass.md` (B, C and D) and `docs/superpowers/plans/2026-12-03-phase1-followups.md` (the source entries). The triage results are in the appendix of this plan.
- **Binding background:** `docs/superpowers/specs/2026-12-03-prio-v1-design.md`, `docs/superpowers/specs/2026-12-03-phase2-web-design.md` and `docs/superpowers/phase2-differences.md`. Don't "fix" any listed Google difference.

## Global Constraints

- **Repo and branch:** worktree `C:\Users\<you>\Code\worktrees\prio-main`, branch `deferred-pass`.
  - Never touch `C:\Users\<you>\Code\Prio-Client` (another branch, with the owner's local changes), and never open its `Tasks.json`.
  - Synthetic fixtures only.
- **Everything from the phase-1 and phase-2 plans' Global Constraints still holds:**
  - TaskChampion `=3.2.0` and the `prio.` key prefix;
  - typed errors (`PrioError`), and **no panic on stored or synced data**;
  - no business rules in TypeScript, except date *labels* in `apps/web/src/lib/dateLabels.ts`;
  - one engine per origin;
  - same-origin `/sync`.
- **Commits:**
  - Stage only the files you changed (`git add <paths>`); the repo has untracked scratch dirs.
  - Commit messages end with:
    ```
    Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
    Claude-Session: https://claude.ai/code/session_014Z6uUFE8tqhEmiUs1QwpiV
    ```
  - Commits are signed via 1Password. If `git commit` fails because of signing, retry once, then use `git -c commit.gpgsign=false commit ...`.
  - Never `--no-verify`, never change git config, never push.
- **Full checks:**
  - Rust, from the repo root: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
    - Sync-server tests need `PRIO_SYNC_URL=http://127.0.0.1:8080`, with `~/.cargo/bin/taskchampion-sync-server --listen 127.0.0.1:8080 --data-dir <tmpdir>` running.
    - Check whether one is already listening before starting another.
  - Web, in `apps/web`: `npm run lint && npx tsc -b && npx vitest run`.
  - Playwright: `npx playwright test <spec> --project=chromium` per task. The full run (all browsers plus `visual`) is for the final task only, because it takes about 20 minutes.
- **WASM builds** (needed by `npm run wasm` and any e2e run):
  - Put `C:/Users/<you>/AppData/Local/Android/Sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/windows-x86_64/bin` first on PATH.
  - Set `CC_wasm32_unknown_unknown=clang` and `AR_wasm32_unknown_unknown=llvm-ar`.
- **Generated TS types:**
  - After changing a ts-rs type, regenerate with the project's existing ts export test (`cargo test -p prio-core --features ts`, see `crates/prio-core/src/ts.rs`).
  - Commit the regenerated files in `apps/web/src/core/generated/`.
- **Visual baselines:** any intended UI change needs `npx playwright test --project=visual --update-snapshots=all`. Look at each changed PNG before committing it.
- **Out of scope:** the worker's CSP header and SharedWorker version skew (phase 4), and touch dragging on the web.

## Review Focus

1. **A device turns sync off, makes tasks, and turns it back on with the same key:** no three-way question, the new tasks upload, and nothing else changes. Test: Task 6, `rejoin_same_account_is_plain_sync`.
2. **Retrying a join after the network dropped part-way** must reach the same end state, and must never delete the account's lists as "duplicates". Test: Task 6, `merge_retry_after_failure_converges`.
3. **A fresh device joining an account with a customised My Tasks name** must keep the account's name on every device, whatever the operation timestamps. Test: Task 6, `fresh_join_keeps_account_meta`.
4. **Travelling with the tab open:** after the time zone changes, "today", reminders and new tasks use the new zone without a reload. Test: Task 4, `set_tz_rebuilds_views`; Task 10, `time zone change applies without reload`.
5. **A local-only browser never contacts `/sync`**, not on focus, edit, interval or reload. Test: Task 8, `local only makes no sync requests`.

---

## File Structure

```
crates/prio-core/src/order.rs          midpoint iterative/capped
crates/prio-core/src/repeat.rs         strict RRULE parsing, UTC UNTIL, doc comments, tests
crates/prio-core/src/sync.rs           error mapping 404/429, URL host check
crates/prio-core/src/views.rs          "My Tasks"-named record, lists() perf, reminder hiding by fire date
crates/prio-core/src/reminders.rs      NEW: reminder policy (plan, late, prune)
crates/prio-core/src/store/mod.rs      ensure_meta, set_tz, record export/import, own-record queries
crates/prio-core/src/store/tasks.rs    push_successor reopen rules
crates/prio-core/src/join.rs           NEW: probe_remote, JoinMode, JoinCheck, join algorithms
crates/prio-core/src/engine.rs         no-op publish, Arc index, set_tz, check_join/join, storage wipe
crates/prio-core/tests/sync_multi.rs   join tests against the sync server
crates/prio-wasm/src/lib.rs            setTz, planReminders, checkJoin, join, onChange errors
crates/prio-cli/src/main.rs            join command, resolve_list, --parent, strict dates, last_client_id
apps/web/src/engine/core.ts            device mode, lastClientId, local mode scheduler, tz refresh, new ops
apps/web/src/engine/rpc.ts             new ops and SyncState, toErrorBody kind check
apps/web/src/app/App.tsx, SyncStatus.tsx, onboarding/Welcome.tsx, settings/KeyPanel.tsx, settings/SyncPanel.tsx (NEW),
  onboarding/JoinFlow.tsx (NEW), state/useDeviceMode.ts (NEW, replaces useKeyInfo usage in Gate)
apps/web/src/reminders/*               thin wrapper over core planReminders
docs/...                               v1 spec §8.1, phase-3 handoff, phase2-differences, follow-ups status
```

---

### Task 1: Core robustness on synced data, and sync errors

**Files:**
- Modify:
  - `crates/prio-core/src/order.rs`
  - `crates/prio-core/src/store/mod.rs` (ensure_meta and its tests)
  - `crates/prio-core/src/views.rs` (`entries`)
  - `crates/prio-core/src/sync.rs`
  - `crates/prio-core/src/index.rs:30` (comment)
- Test: in the same files.

**Interfaces:**
- Consumes: none.
- Produces: no new public API. `SyncKey::decode` now also rejects a URL with no host.

- [ ] **Step 1: Write failing tests**
  - **`order.rs`:**
    - `midpoint_long_keys_no_stack_overflow`: `midpoint(Some(&"a".repeat(100_000)), Some(&("a".repeat(100_000) + "b")))` returns a key strictly between the two, without overflowing the stack.
    - `midpoint_handles_adversarial_synced_keys`: for synced keys such as `""`, `"\u{0}"`, equal bounds and reversed bounds, `midpoint` returns `Some`, or whatever the function's existing contract says (read it first). It never panics.
  - **`store/mod.rs`:** `ensure_meta_with_non_meta_record_at_meta_uuid`. Commit a plain task (title "x", no `prio.schema`) at `META_UUID` through raw TaskChampion ops, then call `Store::open`. Assert that open succeeds without calling `create` on the existing uuid, and that the meta fields are written onto it, so that the index has a meta with `schema == 2`.
  - **`views.rs`:** `synced_record_named_my_tasks_does_not_duplicate`. Build an index with a list record named "my tasks " (other case, trailing space). Assert that `lists()` has exactly one entry whose name is the meta's My Tasks name, and that tasks whose list is `Named("my tasks")` show up in My Tasks' view.
    - Read `views.rs:52-65` and `views::list_view` first, to see how named lists resolve. Then pick the smallest rule that makes this hold: a list name equal (normalised) to the current My Tasks display name resolves to My Tasks.
  - **`sync.rs`:**
    - `decode_rejects_url_without_host`: `http://` and `https:///x` are rejected with "invalid sync key: …".
    - `status_404_and_429_are_unreachable`: `classify` on `Error::Server("<url> responded with 404 Not Found")` and `"… 429 Too Many Requests"` gives `Unreachable`. Match the existing `http_status` parser.
- [ ] **Step 2: Run them and see them fail**
  - Run: `cargo test -p prio-core midpoint_ ensure_meta_with synced_record_named decode_rejects status_404`
  - Expected: FAIL. The midpoint test may stack-overflow, which counts as a fail.
- [ ] **Step 3: Implement**
  - **`midpoint`:** iterative, with the same results as today for normal keys. Existing order tests must still pass.
  - **`ensure_meta`:** when the record at `META_UUID` exists but doesn't parse as `Record::Meta`, write the meta fields onto it with `TaskData` from `load_data` instead of `TaskData::create`.
  - **`classify`:** 404 and 429 map to `Kind::Unreachable`.
  - **`OutOfSync`:** stays `Rejected`. Add a comment that it means the server's version chain lost this replica's base, which a retry doesn't fix. The join's rebuild (Task 6) is what avoids it when switching accounts.
  - **`decode`:** parse out the host (everything after `://` up to `/`, `?` or `#`) and reject an empty one with `bad("server URL has no host")`.
  - **`index.rs:30`:** comment that the meta record is unique (`META_UUID`), so the order of "last wins" doesn't matter.
- [ ] **Step 4: Run the full Rust check.** Expected: all green.
- [ ] **Step 5: Commit** with message `fix(core): never panic on long order keys; meta, My Tasks name and sync error edge cases`.

---

### Task 2: Repeat rules: strict RRULE parsing and successor reopening

**Files:**
- Modify:
  - `crates/prio-core/src/repeat.rs`
  - `crates/prio-core/src/store/tasks.rs` (`push_successor`, around lines 265 to 290)
- Test: the same files.

**Interfaces:** none new.

- [ ] **Step 1: Write failing tests**
  - **`repeat.rs`, parsing:**
    - `rrule_duplicate_part_rejected`: `FREQ=DAILY;FREQ=WEEKLY` and `FREQ=DAILY;INTERVAL=2;INTERVAL=3` return the existing "malformed rule" result. Read how a malformed rule is represented now, `None` or `Err`, and keep that representation.
    - `rrule_until_trailing_garbage_rejected`: `UNTIL=20270101xyz` is malformed. These are accepted: `UNTIL=20270101`, `UNTIL=20270101T000000`, `UNTIL=20270101T235959Z`.
    - `rrule_utc_until_converted_to_local`:
      - With tz `America/Los_Angeles`, `UNTIL=20270102T050000Z` is 2027-01-01 21:00 local, so a daily rule starting 2026-12-30 produces its last date on 2027-01-01, not 2027-01-02.
      - With `Pacific/Auckland`, `UNTIL=20270101T120000Z` is 2027-01-02 01:00 local, so the last date is 2027-01-02.
  - **`repeat.rs`, coverage:**
    - `dst_gap_timed_repeat`: a daily 02:30 repeat in `America/New_York` across 2027-03-14 resolves like the rest of the code (read `local_instant` for how a gap resolves) and never panics.
    - `dst_ambiguous_timed_repeat`: the same for 01:30 on 2027-11-07. It takes the earlier instant, or whatever the existing rule says.
    - `yearly_feb_29`: yearly from 2028-02-29 next falls on 2032-02-29, per RFC 5545, which skips invalid dates. If the code does something else today, keep it but state it in the test name and a comment, and flag it in your report.
    - `interval_gt_1`: weekly with INTERVAL=2 on MO,TH.
    - `timed_with_count_and_until`: `When::At` with COUNT=3, then with UNTIL.
- [ ] **Step 2: Run them.** Expected: the parsing tests FAIL. The coverage tests may pass already; if one fails, it found a bug, so fix the bug.
- [ ] **Step 3: Implement**
  - Strict part parsing: reject duplicate keys, and accept only the exact `UNTIL` shapes above.
  - Convert a `Z` UNTIL to local with the rule's tz.
  - Doc comments:
    - on `next_when`, saying when it returns `None`;
    - on the `all(3)` call, saying why 3.
  - Replace the `with_ymd_and_hms_helper` trait with a plain helper fn.
  - Rename the test variable `bad` that shadows fn `bad`.
- [ ] **Step 4: Write failing tests for `push_successor`** in `store/tasks.rs`:
  - `reopen_successor_keeps_its_edits`: complete repeating task A, which makes successor S. Retitle S to "edited" and set its notes. Uncomplete A, which deletes S, then complete A again. The reopened S still has the title "edited" and its notes, and only its status, date and order fields are restored.
  - `user_deleted_successor_not_reopened`: complete A, which makes S. Then `DeleteTask S` (the user's own delete). Uncomplete A, then complete A again. A **new** successor is created (a different id from S), and S stays deleted.
    - To tell the two kinds of deleted successor apart: read how uncomplete deletes the successor (`tasks.rs`). Mark a successor deleted *by uncomplete* with a new key `prio.auto_deleted = "1"`, written alongside the status change and cleared when it's reopened. Only such successors are reopened.
    - Add the key to `keys.rs`.
- [ ] **Step 5: Implement.** When reopening, set only `status`, `scheduled`/`prio.allday` and `prio.prev`, and clear `prio.auto_deleted`. Don't `put` the whole previous record.
- [ ] **Step 6: Run the full Rust check.** Expected: green.
- [ ] **Step 7: Commit** with message `fix(core): strict RRULE parts and UNTIL; reopening a successor keeps edits and skips user deletes`.

---

### Task 3: The reminder policy moves into the core

**Files:**
- Create: `crates/prio-core/src/reminders.rs`, registered in `lib.rs`.
- Modify:
  - `crates/prio-core/src/views.rs` (`reminders`)
  - `crates/prio-wasm/src/lib.rs`
  - `apps/web/src/reminders/scheduler.ts`, `shown.ts`, `useReminders.ts`, `scheduler.test.ts`
  - `apps/web/src/core/generated/*` (regenerated)
- Test: `reminders.rs` unit tests, `views.rs`, `scheduler.test.ts`.

**Interfaces:**
- Produces, in Rust (`prio_core::reminders`):
  ```rust
  pub const LATE_WINDOW: chrono::Duration;   // 1 hour
  pub const LATE_AFTER: chrono::Duration;    // 5 minutes
  pub const SHOWN_KEEP: chrono::Duration;    // 48 hours
  pub fn reminder_key(r: &Reminder) -> String;   // same string as today's TS: task uuid + fire_at RFC 3339 as serialized
  #[derive(Serialize, TS)] pub struct FireNow { pub reminder: Reminder, pub late: bool }
  #[derive(Serialize, TS)] pub struct Timer { pub reminder: Reminder, pub in_ms: i64 }
  #[derive(Serialize, TS)] pub struct ReminderPlan { pub fire_now: Vec<FireNow>, pub timers: Vec<Timer> }
  pub fn plan(list: &[Reminder], now: DateTime<Utc>, shown: &HashMap<String, i64>) -> ReminderPlan;
  pub fn prune_shown(shown: HashMap<String, i64>, now: DateTime<Utc>) -> HashMap<String, i64>;
  ```
- Produces, in WASM (static functions):
  - `planReminders(list_json, now_ms, shown_json) -> plan json`;
  - `pruneShown(shown_json, now_ms) -> json`;
  - `reminderKey(reminder_json) -> string`.
  - Malformed JSON gives a JsError, like the other wrappers.

- [ ] **Step 1: Write failing tests**
  - Port every case in `apps/web/src/reminders/scheduler.test.ts` to Rust tests in `reminders.rs`, with the same values. It covers the window edges, shown skipping, late at 5 min and pruning at 48 h.
  - In `views.rs`, `successor_reminder_fires_on_time`:
    - A repeating timed task is completed at 2026-06-01 09:00, so its successor fires at 2026-06-02 09:00.
    - `reminders(index, from = 2026-06-02 08:00Z, to = 2026-06-02 12:00Z, …)` in UTC includes the successor.
    - Today it's hidden, because `today` is taken from `from`, an hour before the window. Pick the instants so that `from`'s date is the day before the fire date: use from = 2026-06-01 23:30Z, with fire at 2026-06-02 00:15Z.
- [ ] **Step 2: Run them.** Expected: FAIL (the module is missing, and the successor is hidden).
- [ ] **Step 3: Implement**
  - Write `reminders.rs`.
  - In `views::reminders`, judge hiding per task against the local date of its own `fire_at`, not `from`.
  - Add the WASM functions.
- [ ] **Step 4: Web**
  - `scheduler.ts` keeps its exported names but calls the WASM statics. The constants are re-exported from the core values, or deleted if unused.
    - The page thread can't load WASM, so check where `planReminders` runs first. If it runs in the page, route it through the worker with a new RPC op `planReminders`. Move the other two functions the same way.
  - `scheduler.test.ts` becomes a thin test that the wrapper forwards, or is deleted with its cases now in Rust; say which in the commit.
- [ ] **Step 5: Check.**
  - Run the full Rust check, the web check, and `npx playwright test e2e/reminders.spec.ts --project=chromium`.
  - Expected: green.
- [ ] **Step 6: Commit** with message `refactor: reminder policy lives in the core; successors remind on time`.

---

### Task 4: Engine: time-zone changes, no-op publishing, cheaper snapshots and lists

**Files:**
- Modify:
  - `crates/prio-core/src/engine.rs`
  - `crates/prio-core/src/store/mod.rs`
  - `crates/prio-core/src/views.rs` (`entries`, `summarize`, `norm_key`)
  - `crates/prio-wasm/src/lib.rs`
  - `apps/web/src/engine/core.ts`, `apps/web/src/engine/time.ts`, `apps/web/src/lib/dateLabels.ts`
- Test: `engine.rs`, `views.rs`, `apps/web/src/engine/*.test.ts` if present, `e2e/engine.spec.ts`.

**Interfaces:**
- Produces:
  - `Engine::set_tz(&self, tz: Tz) -> Result<()>`: republishes only if the tz changed.
  - `Store::set_tz(&mut self, tz: Tz) -> Result<()>`: rebuilds the index.
  - `Shared` keeps the snapshot as `Arc<Index>`, and the store publishes without a deep clone.
  - WASM: `PrioWasm::set_tz(&self, tz: String) -> Res<()>`, exported to JS as `setTz`.
  - TS: the worker reads `Intl.DateTimeFormat().resolvedOptions().timeZone` freshly via a `currentTz()` function. It calls `prio.setTz` when that differs from the last one, before every request it handles and on each port's `visibilitychange` message, if the protocol has one; otherwise just before each request.

- [ ] **Step 1: Write failing tests (Rust)**
  - `set_tz_rebuilds_views` (engine): open in memory with UTC, create a task dated today in Pacific/Kiritimati terms, `set_tz(Pacific/Kiritimati)`. Assert that `snapshot().tz` changed, that the revision went up by exactly 1, and that a second `set_tz` with the same zone leaves the revision unchanged.
  - `noop_command_does_not_publish` (engine): `Rename` My Tasks to its current name (or any command whose result leaves the `Index` equal) leaves `revision()` unchanged.
  - `lists_linear` (views): 2,000 lists × 20,000 tasks; `lists()` finishes in under 200 ms in release. Mark it `#[ignore]` unless the `perf` test pattern is used; follow `tests/perf.rs`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement**
  - **Publishing:** publish only when `index != before`. That's cheap, because `Index` is `PartialEq`.
  - **Snapshots:** make the store own `Arc<Index>`, and replace it on refresh, so that publishing is an `Arc` clone.
  - **Engine wiring:** add `Msg::SetTz`.
  - **`lists()`:** one pass over tasks, building per-norm counts, then entries. `norm_key` must not allocate per comparison.
  - **cfg gating:** where `engine.rs` gates on `not(target_arch = "wasm32")` for native-only items (lines about 207 and 227), use `feature = "native"` consistently, if the crate's feature layout allows it. If it doesn't, leave it and say why in the report.
- [ ] **Step 4: Web**
  - Use `currentTz()` in `core.ts` in place of the module-level `tz` everywhere (`todayIn`, `msUntilMidnight`, open).
  - Remove the duplication between `engine/time.ts` `parts` and `lib/dateLabels.ts` `zonedParts`: one implementation, imported by both.
- [ ] **Step 5: Check.** Run the full Rust check and the web check. Expected: green.
- [ ] **Step 6: Commit** with message `fix(engine): follow time-zone changes; skip no-op publishes; cheaper snapshots and lists`.

---

### Task 5: Join building blocks: probe, own records, and storage wipe/rebuild

Read the design §3, §5.2 and §5.3 first.

**Files:**
- Create: `crates/prio-core/src/join.rs`, registered in `lib.rs`.
- Modify:
  - `crates/prio-core/src/store/mod.rs`
  - `crates/prio-core/src/engine.rs` (storage factory, wipe and reopen)
- Test: `join.rs` unit tests (in-memory), `crates/prio-core/tests/sync_multi.rs` (probe against the server).

**Interfaces:**
- Produces, in `prio_core::join`:
  ```rust
  pub struct RemoteSummary {
      pub record_uuids: HashSet<Uuid>,           // every record on the server except META_UUID, deleted ones included
      pub has_data: bool,                        // ≥1 non-deleted task or list record
      pub tasks: usize, pub lists: usize,        // non-deleted counts, for the UI
      pub meta: Option<MetaRecord>,              // server's meta, if it has one
      pub list_entries: Vec<(String, Option<String>)>, // (norm name, order) of server lists, incl. names only on tasks; deleted records excluded
  }
  pub async fn probe_remote(cfg: &SyncConfig) -> Result<RemoteSummary>;
  ```
  - It uses a bare `Replica<InMemoryStorage>`: no `Store::open` and no `ensure_meta`, so it commits nothing and uploads nothing.
  - It builds the summary with the existing `parse_record` and `Index::from_records` and `views::entries`. Expose a crate-private helper there if needed.
- Produces, on `Store<S>`:
  - `pub(crate) async fn own_records(&mut self, remote: &HashSet<Uuid>) -> Result<HashMap<Uuid, TaskData>>`: local records whose uuid isn't in `remote`, excluding `META_UUID`.
  - `pub(crate) fn has_data(records) -> bool`: at least one non-deleted task or list record. Completed tasks count.
  - `pub(crate) async fn export_all(&mut self) -> Result<Vec<(Uuid, HashMap<String,String>)>>`: every record, including meta and deleted ones.
  - `pub(crate) async fn import_as_new(&mut self, recs: Vec<(Uuid, HashMap<String,String>)>) -> Result<()>`: commits Create plus one Update per property for each record, with no undo point.
  - `pub(crate) async fn write_meta(&mut self, meta: &MetaRecord) -> Result<()>`: writes every meta field, with no undo point.
- Produces, in the engine:
  - The owner can **wipe**: it drops the store, destroys the storage, recreates empty storage of the same kind, and reopens. If the owner needs data to survive the wipe (the rebuild), it exports before the wipe and calls `import_as_new` after.
  - Storage-specific wipes:
    - In memory: a new `InMemoryStorage`.
    - SQLite: delete the `taskchampion.sqlite3` file in the data dir. Check the file name in TaskChampion 3.2.0's `SqliteStorage::new`.
    - IndexedDB: `indexedDB.deleteDatabase(name)` via `web_sys`, awaited. Then `IndexedDbStorage::new(name)`. If any other connection blocks the delete, return `PrioError::Storage`. The worker is the only connection, because there is one engine per origin.
  - To support this, `Engine::start` takes a factory that can be called more than once (`Fn`, not `FnOnce`) plus a `wipe` function.
  - These are internal: `Msg::Wipe { keep_data: bool }`. Task 6 is the only caller.
- Error behaviour: if the wipe fails after the export, the owner keeps the old store open and returns the error. The export is held in memory only.

- [ ] **Step 1: Write failing tests**
  - **`join.rs`, in memory:**
    - `has_data_rules`: false for a fresh store, a meta-only store, and a store whose only task is deleted. True for one open task, one completed task, and one list record.
    - `own_records_excludes_remote_and_meta`.
  - **`engine.rs`:**
    - `wipe_empties_store`: in memory. After a wipe, `snapshot()` has no tasks and a default meta, and the revision went up.
    - `wipe_keep_data_rebuilds_unsynced`: in memory. Create two tasks and a list, then sync to a test server (use `sync_url()`, and skip without one). Wipe with `keep_data`. Then the same ids and fields are present, and `Replica::num_local_operations() > 0`, so everything will upload again. The base version is reset (NIL).
    - Native SQLite: `wipe_sqlite_deletes_file`.
  - **`sync_multi.rs`:**
    - `probe_new_key_is_empty_and_uploads_nothing`: probe a fresh key, then probe again with a second fresh replica. Both say `has_data == false` and `record_uuids.is_empty()`. Then check that a device that syncs that key and calls `num_local_operations` sees no versions. The simplest check: a new `Device` syncing that key gets `SyncOutcome.changed == false`.
    - `probe_sees_tasks_and_deletes`: device A adds a task and syncs, so the probe has data, with tasks == 1. A deletes the task and syncs: `has_data == false`, and the uuid is still in `record_uuids`.
    - `probe_reports_meta_and_lists`: A renames My Tasks to "Inbox" and creates "Work", then syncs. The probe's `meta.my_tasks_name == Some("Inbox")`, and `list_entries` contains "work".
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces above.
- [ ] **Step 4: Check.** Run the full Rust check with `PRIO_SYNC_URL` set. Expected: green.
- [ ] **Step 5: Commit** with message `feat(core): probe a sync key without writing; own-record queries; engine storage wipe and rebuild`.

---

### Task 6: Join modes in the core

Read the design §5.3 again. It is the algorithm.

**Files:**
- Modify:
  - `crates/prio-core/src/join.rs`
  - `crates/prio-core/src/engine.rs`
  - `crates/prio-core/src/ts.rs` (export the new types)
- Test: `crates/prio-core/tests/sync_multi.rs`.

**Interfaces:**
- Consumes: everything Task 5 produces.
- Produces:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)] #[cfg_attr(feature="ts", derive(TS), ts(export))]
  pub enum JoinMode { Merge, KeepLocal, KeepRemote }
  #[derive(Debug, Clone, PartialEq, Serialize)] #[cfg_attr(feature="ts", derive(TS), ts(export))]
  pub struct JoinCheck { pub ask: bool, pub same_account: bool, pub remote_tasks: usize, pub local_tasks: usize }
  impl Engine {
      pub async fn check_join(&self, cfg: SyncConfig, last_client_id: Option<Uuid>) -> Result<JoinCheck>;
      /// `mode` may be None only when check_join would say ask == false; otherwise InvalidInput("choose how to join").
      pub async fn join(&self, cfg: SyncConfig, last_client_id: Option<Uuid>, mode: Option<JoinMode>) -> Result<SyncOutcome>;
  }
  ```
- `check_join` decides as follows:
  - `same_account = last_client_id == Some(cfg.client_id)`.
  - `ask = !same_account && remote.has_data && has_data(own_records(remote.record_uuids))`.
- `join` re-probes internally, so it's retry-safe, then:
  - **Same account:** plain sync.
  - **Otherwise,** if the replica was synced before with another account (`last_client_id` is `Some` and different), rebuild first (wipe with `keep_data`), except for KeepRemote.
  - **KeepRemote:** wipe, write the remote meta, then sync. Do the same when this device has no own data: write the remote meta, then sync, with no wipe.
  - **Merge** (or no own data on one side): write the remote meta (if any). Hard-delete own list records whose norm name is in `remote.list_entries`. Reorder the remaining own list records after the remote's last ordered entry, keeping their relative order. All of that is one commit with no undo point. Then sync.
  - **KeepLocal:** hard-delete every uuid in `remote.record_uuids`, then rewrite this device's meta, so that the timestamps are fresh. One commit, then sync.
    - First check with a test that `Delete` ops for uuids this replica lacks upload and win.
    - If they don't, sync first, then delete, then sync again. Note which one in a code comment.
  - **Server has no data:** plain sync, but write the remote meta first if the server has one.
- The wire format: whoever stores `lastClientId` (the worker or the CLI) sets it after `join` or `sync` succeeds. The core doesn't store it.

- [ ] **Step 1: Write failing tests** in `sync_multi.rs`. The names come from the design §6. Use the existing `Device` helper, and add `Device::join(mode, last)` and a probe helper as needed. Assert on **ids**, not counts.
  - `new_key_with_local_tasks_uploads`: A has tasks offline. It joins a fresh key with mode None, and `check_join.ask == false`. B joins with None and sees the same task ids, list order and My Tasks name.
  - `join_asks_only_when_both_sides_have_data`: covers all four combinations of local data and server data. Also, same account with both having data gives `ask == false`.
  - `merge_combines_lists_and_keeps_account_layout`:
    - The server (A) has My Tasks renamed "Inbox", sort Date, and lists "Work" and "Errands", in the order Errands, Work.
    - B, offline, has "work" (lowercase), "Home" and tasks in each.
    - B merges. Then A and B both sync twice more.
    - Both see: the name "Inbox"; sort Date; one Work list; the order [Inbox?, Errands, Work, Home], in the account's existing order with Home last; every task id from both sides; and no deleted-but-visible duplicates.
  - `merge_retry_after_failure_converges`: B's merge fails at the sync step (point B at an unreachable URL for the first call, by making a `SyncConfig` with a bad port). Then B retries with the real URL. The end state is the same as above, and A's Work record is never deleted.
  - `keep_remote_discards_without_traces`: B has tasks offline and joins A's key with KeepRemote. B's ids are exactly A's ids. A syncs, and a fresh probe's `record_uuids` doesn't contain any of B's old uuids.
  - `keep_local_replaces_account`: A and C are synced with tasks. B joins with KeepLocal. Then A and C sync: they hold exactly B's ids, and the meta is B's.
  - `rejoin_same_account_is_plain_sync`: A turns sync off (no core action: just stop syncing), adds a task, then joins the same key with last = Some(key.client_id). `ask == false`, the task uploads, and A's other data is untouched (same ids, same list records).
  - `switch_account_merge_uploads_everything`: A is synced to key X with 3 tasks. It joins key Y, which has data, with Merge and last = Some(X.client_id). A probe of Y then contains all 3 of A's task uuids.
  - `fresh_join_keeps_account_meta`: A names My Tasks "Inbox" and syncs. Then wait 1 s, or construct things so that B's `ensure_meta` timestamp is later. B is fresh and joins with None. Both say "Inbox".
  - `join_without_mode_when_asking_is_invalid_input`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces, then regenerate the TS types.
- [ ] **Step 4: Check.** Run the full Rust check with `PRIO_SYNC_URL`. Expected: green.
- [ ] **Step 5: Commit** with message `feat(core): join a sync key with merge, keep local or keep remote`.

---

### Task 7: WASM and CLI surfaces, plus CLI fixes

**Files:**
- Modify:
  - `crates/prio-wasm/src/lib.rs`
  - `crates/prio-cli/src/main.rs`
  - `crates/prio-core/src/import_google.rs` (`clip_name`)
  - `README.md` (CLI section)
- Test:
  - `crates/prio-cli/tests/cli.rs`;
  - `crates/prio-wasm/tests/*` (follow the existing wasm tests);
  - the `import_google.rs` tests.

**Interfaces:**
- Consumes: Task 6's `check_join` and `join`.
- Produces:
  - **WASM:**
    - `checkJoin(key: string, lastClientId: string | null) -> JoinCheck json`;
    - `join(key: string, lastClientId: string | null, mode: "Merge" | "KeepLocal" | "KeepRemote" | null) -> SyncOutcome json`;
    - `onChange` logs listener exceptions with `web_sys::console::error_1` instead of dropping them.
  - **CLI:**
    - `prio join <key|-> [--merge | --keep-local | --keep-server]`. The flags are mutually exclusive.
    - The CLI stores `last_client_id` (a plain file next to the key file, holding the uuid) after `join` and after each successful `sync`.
    - It reads the file on `join`.
    - When `ask` is true and no flag is given, it exits non-zero with: `this key already has tasks and so does this device: rerun with --merge, --keep-local (replaces the tasks on the server and your other devices) or --keep-server (discards this device's tasks)`.

- [ ] **Step 1: Write failing tests (`cli.rs`)**
  - `join_without_flag_errors_when_both_have_data` and `join_merge_flag_merges`: these need `PRIO_SYNC_URL`, and are skipped without it, like the existing sync test.
  - `resolve_list_ambiguous_errors`: two list records "Work" and "work" (create one via import or two data dirs synced). `prio add --list work x` errors with `ambiguous list name`.
  - `add_parent_unknown_errors`: `prio add --parent <unknown id> x` errors instead of falling back to My Tasks.
  - `date_must_be_zero_padded`: `--date 2026-1-5` is rejected, and `2026-01-05` works.
  - Extend `cli_roundtrip`'s sync half: check starred and open state after the sync, the `PRIO_SYNC_KEY` path, and that stderr has no key material.
  - In `import_google.rs`, `clip_name_trims_trailing_space`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
  - The strict dates use a regex-free check: 10 chars with `-` at positions 4 and 7, then chrono.
  - README: add `join` to the CLI section, with when to use it.
- [ ] **Step 4: Check.**
  - Run the full Rust check.
  - Run the WASM tests: `wasm-pack test --headless --chrome crates/prio-wasm`.
  - Expected: green.
- [ ] **Step 5: Commit** with message `feat: join in WASM and CLI; CLI list, parent and date strictness`.

---

### Task 8: Web local-only mode and the join flow

Read the design §5.1, §5.4 and §5.5. The copy there is exact.

**Files:**
- Modify:
  - `apps/web/src/engine/core.ts`, `apps/web/src/engine/rpc.ts`
  - `apps/web/src/app/App.tsx`, `apps/web/src/app/SyncStatus.tsx`, `apps/web/src/app/TopBar.tsx`
  - `apps/web/src/onboarding/Welcome.tsx`, `apps/web/src/settings/KeyPanel.tsx`, `apps/web/src/settings/SettingsDialog.tsx`
- Create:
  - `apps/web/src/state/useDeviceMode.ts`
  - `apps/web/src/onboarding/JoinFlow.tsx`: the paste, check, choice and confirm dialog. Welcome and Settings both use it.
  - `apps/web/src/settings/SyncPanel.tsx`: "Turn on sync" when local.
- Test:
  - `e2e/onboarding.spec.ts`, `e2e/settings.spec.ts`;
  - a new `e2e/join.spec.ts`;
  - vitest for `useDeviceMode` if there is logic in it.

**Interfaces:**
- Consumes: Task 7's WASM `checkJoin` and `join`.
- Produces, as RPC ops (worker side, in `rpc.ts` types):
  - `deviceMode` → `"welcome" | "local" | "synced"`;
  - `setLocalOnly` → void;
  - `checkJoin { key }` → `JoinCheck`;
  - `join { key, mode: JoinMode | null }` → void.
    - It stores the key and `lastClientId` (the key's client id) only after success.
    - For `KeepRemote`, it stores the key as soon as the core reports that the wipe happened. If the core can't report that, store it right after calling the wipe phase. Simplest: store the key just before calling `join` with `KeepRemote`, and if it fails, leave it stored, because a retry is then an ordinary sync.
    - It ends in `synced` and starts background sync.
  - `clearKey` → it now also sets `mode = "local"`, and keeps `lastClientId`.
  - `setKey` → kept for tests if they use it. Otherwise Welcome uses `join`.
- `SyncState.status`:
  - `"nokey"` becomes `"local"`. Update every consumer.
  - In `local`, `syncOnce` returns without touching the network, and focus, interval and edit triggers do nothing.
- The worker's settings store gains `mode` and `lastClientId`. On start, if `syncKey` exists and `lastClientId` doesn't, set it from the key's client id. Use `checkKey`'s `KeyInfo` if it exposes the client id; otherwise decode it in WASM.
- `Gate`: `welcome` shows Welcome, otherwise Shell. `useDeviceMode()` re-reads when the sync status changes, as `useKeyInfo` does.
- `SyncStatus` renders nothing in `local`.
- Settings:
  - **Synced:** shows the key panel, and the button is renamed "Turn off sync on this device". The confirm text is exactly: "Tasks stay on this device and on the server. This device stops syncing until you turn sync on again with your key."
  - **Local:** shows `SyncPanel`, with "Turn on sync" leading to Create or Join (the `JoinFlow`).
- Welcome: a third button, "Use on this device only".
- The join dialog's copy comes exactly from the design §5.5. Merge is the default, focused choice. "Keep this device's tasks" opens a second confirm with a destructive (error-coloured) button.

- [ ] **Step 1: Write failing e2e tests (`join.spec.ts`, `onboarding.spec.ts`, `settings.spec.ts`)**
  - `local only makes no sync requests`:
    - Choose "Use on this device only", add a task, focus or blur the window, wait 65 s with the mocked clock (see `e2e/fixtures.ts` for the clock helper), then reload.
    - Assert no request URL contains `/sync`, the board is shown with the task, and there's no sync button in the top bar.
  - `turn on sync with new key uploads`: start local, add a task, Settings → Turn on sync → Create, then save the key. A second context joins with the key and sees the task.
  - `join with data on both sides asks`: context A is synced with a task. Context B is local with a different task, and joins A's key.
    - It shows the three choices.
    - Run each choice in its own test: merge gives both tasks; keep-server gives only A's; keep-local gives only B's after the extra confirm, and A loses its task after a sync.
    - Cancel stores no key, and B stays local.
  - `turn off sync keeps tasks`: synced, with a task. Settings → Turn off sync → confirm. The board stays, showing the task, with no sync icon. A reload stays local.
  - `fresh device joining needs no choice`: Welcome → Join with A's key shows A's tasks directly.
- [ ] **Step 2: Run them.**
  - Run: `npx playwright test e2e/join.spec.ts e2e/onboarding.spec.ts e2e/settings.spec.ts --project=chromium`.
  - Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces.
- [ ] **Step 4: Check.**
  - Run the web check and the three specs again on chromium.
  - Update the visual baselines for Welcome, Settings and the top bar, and review the PNGs.
  - Expected: green.
- [ ] **Step 5: Commit** with message `feat(web): use Prio on this device only; join with merge, keep local or keep server`.

---

### Task 9: Web behaviour fixes and robustness

**Files** (as found by the triage):
- `apps/web/src/tasks/ListCard.tsx` (Move to top; card count `aria`)
- `apps/web/src/app/Board.tsx:85` (the Starred card's subtasks)
- `apps/web/src/dialogs/RepeatDialog.tsx`, `apps/web/src/dialogs/DateTimePicker.tsx` (repeat dialog errors)
- `apps/web/src/dialogs/calendar.tsx` (the today ring)
- `apps/web/src/main.tsx` (font subset; `navigator.storage.persist()`)
- `apps/web/src/engine/rpc.ts` (`toErrorBody` kind)
- `apps/web/src/state/EngineProvider.tsx` (memoised context)
- `apps/web/src/app/SyncStatus.tsx` (never-synced icon)
- `apps/web/src/engine/core.ts` (revived port `visible`; key epoch after the IndexedDB write)
- An `h1` on the board.

**Interfaces:** none new. These rules apply:
- **"Move to top":**
  - It is shown only when the list's sort is My order, and the task isn't first in My order. The keyboard path already guards this with `myOrder` at `ListCard.tsx:120`; mirror it.
  - Under other sorts, hide the item; Google hides it under Date sort.
- **The Starred card** passes each task's real subtasks from the core's starred view, if it provides them. If the core's starred view is flat by design (read `views::starred`), then the card's count must count only the top-level starred tasks it shows. Pick whichever matches the phase-2 design; it is binding.
- **Repeat dialog:** validation errors (invalid rule from the core) show inside the dialog, and the dialog stays open. Get them by having the dialog call the save itself and close only on success.
- **The calendar's today** comes from the engine clock (`today` from the worker or the `now` prop the dialogs already receive), not `dayjs()`. Pass it to MUI's `referenceDate` or day-render logic.
- **Persistent storage:** call `navigator.storage?.persist?.()` once at startup, and ignore the result and any errors.
- **Font subset:**
  - Replace the full Material Symbols import with a subset containing only the icon names used. Grep for `<Icon name="…"` and `name:` props.
  - Generate it with the fontsource variable font plus `pyftsubset` (fonttools) or the Google Fonts `icon_names=` CSS API, downloaded **once at build-authoring time** and committed as `apps/web/src/assets/material-symbols-subset.woff2`.
  - No network at runtime. If fonttools isn't installed, `pip install fonttools brotli`.
  - Add a vitest test that fails if the code uses an icon name missing from a committed `icons.json` list, so that a new icon forces a subset rebuild.
- **`toErrorBody`:** accept only the known `kind` values of `ErrorBody`; anything else becomes `{kind: "internal", …}`, or whatever the existing fallback is.
- **Sync icon:** `idle` with `lastSyncedMs === null` uses `cloud` (outline), not `cloud_done`.
- **Card count:** the `aria-label` includes the count, as "<title>, N tasks".
- **Board `h1`:** a visually hidden `h1` "Prio".

- [ ] **Step 1: Write failing tests**
  - **e2e:**
    - `move to top hidden under date sort` and `move to top uses my order`;
    - `repeat dialog shows error and stays open`: use the test hook, or an RRULE the core rejects, if the UI can produce one. If it can't, stub the RPC to reject.
    - `calendar today follows engine clock`: mocked clock at 2027-03-01, so the today ring is on the 1st.
    - `card count is announced`.
  - **vitest:**
    - `toErrorBody rejects unknown kind`;
    - `icons subset covers used icons`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Check.**
  - Run the web check and the affected specs on chromium.
  - Update and review the visual baselines.
  - Check that the built `dist` font asset is under 100 KB (`ls -l dist/assets/*.woff2` after `npm run build`).
- [ ] **Step 5: Commit** with message `fix(web): move to top, starred count, repeat errors, calendar today, persistent storage, icon font subset`.

---

### Task 10: Remaining tests, typing and docs

**Files:**
- Tests:
  - `crates/prio-core/src/views.rs`, `crates/prio-core/src/store/tasks.rs`, `crates/prio-core/src/store/lists.rs`, `crates/prio-core/src/store/mod.rs`
  - `crates/prio-core/src/import_google.rs`, `crates/prio-core/src/engine.rs`
  - `crates/prio-core/tests/perf.rs`, `crates/prio-core/tests/sync_multi.rs`, `.github/workflows/ci.yml`
  - `apps/web/e2e/*`, `apps/web/e2e/fixtures.ts`
- Types:
  - `crates/prio-core/src/model.rs` (`TaskPatch` tri-state fields, `Weekday`)
  - `apps/web/src/core/generated/*`
- Docs:
  - `docs/superpowers/specs/2026-12-03-prio-v1-design.md` (§8.1 and onboarding)
  - `docs/superpowers/handoff-phase3.md`
  - `docs/superpowers/phase2-differences.md`
  - `docs/superpowers/plans/2026-12-03-phase1-followups.md` (mark each entry done or won't-do, with the commit)
  - A short "Global undo" paragraph in the phase-2 design.

**Interfaces:** none new.

- [ ] **Step 1: Core tests.** Add each one. Each must pass; a failure is a bug, so fix it in this task.
  - **Views:** an A↔B parent cycle; Date-sort ties; subtasks under a non-MyOrder list; the "Errands" key.
  - **Undo:** for move, delete, uncomplete and cascaded completion. Also:
    - the state is unchanged after a rejected update;
    - a deleted successor isn't recreated;
    - the order is backfilled on move.
  - **Deadlines:** `deadline_never_reminds` strengthened (a deadline-only task over a 30-day window gives no reminder); clearing the date leaves the deadline alone.
  - The schema-1 test goes through `Store::open`, not `ensure_meta`.
  - The meta-once test uses `tempfile` (panic-safe).
  - Fix the stale-index test's "+1 for meta" comment or assertion.
  - **Sync:** `concurrent_same_list_name_collapses` also asserts that the order and sort come from the lowest uuid.
  - **Engine:** a failed open; sync after stop; the sync-changed publish; and the slow-sync test skipped when `HTTP_PROXY`/`HTTPS_PROXY` is set.
  - **Import:** non-Google fields survive a re-import; the starred and completed fallbacks; an API-fixture idempotence test; a bad task after valid ones.
  - **Perf:** assert the dataset distribution (the repeat share is about 5%, and fix the generator if it's 4.3%). CI fails if zero perf tests ran.
- [ ] **Step 2: Types.**
  - `TaskPatch` tri-state fields generate `T | null | undefined`-style types that are distinguishable in TS: use `#[ts(optional)]` with `Option<Option<T>>` as the project's serde layout allows. Read the existing serde attributes and keep the wire format unchanged. Verify with the existing web tests.
  - `Weekday` exports as a string-literal union.
  - Fix any serde-attribute warnings under `--features ts`.
- [ ] **Step 3: Web e2e.** Add:
  - quick double add (two Enter presses fast gives two tasks);
  - back and forward between My Tasks and Starred;
  - shortcuts ignored while typing in the title, the notes and the date field;
  - spring-forward in the date picker (2027-03-14, `America/New_York`);
  - offline with the SharedWorker path, not only the fallback;
  - the `ListCard` size is stable between an empty and a filled card.
  - `fixtures.ts`: clear the `Promise.race` timer.
- [ ] **Step 4: Docs.**
  - **v1 spec §8.1 and onboarding:** local-only and the three-way join, per the design §5.7. Link the design.
  - **`handoff-phase3.md`:**
    - The phone's onboarding offers the same three choices and the join flow through `check_join`/`join` (flutter_rust_bridge).
    - The phone stores `mode` and `lastClientId` in its settings.
    - It uses the core's reminder policy (Task 3) and `set_tz` (Task 4).
    - Remove the "before phase 3, the deferred-items pass runs" line, or reword it as done.
  - **`phase2-differences.md`:** local-only (Google is always signed in).
  - **The follow-ups doc:** every entry marked.
- [ ] **Step 5: Full check.**
  - Run the full Rust check, the core and WASM wasm-pack tests, and the web check.
  - Then run the **full** Playwright run in the background (`npx playwright test`, about 20 minutes): all three browsers plus `visual`.
  - Expected: green everywhere.
- [ ] **Step 6: Commit** with message `test: close the deferred test gaps; docs for local-only and the phone`.

---

## Appendix: triage (2026-12-04, HEAD b6ff3e7)

- **Already fixed; no task:**
  - complete on a completed repeating task returns the existing successor (`tasks.rs:303`);
  - `update_task` validates only patched schedule fields (`tasks.rs:171`);
  - print uses visibility;
  - the T7 cascade;
  - the taskchampion pin and the CLI data dir 0700;
  - convergence checks ids;
  - `views::task` doc;
  - the `keys::DUE` doc;
  - the renamed `malformed_due_is_ignored`.
- **Won't do:**
  - `(DUE, None)` clearing a foreign due (settled by ruling);
  - OutOfSync stays Rejected (Task 1 comment);
  - CLI pairing with a web key (documented in the README).
- **Phase 4:** the worker CSP header; SharedWorker version skew.
- **Out of scope:** touch dragging.
- **Everything else:** assigned to Tasks 1 to 10 above.
