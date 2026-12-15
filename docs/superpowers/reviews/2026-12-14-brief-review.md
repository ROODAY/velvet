# Review against the brief (0.7.0)

Date: 2026-12-14. Scope: `main` at `9e11ea7` (0.7.0) against the owner's product brief (kept outside the repo). Read-only; no code changed. "Verified" means read in the code (file named); "inferred" means not checked against a running system. No real Taskwarrior was run for this review.

## 1. Data safety (first, as the brief asks)

Ordinary edits are safe: every edit path (edit, complete, uncomplete, delete, move, rename, reorder, indent, undo) diffs Prio's typed fields and writes only the changed keys onto the stored map, so UDAs, annotations, `depends`, `priority`, other tags and unknown keys survive (`crates/prio-core/src/record.rs`, `store/tasks.rs`). Nothing sends plaintext off the device: the push body is the constant `{"t":"sync"}` (`crates/prio-server/src/push.rs`), the live channel sends `event: sync` only (`events.rs`), reminders are scheduled on the device, and no analytics or crash-reporting SDK is present. The server only lets the account's own client id write (`crates/prio-server/src/gate.rs`); unknown client ids are never auto-created.

Findings that break principle 4 (never break Taskwarrior data), most severe first:

| # | Finding | Evidence | Status |
|---|---|---|---|
| D1 | **A repeat's next task drops every key Prio doesn't model** (priority, tags, annotations, UDAs, `depends`, `wait`, `until`). It is built from the typed `TaskRecord`, not the stored map. | `crates/prio-core/src/store/tasks.rs:313-327` | Verified |
| D2 | **Renaming or deleting a list skips Taskwarrior `recurring` templates.** Instances move; the template keeps the old `project` and Taskwarrior keeps spawning instances there: a rename splits the list, a delete brings it back. | `record.rs:64` (`recurring` → `Ignored`), `store/lists.rs` `rename_list`/`delete_list` | Verified |
| D3 | **Prio's `prio.deadline` and `prio.allday` win over Taskwarrior's `due` and `scheduled`.** A date changed in the `task` CLI on a Prio task is ignored by Prio, which keeps showing the old date. | `keys.rs`, `record.rs` | Verified |
| D4 | **`prio-list` / `prio-meta` statuses were never checked against the `task` CLI.** TaskChampion tolerates them; whether Taskwarrior 3's reports (`task all`, `task export`) show, mangle or reject them is unknown. `tool/taskwarrior/check.sh` runs a real Taskwarrior 3 manually but doesn't check this, and no automated test runs `task`. | `docs/superpowers/specs/2026-12-03-prio-v1-design.md:154`, `tool/taskwarrior/check.sh` | Unverified risk |
| D5 | Uncompleting a repeating task deletes its successor even if the successor was edited (the comment says "if nobody touched it"). The edits come back only if it's completed again. | `store/tasks.rs:~409-424` | Verified |
| D6 | Deleting a pending task doesn't set `end`; completing doesn't clear `start`. Taskwarrior does both (inferred). | `store/tasks.rs` `delete_task`, `complete` | Verified (Prio side) |
| D7 | Re-importing the same Google file overwrites later Prio edits and un-deletes tasks deleted since. No duplicates, but not "safe to run twice" in the brief's sense. | `crates/prio-core/src/import_google.rs:~366-418` | Verified |
| D8 | Web: Undo silently does nothing from ~2 s (the edit sync) to 5 s (the snackbar); the `Undone(false)` result is ignored. No data lost, but the user is told it worked. Android reports "Couldn't undo". | `apps/web/src/engine/core.ts:49`, `apps/web/src/tasks/Snackbar.tsx:29-32` | Verified |
| D9 | "Remove them from this device" (cross-account question, web) clears unsynced changes with no confirm and no Export offer. | `apps/web/src/account/SignInFlow.tsx:~600`, `signin.ts` | Verified |
| D10 | Web shows an idle cloud while sync is failing for any non-network error (an unfinished-upload retry that finds other data, storage errors, a proxy answering HTML). The error goes only to the console. Android shows "Couldn't sync". | `apps/web/src/engine/rpc.ts:275-290`, `session.ts:~167` | Verified |
| D11 | Rejoin after a key replacement or server move reports how many changes it added, not the ones it dropped (edits to tasks the server no longer has, or older than the server's). | `crates/prio-core/src/rejoin.rs:~125-200` | Verified |

Also accepted already by the owner, listed for completeness: deleted records are hard-deleted after 180 days on every device, Taskwarrior included (`store/mod.rs:50`, TaskChampion `expire_tasks`).

## 2. Requirements

W = web, A = Android, C = CLI. iOS and desktop are not built (see Platforms).

### Principles

| Principle | Status | Evidence |
|---|---|---|
| 1. Tasks only | Done | No out-of-scope features found |
| 2. Local-first | Done | Local-only mode on every client (accounts spec, decision 17) |
| 3. Private by design | Done | Client-side TaskChampion encryption on all clients (`crates/prio-core/src/sync.rs`); 32-byte random key never sent to the server (`key.rs`); push/live payloads contain no content; no analytics |
| 4. Never break Taskwarrior data | **Conflicts** | D1–D4, and repeats use their own model (below) |
| 5. No lock-in | Partial | Export on all clients, but in a Prio format (`export.rs`), not Taskwarrior JSON; self-hosting is free and documented |
| 6. Simple by default, powerful on request | Partial | The default UI follows Google Tasks; there is no advanced setting or view |
| 7. Open source | Done | See Licensing |

### Default UI ("basic")

| Requirement | W | A | C | Notes |
|---|---|---|---|---|
| Description, done/pending | Done | Done | Done | |
| Delete and undo | Partial | Done | Done | Web: D8 |
| Lists mapped to projects | Done | Done | Done | `project` = list name |
| Subtasks | Done | Done | Partial | One level, `prio.parent` (not Taskwarrior's `depends`); CLI has no drag |
| Drag to reorder | Done | Done | n/a | |
| Due date and time | Partial | Partial | Partial | Prio's date is stored in `scheduled`, its date-only deadline in `due`; a Taskwarrior user's due date shows only as a deadline |
| Reminders | Partial | Done | Partial | Web: in-page notifications while open; CLI lists them |
| Recurring tasks matching Taskwarrior | **Conflicts** | **Conflicts** | **Conflicts** | Own model: RRULE in `prio.repeat`, successor via `prio.prev` (`repeat.rs`); Taskwarrior's `recur`/`mask`/`parent` are not read or written; Taskwarrior's repeating instances show as plain tasks |
| Priority | Missing | Missing | Missing | |
| Tags | Missing | Missing | Missing | Only the `starred` tag |
| Today view | Missing | Missing | Missing | Views: lists, All tasks (web), Starred (`views.rs`) |
| Upcoming view | Missing | Missing | Missing | |
| Natural-language quick add | Missing | Missing | Missing | |
| Search | Missing | Missing | Missing | |

### Advanced UI

All Missing on every client: scheduled/wait/until/start/stop, annotations, dependencies, UDA display and edit, urgency and urgency sorting, filter syntax, saved filters/reports, contexts, a Taskwarrior command bar, and the "advanced" setting itself. Tasks with a future `wait` show as ordinary open tasks (`record.rs:58`). Unknown fields are preserved on edits (section 1) but never shown.

### Correctness tests

| Requirement | Status | Evidence |
|---|---|---|
| Tests that write in Prio and read with the Taskwarrior CLI, and the reverse, for every field | Missing | `tool/taskwarrior/check.sh` (manual, sync only, Docker); `crates/prio-cli/tests/taskwarrior.rs` tests only the taskrc; `views.rs` `index_tolerates_taskwarrior_data` parses Taskwarrior-shaped maps without running `task` |

### Sync and storage backends

| Backend | Status | Evidence |
|---|---|---|
| None (local only) | Done | All clients |
| Self-hosted `taskchampion-sync-server` | **Conflicts** | Clients sync only to Prio's server through `/s/<token>` (`sync.rs` `SyncConfig::session`); stock-server sync was dropped by design (accounts spec decision 17). prio-server can open a stock server's data folder, and the Taskwarrior CLI can sync to prio-server |
| S3 / S3-compatible | Missing | TaskChampion's `server-aws` feature not enabled |
| Google Cloud Storage | Missing | `server-gcp` not enabled |
| Google Drive | Missing | Not a TaskChampion backend; would be custom (unverified) |
| Hosted sync, Taskwarrior-compatible | Done | `prio taskwarrior` or Settings → Set up Taskwarrior mints a sync-only token and writes a taskrc (`crates/prio-core/src/taskwarrior.rs`, `docs/self-hosting.md`); the plain route and Allow Taskwarrior were removed in 0.5 |
| Hosted service restricts writers | Done | `gate.rs` (account's own client id only) |
| Switching backends loses no data | Partial | Server moves and uploads are guarded (`sync.rs` `GuardedServer`, upload marker); D9, D11 |
| Clear sync status and conflicts | Partial | Android and CLI honest; web D10; no conflict UI (TaskChampion merges per property, last writer wins) |

### Import and export

| Requirement | Status | Evidence |
|---|---|---|
| Google Tasks | Done (D7) | Takeout and API dump files (`import_google.rs`); repeats not converted, listed for the user |
| Microsoft To Do | Missing | Deadline: June 30, 2027 |
| Apple Reminders, Todoist, TickTick, Things 3 | Missing | |
| Taskwarrior JSON, todo.txt, `.ics`, CSV | Missing | |
| Importer rules (preview, explicit mapping, report, idempotent) | Partial | Google import is idempotent by uuid-v5 and reports what it skipped; no preview step (inferred from code reading; not rechecked in the UI) |
| Export, no account needed, Taskwarrior JSON minimum | Partial | Export exists on every client without an account, but is `prio-export` JSON (raw TaskChampion keys), which `task import` can't read |

### Platforms

| Platform | Status |
|---|---|
| Android | Done |
| Web | Done (TaskChampion as wasm, IndexedDB storage, key held in the browser) |
| iOS, iPadOS | Missing (scaffold only in `apps/mobile/ios`; deferred by the owner) |
| macOS, Linux, Windows | Missing as apps (no Flutter desktop targets); the CLI runs on all three |
| Widgets, share sheet, quick-add shortcuts | Missing (allowed by the brief) |

### Licensing

| Requirement | Status | Evidence |
|---|---|---|
| LICENSE with AGPL-3.0 text | Done | `LICENSE` (full text), every crate `license = "AGPL-3.0-only"` |
| SPDX identifiers | Missing | None in any source file (optional) |
| CLA document | Done | `CLA.md`: a license grant, sublicensable "under any terms the Maintainer chooses", naming paid hosting and commercial licenses; App Store distribution is covered by that wording but not named |
| A way to sign the CLA | Partial | A checkbox in `.github/pull_request_template.md`; nothing checks it in CI, and there is no CLA bot |
| Third-party notices | Done | About → Open-source licenses (0.6.0). Open: `mobile_scanner` bundles Google's proprietary ML Kit |

## 3. Code that breaks a principle or adds a non-goal

- Repeats (principle 4): own RRULE model instead of Taskwarrior recurrence; D1–D3.
- Export format (principle 5): open (JSON), but not Taskwarrior's.
- Non-goals: none found. The "agent" API is account tokens with scopes for scripts and Taskwarrior (`crates/prio-server/src/accounts/scopes.rs`), not an AI feature.
- Name: the product is "Prio" everywhere; the brief names it Velvet Tasks.

## 4. Top 5 next, by user impact

1. **Taskwarrior data fidelity** (D1–D6, repeats, dates, export, automated round-trip tests). The data model is the one thing that gets harder to change with every user.
2. **Rename to Velvet Tasks** before any store release; the Android app id is the costly part.
3. **Microsoft To Do import.** It's the brief's top import, and Microsoft retires the app on June 30, 2027.
4. **Basic UI gaps:** Today and upcoming views, search, quick add, priority and tags, without which Prio isn't the brief's "basic" app.
5. **Sync honesty fixes** (D8–D11): the web's silent failures and undo, and confirms before dropping unsynced changes.

## 5. Open questions for the owner

1. Repeats: adopt Taskwarrior's recurrence model, keep Prio's, or both (the spec for item 1 lays these out)? Taskwarrior's `recur` can't express everything Google's repeats can (e.g. "every Monday and Wednesday"; inferred from Taskwarrior's documented durations, to check).
2. Dates: should Prio's main date move from `scheduled` to Taskwarrior's `due`, with `scheduled` in the advanced view?
3. Rename depth: user-facing name only, or also the Android app id, images, crate names and the `prio.*` data keys? (Changing the data keys means migrating every user's data; recommended to keep `prio.*`.)
4. Stock `taskchampion-sync-server` and S3/GCS: the brief says "must work" for the stock server; Prio deliberately dropped it for accounts. Bring it back as a "bring your own server" option?
5. Platform order after Android and web: desktop (Flutter desktop) or iOS first?
6. The brief's open questions (sharing with a partner, hosted price and trial, Google Drive) are still open.
