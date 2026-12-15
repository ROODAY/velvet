# Velvet: the rename and the Taskwarrior data model

Date: 2026-12-14. Status: draft for the owner's review.
Sources: the owner's product brief (kept outside the repo) (principle 4, "Taskwarrior feature coverage", "Import and export"), the [review against the brief](../reviews/2026-12-14-brief-review.md) (findings D1–D7), and the conversation of 2026-12-14. The product is now called **Velvet** (velvettasks.app). This spec covers two pieces of work that ship together as one release, so the owner migrates once:

1. **The rename:** everything called Prio becomes Velvet (owner, 2026-12-14: "rename everything prio to velvet while we're here").
2. **The Taskwarrior data model:** Velvet's storage on Taskwarrior's terms.

They are planned as two plans, the rename first. Below, "Velvet" names the new code; paths like `crates/prio-core` are today's names.

## Intent

Velvet's data should be Taskwarrior's data. Under the hood, every concept Velvet stores uses Taskwarrior's own fields and semantics wherever Taskwarrior has one, so a Taskwarrior 3 user and a Velvet user see the same tasks, and every Taskwarrior feature (priority, tags, annotations, dependencies, wait, until, UDAs, urgency, repeats) is already supported in the data and only needs exposing in the UI later. **Apart from the name, the UI doesn't change in this spec:** it stays simple and Google Tasks-like. Easing people into Taskwarrior's power features is later work that this spec makes cheap.

Why now: the data model gets harder to change with every user, and the owner is currently the only user, so breaking changes cost one migration of the owner's data and nothing else (owner, 2026-12-14).

## Goals

1. Everything Velvet writes round-trips through the Taskwarrior 3 CLI unchanged, including fields Velvet doesn't show.
2. Everything Taskwarrior 3.6 writes is read correctly by Velvet: shown where Velvet has a UI for it, kept intact where it doesn't.
3. Repeats use TaskChampion's **iterative tasks**, the model Taskwarrior 3.6 supports natively.
4. Velvet's own bookkeeping (lists, settings) stays out of Taskwarrior's everyday reports.
5. An automated test suite proves 1–4 against a real Taskwarrior.
6. The owner's existing data is migrated by Velvet, with a backup first.
7. No "Prio" is left in code, builds, images, docs or the UI, except in history (changelogs, old specs, git) and in migration code that reads the old names.

## Non-goals

- New UI for Taskwarrior features (priority, tags, annotations, dependencies, wait, until, start/stop, urgency, filters, the advanced view). Data support only.
- Taskwarrior 3.5 and older. **Velvet supports Taskwarrior 3.6 and later** (owner, 2026-12-14).
- Taskwarrior's legacy recurrence (`recur`, `mask`, templates). Velvet neither writes it nor shows it as repeating. The one thing kept is the list-rename safety fix (D2), so a Velvet rename can't split a Taskwarrior user's list (see "Legacy recurrence").
- New branding (logo, colours, icon) or the public website. The rename changes names only.
- The owner's infrastructure names (`prio.ts.rooday.com`, the compose repo's service names). Those are the owner's to change.
- Other importers (Microsoft To Do and the rest of the brief's list) and other backends (S3, GCS).
- Backward compatibility for other users' data: the owner is the only user (owner, 2026-12-14).

## Anti-goals (a failure even if it technically works)

- A translation layer that rewrites one Velvet concept into several Taskwarrior records, or encodes one in a lossy way (for example one repeat as two templates). The owner wants no hacky mapping layers.
- Any change that drops, rewrites or reorders a field Velvet doesn't own.
- Repeats that pile up: a missed repeating task must never leave a stack of copies to clean up.
- Velvet records showing up as tasks in Taskwarrior's everyday reports.
- Touching the owner's real data in any test, or handling the sync key.

# Part 1: the rename

## Names

**`velvet` everywhere a name only has to be unique inside the project. `velvettasks` where it has to be unique worldwide.** This is Claude's call; the owner asked whether plain `velvet` has issues. Plain `velvet` is fine for internal names:
- the crates aren't published (`publish = false` in every crate);
- the Dart package, TypeScript identifiers and data keys never leave the project.

The global names are where clashes matter:
- An Android app id must be unique on Google Play.
- A URL scheme is shared by every app on a phone.
- An apt or Homebrew package name is shared with every other package. From memory, not checked: Debian already has a package called `velvet`, the Velvet genome assembler, whose commands are `velveth` and `velvetg`, so a future `.deb` should be `velvet-tasks`. The command `velvet` itself doesn't clash with it.

| Thing | Today | After |
|---|---|---|
| Product name in the UI, docs, README, CLA, About | Prio | Velvet. The app label is "Velvet"; About and store text say "Velvet Tasks" |
| Crates | `prio-core`, `prio-cli`, `prio-server`, `prio-wasm`, `prio-strength` | `velvet-core`, `velvet-cli`, `velvet-server`, `velvet-wasm`, `velvet-strength` (Rust modules `velvet_core` etc.) |
| CLI command | `prio` | `velvet` |
| Server binary and its database | `prio-server`, `prio-server.sqlite3` | `velvet-server`, `velvet-server.sqlite3` |
| Images | `ghcr.io/rooday/prio-server`, `prio-web` | `ghcr.io/rooday/velvet-server`, `velvet-web`. The old images stay published as they are |
| Environment variables | `PRIO_*` (`PRIO_TOKEN`, `PRIO_DOMAIN`, `PRIO_SMTP_URL`, …) | `VELVET_*`. Only the new names are read |
| Android app id and namespace | `app.prio` | `app.velvettasks`. This is a new app: it installs beside Prio rather than updating it. Same signing key; the version code continues |
| Dart package | `prio` (check `pubspec.yaml`) | `velvet` |
| URL scheme (setup codes, QR) | `prio://` | `velvettasks://` |
| Web storage (IndexedDB) | `prio`, the settings database | `velvet`, … (fresh) |
| CLI data folder | `%APPDATA%\prio-cli` and the Linux/macOS equivalents | `…\velvet-cli`, moved over automatically (below) |
| Data keys | `prio.*` | `velvet_*` (Part 2). The list and settings statuses keep `prio-list` and `prio-meta`, because a status must start with `p` (Part 2) |
| Repository | `ROODAY/prio` | `ROODAY/velvet`. The owner renames it in GitHub settings; GitHub redirects the old URL. Afterwards Claude updates the `public` remote and the links in the repo |

## What survives the rename on each device

- **CLI:** on first run, if `velvet-cli` doesn't exist and `prio-cli` does, the CLI moves the folder (one rename) and says so. The key, session and tasks come along, so nobody types the key. The `prio` binary in `~/.cargo/bin` is left alone; the runbook tells the owner to remove it.
- **Web:** starts empty under the new storage names. The owner signs in again with a setup code from another device (the existing pairing flow). The tasks come from the server.
- **Android:** the new app id is a fresh install. The owner pairs it by scanning the web's setup QR, checks it synced, then uninstalls Prio. Its exact-alarm and notification permissions are asked again.
- **Server:** on start, if `velvet-server.sqlite3` is missing and `prio-server.sqlite3` exists in the data folder, the server renames it, along with its `-wal`/`-shm` files. The sync data folder keeps its layout. Sessions and devices survive, so a CLI that moved its folder keeps syncing.
- **Push:** ntfy topics, UnifiedPush instance names and web push are re-registered by each device on its next start, as today. Builder: list any server-side name that includes "prio" and treat it like the database.

## Deployment

The release needs a compose change on the owner's server: the new image names, `VELVET_*` variables, and the same data volume. As always, Claude asks before opening that compose PR and before deploying. The runbook's order is:
1. back up;
2. deploy the new server;
3. move the CLI;
4. sign the web in again;
5. install and pair the new Android app;
6. let one device run the data migration (Part 2);
7. check;
8. uninstall Prio.

# Part 2: the Taskwarrior data model

## What was verified (2026-12-14)

Against Taskwarrior 3.4.2, 3.5.0 and 3.6.0 in Docker (throwaway data; images built from Debian sid and upstream's `docker/task.dockerfile`), and the current source of Taskwarrior (`master`, 3.6.0+) and TaskChampion (`master`, 3.2.1-pre):

- **Taskwarrior 3.6.0 was released 2026-11-25.** Its Rust part uses `taskchampion = "3.2.0"` with `iterative-tasks` on (`src/taskchampion-cpp/Cargo.toml`). Velvet already pins `taskchampion =3.2.0` (released 2026-11-21).
- **Iterative tasks** (`taskchampion/docs/src/iterative-tasks.md`, `src/task/task.rs`):
  - Status `iterative`. Fields: `iter` (an RRULE without DTSTART, a Taskwarrior shorthand like `daily`, an ISO-8601 duration, or an English phrase) and `iter_type` (`fixed`, `fixed+` or `chained`). `iter_count` counts up from 1.
  - The anchor is the first of `due`, `scheduled` or `wait`. The rule is re-derived from `iter` on every completion, so editing `iter` takes effect.
  - Completing it closes it and creates the successor, with id `uuidv5(ITERATIVE_NAMESPACE, completed uuid)` (`task.rs:27, 559`). Two devices completing the same task converge on one successor. There is one live task per series.
  - Successor fields: everything is copied except `dep_*` and `annotation_*` (not copied), `iter`/`iter_type` (moved from the completed task to the successor), `start` (cleared), and `entry`/`modified` (set to now).
  - `fixed+` picks the first occurrence strictly after the later of now and the completed occurrence (`task.rs:474-479`). Missed occurrences are skipped, and completing early still advances.
  - Deleting the live task ends the series. So does clearing `iter`.
  - **On wasm, TaskChampion computes in UTC** (`src/task/time.rs`: `local_tz()` returns `Tz::UTC` on `wasm32`). Timed repeats on the web would shift by an hour across DST.
- **Taskwarrior 3.6.0 runs iterative tasks.** `task add … iter:… iter_type:fixed+ status:iterative` works. Completing gave one successor with a v5 uuid: weekly Mon+Wed skipped missed days (Dec 7 → Dec 16); `FREQ=MONTHLY;BYDAY=2TU` went Dec 8 → Jan 12. Taskwarrior has no setting to turn the feature on or off.
- **Taskwarrior 3.4.2 and 3.5.0 with an iterative task:** `task next` and `task list` work, but `task all`, `task export` and any command naming the task fail with "The status 'iterative' is not valid." The cause is `Task::textToStatus` (`src/Task.cpp:154`): Taskwarrior reads a status by its first letter. `p` reads as pending, `c` completed, `d` deleted, `r` recurring, `i` iterative (3.6+), `w` pending; anything else throws.
- **Unknown statuses** that start with `p` (today's `prio-list` and `prio-meta`) read as pending in Taskwarrior. TaskChampion leaves them out of the working set, so they get no ID and don't show in `task`, `next` or `list`. They do show in `task all` and in a bare `task export`, and a user can `done` or `modify` them by uuid (verified: `task <uuid> done` completed a list record; `modify foo:bar` overwrote its description).
- **Hiding:** an include file with `uda.velvet_kind.type=string` and `report.all.filter=velvet_kind.none:` hides records that carry `velvet_kind` from `task all`, `task export all` and `task tags`. A bare `task export`, `task count`, `task stats` and `task summary` still count them (verified, 3.5).
- **Dotted keys can't be filtered:** `prio.kind.none:` fails with "unrecognized attribute modifier 'kind.none'". Taskwarrior shows dotted keys only in `task info`, as `[prio.details my notes]`.
- **Taskwarrior's date conventions:** `due:2026-01-20` is stored as local midnight, and `eod` as 23:59:59 local. A past `until` makes Taskwarrior delete the task by itself (`handleUntil`). `done` and `delete` set `end`, and `done` removes `start` (`CmdDone.cpp:90-94`, `CmdDelete.cpp:92`).
- **Legacy recurrence** (`recur.cpp`) generates every missed instance, which is the pile-up. Monthly dates are computed from the previous instance and clamped to the month's end, so a series from Jan 31 drifts (Jan 31 → Feb 28 → Mar 28 → …). The man page recommends turning recurrence on for only one synced client, "a workaround for a duplication bug".
- **Taskwarrior has no subtasks.** Its `parent` field means "created by this recurring template". It accepted a circular dependency without error.
- **Google** documents none of the repeat options or the overdue behaviour (support.google.com/tasks/answer/7675838). The Tasks API has no repeat field.

## Approaches considered (repeats)

1. **Taskwarrior's legacy recurrence** (`recur`, templates, `mask`). It works with every Taskwarrior 3 version. But it piles up missed copies, drifts on day 29–31, has a documented duplication bug, and can't express "Mon and Wed" or "2nd Tuesday" without splitting one repeat into several templates.
2. **Keep Velvet's own model** (`prio.repeat` RRULE plus a successor chain), made safe. This is the least work, but Taskwarrior sees Velvet's repeats as one-off tasks, which breaks principle 4.
3. **TaskChampion iterative tasks (chosen).** This is TaskChampion's and Taskwarrior 3.6's own model:
   - it uses RRULE, so every Google option is expressible;
   - there is one live task per series, so nothing piles up;
   - `fixed+` gives the skip-missed behaviour the owner wants;
   - the successor ids are deterministic, so duplicates are prevented by design;
   - it is nearly Velvet's current design, which borrowed from it.

   Costs:
   - Taskwarrior 3.5 and older break on `task all` and `export` once an iterative task exists.
   - The feature is labelled experimental.
   - TaskChampion computes in UTC on the web.
   - One new dependency, `text2rrule` (approved by the owner, 2026-12-14).

The owner chose 3 ("for iterative tasks, I'm leaning towards yes"; then "yes write the spec", 2026-12-14).

## The data model

Each task is a TaskChampion task, a string-to-string map. **Velvet reads and writes only the keys below. Every other key is left exactly as it is, on every write path** (fix for D1: no path may rebuild a task from Velvet's typed record). Velvet's own keys move from the `prio.` prefix to `velvet_` with no dots, so Taskwarrior can filter on them and show them in reports.

| Concept (UI)                                                                               | Storage                                                                                                   | Notes                                                                                                                                            |
| ------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Title                                                                                      | `description`                                                                                             |                                                                                                                                                  |
| Details                                                                                    | `velvet_details`                                                                                          | Not annotations. Annotations (`annotation_<ts>`) are a separate, later feature; Velvet preserves them                                            |
| List                                                                                       | `project`; absent = My Tasks                                                                              | As now. Hierarchical projects (`Home.Garden`) stay opaque list names                                                                             |
| Status                                                                                     | `status`: `pending`, `completed` (+`end`), `deleted` (+`end`), `iterative` (open repeating task)          | Delete sets `end` if missing; complete sets `end` and removes `start`, as Taskwarrior does (D6). `waiting` reads as pending (Taskwarrior 2 data) |
| Hidden until                                                                               | `wait`                                                                                                    | A task with `wait` in the future is hidden from Velvet's views until then, as in Taskwarrior. No UI to set it                                    |
| Date (Google's date, optional time)                                                        | `scheduled`. Date-only: `scheduled` = **local midnight** of that day, plus `velvet_allday` = `YYYY-MM-DD` | Midnight replaces today's noon, to match Taskwarrior. See "Date authority"                                                                       |
| Deadline (date only)                                                                       | `due` = 23:59:59 local of that day (Taskwarrior's `eod`), plus `velvet_deadline` = `YYYY-MM-DD`           | As now, renamed                                                                                                                                  |
| Repeat                                                                                     | `status: iterative`, `iter` = RRULE (no DTSTART), `iter_type` = `fixed+`, `iter_count`                    | See "Repeats". The anchor is `scheduled` (Velvet's date). Velvet's rule that a repeating task has a date and no deadline stays in the UI         |
| Starred                                                                                    | tag `starred` (`tag_starred`) plus `velvet_starred_at`                                                    | As now, renamed                                                                                                                                  |
| Subtask                                                                                    | `velvet_parent` = parent uuid, **and** the parent's `depends` includes the subtask                        | See "Subtasks"                                                                                                                                   |
| Manual order                                                                               | `velvet_order` (fractional index, scoped to list and parent)                                              | As now, renamed                                                                                                                                  |
| Completed-with link                                                                        | today's `prio.completed_with` (renamed `velvet_completed_with`)                                           | Kept as is                                                                                                                                       |
| Google import id                                                                           | today's `prio.google_id` (renamed `velvet_google_id`)                                                     | Kept as is                                                                                                                                       |
| Priority, tags, annotations, `depends` (non-subtask), `until`, `start`, UDAs, unknown keys | Taskwarrior-native                                                                                        | Preserved on every write. Not shown in the UI. Readable and writable through the core for later UI                                               |

The other `prio.*` keys in `crates/prio-core/src/keys.rs` follow the same rule (`prio.x` → `velvet_x`): `prio.auto_deleted`, `prio.sort`, `prio.schema`, `prio.my_tasks_name` and `prio.kind`. `prio.repeat`, `prio.repeat_count` and `prio.prev` go away (see Repeats and Migration). If the code has any key not listed here, the same rule applies, and the plan lists it.

### Date authority (D3)

Velvet's day keys (`velvet_allday`, `velvet_deadline`) exist so a date-only task keeps its day across time zones. They only count while they agree with the timestamp; otherwise the timestamp wins, so a date changed in the Taskwarrior CLI shows up in Velvet.

- **Agreement test:** the day key agrees with the timestamp if the timestamp is local midnight (for `scheduled`) or 23:59:59 (for `due`) of that day in _some_ real UTC offset (−12:00 to +14:00). That allows a task written in another time zone.
- **No day key (Taskwarrior wrote it):** a `scheduled` or `due` at exactly local midnight on this device counts as date-only. A `due` at 23:59:59 local counts as a deadline on that day. Anything else counts as a timed date. Velvet doesn't write a day key on read; it writes one only when the user edits the date.
- **A timed `due` from Taskwarrior** (not 23:59:59) has no place in Velvet's date-only deadline. Show it as a deadline on that local day, keep the stored value, and never rewrite it unless the user edits the deadline.

### Repeats

- **Creating or editing a repeat** in Velvet sets `status: iterative`, `iter` (the RRULE text Velvet's repeat dialog builds today), `iter_type: fixed+`, and `iter_count: 1` (on create). It does this through TaskChampion's `Task::set_status` or the equivalent, so TaskChampion's own validation runs.
- **Completing** a repeating task goes through TaskChampion's completion (`Task::done` / `set_status(Completed)`), which creates the successor. **Exception:** where TaskChampion's time zone isn't the device's (wasm always, and any native platform where `chrono::Local` isn't the device zone), Velvet computes the successor itself:
  - same fields and same successor uuid (`ITERATIVE_NAMESPACE`);
  - same `fixed+` and `iter_count` rules;
  - same `COUNT`/`UNTIL` ending;
  - but in Velvet's time zone (the core's `tz`).

  A parity test runs both paths on the same inputs in a fixed zone and requires identical results. The builder checks Android's `chrono::Local` in plan task 1.

- **Reading** `iter_type: fixed` and `chained` series (made in Taskwarrior) works: Velvet shows them as repeating, and completion goes through the same path.
- **Rules Velvet's dialog can't show** (an `iter` that is a Taskwarrior shorthand, an ISO duration, an English phrase, or an RRULE outside Velvet's dialog, such as hourly) show a read-only repeat line with the raw text. The rule stays untouched unless the user replaces it.
- **Where the rule lives:** only on the live task, as in TaskChampion. A completed instance has no `iter`. It belongs to a series if a record with uuid `uuidv5(ITERATIVE_NAMESPACE, its uuid)` exists, deleted or not. Velvet adds no extra keys to either record, so its own successor path produces exactly TaskChampion's output; the parity test compares the full maps.
- **The anchor** is TaskChampion's: the first of `due`, `scheduled` or `wait`. Velvet's successor path picks it the same way. A Velvet repeat has only `scheduled`, so it anchors there. If a Taskwarrior user adds a `due`, the series follows the `due` in both apps. Velvet shows that task's deadline normally and keeps its rule that a repeating task can't get a deadline only for its own edits.
- **Subtasks:** Velvet's existing rules stay. A repeating task can't have subtasks, and a task with subtasks can't repeat (`store/tasks.rs:72, 172`), so a successor never needs to carry subtasks. A Taskwarrior-made iterative task with `velvet_parent` keeps it on the successor (TaskChampion copies it), so it stays under the same parent.
- **Uncompleting** a completed instance (Google's uncheck): copy `iter`, `iter_type` and the predecessor's `iter_count` back from its successor record, whether that record is open or deleted. Reopen the instance as `iterative`, and delete the successor if it's still open. If no successor record exists (expired), reopen it as a one-off task. Instances completed before the migration use Velvet's old successor ids; unchecking one reopens it as a one-off task (see Migration). The successor's edits stay on its deleted record, which is today's behaviour (D5 is accepted, not changed). Completing again reuses the same successor uuid. The builder verifies what TaskChampion does when the successor uuid already exists as a deleted record, and makes Velvet reopen that record instead of failing.
- **Deleting** a repeating task deletes the live instance, which ends the series (TaskChampion's rule). Velvet's "Delete" on a repeating task means "delete the series", which matches.
- **Minimum Taskwarrior: 3.6.** `velvet taskwarrior` runs `task --version` when it can. Below 3.6 it stops with "Velvet needs Taskwarrior 3.6 or later (found 3.5.0)" and changes nothing. If it can't run `task` (Taskwarrior on another machine), it sets up and prints the requirement. `docs/self-hosting.md` and the README state the minimum.
- **Legacy recurrence** (`recur`). Taskwarrior 3.6 still supports it, so a user can still have it:
  - Velvet doesn't treat it as repeating. A template (`status: recurring`) stays hidden, as today. Its instances are ordinary pending tasks to Velvet, with no repeat shown.
  - Velvet never generates instances, and never rewrites or deletes templates, with one exception: renaming or deleting a list also renames or deletes the templates with that `project` (D2). A rename sets their `project`. A delete sets their status to `deleted` with `end`, as Taskwarrior deletes a template. This is exactly what Taskwarrior 3.6 itself does: `task project:Old modify project:New` and `task project:Old delete` include the template (verified 2026-12-14). Without it, Taskwarrior keeps creating tasks under the old list name, and the list comes back.
- **Upstream:** draft a small TaskChampion PR that lets the caller supply the time zone used for iterative scheduling on wasm (and in general). **Ask the owner before opening it.** Velvet keeps its own successor path until a released TaskChampion has the fix and Velvet upgrades.

### Subtasks

- The tree is `velvet_parent`, as today: one level in the UI (Google's rule); the data allows any depth. A task deeper than one level shows at level one under its top-level ancestor.
- When Velvet makes a task a subtask, it also adds the subtask to the parent's `depends`. When it un-nests, moves or deletes a subtask, it removes that entry. Taskwarrior then shows the parent as blocked until its subtasks are done.
- `velvet_parent` decides the tree. A dependency that Taskwarrior users add or remove changes nothing in the tree: Velvet doesn't re-add a mirror dependency the user removed, and it doesn't treat a plain dependency as a subtask.
- Completing a parent completes its subtasks (as today), so the mirrored dependencies never block anything inside Velvet.
- A later advanced view shows "Blocked by" and "Blocks" from `depends`, skipping the entries that mirror a subtask (the subtask's `velvet_parent` points back).

### Lists and settings records

- These stay per-record, as today: one record per list (`status: prio-list`) and one settings record (`status: prio-meta`, the fixed `META_UUID`). The statuses must keep starting with `p`: that's what makes Taskwarrior read them as pending instead of failing, and keeps them out of the working set. Don't rename them to `velvet-…`; a `v` status breaks Taskwarrior.
- Each record gets `velvet_kind` = `list` or `settings` (replacing `prio.kind`).
- The include file that `velvet taskwarrior` writes gains:
  ```
  uda.velvet_kind.type=string
  uda.velvet_kind.label=Velvet
  report.all.filter=velvet_kind.none:
  ```
  If the user's own config already sets `report.all.filter` (read with `task _get rc.report.all.filter` or by parsing the taskrc, whichever works; the builder checks), the line written is `report.all.filter=(<theirs>) velvet_kind.none:`. The user's contexts are left alone.
- Every Velvet record's `description` reads `Velvet list: <name>` or `Velvet settings`, so a stray row in a bare `task export` explains itself. The list name moves to `velvet_name` on list records. Builder: today's list record keeps its name in `description`; move it.
- **Self-repair:** if a list or settings record's status no longer starts with `prio-` (a Taskwarrior user completed or deleted it), Velvet treats it as still active and puts the status back on its next write to that record. It doesn't write just to repair it. The UI only needs it to keep working.
- **Remaining cost, accepted:** a bare `task export`, `task count`, `task stats` and `task summary` include one row per list plus one for settings.

### Velvet's other fixes in this spec

- **D1:** every write path, including successor creation and import, changes only Velvet-owned keys on the stored map. Iterative completion copies fields by TaskChampion's own table.
- **D6:** delete sets `end`; complete sets `end` and removes `start`.
- **`wait`:** tasks with a future `wait` are hidden from Velvet's views (lists, Starred, All tasks, CLI `show`) and from reminders until the `wait` passes.

## Export and import

- **Taskwarrior JSON export** on every client (web, Android, CLI `velvet export --taskwarrior`, or a format flag; builder's call on the CLI spelling). It's the format `task export` writes (the dates as `YYYYMMDDTHHMMSSZ`, `tags`, `annotations` and `depends` as arrays), it's readable by `task import`, and it covers only tasks: no list or settings records, and no deleted tasks unless asked.
- **The existing full backup** (`prio-export`, raw keys of every record) stays as "Velvet backup", for a complete restore.
- **Taskwarrior JSON import:**
  - it reads `task export` output;
  - it previews the counts before writing: new tasks, tasks already present by uuid, and anything it can't read;
  - it adds new uuids and leaves existing ones unchanged, so it's safe to run twice;
  - it reports what it skipped.

  Lists come from `project`. Each imported task keeps all its keys.

## Migration of existing data (schema 3)

`prio.schema` (renamed `velvet_schema`) goes from 2 to 3. On the first sync after upgrading, the first device to run 3 migrates every record in one undoable commit, then syncs:

1. Rename every `prio.<key>` to `velvet_<key>`, and add `velvet_kind`. On list records, copy the name to `velvet_name` and set `description` as above.
2. Date-only `scheduled` moves from local noon to local midnight of its `velvet_allday` day, in the migrating device's time zone (the core's `tz`). Two devices in different zones may write different midnights. Sync keeps one of them, and either passes the date-authority agreement test, so the day is the same either way.
3. Repeating series: the live (open) instance becomes `status: iterative` with `iter` = its RRULE, `iter_type: fixed+` and `iter_count` = its `repeat_count`. `prio.repeat`, `prio.repeat_count` and `prio.prev` are removed from **every** record, live and history alike. A pre-migration completed instance is then a plain completed task, and unchecking it reopens it as a one-off. That's accepted: only the owner's history is affected. Builder: confirm how Velvet's RRULE text maps to `iter` (`COUNT` and `UNTIL` included) and that a migrated live task's next successor date matches what Velvet would have produced.
4. Subtasks get their parent's mirror `depends`.

Every step is deterministic per record, so two devices migrating at once write the same values and converge.

**Older clients:** 0.7 doesn't check for a newer schema. It refuses only schema 1 (`crates/prio-core/src/store/mod.rs:266`). After the migration it would also read list records without `prio.kind` wrongly, and would write `prio.*` keys again. So the runbook has the owner update **every** device (CLI, web, Pixel) before any device migrates, and no 0.7 client may sync afterwards. From this version on, a client that finds a schema newer than it knows stops writing and syncing for that account and says "Update Velvet to keep syncing". That covers the next migration.

**The owner's migration:** a runbook in `docs/` tells the owner to:

- back up the server folder (as before each release);
- export a Velvet backup from one device;
- update every device;
- let one device migrate;
- check the result.

Claude never handles the sync key. A rehearsal runs the migration on a synthetic copy that has the owner's kinds of data (lists, subtasks, starred, timed and date-only dates, deadlines, every repeat shape Velvet's dialog makes), never on the owner's data.

## Tests

- **Unit tests in prio-core** for each row of the data table, date authority, repeats (both successor paths and the parity test), subtasks and dependencies, list record repair, the `wait` hiding, and the migration.
- **A round-trip suite against real Taskwarrior,** automated, building on `tool/taskwarrior/check.sh`:
  - a local prio-server, the Linux CLI and Taskwarrior 3.6.0 in Docker (from upstream's `docker/task.dockerfile`, as 3.4.2 is built today);
  - for every field in the table, plus priority, tags, annotations, `depends`, `wait`, `until`, `start` and a UDA: write in Velvet, sync, read with `task export`; and write with `task`, sync, read with `velvet export` (raw);
  - assert that nothing changed except what the step changed;
  - repeats: create in each app, complete in the other, check one successor; complete on both before syncing, check they converge;
  - lists: `task all`, `task export all` and `task tags` don't show Velvet records; a damaged list record is repaired;
  - Taskwarrior 3.5 in the same harness: `velvet taskwarrior` refuses with the minimum-version message and changes nothing.
- **CI:** add the round-trip suite as a job. It changes `.github/workflows`, so the owner merges that PR. Cache the Taskwarrior image if the build is slow.
- Wrap-up as always: the full suites, a manual pass in Chrome and the emulator, then the PR and green CI.

## Left to the builder

- Plan order and task size; code structure.
- The CLI spelling for the Taskwarrior export and import.
- Which platforms need Velvet's own successor path (check `chrono::Local` on Android and the CLI's platforms).
- How the round-trip suite is structured, and whether it lives in `tool/taskwarrior/` or as a Rust test that shells out to Docker.

## Calls made by Claude (for the owner to check)

1. Velvet keys use the `velvet_` prefix (not `velvettasks_`): short, and internal to the project.
2. List and settings statuses stay `prio-list` and `prio-meta`, because a status must start with `p`.
3. New repeats are always `fixed+`. Velvet's UI doesn't offer `fixed` or `chained`, but reads and completes them.
4. The Taskwarrior JSON export excludes Velvet's records and deleted tasks; the full backup has everything.
5. `velvet taskwarrior` refuses Taskwarrior 3.5 or older outright (the owner set 3.6 as the minimum). If it can't run `task`, it sets up anyway and prints the requirement.
6. A timed `due` from Taskwarrior shows as a date-only deadline but is never rewritten unless edited.
7. The repeat rule lives only on the live task, as in TaskChampion. Unchecking a completed instance takes the rule back from its successor; pre-migration history reopens as one-off tasks.
8. The repeat anchor is TaskChampion's (`due`, then `scheduled`, then `wait`) in both successor paths.
9. The migration converts date-only times in the migrating device's time zone.
10. `velvet` for internal names; `velvettasks` for the Android app id (`app.velvettasks`) and the URL scheme (`velvettasks://`); `velvet-tasks` for any future OS package.
11. The app label is "Velvet"; About and store text say "Velvet Tasks".
12. Only the new `VELVET_*` variables are read: no fallback to `PRIO_*`.
13. The web and Android start fresh and are paired again, while the CLI folder and the server database are moved automatically. Moving them keeps the CLI signed in without anyone typing the key.
14. The rename and the data model ship as one release, so the owner migrates once.
