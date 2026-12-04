# Phase 1 follow-ups

These are deferred minor findings from the phase-1 reviews, kept so the work isn't lost when the review workspace is deleted. The final whole-branch review triaged all of them as safe to defer.

## Resolved in phase 2

Settled by phase-2 spec §6 and implemented in the core (`8e14c2a`, `e074b6b`), with core unit tests and e2e coverage in `apps/web/e2e/tasks.spec.ts`:
- Uncompleting a repeating task's predecessor now deletes its open successor, so one instance stays open.
- Uncompleting a subtask under a completed parent reopens it and promotes it to the top level.
- A repeating subtask's successor showing top-level can no longer happen: the core rejects a repeat rule on a subtask and rejects indenting a repeating task.
- T7: the parent-complete cascade completing a repeating subtask without a successor. The case is gone with the rule above; legacy repeating subtasks from older data get no successor and no duplicate (`e074b6b`).

## Deferred minors (from the review ledger)
- T4: conflicting or duplicate RRULE parts are accepted silently (last one wins).
- T4: UNTIL accepts trailing garbage; a foreign-written UTC UNTIL can be read one day late.
- T4: next_due's silent None on internal failure needs a doc comment; `all(3)` needs a comment.
- T4: DST gap and ambiguity, yearly Feb 29, daily interval>1, and At with COUNT/UNTIL are untested.
- T4: the with_ymd_and_hms_helper trait is odd.
- T4: the test variable `bad` shadows fn bad.
- T5: order::midpoint recursion is unbounded for very long keys from sync (cap or make iterative).
- T5: lists() is O(lists x tasks), with norm_key allocations.
- T5: "latest Meta" depends on HashMap order (needs a comment).
- T5: a list record named "My Tasks" duplicates My Tasks. CARRY TO T6: uniqueness must treat the current My Tasks display name as taken.
- T5: test gaps: parent cycle A<->B, Date ties, subtasks under non-MyOrder lists, the Errands key assertion.
- T5: views::task returns None for Deleted tasks (later tasks should know).
- T6: ensure_meta with a non-meta record at META_UUID calls create on an existing uuid.
- T6: the meta-once test's tempdir cleanup isn't panic-safe (use tempfile).
- T7: the parent-complete cascade completes a repeating subtask without creating its successor, so the series ends silently.
- T7: update_task re-validates the existing rule and due on every patch, so a malformed synced or imported task can't be retitled.
- T7: complete on an already-completed repeating task returns None instead of the existing successor.
- T7: test gaps: unchanged-after-error, undo for move/delete/uncomplete, a deleted successor not recreated, the move order backfill.
- T8: OutOfSync maps to SyncRejected (maybe should be retriable).
- T8: the concurrent same-name test doesn't check that the lowest uuid supplies order and sort.
- T8: decode accepts "http://" with no host.
- T8: 404/429 map to Storage (should probably be Unreachable).
- T8: the stale-index test's count uses "+1 for meta".
- T8: pin taskchampion to "=3.2.0", since the error mapping depends on its exact strings.
- T9: no-op Ok commands publish. Cheap fix: skip publish when the index is unchanged (Index is PartialEq).
- T9: cfg gating should use feature="native", not just not(wasm32). Declare tokio's time and net features explicitly.
- T9: test-only fields in Shared; HTTP_PROXY could break the slow-sync test; gaps: failed open, sync after stop, sync-changed publish.
- T9: full Index clone per publish, O(n). Revisit in perf (T12).
- T10: clip_name may leave trailing whitespace (trim_end after the clip).
- T10: test gaps: non-Google fields survive re-import; starred/completed fallbacks on re-import; API fixture re-import idempotence; a bad task after valid ones.
- T11: resolve_list should error on an ambiguous case-insensitive duplicate.
- T11: the sync half of cli_roundtrip doesn't check starred, open state, stderr free of the key, or the --key and PRIO_SYNC_KEY paths.
- T11: add --parent falls back silently; %m and %d are lenient.
- T11: the data dir 0700 applies only via key commands. Call create_data_dir before Engine::open_sqlite for all commands.
- T12: assert the dataset distribution; fail the perf job if 0 tests ran; repeat share 4.3% vs 5%; print a note in debug.

## Deferred in phase 2 (from the phase-2 review ledger)

Core
- Reminders hide a successor by its from-date; the web re-plans hourly, so a successor's reminder can be up to an hour late.
- `push_successor` reopening an old successor overwrites edits made to it.
- The convergence test for two devices completing the same repeating task checks counts, not ids.
- No test covers undo of a cascaded completion.
- `deadline_never_reminds` is a weak test; a rejected update's resulting state is not asserted; `(DUE, None)` clears a foreign `due` by ruling.
- No test that clearing a date leaves the deadline alone; schema-1 test calls `ensure_meta` directly; stale test name `malformed_due_is_ignored`; `keys::DUE` doc comment is out of date.

Wasm and generated types
- ts-rs emits `T | null | null` for tri-state patch fields; serde-attribute warnings appear under `--features ts`; `Weekday` is typed as a string.
- `onChange` swallows exceptions thrown by JS listeners.

Web: engine, worker and sync
- The meta CSP does not govern the worker: send a CSP header at deploy time (phase 4).
- The time zone is fixed when the worker starts.
- `toErrorBody` does not check `kind`; the context value is not memoised.
- A revived port is marked visible; the epoch bumps before the IndexedDB write; the fixture timer is not cleared.
- The sync icon does not distinguish idle-never-synced; the offline e2e uses only the fallback worker.
- No back/forward navigation e2e; no count `aria` on cards; no `h1`.
- The Material Symbols font is 756 KB (subset it).

Web: tasks, editing and dialogs
- The Starred card is flat (`subtasks: []`), which affects its count.
- Global Undo semantics are not specified beyond the snackbar.
- No e2e that a quick double add does not duplicate.
- The repeat dialog reports errors after it has closed.
- Print uses `display` rather than visibility rules.
- No test for the spring-forward gap in the date picker; the calendar's today ring uses `dayjs()` now, not the engine clock.
- "Move to top" works on display order, not My order.

Web: drag and drop, keyboard
- No touch dragging.
- `ListCard` size is not covered by a test.
- More ignore-while-typing keyboard tests are wanted.

From the final phase-2 review
- SharedWorker version skew: after a deploy, an old engine keeps serving new tabs until every tab closes (phase 4, with the deploy story).
- `navigator.storage.persist()` is never requested, so the browser may evict the local replica under storage pressure (phase 4).
- Time-zone helpers are duplicated between the engine and the date labels.
- The reminder policy (5-minute late label, 1-hour late window, 48 h prune of `prio.shown`) lives in TypeScript; the phone will need it too, so move it to the core.
- Pairing the CLI with a key generated on the web needs the key copied by hand (documented in the README).
