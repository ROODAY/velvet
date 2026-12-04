# Phase 1 follow-ups

These are deferred minor findings from the phase-1 reviews, kept so the work isn't lost when the review workspace is deleted. The final whole-branch review triaged all of them as safe to defer.

## Decide in phase 2 (UI toggles)
- Uncompleting a repeating task's predecessor leaves its open successor, so two instances are open.
- Uncompleting a subtask under a completed parent leaves an open child under a completed parent.
- A cascaded repeating subtask's successor shows top-level while its parent is completed.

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
