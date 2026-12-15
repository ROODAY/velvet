# Velvet plan 2: the Taskwarrior data model — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Velvet stores its data on Taskwarrior's terms:
- `velvet_*` keys;
- TaskChampion iterative repeats;
- Taskwarrior date conventions;
- subtasks mirrored as dependencies;
- hidden list records;
- a migration of existing data;
- Taskwarrior JSON export and import.

A real Taskwarrior 3.6 round-trip suite proves it.

**Architecture:** All data logic lives in `velvet-core`:
- the key codec (`keys.rs`), and record parsing and writing (`record.rs`);
- a new `iter` module, a port of TaskChampion's iterative scheduling (MIT, credited);
- a new `successor` module, which builds a completed repeat's successor map exactly as TaskChampion does;
- a new `migrate` module (schema 2 → 3);
- a new `tw_json` module (export and import).

Velvet computes repeat successors itself on every platform, in the core's `tz`, because TaskChampion uses UTC on wasm and `chrono::Local` elsewhere. A parity test pins this path to TaskChampion's `Task::done`. Clients change only where they show new data: the repeat text, the export and import entries, and the "update Velvet" state.

**Tech Stack:** Rust (taskchampion 3.2.0 with `iterative-tasks`, rrule 0.14, text2rrule 0.1.3, chrono-tz), React (apps/web), Flutter (apps/mobile), Docker plus Taskwarrior 3.6.0.

**Spec:** `docs/superpowers/specs/2026-12-14-taskwarrior-data-model-design.md` (Part 2). Plan 1 (`2026-12-14-velvet-1-rename.md`) must be done first: paths here use the `velvet-*` crate names.

## Global Constraints

- Velvet reads and writes only the keys in the spec's data table. **Every other key is left exactly as it is, on every write path.** No path may rebuild a task from a typed record onto a fresh map.
- Key renames: `prio.x` → `velvet_x`, covering `details`, `parent`, `order`, `deadline`, `allday`, `starred_at`, `completed_with`, `google_id`, `sort`, `schema`, `my_tasks_name` and `kind`→`velvet_kind`. `prio.auto_deleted`, `prio.repeat`, `prio.repeat_count` and `prio.prev` are removed.
- Statuses `prio-list` and `prio-meta` are kept, because a status must start with `p`.
- Repeats:
  - `status: iterative`, `iter` = RRULE without DTSTART, `iter_type: fixed+`, `iter_count`;
  - the successor id is `Uuid::new_v5(&ITERATIVE_NAMESPACE, completed_uuid.as_bytes())`, with `ITERATIVE_NAMESPACE = Uuid::from_u128(0x6ab813ab_3ff5_56f4_820e_31ada24844af)`;
  - the anchor is the first of `due`, `scheduled`, `wait`;
  - `fixed+` takes the first occurrence strictly after `max(now, anchor)`.
- Dates:
  - date-only `scheduled` is **local midnight** plus `velvet_allday`;
  - a deadline is `due` = 23:59:59 local plus `velvet_deadline`;
  - a day key counts only while it agrees with its timestamp in some offset from −12:00 to +14:00.
- Taskwarrior minimum: 3.6.0.
- The `velvet taskwarrior` include adds `uda.velvet_kind.type=string`, `uda.velvet_kind.label=Velvet` and `report.all.filter=velvet_kind.none:`. If the user has their own filter, it becomes `report.all.filter=(<theirs>) velvet_kind.none:`.
- Schema: `velvet_schema = 3`. A client that finds a schema above 3 stops writing and syncing and says exactly `Update Velvet to keep syncing`.
- New dependencies: only `text2rrule = "=0.1.3"` (owner-approved), plus TaskChampion's `iterative-tasks` feature. `strum` is not added; parse `iter_type` by hand.
- Ported code from TaskChampion (MIT) carries a header comment crediting it, as `crates/velvet-server/src/sync/api.rs` does.
- Testing cadence: run only the focused tests per task. Full suites, the Chrome and emulator manual pass, then the PR and CI come in Task 14.
- Commits are signed; the fallback is the same as in plan 1. Never touch the owner's real data. Never handle the sync key.

## Review Focus

1. **A Taskwarrior user edits a Velvet task's `due` or `scheduled` in the CLI.** Expect: Velvet shows the new date (date authority), and its old day key doesn't win.
2. **Two devices complete the same repeating task offline.** Expect: one successor (same uuid); after sync, exactly one open instance.
3. **A repeating task is completed across a DST change on the web** (`tz` America/New_York, daily at 09:00, completed on the DST morning). Expect: the successor is at 09:00 local, not 08:00 or 10:00.
4. **Taskwarrior completes or deletes a `prio-list` record.** Expect: the list still shows in Velvet, and Velvet's next write to that record restores the `prio-list` status.
5. **A newer client migrated the data, then an un-migrated schema-3-aware client syncs.** Expect: it adopts the migrated data and doesn't re-run step 2 on top of it, so no double shift of midnight.

Each of these is pinned by a named test in its owning task.

---

### Task 1: Key names, record parsing, and list and settings records

**Files:**
- Modify: `crates/velvet-core/src/keys.rs`, `crates/velvet-core/src/record.rs`, `crates/velvet-core/src/model.rs` (`MetaRecord::default().schema = 3`)
- Test: `record.rs` tests

**Interfaces:**
- Produces:
  - consts `DETAILS="velvet_details"`, `PARENT="velvet_parent"`, `ORDER="velvet_order"`, `DEADLINE="velvet_deadline"`, `ALLDAY="velvet_allday"`, `STARRED_AT="velvet_starred_at"`, `COMPLETED_WITH="velvet_completed_with"`, `GOOGLE_ID="velvet_google_id"`, `SORT="velvet_sort"`, `SCHEMA="velvet_schema"`, `MY_TASKS_NAME="velvet_my_tasks_name"`, `KIND="velvet_kind"`, `KIND_LIST="list"`, `KIND_SETTINGS="settings"`, `LIST_NAME="velvet_name"`, `WAIT="wait"`, `START="start"`, `ITER="iter"`, `ITER_TYPE="iter_type"`, `ITER_COUNT="iter_count"`, `STATUS_ITERATIVE="iterative"`, `ITERATIVE_NAMESPACE`;
  - `pub const SCHEMA_VERSION: u32 = 3`.
  - List records write `description = "Velvet list: <name>"` and `velvet_name = <name>`. Settings writes `description = "Velvet settings"`.
  - `parse_record` reads a list record's name from `velvet_name`, and treats a record with `velvet_kind=list|settings` as list or settings **whatever its status** (self-repair). `deleted` comes only from `status == "deleted"` *and* Velvet having written it. Velvet writes a deleted list with `velvet_kind=list` and status `deleted`.
  - `write_list_fields` and `write_meta_fields` always write the `prio-list`/`prio-meta` status when the record isn't deleted, which is the repair on the next write.

- [ ] **Step 1: Write the failing tests** in `record.rs`:
  - `list_record_round_trip_new_keys`: write a `ListRecord{name:"Groceries",…}`. The map has `velvet_kind=list`, `velvet_name=Groceries`, `description="Velvet list: Groceries"` and `status=prio-list`. Parsing gives back the same record.
  - `list_record_completed_by_taskwarrior_still_a_list` (Review Focus 4): a map with `velvet_kind=list`, `status=completed` and `velvet_name=X` parses as `Record::List` with `deleted=false`. Writing it with no field changes sets `status` back to `prio-list`.
  - `settings_record_description_and_schema`: the default meta writes `velvet_schema=3`, `velvet_kind=settings` and `description="Velvet settings"`.
  - `unknown_keys_untouched_by_write`: a task map with `priority=H`, `tag_work=""`, `annotation_1=a`, `depends=u`, `dep_u=x`, `myuda=v` and `wait=…`. A `write_task_fields` that changes only the title leaves every one of those byte-identical.
- [ ] **Step 2: Run** `cargo test -p velvet-core record`. Expected: FAIL.
- [ ] **Step 3: Implement** the key renames and record changes above. Remove `REPEAT`, `REPEAT_COUNT`, `PREV` and `AUTO_DELETED` from `keys.rs`. The compile errors they cause in `store/tasks.rs`, `views.rs` and `repeat.rs` are fixed in Task 5: until then, keep those call sites compiling with `todo!()`-free stubs that return `None`, and mark them `// Task 5`.
- [ ] **Step 4: Run** `cargo test -p velvet-core record`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): velvet_ keys, self-repairing list and settings records`

### Task 2: Dates on Taskwarrior's terms (midnight, eod, authority)

**Files:**
- Modify: `crates/velvet-core/src/keys.rs` (`encode_when`, `decode_when`, `encode_deadline`, `decode_deadline`)
- Test: `keys.rs` tests

**Interfaces:**
- Produces:
  - `encode_when(&When, Tz) -> (String, Option<String>)` (date-only → local midnight);
  - `decode_when(scheduled: Option<&str>, allday: Option<&str>, tz: Tz) -> Option<When>`;
  - `decode_deadline(due: Option<&str>, deadline: Option<&str>, tz: Tz) -> Option<NaiveDate>`;
  - `fn day_agrees(ts: DateTime<Utc>, day: NaiveDate, local: NaiveTime) -> bool`. This is true if `ts` equals `day` at `local` (00:00:00 or 23:59:59) in some UTC offset in whole minutes from −12:00 to +14:00. Iterate the offsets in 15-minute steps, which covers every real zone.

- [ ] **Step 1: Write the failing tests:**
  - `date_only_is_local_midnight`: `AllDay(2026-01-20)` in America/New_York → `scheduled = 1768885200` (2026-01-20T05:00Z), `allday = "2026-01-20"`.
  - `allday_kept_when_written_elsewhere`: midnight in Asia/Tokyo with `allday=2026-01-20`, read in New York → `AllDay(2026-01-20)`.
  - `taskwarrior_moved_date_wins` (Review Focus 1): `allday=2026-01-20` but `scheduled` = local midnight of 2026-01-25 → `AllDay(2026-01-25)`.
  - `bare_local_midnight_is_date_only`: no `allday`, `scheduled` = New York midnight of 2026-02-01 → `AllDay(2026-02-01)`.
  - `bare_other_time_is_timed`: no `allday`, 09:30 local → `At(..)`.
  - `deadline_from_taskwarrior_eod`: no `velvet_deadline`, `due` = 23:59:59 local on 2026-03-05 → `Some(2026-03-05)`.
  - `deadline_timed_due_shows_local_day`: `due` = 15:00 local on 2026-03-05 with no day key → `Some(2026-03-05)`. The stored value isn't rewritten on unrelated edits (assert through `write_task_fields` with the title changed).
  - `deadline_key_disagrees_due_wins`: `velvet_deadline=2026-03-05`, `due` = eod 2026-03-09 → `Some(2026-03-09)`.
- [ ] **Step 2: Run** `cargo test -p velvet-core keys`. Expected: FAIL.
- [ ] **Step 3: Implement.** `record.rs` passes `due` into `decode_deadline`. Don't rewrite a stored `due` or `scheduled` unless the typed value changed: the existing diff in `apply` already does this, so keep the comparison on typed values.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): Taskwarrior date conventions and date authority`

### Task 3: Port TaskChampion's iterative scheduling (`iter` module)

**Files:**
- Create: `crates/velvet-core/src/iter.rs`, a port of `taskchampion-3.2.0/src/task/iter.rs` (`str2rrule`, the Taskwarrior shorthand and ISO-8601 parsing, `selects_within_period`, `without_count`, `bake`) plus the next-anchor logic from `task.rs` (the `fixed`, `fixed+` and `chained` match around lines 455–520). It takes the zone as a parameter instead of `local_tz()`.
- Modify: `crates/velvet-core/Cargo.toml` (`text2rrule = "=0.1.3"`; `taskchampion` features += `"iterative-tasks"`), `crates/velvet-core/src/lib.rs`
- Test: `iter.rs` unit tests, and `crates/velvet-core/tests/iter_parity.rs` (new)

**Interfaces:**
- Produces:
  - `pub enum IterType { Fixed, FixedPlus, Chained }`, with `IterType::parse(&str) -> Option<IterType>` accepting `fixed|fx|fixed+|f+|fp|chained|ch`, and `as_str()` giving `fixed`, `fixed+` or `chained`;
  - `pub fn parse_iter(iter: &str) -> Result<rrule::RRule<rrule::Unvalidated>>`;
  - `pub fn next_anchor(iter: &str, iter_type: IterType, anchor: DateTime<Utc>, now: DateTime<Utc>, iter_count: u32, tz: chrono_tz::Tz) -> Result<Option<DateTime<Utc>>>`. It returns `None` when the series has ended (`COUNT` reached or `UNTIL` passed).

- [ ] **Step 1: Write the failing unit tests**, ported from TaskChampion's own tests for these functions, plus:
  - `fixed_plus_skips_missed`: weekly MO,WE, anchor Mon 2026-12-07 00:00 New York, now 2026-12-14 18:00 → Wed 2026-12-16 00:00 local.
  - `fixed_plus_completed_early_advances`: daily 09:00, anchor today 09:00, now today 08:30 → tomorrow 09:00.
  - `fixed_plus_same_day_later_time`: daily 09:00, anchor Mon 09:00, now Wed 08:30 → Wed 09:00 (the owner's example).
  - `dst_keeps_wall_clock` (Review Focus 3): daily 09:00 New York, anchor 2026-03-07 09:00 EST, now 2026-03-08 10:00 EDT → 2026-03-09 09:00 EDT.
  - `nth_weekday`: `FREQ=MONTHLY;BYDAY=2TU`, anchor 2026-12-08 → 2027-01-12.
  - `count_ends`: `FREQ=DAILY;COUNT=3` with `iter_count=3` → `None`.
  - `shorthand_and_phrase`: `daily`, `P2W` and `every monday` parse.
- [ ] **Step 2: Write the parity test** `tests/iter_parity.rs`, `#[cfg(unix)]`:
  - In a `main`-style harness (`harness = false` in `Cargo.toml`), set `TZ=America/New_York` before any chrono call.
  - For a table of cases (the unit cases above plus `chained`), create a TaskChampion `Replica` in memory, make the task iterative through `Task::set_status(Status::Iterative)`, and complete it with `Task::done`.
  - Compare the successor's `due`/`scheduled`/`wait` with `velvet_core::iter::next_anchor(…, tz = America/New_York)`, plus the shift.
  - The time must be the real clock (TaskChampion's mock is private), so choose anchors relative to `Utc::now()`.
- [ ] **Step 3: Run** `cargo test -p velvet-core iter` and, in WSL or CI (Linux), `cargo test -p velvet-core --test iter_parity`. Expected: FAIL.
- [ ] **Step 4: Implement the port.**
- [ ] **Step 5: Run both.** Expected: PASS. On Windows the parity test is compiled out; run it in WSL: `wsl -e bash -lc 'cd /mnt/c/Users/Rudhra/Code/worktrees/velvet && CARGO_TARGET_DIR=$HOME/velvet-target cargo test -p velvet-core --test iter_parity'`.
- [ ] **Step 6: Commit** `feat(core): port TaskChampion iterative scheduling with an explicit time zone`

### Task 4: Successor maps (`successor` module)

**Files:**
- Create: `crates/velvet-core/src/successor.rs`
- Test: unit tests in it, and one more case in `tests/iter_parity.rs` comparing full maps

**Interfaces:**
- Consumes: `iter::next_anchor`, `IterType` (Task 3).
- Produces:
  - `pub fn successor_id(completed: Uuid) -> Uuid` (with `ITERATIVE_NAMESPACE`);
  - `pub fn complete_iterative(completed: &HashMap<String,String>, uuid: Uuid, now: DateTime<Utc>, tz: Tz) -> Result<CompletedIterative>`, where `pub struct CompletedIterative { pub completed: Vec<(String, Option<String>)>, pub successor: Option<(Uuid, HashMap<String,String>)> }`;
  - `completed` holds the key changes for the completed task: `status=completed`, `end=now`, and removing `iter` and `iter_type`;
  - `successor` is TaskChampion's field table: everything is copied except `dep_*`, `annotation_*` and `start`; `entry` and `modified` are now; `status=iterative`; `iter_count` is +1; `iter` and `iter_type` are copied; `due`, `scheduled`, `wait` and `until` are shifted by the anchor delta. It's `None` when the series has ended.

- [ ] **Step 1: Write the failing tests:**
  - `successor_copies_unknown_keys_drops_deps_and_annotations`: a completed map with `priority=H`, `tag_x=""`, `velvet_details=d`, `myuda=v`, `annotation_5=a`, `dep_u=x`, `depends=u` and `start=1`. The successor has the first four, and lacks `annotation_5`, `dep_u`, `depends` and `start`.
  - `successor_shifts_all_dates_by_anchor_delta`: `scheduled` (anchor) and `wait` one day earlier → both move by the same delta.
  - `successor_id_matches_taskchampion`: equals `Uuid::new_v5(&Uuid::from_u128(0x6ab813ab_3ff5_56f4_820e_31ada24844af), uuid.as_bytes())`.
  - `series_end_gives_no_successor`.
  - parity (unix): `Task::done`'s successor map equals `complete_iterative`'s, key for key, except `entry` and `modified`.
- [ ] **Step 2: Run** `cargo test -p velvet-core successor`. Expected: FAIL.
- [ ] **Step 3: Implement.** For `depends`: check in TaskChampion 3.2.0's `task.rs` field-copy code whether the `depends` key is dropped along with `dep_*`, and match it exactly; the parity test enforces this.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): build repeat successors exactly as TaskChampion does`

### Task 5: Repeats in the store and views

**Files:**
- Modify: `crates/velvet-core/src/model.rs`, `record.rs`, `repeat.rs`, `store/tasks.rs`, `views.rs`, `engine.rs` (only if signatures change)
- Test: `store/tasks.rs` tests (rewrite the repeat tests), `views.rs` tests

**Interfaces:**
- Consumes: `successor::{complete_iterative, successor_id}` (Task 4); keys (Task 1).
- Produces:
  - `TaskRecord` loses `repeat_count` and `prev`. It gains `iter: Option<String>`, `iter_type: Option<String>`, `iter_count: u32` (1 when absent) and `wait: Option<DateTime<Utc>>` (used in Task 8). `repeat: Option<RepeatRule>` is now derived: `RepeatRule::from_iter(iter, tz)` when the text is representable.
  - `TaskItem` gains `repeat_text: Option<String>`: the raw `iter` when `repeat` is `None` but the task is iterative.
  - `RepeatRule::to_iter(&self, tz: Tz) -> String`: an RRULE without DTSTART, with `UNTIL` written as the UTC instant of 23:59:59 local on the end date (`YYYYMMDDTHHMMSSZ`) and `COUNT` kept.
  - `RepeatRule::from_iter(s: &str, tz: Tz) -> Option<RepeatRule>` accepts what `to_iter` writes, plus the old `UNTIL=YYYYMMDD` form.
  - `TaskStatus::Open` covers `pending`, `waiting` and `iterative`. `record.rs` writes `status=iterative` when `iter` is set and the task is open.

- [ ] **Step 1: Write the failing tests** (replace the old repeat tests in `store/tasks.rs`):
  - `add_repeating_writes_iterative`: `NewTask{repeat: daily, when: AllDay(..)}` → the map has `status=iterative`, `iter=FREQ=DAILY;INTERVAL=1`, `iter_type=fixed+`, `iter_count=1`, and no `prio.repeat`.
  - `complete_repeating_creates_one_successor`: `complete` returns `Some(successor_id(id))`. That successor is open, with `iter_count=2` and a later date; the completed record has no `iter`.
  - `complete_twice_same_successor` (Review Focus 2): complete on two stores built from the same ops, then merge the ops into one store → one open instance.
  - `uncomplete_restores_rule_from_successor`: complete, then uncomplete → the original has `status=iterative` and the successor's `iter`, `iter_type` and `iter_count - 1`; the open successor is deleted.
  - `uncomplete_then_complete_reopens_deleted_successor`: the second complete returns the same successor uuid, with its status back to `iterative`, and doesn't fail.
  - `uncomplete_without_successor_is_one_off`: remove the successor record (expire it), then uncomplete → `status=pending`, no `iter`.
  - `delete_repeating_ends_series`: delete → `deleted`, no successor created.
  - `taskwarrior_shorthand_shows_repeat_text`: a map with `iter=every monday`, `iter_type=fixed+`, `status=iterative` → `TaskItem.repeat=None`, `repeat_text=Some("every monday")`. `update_task` with an unrelated patch leaves `iter` unchanged.
  - `repeating_with_due_anchors_on_due`: an iterative task with both `scheduled` and `due` (Taskwarrior added the due) → the successor moves `due` by the rule, and `scheduled` by the same delta.
  - `to_iter_until_is_utc_end_of_day`: an end-on-2027-01-31 rule in New York → `UNTIL=20270201T045959Z`.
  - Keep the existing rules: a subtask can't repeat, a task with subtasks can't repeat, a repeating task can't take a deadline (Velvet edits only).
- [ ] **Step 2: Run** `cargo test -p velvet-core store::tasks views repeat`. Expected: FAIL.
- [ ] **Step 3: Implement.**
  - `complete` on an iterative task applies `complete_iterative`'s changes onto the stored map (key by key, through `TaskData::update`). It creates the successor with `TaskData::create`, or, if that uuid exists as a deleted record, updates it back to the successor's values.
  - Delete `live_successor`, `past_gap`, `push_successor` and `AUTO_DELETED` handling.
  - `TaskItem.next` = the date of the open record at `successor_id(id)`.
  - `next_when` in `repeat.rs` is removed if nothing uses it after this change.
- [ ] **Step 4: Run** the same tests. Expected: PASS. Then `cargo test -p velvet-core` (whole crate, since repeats touch many tests).
- [ ] **Step 5: Commit** `feat(core): repeats are TaskChampion iterative tasks`

### Task 6: Subtasks mirror into `depends`; complete and delete set Taskwarrior fields

**Files:**
- Modify: `crates/velvet-core/src/store/tasks.rs`, `record.rs`
- Test: `store/tasks.rs` tests

**Interfaces:**
- Produces: a parent's map gets the dependency keys that Taskwarrior 3.6 writes for `task <parent> modify depends:<child>`. As observed in 3.5, those are `dep_<child-uuid> = "x"` and a comma-separated `depends` holding the child uuids. Plan task 12's round-trip test confirms 3.6.

- [ ] **Step 1: Write the failing tests:**
  - `add_subtask_mirrors_dependency`: parent P plus subtask C → P's map has `dep_<C>=x`, and `depends` contains C.
  - `outdent_and_delete_remove_mirror`: outdent C → P's mirror is removed. Indent again and delete C → removed.
  - `user_removed_mirror_not_readded`: remove `dep_<C>` and its `depends` entry from P's map directly, then edit P's title → still absent.
  - `plain_dependency_is_not_a_subtask`: A with `dep_<B>` and no `velvet_parent` on B → B shows at top level.
  - `complete_sets_end_and_clears_start`: a task with `start` → after complete, `end` is set and `start` is absent.
  - `delete_sets_end`: delete an open task → `end` is set.
  - `move_carries_mirror`: moving P with its subtask to another list keeps the mirror.
- [ ] **Step 2: Run** `cargo test -p velvet-core store::tasks`. Expected: FAIL.
- [ ] **Step 3: Implement** the mirror writes in `add_task` (with a parent), `move_task` (parent changes) and `delete_task` (subtask). Write `end` on delete when it's missing, and remove `start` on complete, all through `record.rs`'s diffed writer.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): mirror subtasks as dependencies; Taskwarrior end and start rules`

### Task 7: List rename and delete include legacy recurring templates

**Files:**
- Modify: `crates/velvet-core/src/store/lists.rs`
- Test: `store/lists.rs` tests

**Interfaces:**
- Consumes: `Store::all_data()` (existing). Templates are `status == "recurring"` maps, which the index ignores.

- [ ] **Step 1: Write the failing tests:**
  - `rename_list_renames_recurring_template`: a raw template map `{status: recurring, project: Old, recur: weekly, due: …, mask: "-"}` plus a Velvet list "Old". `rename_list(Old → New)` → the template's `project=New`; `mask` and `recur` are unchanged.
  - `delete_list_deletes_recurring_template`: → the template's `status=deleted`, `end` is set, and the other keys are unchanged.
  - `templates_of_other_lists_untouched`.
- [ ] **Step 2: Run** `cargo test -p velvet-core store::lists`. Expected: FAIL.
- [ ] **Step 3: Implement.** Scan `all_data()` for `recurring` records whose `project` matches by the same name normalisation the list code uses (`norm`). Write them in the same commit.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): list rename and delete include Taskwarrior recurring templates`

### Task 8: Hide waiting tasks

**Files:**
- Modify: `crates/velvet-core/src/views.rs` (`list_view`, `all_tasks`, `starred_view`, `reminders`, list counts in `lists`), `record.rs` (parse `wait`)
- Test: `views.rs` tests

- [ ] **Step 1: Write the failing tests:**
  - `future_wait_hidden_everywhere`: an open task with `wait` tomorrow is absent from `list_view`, `all_tasks`, `starred_view` (when starred) and `reminders`, and isn't counted in `lists`.
  - `past_wait_shown`: `wait` yesterday → shown.
  - `views::task(id)` still returns a waiting task, so opening it by id works.

  "Now" comes from the existing clock parameter the views take (`today`, or a `now` the reminders take). Add a `now: DateTime<Utc>` parameter where a view has only `today`, and thread it from `engine.rs`.
- [ ] **Step 2: Run** `cargo test -p velvet-core views`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS. Then `cargo build --workspace` (callers of the changed view signatures in the CLI, wasm and mobile bridge compile).
- [ ] **Step 5: Commit** `feat(core): hide tasks until their wait date`

### Task 9: Schema 3 migration and the newer-schema stop

**Files:**
- Create: `crates/velvet-core/src/migrate.rs`
- Modify: `crates/velvet-core/src/store/mod.rs` (`ensure_meta` → `ensure_schema`), `crates/velvet-core/src/error.rs` (new `VelvetError::UpdateRequired`), `engine.rs` (refuse writes and syncs when `UpdateRequired`), the CLI, web and mobile error display
- Test: `migrate.rs` tests, `store/mod.rs` tests, and one CLI test

**Interfaces:**
- Produces:
  - `pub(crate) fn migrate_record(uuid: Uuid, data: &HashMap<String,String>, tz: Tz) -> Vec<(String, Option<String>)>`: the key changes for one record. It's deterministic and idempotent: on already-migrated data it returns empty.
  - `Store::open` runs it over `all_data()` in one commit when the settings record says schema 2 or has `prio.schema`, then writes `velvet_schema=3`.
  - The commit has **no undo point**, like `ensure_meta` today. The spec says "one undoable commit", but an in-app Undo that un-migrates under schema 3 would corrupt the data. The backup in the runbook is the way back. Mention this deviation in the PR.
  - Schema > 3 → `Err(VelvetError::UpdateRequired)`, whose `Display` is exactly `Update Velvet to keep syncing`.

- [ ] **Step 1: Write the failing tests:**
  - `migrates_keys`: a schema-2 task map with every `prio.*` key → the same values under `velvet_*`, and no `prio.` keys left.
  - `migrates_list_and_meta_records`: `prio.kind=list` → `velvet_kind=list`, `velvet_name` = the old description, `description="Velvet list: <name>"`; meta → `velvet_kind=settings`, `velvet_schema=3`.
  - `moves_allday_noon_to_midnight`: `prio.allday=2026-01-20`, `scheduled` = noon New York → `scheduled` = midnight New York.
  - `live_repeat_becomes_iterative`: an open task with `prio.repeat=FREQ=WEEKLY;INTERVAL=1;BYDAY=MO;UNTIL=20270131` and `prio.repeat_count=4` → `status=iterative`, `iter` = `RepeatRule::to_iter` of it (`UNTIL` as UTC), `iter_type=fixed+`, `iter_count=4`, and no `prio.repeat*` or `prio.prev`.
  - `history_loses_repeat_keys`: a completed task with `prio.repeat` and `prio.prev` → both removed; `status` unchanged.
  - `subtask_gets_mirror`: child C with `prio.parent=P` → P gets `dep_<C>` and `depends`.
  - `migration_idempotent` (Review Focus 5): migrate, then run `migrate_record` on every result → all empty. In particular, `scheduled` isn't shifted again.
  - `two_devices_converge`: migrate two copies in different zones (New York, Tokyo), merge the ops → valid date-only tasks with the same `velvet_allday`.
  - `newer_schema_stops`: settings `velvet_schema=4` → `Store::open` gives `UpdateRequired`. The engine refuses `AddTask` and `sync` with the same error.
  - `synthetic_rehearsal`: a fixture built in the test holding every shape the owner has (lists including an empty one, subtasks, starred, timed and date-only dates, deadlines, each repeat shape the dialog makes: daily, weekly MO+WE, monthly day 31, monthly 2nd TU, yearly, ending on a date and after N) → after migration, `views::lists` and every `list_view` equal the pre-migration views field for field, except dates moved to midnight and `TaskItem.repeat` (unchanged rules).
- [ ] **Step 2: Run** `cargo test -p velvet-core migrate store::`. Expected: FAIL.
- [ ] **Step 3: Implement.** The CLI prints the error as is. Web and Android show it in the sync status the way `disabled` is shown (red, no retry): web `SyncStatus.tsx` plus `rpc.ts` `syncStatusFor`; Android `sync_indicator.dart`.
- [ ] **Step 4: Run** the core tests plus `cargo test -p velvet-cli`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): migrate data to schema 3; stop on a newer schema`

### Task 10: Taskwarrior JSON export and import (core and CLI)

**Files:**
- Create: `crates/velvet-core/src/tw_json.rs`
- Modify:
  - `engine.rs`: new `Command::ExportTaskwarrior`, `Command::PreviewTaskwarriorImport { json }` and `Command::ImportTaskwarrior { json }`; `CommandOutput::TwPreview(TwImportPreview)`;
  - `export.rs`: the backup format id becomes `velvet-backup`;
  - `crates/velvet-cli/src/main.rs`: `velvet export` keeps the backup; `velvet export --taskwarrior` writes Taskwarrior JSON; `velvet import-taskwarrior <file> [--yes]` previews, then asks (`--yes` skips the question).
- Test: `tw_json.rs` tests, `crates/velvet-cli/tests/tw_json.rs`

**Interfaces:**
- Produces:
  - `pub struct TwImportPreview { pub new_tasks: usize, pub already_present: usize, pub unreadable: Vec<String> }`;
  - `Store::export_taskwarrior(&mut self) -> Result<String>`: a JSON array in `task export` format. Dates are `YYYYMMDDTHHMMSSZ`; `tags`, `annotations` (`{entry, description}`) and `depends` are arrays; UDAs are kept as strings. It holds only tasks that aren't deleted (no list or settings records).
  - `Store::import_taskwarrior(&mut self, json: &str, apply: bool) -> Result<TwImportPreview>`: adds tasks whose uuid isn't present, keeps all their keys (converted back to TaskChampion's map form), and leaves present uuids unchanged.

- [ ] **Step 1: Write the failing tests:**
  - `export_matches_task_export_shape`: a fixture task with tags, an annotation, a dependency, a UDA, `due` and `scheduled` → the expected JSON object (written out in the test).
  - `export_excludes_records_and_deleted`.
  - `import_round_trip`: export → import into an empty store → the same maps (except `modified`).
  - `import_twice_no_duplicates`: the second preview gives `new_tasks=0, already_present=N`.
  - `import_reports_unreadable`: an entry without `uuid`, and one that isn't an object, are listed in `unreadable` with their index.
  - CLI: `velvet export --taskwarrior` on a temp data dir prints an array; `velvet import-taskwarrior f.json --yes` prints `Added N tasks; M were already here.`
- [ ] **Step 2: Run** `cargo test -p velvet-core tw_json` and `cargo test -p velvet-cli --test tw_json`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat: Taskwarrior JSON export and import`

### Task 11: Clients: repeat text, export and import entries

**Files:**
- Modify:
  - web: `apps/web/src/settings/ImportExport.tsx` (a format choice: "Velvet backup" or "Taskwarrior JSON"; an import of Taskwarrior JSON with a preview dialog showing the counts), and the task details component that shows the repeat (show `repeat_text` read-only as `Repeats: <text>` when `repeat` is null), plus `apps/web/src/engine/rpc.ts` for the new commands;
  - Android: `apps/mobile/lib/src/ui/settings/export.dart` and `settings_screen.dart` (the same two entries), the task detail screen (the read-only repeat line), and the bridge API in `apps/mobile/rust/src/api` with regenerated bindings.
- Test: web component tests (`*.test.tsx`) for the preview dialog and the repeat line; a Flutter widget test for each; one Playwright spec (`e2e/import-export.spec.ts`, extended): export Taskwarrior JSON, then import it into a fresh profile, and the counts show.

- [ ] **Step 1: Write the failing tests** named above. The assertions:
  - the preview shows `N new, M already here, K unreadable`;
  - the repeat line text is `Repeats: every monday`.
- [ ] **Step 2: Run** `npm test` (web) and `flutter test test/<new files>`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the same, plus `npx playwright test e2e/import-export.spec.ts --project=chromium`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(clients): Taskwarrior export and import, read-only repeat text`

### Task 12: `velvet taskwarrior`: the version check and hiding Velvet records; the round-trip suite

**Files:**
- Modify: `crates/velvet-core/src/taskwarrior.rs` (the include text), `crates/velvet-cli/src/main.rs` or the account command that runs `velvet taskwarrior` (the version check and the filter merge), the web and Android "Set up Taskwarrior" text (show the minimum version), `docs/self-hosting.md` (Taskwarrior 3.6 minimum, what the include does)
- Create: `tool/taskwarrior/roundtrip.sh`. It builds or uses `velvet-tw:3.6.0` (from upstream's `docker/task.dockerfile` at tag `v3.6.0`), plus a local `velvet-server:dev`, the Linux CLI, and a throwaway account (`VELVET_CHECK_PASSWORD`), as `check.sh` does.
- Modify: `.github/workflows/ci.yml`, a job `taskwarrior-roundtrip` that runs it, with the image cached by key `tw-3.6.0`
- Test: `taskwarrior.rs` unit tests, a CLI test, and the script itself

**Interfaces:**
- Produces:
  - `TaskwarriorSettings::taskrc()` now also emits the three `uda`/`report.all.filter` lines;
  - `pub fn merged_all_filter(existing: Option<&str>) -> String` returns `velvet_kind.none:` or `(<existing>) velvet_kind.none:`;
  - `pub fn check_task_version(output: &str) -> Result<(), String>` parses `task --version` output (`3.6.0`) and errs with `Velvet needs Taskwarrior 3.6 or later (found X)`.

- [ ] **Step 1: Write the failing unit tests:**
  - `taskrc_includes_hiding_lines`;
  - `merged_filter_with_and_without_existing`;
  - `version_check`: `3.6.0` and `3.7.1` pass; `3.5.0` errs with the exact message; unparseable output passes, with the caller printing the requirement.
  - CLI test (with a fake `task` on `PATH` printing `3.5.0`): `velvet taskwarrior --yes` exits non-zero and writes no include.
- [ ] **Step 2: Run** `cargo test -p velvet-core taskwarrior` and `cargo test -p velvet-cli --test taskwarrior`. Expected: FAIL, then implement, then PASS.
- [ ] **Step 3: Write `roundtrip.sh`.** Each check prints `ok <name>` or `FAIL <name>`, and the script exits non-zero on any FAIL. The checks:
  - every field in the spec's table, plus priority, tags, an annotation, `depends`, `wait`, `until`, `start` and a UDA, written in Velvet → sync → `task export` shows it; written with `task` → sync → `velvet export` (raw) shows it. Nothing else changed: compare whole maps, ignoring `modified`;
  - a repeat made in Velvet and completed in Taskwarrior → one successor, seen by both; made in Taskwarrior with `iter:every monday` and completed in Velvet → the same;
  - both complete the same instance before syncing → one successor after both sync;
  - `task all`, `task export all` and `task tags` don't show Velvet records;
  - `task <list-uuid> done`, then a Velvet sync and a Velvet list edit → the record is back to `prio-list`;
  - a date changed with `task <id> modify scheduled:…` shows in `velvet show`;
  - the subtask mirror appears as `depends` in `task export`;
  - Taskwarrior 3.5 (`prio-tw-check:sid`, renamed `velvet-tw:3.5`): `velvet taskwarrior` refuses.
- [ ] **Step 4: Run it** in WSL (keep a `wsl -e sleep 900` running in the background; check progress at least every 5 minutes): `VELVET_CHECK_PASSWORD=<throwaway> tool/taskwarrior/roundtrip.sh velvet-server:dev`. Expected: all `ok`, exit 0. Then fix the dependency keys in Task 6 if `depends` differs from 3.6's own writes.
- [ ] **Step 5: Commit** `feat: velvet taskwarrior needs 3.6 and hides Velvet records; Taskwarrior round-trip suite`

### Task 13: Owner runbook (data migration) and the upstream time-zone PR draft

**Files:**
- Modify: `docs/upgrading-from-prio.md` (from plan 1), adding the data-migration steps:
  - back up the server folder;
  - export a Velvet backup from one device;
  - update **every** device first, because 0.7 must not sync after the migration;
  - let one device migrate;
  - check Lists, repeats and dates against the backup.

  It says the sync key is never needed for any step.
- Create: outside the repo, in `C:\Users\Rudhra\Code\worktrees\tc-tz` (a fresh clone of `GothenburgBitFactory/taskchampion`, branch `iter-timezone`), a small change that lets a caller set the time zone that iterative scheduling uses (for example `Replica::set_time_zone(Tz)`, or a `Task::done_in(tz, ops)`; pick what fits upstream's style after reading `src/task/time.rs`), with tests. **Don't push and don't open a PR**; the owner is asked first.

- [ ] **Step 1: Write the runbook section.**
- [ ] **Step 2: Make the upstream draft.** Run `cargo test` in the clone. Expected: PASS. Write a one-paragraph PR description into `C:\Users\Rudhra\Code\worktrees\tc-tz\PR.md`.
- [ ] **Step 3: Commit** the runbook in this repo: `docs: owner runbook for the Velvet data migration`

### Task 14: Wrap-up: full suites, manual pass, PR

- [ ] **Step 1: Full suites:**
  - `cargo test --workspace`;
  - `cargo clippy --workspace --all-targets -- -D warnings`;
  - `apps/web`: `npm test`, typecheck, `npx playwright test` (all three browsers);
  - `apps/mobile`: `flutter analyze`, `flutter test`;
  - `tool/check-no-prio.sh`;
  - `tool/taskwarrior/roundtrip.sh`.

  Expected: all pass. Record any known flakes per the handoff.
- [ ] **Step 2: Manual pass in Chrome** (or Playwright Chromium with screenshots, if the password manager blocks automation) against a local `velvet-server`, with throwaway accounts only:
  - sign up and pair;
  - add a daily repeat, complete it, and check the next instance and the date;
  - check that an overdue repeat skips missed days;
  - export Taskwarrior JSON and import it into a second profile;
  - check About shows Velvet Tasks;
  - rename and delete a list.
- [ ] **Step 3: Manual pass on the emulator** (`Medium_Phone_API_36.0`, `app.velvettasks`): pair by setup code, the repeats as above, a reminder firing for a date-only task at the reminder time, and the read-only repeat line for a task created with `task … iter:every monday`.
- [ ] **Step 4: Run the migration rehearsal by hand.**
  1. Build a 0.7-shaped dataset with the `v0.7.0` CLI binary (`git worktree` at tag `v0.7.0`, temp data dir) against a local 0.7 server image.
  2. Upgrade the server to `velvet-server:dev` (its database renames).
  3. Point the new CLI at a copy of that data dir. It moves the folder and migrates.
  4. Check `velvet show` and the views.
- [ ] **Step 5: Open the PR** to `public` (signed commits only):
  - the title is `Velvet: rename and Taskwarrior data model`;
  - the body lists both plans, the manual passes, the migration rehearsal, and that `ci.yml` changed, so the owner merges;
  - it ends with the attribution lines.

  Watch CI to green, and rerun known flakes once.
- [ ] **Step 6:** Ask the owner before tagging, releasing, the compose PR, deploying, and opening the upstream TaskChampion PR.
