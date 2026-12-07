# Takeout import fixes (the cut-over without the Tasks API)

Short design, 2026-12-07. Replaces item 1 of `handoff-next.md` (Google Tasks API import).

## Why

The owner switches off Google Tasks once their real data is in Prio. The plan was a Google Tasks API import, to get subtasks and manual order that Takeout lacked. A comparison on the throwaway test account (Takeout and API side by side, same day) changed that.

| | Takeout (2026-12) | Tasks API |
|---|---|---|
| Task and list ids | identical in both | identical in both |
| Starred, `star_time` | yes | **no** |
| Time of day | yes (`scheduled_time`) | **no** (`due` is date-only) |
| Subtasks (`parent`) | **yes, now** | yes |
| Manual order (`position`) | no | yes |
| Deadline | yes (`due`) | yes (`deadline` object) |
| Repeat rule | no (only `task_recurrence_id`) | no |

The owner wants stars and times kept, and says they never reorder by hand. In Google every list shows "My order", but with no dragging that order is "newest created first". This was checked on the test account: new tasks go to the top of the list, and new subtasks go to the top of their parent's subtasks. So **Takeout alone is enough**, and the API import, OAuth client and Cloud project are dropped.

The comparison also found three bugs that would hit the owner's real data in today's Takeout importer.

## Goals

1. **All-day dates.** Google writes a date-only task as midnight *in the account's time zone* (`2026-12-08T08:00:00Z` for Pacific); older exports used `00:00:00Z`. The importer treats only UTC midnight as all-day, so date-only tasks currently import as timed. New rule: a `scheduled_time` start is all-day iff it has no fractional seconds and is midnight in UTC **or** midnight in the store's time zone (`index.tz`), and the all-day date is that day.
2. **Hidden past repeat occurrences.** Takeout lists past, uncompleted occurrences of a repeating task with `"visibility": "PAST_HIDDEN"`, which Google never shows. Skip them and count them in `skipped`. The current occurrence imports as a one-off task, as before.
3. **Deadlines.** In Takeout, `due` is the deadline: "Parent" has `due: 2026-12-04T08:00:00Z` in Takeout and `deadline: {date: 2026-12-04}` in the API. Map `due` to `deadline` (a `NaiveDate`: the date of that instant in the store's time zone, or the UTC date if it is UTC midnight). The date (`when`) comes **only** from `scheduled_time` and no longer falls back to `due`. Also accept the API's `deadline: {date: {year, month, day}}` object, so API-shaped input keeps working.
4. **Order without `position`.** Siblings without `position` (same list and parent) sort by `created`, newest first, then Google id. Siblings with a `position` still sort by it, ahead of those without, as today.
5. **Repeats to re-create.** `ImportReport` gets `repeats: Vec<String>`: the titles of imported tasks that carry a `task_recurrence_id` (one per series, sorted, deduplicated). The CLI, web and phone show "Re-create these repeats by hand: …" after an import when the list isn't empty. The owner tells Claude the rules, and Claude sets them with `prio edit --repeat`.

## Non-goals

- The Google Tasks API import, OAuth, and reading the repeat rule (Google doesn't export it).
- Deadlines on repeating tasks. The core rejects them, and Google doesn't allow them either; a repeat-series task with a `due` keeps the deadline only while it stays a one-off.

## Constraints

- Idempotency is unchanged: UUIDv5 of `google:{id}` and `google-list:{id}`. A re-run updates in place.
- Fixtures are synthetic, in the 2026-12 Takeout shape. Never the owner's real `Tasks.json`.
- `ImportReport` is shared with the web (ts-rs, `apps/web/src/core/generated`) and the phone (flutter_rust_bridge, `apps/mobile/lib/src/rust`). Regenerate both bindings, don't hand-edit them.

## Approaches

1. **Fix the Takeout importer** (chosen). One code path in `prio-core`, and every client gets the fix.
2. Takeout plus an API pass for `position`. This was the original plan; it is only worth it for hand-ordered lists, which the owner doesn't have.
3. API only. It loses stars and times, which the owner wants kept.

## Left to the builder

- Wording of the repeat list on web and phone (follow the existing import-result text).
- Docs: update v1 spec §7.3 and `handoff-next.md` item 1 to match this design (Takeout now has `parent`; the API import is dropped).

Decided calls:

- **Source shape.** A task is Takeout-shaped iff it has `created`.
  - Takeout-shaped: the date comes only from the last current `scheduled_time`, and `due` is the deadline.
  - API-shaped: the date comes from `scheduled_time`, else `due`, and the deadline from a `deadline: {"date": {year, month, day}}` object.
- **Re-import and deadlines.** The import sets a task's deadline only when Google supplies one, and never on a repeating task. So a deadline set in Prio survives a re-import of a task without one. A deadline removed in Google is not cleared by a re-import.
- **Phone report.** The phone shows the import report, including the repeat list, in a brief SnackBar. The web and the CLI show it persistently.
- **All-day ambiguity, accepted.** Takeout gives no all-day flag, only a start instant, and exports have used both conventions: `00:00:00Z` (an earlier export) and midnight in the account's zone (the 2026-12-07 test export). The importer accepts both, so two kinds of timed task are read as all-day:
  - a task timed at exactly local midnight;
  - in zones west of UTC, a task timed at exactly the hour that is UTC midnight, for example 4:00 PM PST.

  Dropping the UTC rule would turn every all-day task in a `00:00:00Z`-style export into a timed task, which is far worse. Before the cut-over, check the real export for timed tasks at those hours.
- **Store zone.** The all-day and deadline dates use the importing device's time zone, which must be the Google account's zone.
- **Re-creating repeats.** A task imported with a deadline must have its deadline cleared before a repeat is set, because the core rejects a deadline on a repeating task. Google allows neither.

## Cut-over (after merge and release)

1. The owner requests a fresh Takeout of their real account (Tasks only).
2. The owner imports it on the web or with the CLI.
3. Claude re-creates the listed repeats with the CLI from the rules the owner gives.
