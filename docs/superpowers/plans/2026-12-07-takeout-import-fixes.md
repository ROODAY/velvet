# Takeout Import Fixes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the Google Takeout importer import today's Takeout format correctly (all-day dates in the account's zone, hidden past repeat occurrences, deadlines, newest-first order), and report repeating tasks so they can be re-created by hand.

**Architecture:** All rules live in `crates/prio-core/src/import_google.rs`. `ImportReport` gains a `repeats` list, which flows to the CLI, the web app (ts-rs bindings) and the phone (flutter_rust_bridge DTO). No new modules.

**Tech Stack:** Rust (prio-core, prio-cli), TypeScript/React (apps/web), Dart/Flutter (apps/mobile), with ts-rs and flutter_rust_bridge codegen.

**Spec:** `docs/superpowers/specs/2026-12-07-takeout-import-fixes-design.md`

## Global Constraints

- Idempotency unchanged: task uuid = UUIDv5(`PRIO_NAMESPACE`, `google:{id}`), list uuid = UUIDv5(`google-list:{id}`).
- Fixtures are synthetic. Never read, copy or derive from the owner's real `Tasks.json` (the primary checkout `Prio-Client` is off-limits).
- Generated bindings are regenerated, never hand-edited: web `cargo test -p prio-core --features ts export_bindings` (output in `apps/web/src/core/generated/`), phone `bash tool/codegen.sh` from `apps/mobile`.
- No personal details (real paths, emails, account names) in code, fixtures or commits.
- Commits are signed. If signing fails, retry once, then `git -c commit.gpgsign=false commit`, and report it. Never `--no-verify`. Never change git config. Never push.
- Commit trailer:
  ```
  Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_014Z6uUFE8tqhEmiUs1QwpiV
  ```

## Source-shape rule (designer's call, not in the spec)

Takeout and the API both use the field `due`, but they mean different things by it. In Takeout it is the **deadline**; in the API it is the **date**. A task is **Takeout-shaped iff it has `created`**. Every Takeout task carries `created`, and API tasks never do. The rules:
- **Takeout-shaped tasks:**
  - the date comes only from the last `current` `scheduled_time` entry;
  - `due` is the deadline.
- **Other tasks (API-shaped):**
  - the date comes from `scheduled_time` if it is present, else from `due` (today's behaviour);
  - the deadline comes from a `deadline: {"date": {"year","month","day"}}` object if one is present.

## Review Focus

1. **A store whose zone is ahead of UTC** (Asia/Tokyo): Google writes the Dec 8 all-day task as `2026-12-07T15:00:00Z`, and it must import as AllDay(2026-12-08), not Dec 7. Test: `all_day_in_store_zone_ahead_of_utc` (Task 1).
2. **A genuinely timed task at a whole hour that isn't local midnight** (`2026-12-23T17:00:00Z` in Los Angeles is 9:00 AM) must stay timed. Test: `timed_task_stays_timed_in_store_zone` (Task 1).
3. **A re-run after the owner has edited an imported task in Prio** keeps today's behaviour (the import overwrites the fields it owns). Nothing new is needed; `import_is_idempotent_and_atomic` must still pass.
4. **A PAST_HIDDEN occurrence that is also a parent's id**: its children must not crash the import, and they become top-level, just like a missing parent today. Test: `past_hidden_parent_orphans_children` (Task 1).
5. **Repeat series titles that are empty or duplicated**: list each title once. An empty title shows as `(untitled)`. Test: `repeats_listed_once_per_title` (Task 1).

---

### Task 1: Importer rules in prio-core

**Files:**
- Modify: `crates/prio-core/src/import_google.rs`. The input structs are `GTask` and `GList` (around lines 24-76), followed by `to_when`, `prepare`, `fallback_cmp`, `assign_orders` and `import_google` (which sets `rec.deadline`), plus the tests module.
- Modify: `crates/prio-core/src/model.rs:200` (`ImportReport`).
- Create: `crates/prio-core/tests/fixtures/google_takeout_2026.json`, a synthetic copy of the 2026-12 Takeout shape (below).
- Fix every other construction of `ImportReport` that the compiler reports (for example in `engine.rs`).

**Interfaces:**
- Produces: `pub struct ImportReport { pub lists_created: usize, pub tasks_created: usize, pub tasks_updated: usize, pub skipped: usize, pub repeats: Vec<String> }`, with derives unchanged.
- `repeats`:
  - holds the distinct titles of imported (non-skipped) tasks that have a `task_recurrence_id`;
  - is sorted ascending;
  - shows an empty or missing title as `(untitled)`.
- `GTask` gains:
  - `visibility: Option<String>`;
  - `task_recurrence_id: Option<String>`;
  - `deadline: Option<GDeadline>`, where `struct GDeadline { date: GDate }` and `struct GDate { year: i32, month: u32, day: u32 }`.

**Rules:**
- **All-day** (`to_when` gains the store zone `tz: chrono_tz::Tz`; `prepare` receives `tz` from `import_google`, which already has `index.tz`):
  - The instant is all-day iff its fractional part is zero and it is midnight in UTC **or** midnight in `tz`.
  - UTC midnight gives `AllDay(utc date)`. Otherwise, midnight in `tz` gives `AllDay(local date)`.
- **PAST_HIDDEN:** a task with `visibility == Some("PAST_HIDDEN")` is skipped exactly like `deleted: true` (`report.skipped += 1`). Its id is not in the import, so its children fall back to top level through the existing `resolve_parents`.
- **Deadline:**
  - For Takeout-shaped tasks, `due` maps to `deadline`: the UTC date if it is UTC midnight, else the date in `tz`.
  - For API-shaped tasks with a `deadline` object, use `NaiveDate::from_ymd_opt`; an invalid date is `InvalidInput`, like the other bad fields.
  - Set `rec.deadline` from the prep, replacing today's `deadline: None` path for existing records too.
  - **Exception:** if the record ends up with `repeat.is_some()` (a re-run over a task the owner has since made repeating), keep `rec.deadline` unchanged, because the core rejects a deadline on a repeating task.
- **Order** (`fallback_cmp`, used only when neither sibling has `position`):
  - sort by `created`, newest first, where tasks with `created` come before tasks without;
  - then by Google id.
  - The date and title ordering are removed.

**Fixture `google_takeout_2026.json`:** used with the store zone `America/Los_Angeles`. Two lists:
- **`L1` "My Tasks"**, with these tasks (all have `created`):
  - **`star`:** starred with `star_time`, no date, created `2026-12-07T18:51:39Z`.
  - **`dateonly`:** `scheduled_time` current start `2026-12-08T08:00:00Z`, created `2026-12-07T18:51:45Z`.
  - **`timed`:** start `2026-12-23T17:00:00Z`, created `2026-12-04T01:50:42Z`.
  - **`sub2`:** parent `timed`, created `2026-12-07T19:20:00Z`.
  - **`sub1`:** parent `timed`, created `2026-12-07T19:10:00Z`.
  - **`rep-now`:** "Repeat test", `task_recurrence_id` `R1`, start `2026-12-08T08:00:00Z`.
  - **`rep-old1`** and **`rep-old2`:** "Repeat test", `R1`, `"visibility":"PAST_HIDDEN"`, earlier starts.
  - **`dl`:** "Parent", status completed, `completed` set, `due` `2026-12-04T08:00:00Z`.
- **`L2` "Errands"**:
  - **`rep2`:** "Sub repeat", `task_recurrence_id` `R2`, no date.

- [ ] **Step 1: Write the failing tests** in the `tests` module (store zone `chrono_tz::America::Los_Angeles` unless named otherwise):
  - **`takeout_2026_all_day_and_timed`:**
    - `when` of `dateonly` is `AllDay(2026-12-08)`;
    - `when` of `timed` is `At(2026-12-23T17:00:00Z)`;
    - `when` of `rep-now` is `AllDay(2026-12-08)`.
  - **`timed_task_stays_timed_in_store_zone`:** a single task with start `2026-12-23T17:00:00Z` imports as `At(..)`.
  - **`all_day_in_store_zone_ahead_of_utc`:** store zone `Asia/Tokyo`; start `2026-12-07T15:00:00Z` imports as `AllDay(2026-12-08)`.
  - **`past_hidden_occurrences_skipped`:**
    - `rep-old1` and `rep-old2` are absent from the index;
    - `rep-now` is present;
    - `report.skipped == 2`.
  - **`past_hidden_parent_orphans_children`:** a child whose parent is PAST_HIDDEN imports with `parent == None`.
  - **`takeout_due_is_deadline`:**
    - `dl` has `deadline == Some(2026-12-04)` and `when == None`;
    - API-shaped `{"id":"a","title":"t","due":"2026-05-01T00:00:00Z","deadline":{"date":{"year":2026,"month":5,"day":3}}}` gives `when == AllDay(2026-05-01)` and `deadline == Some(2026-05-03)`.
  - **`order_newest_created_first`:**
    - top-level order in L1 (by `order`): `sub`-less siblings `star` < `dateonly` < `timed` (newest created first);
    - under `timed`: `sub2` < `sub1`;
    - a sibling without `created` sorts after those with it.
  - **`repeats_listed_once_per_title`:**
    - the fixture gives `report.repeats == ["Repeat test", "Sub repeat"]`;
    - adding an untitled `R3` task gives `"(untitled)"` in the list.
  - **`reimport_2026_changes_nothing`:** a second import of the fixture gives `tasks_created == 0` and `tasks_updated == 0`.
  - Update the existing test `dates_status_and_order_without_position` to the new rules. Its tasks have no `created`, so they stay API-shaped and `due` still gives the date. Only its order assertions change, to "by Google id" (all tasks lack `created`).

- [ ] **Step 2: Run** `cargo test -p prio-core import_google`. Expected: the new tests FAIL (missing fields, wrong `when`, wrong order).

- [ ] **Step 3: Implement** the rules above in `import_google.rs`, and add `repeats` to `ImportReport` and its constructors.

- [ ] **Step 4: Run** `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Expected: everything passes, sync tests skipped without `PRIO_SYNC_URL`. Clippy covers the CLI and the mobile bridge crate, so fix any `ImportReport` construction errors there by passing `repeats` through. (The CLI output itself is Task 2.)

- [ ] **Step 5: Commit** `prio-core: import today's Takeout format (all-day in the account zone, hidden repeats, deadlines, newest-first order)`.

### Task 2: Show the repeat list in the CLI, web and phone

**Files:**
- Modify: `crates/prio-cli/src/main.rs` (the `Cmd::ImportGoogle` arm, around line 531), plus a CLI test in `crates/prio-cli/tests/` next to the existing import test (find it with `grep -rn import-google crates/prio-cli/tests`).
- Regenerate: `apps/web/src/core/generated/ImportReport.ts`.
- Modify: `apps/web/src/settings/ImportExport.tsx` (`reportText`) and its unit test (find it with `grep -rn reportText apps/web/src`).
- Modify: `apps/mobile/rust/src/api/types.rs` (`ImportReportDto` around line 725, and the two conversions around lines 753 and 1030), then regenerate with `bash tool/codegen.sh`.
- Modify: `apps/mobile/lib/src/ui/settings/settings_screen.dart` (`importReportText`, line 19) and its unit test (`grep -rn importReportText apps/mobile/test`).

**Interfaces:**
- Consumes: `ImportReport.repeats: Vec<String>` (Task 1).
- Produces: `ImportReportDto.repeats: Vec<String>`, which is `List<String> repeats` in Dart.

**Copy** (one wording everywhere, appended on its own line after the existing summary, and only when `repeats` is non-empty):
`Re-create these repeats by hand: Repeat test, Sub repeat`

- [ ] **Step 1: Write the failing tests:**
  - **CLI:** importing the Task 1 fixture prints a line equal to `Re-create these repeats by hand: Repeat test, Sub repeat`, and `--json` output has `"repeats": ["Repeat test","Sub repeat"]`. The CLI's store zone comes from the machine: pass `TZ=America/Los_Angeles` the way the existing CLI tests set the zone, or check how they do it.
  - **Web `reportText`:** with `repeats: []` the text is unchanged. With `repeats: ["A","B"]` it ends with `\nRe-create these repeats by hand: A, B`. Check that the component renders newlines (`white-space: pre-line` or separate elements; follow what's there).
  - **Dart `importReportText`:** the same two cases.

- [ ] **Step 2: Run them, expecting FAIL:**
  - `cargo test -p prio-cli`;
  - `npm test` from `apps/web`;
  - `flutter test --exclude-tags golden test/<the settings test>` from `apps/mobile`.

- [ ] **Step 3: Implement:**
  - CLI output;
  - `cargo test -p prio-core --features ts export_bindings`, then `reportText`;
  - the DTO field and conversions;
  - `bash tool/codegen.sh`, then `importReportText`.

- [ ] **Step 4: Run the full checks:**
  - Rust: as in Task 1 Step 4.
  - Web: `npm run lint && npm run typecheck && npm test`.
  - Mobile: `flutter analyze && flutter test --exclude-tags golden`.
  - Expected: all pass, and `git status` shows only intended generated-file changes.

- [ ] **Step 5: Commit** `import: list repeating tasks to re-create (CLI, web, phone)`.

### Task 3: Docs

**Files:**
- Modify: `docs/superpowers/specs/2026-12-03-prio-v1-design.md` §7.3.
- Modify: `docs/superpowers/handoff-next.md` item 1.
- Modify: the spec `2026-12-07-takeout-import-fixes-design.md`, to add the source-shape rule above under "Left to the builder" as a decided call.
- Modify: the root `README.md`, if it describes what the Takeout import keeps or drops (`grep -n -i takeout README.md apps/*/README.md`).

- [ ] **Step 1: Update the docs:**
  - **§7.3:** Takeout (2026) carries subtasks (`parent`), stars, times, deadlines (`due`) and `task_recurrence_id`, but no manual order and no repeat rule. The import:
    - orders tasks without `position` newest-created first;
    - skips `PAST_HIDDEN` occurrences;
    - lists repeats to re-create.

    The API import was dropped on 2026-12-07; see the new spec.
  - **`handoff-next.md` item 1:** replace it with the cut-over steps from the spec's last section, and point to the spec.

- [ ] **Step 2: Verify** with `git diff --stat`: only docs changed, and no personal details (`grep -n -i "rudhra\|gmail\|nightmare" ` over the changed files returns nothing).

- [ ] **Step 3: Commit** `docs: Takeout-only cut-over`.
