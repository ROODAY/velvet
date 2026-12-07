# Prio v1: Design

**Status:** awaiting owner approval · **Date:** 2026-12-03 · **Branch:** `rewrite/v1`
**Spike evidence:** branch `spike/stack` (all checks passed; see "What the spike proved")

## 1. Intent

Prio is a to-do app the owner controls end to end. It replaces Google Tasks as the owner's daily driver. v1 is a faithful clone of the **Google Tasks experience** (look, feel, features) on **Android, iOS and desktop web**, with **multi-device sync**, self-hosted by the owner.

Why: the owner wants to own their task data and leave Google. Later, Prio grows past Google Tasks with Taskwarrior-style power features, gets a CLI/API so AI agents can manage tasks, and is offered as a cheap hosted service (~$1/month) for people who don't want to self-host.

Guiding split: **internals follow Taskwarrior; the user experience follows Google Tasks.**

The owner will switch only once both phone and desktop web work with synced data. **The owner's phone is Android.** So v1 is "done" when the owner can stop using Google Tasks with Android plus desktop web. iOS is built and tested in v1, but installing it (TestFlight) comes after the switch.

## 2. Goals, non-goals, anti-goals

**Goals (v1)**
- Feature and feel parity with Google Tasks on Android, iOS and web (section 6).
- Local-first: every client works fully offline and syncs when it can.
- End-to-end encryption: the sync server stores only ciphertext and cannot read tasks.
- Self-hostable with Docker, reachable over Tailscale.
- Import of the owner's Google Tasks data, as faithfully as possible (§7.3).
- Content-free **wake-up push**: when an account changes, its other devices are told to sync, Signal-style (§8.2). Reminders set on one device then reach the others within seconds.
- A codebase that is maintainable and well tested: business rules live in one place.

**Non-goals (v1, but don't block them)**
- Hosted multi-user service: accounts, billing, public signup.
- Agent CLI/API. A dev CLI exists, but the agent-facing product is later.
- Taskwarrior power UI: tags, filters, saved views, dependencies, custom fields.
- Google integrations Google Tasks has (Gmail/Docs/Chat-linked or assigned tasks, Calendar display), sharing, collaboration.
- Live two-way sync with Google Tasks.

**Anti-goals (failure even if it "works")**
- The server can read task content.
- Sync loses or duplicates tasks.
- It feels like a generic to-do app rather than Google Tasks.
- Business rules duplicated per platform and drifting apart (the old Kotlin/TypeScript port problem).

## 3. Constraints and facts

- Starting fresh. The old Kotlin/Automerge Android app is archived at tag `legacy-kotlin-automerge`. There is no data to migrate except a Google Tasks export.
- Dev machine is Windows. There is no Mac, so iOS builds and tests run on GitHub-hosted macOS runners. Docker is not installed locally; the sync server runs from `cargo install` for dev.
- Hosting: the owner self-hosts behind **Tailscale** first. The hosted service later must be **public** on a domain. One deployment shape serves both; only the edge config differs.
- The CLI/API, when built, is a **client** that holds keys. Agents authenticate to it, never to the server. The server must never be able to decrypt, including when hosting other people's data.

## 4. Approaches considered

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| A | **Shared Rust core on TaskChampion + Flutter (Android, iOS) + React web** | Two UI codebases. Rust bridge tooling (flutter_rust_bridge, wasm-bindgen). Business logic, sync and E2EE written once; mature sync engine; Taskwarrior-native data; first-class web | **Chosen** |
| B | Same core, Flutter for web too | One UI codebase, but Flutter web is heavier (about 1.1 to 1.5 MB engine before app code) and weaker at text input, shortcuts and accessibility; desktop web is half of daily use | Rejected |
| C | TypeScript everywhere (React + Expo), own encrypted sync | One language, but we would design and own sync and crypto, where subtle bugs live; no Taskwarrior compatibility | Fallback, not needed |
| D | Kotlin/Compose Multiplatform, keep old code | Least mature web story; own sync | Rejected |
| E | Native per platform (Kotlin, Swift, TS) | Three UIs and three copies of the logic | Rejected |
| F | Keep Automerge | automerge-java at 0.0.8; data model unrelated to Taskwarrior; likely cause of the old app's slowness | Rejected |

The owner picked A after the spike. The owner's concern that Flutter would be less robust than native was checked. On phones, Flutter is at parity for reminders and background work, since both hit the same OS limits. Home-screen widgets need native code either way.

## 5. Architecture

```
crates/prio-core     Rust. Domain rules + engine over TaskChampion. The only place business logic lives.
crates/prio-wasm     Thin wasm-bindgen wrapper (IndexedDB storage).
crates/prio-cli      Thin dev/admin CLI (SQLite storage). Seed of the future agent CLI.
apps/mobile          Flutter app (Android + iOS). Its rust/ crate is a thin flutter_rust_bridge wrapper.
apps/web             React + TypeScript + Vite.
deploy/              docker-compose: official taskchampion-sync-server image + Caddy (web files + /sync proxy).
docs/                Design and plans.
```

### 5.1 Sync and encryption
- Use the official **taskchampion-sync-server** (v0.7.x) unmodified (no fork). Config lives in `deploy/`.
- TaskChampion encrypts every version and snapshot client-side: ChaCha20-Poly1305, key from PBKDF2 over the account secret. The server sees opaque blobs, sizes, timing and the client id.
- Conflicts merge per property in TaskChampion's operation model, so concurrent edits to different fields of the same task both survive.

### 5.2 The engine (lesson from the spike)
The spike showed calls into the core must be serialized. On the phone, the core's futures are not `Send`; on the web, overlapping calls panic with a `BorrowMutError`. So prio-core exposes an **engine**:
- One owner task holds the `Replica`. It runs on a dedicated thread with a current-thread runtime (native) or `spawn_local` (web). Callers send commands over a queue and await replies.
- The engine keeps an in-memory index of tasks, updated incrementally on commit, and emits a **change event** (a revision number) after every local commit and every sync that brought changes.
- The UI asks for **view models**: the list of lists, a list's view (open tasks as a parent/subtask tree in display order, plus completed tasks), the starred view, and task detail. It re-renders on change events. No platform does its own sorting, grouping or recurrence math.
- Errors are typed: sync-unreachable, auth-rejected, corrupt, invalid-input.
- Reads never wait: they are served from an immutable snapshot of the in-memory index. Edits queue behind a running sync (normally well under a second) and the UI does not freeze while they wait.

### 5.3 Sync triggers
- On app open and resume.
- About 2 s after the last local edit (debounced).
- Every 60 s while in the foreground.
- Pull-to-refresh on mobile and a sync button on web.
- On a **wake-up push** (§8.2), the main way background devices learn about changes.
- In the background, as a fallback: Android WorkManager (about 15 min); iOS BGAppRefresh, best-effort.
- Offline is normal, not an error. The UI shows sync state quietly (last synced time, offline indicator).

## 6. Google Tasks parity (v1 feature list)

**Lists**
- A default list, "My Tasks". Users can create, rename and delete lists; deleting a list deletes its tasks, after a confirmation.
- List order is synced.
- Each list has a sort mode: **My order**, **Date**, or **Starred recently**.

**Tasks**
- Fields: title, details, date with optional time, repeat, starred, and list (move to another list).
- **Subtasks, one level deep.** Completing a parent completes its subtasks. A repeating task can't have subtasks (Google's rule).
- Complete, uncomplete, delete, all with an undo snackbar.
- New tasks go to the top of the list in My order.

**Starred** view across all lists.

**Added in phase 2 (design §9):** All tasks board with list checkboxes; Create button and dialog; inline editing instead of a details panel; deadlines; sorts Deadline and Title; Print list; Clean up old tasks; the repeat display rules of the phase-2 design §6; subtasks can't repeat; unchecking a subtask under a completed parent promotes it.

**Completed section** per list: collapsed by default, with "Delete all completed tasks".

**Repeat**
- Every N days, weeks (choosing weekdays), months or years.
- Start date, optional time.
- Ends: never, on a date, or after N times.
- Completing a repeating task creates the next one immediately.

**Reminders**
- Timed tasks notify at their time on every device that has the app.
- Date-only tasks notify at a configurable daily time (**default 9:00, can be turned off**; my call, see §10).
- Tapping a notification opens the task.
- **Who schedules:** the core provides an "upcoming reminders" view model, the next N reminders in time order. Each app schedules OS notifications from it, and reschedules after every change event. On iOS that's the nearest 60, under the OS limit of 64.
- **Late reminders:** if a device learns, after a sync, of a reminder whose time passed less than 1 h ago and that it never showed, it fires the reminder immediately, marked late.
- **Completing a task cancels its reminder** on every device as each one syncs. A wake-up push makes that near-instant.

**Mobile UI (Material 3, Google Tasks Android layout)**
- Starred tab plus one tab per list, with "+ New list".
- An add button opens a bottom sheet with title, details, date and star.
- Swipe to complete. Drag to reorder; drag right or left to make or unmake a subtask.
- A full task-detail screen.
- Dark mode, and Android dynamic color.

**Web UI (Google Tasks full-page web layout)**
- Sidebar with lists and starred; main task pane; task details panel.
- Keyboard: Enter adds the next task, Tab and Shift-Tab indent and outdent, plus shortcuts for complete and delete.
- Drag to reorder and indent.
- Reminders fire only while a Prio tab is open (Notification API). This is a v1 limitation, because with E2EE the server can't schedule them.

**Settings**
- Sync status, pair a device, reminder default time, theme.
- Import Google Tasks.
- Export (JSON backup of everything).

## 7. Data model (TaskChampion keys)

Each task is a TaskChampion task, a string-to-string map. **Prio reads and writes only the keys below.** Prio-specific keys use the `prio.` namespace (TaskChampion namespaced UDAs) so they can't collide with Taskwarrior's own keys.

| Concept | Storage | Notes |
|---|---|---|
| Title | `description` | Taskwarrior-native |
| Details | `prio.details` | Taskwarrior has no notes field; annotations are timestamped log entries, not an editable body |
| List membership | `project` = list name; absent = "My Tasks" | Taskwarrior-native: one project per task, as decided with the owner |
| List records | A record with status `prio-list` (or `deleted`) and `prio.kind` = `list`; `description` = list name; `prio.order`; `prio.sort` | Needed for empty lists, list order and sort mode. Taskwarrior ignores unknown statuses, so these stay out of the `task` CLI's way |
| Starred | tag `starred` + `prio.starred_at` (timestamp) | The timestamp drives "Starred recently" |
| Subtask | `prio.parent` = parent uuid | Not Taskwarrior's `parent`, which belongs to its recurrence |
| Manual order | `prio.order` = fractional-index string, scoped to (list, parent) | Ties (concurrent inserts) break by uuid; the UI must tolerate ties |
| Date / time | `scheduled` timestamp; for date-only tasks `prio.allday` = the date (`YYYY-MM-DD`, authoritative) and `scheduled` = **12:00 local** on that date | The stored date never depends on time zones. Taskwarrior-native `scheduled` keeps the CLI useful. Amended by the phase-2 design §5.1 (was `due`) |
| Deadline | `prio.deadline` = `YYYY-MM-DD` (authoritative) and `due` = **23:59:59 local** on that day | Date only. Added in phase 2 (design §5.1) |
| Repeat link | `prio.prev` = predecessor's uuid, on a successor | Added in phase 2 (design §6) |
| Repeat | `prio.repeat` = RRULE (no DTSTART); `prio.repeat_count` = position in the series (starts at 1) | Prio creates successors itself; see below |
| Schema | `prio.schema` = 2 on the meta record | Schema 1 stored the date in `due`; there is no migration (phase-2 design §5.4) |
| Complete / delete | status `completed` + `end`; status `deleted` | Taskwarrior-native |

**Lists** = list records ∪ distinct `project` values in use (∪ "My Tasks").
- **Renaming** a list updates the record and every task's `project` in one commit.
- **Concurrent rename and offline add:** if one device renames a list while another adds a task to it offline, the task can arrive under the old name. The UI then shows an auto-surfaced list with that name. Nothing is lost, and the user can merge or move it. This is an accepted trade-off of name-based membership. A `.` in a list name means hierarchy to Taskwarrior; Prio treats names as opaque.

**Repeating tasks** are handled by prio-core, not TaskChampion's `iterative-tasks` feature. On WASM, that feature computes dates in UTC, which would shift timed repeats by an hour across DST on the web. Prio borrows its design:
- **Completing** a repeating task immediately creates its successor.
- The successor's uuid is **UUIDv5 of the predecessor's uuid** in a fixed Prio namespace. Two devices completing the same instance offline therefore create the same successor, and sync merges them into one.
- The successor copies the task's fields, gets the next `scheduled`, and gets `prio.repeat_count + 1`.
- **Computing the next date** uses the `rrule` crate in the user's time zone with the repeat semantics: next occurrence strictly after the current one's scheduled time.
- **Series end:** "ends after N times" stops when `repeat_count` reaches N, and "ends on" uses `UNTIL`.
- Successors are plain `pending` tasks, so the stock `task` CLI sees them.

**Schema versioning:** a single record with status `prio-meta` holds `prio.schema` = integer, so future migrations can be detected.

### 7.1 List rules
- **List names are unique** (case-insensitive, trimmed, non-empty) when created or renamed. This differs from Google, which allows duplicates; name-based membership needs uniqueness.
- If two devices create the same name offline, their records collapse into one list. The record with the lowest uuid supplies the order and sort mode.
- **"My Tasks"** is the list of tasks with no `project`. It can be renamed, which changes only its display name, stored on the `prio-meta` record. It can't be deleted (Google's rule).

### 7.2 Subtask rules
- **Completing** a parent completes all its open subtasks in the same commit. **Uncompleting** the parent restores exactly the subtasks that commit completed.
- **Moving** a parent to another list moves its subtasks in the same commit. **Deleting** a parent deletes them.
- **Malformed links** can come from concurrent edits: a parent that's missing, deleted, in another list, or itself a subtask. The view builder shows such a task at the top level. Nothing is ever hidden or lost. No repair writes are made.
- **Undo** is an engine command built on TaskChampion undo points. It commits the reverse operations, so it syncs to other devices like any edit.

### 7.3 Google Tasks import
- Import lives in prio-core, so every client and the CLI use the same code.
- The source is the **Takeout `Tasks.json`** (2026 format). It has titles, notes, dates and times (`scheduled_time: [{current, start}]`; a start at midnight in UTC or in the account's time zone means all-day), starred with `star_time`, status/completed, subtasks (`parent`), deadlines (`due`) and `task_recurrence_id`. It has **no manual order and no repeat rule**.
- The import:
  - orders tasks without `position` newest-created first (new tasks go to the top in Google too);
  - skips `PAST_HIDDEN` occurrences of repeating tasks, which Google never shows;
  - lists the repeating tasks, so the owner can re-create them by hand ("Re-create these repeats by hand: …").
- The Google Tasks API import (OAuth) was dropped on 2026-12-07, because Takeout now carries subtasks. See [`2026-12-07-takeout-import-fixes-design.md`](2026-12-07-takeout-import-fixes-design.md).
- Repeat rules are lost, because Google exposes them nowhere. The owner re-creates repeats by hand.
- **Idempotent:** each Prio uuid is a UUIDv5 of the Google task id. Re-running an import updates tasks in place and never duplicates them.

### 7.4 Time and lifecycle
- **Timed tasks** are absolute instants. When travelling, a reminder fires at the same moment, displayed in local time.
- **All-day** tasks use the local-noon rule above. Timed repeats keep their local wall-clock time across DST (§7).
- **"Delete all completed"** sets status `deleted`.
- **Deleted tasks** are purged after 180 days by TaskChampion's `expire_tasks`, run at startup.
- **Snapshots** are uploaded when the server requests them. This is built into TaskChampion sync. Phones pass `avoid_snapshots = true`; web and CLI pass `false`. That keeps new-device first sync fast.

## 8. Accounts, pairing, deployment

### 8.1 Account = sync key
- An account is `{server URL, client id (UUID), 32-byte random secret}`, encoded as one string (`prio1:…`) and as a QR code.
- **Every device of an account shares the same client id and secret.** This is how TaskChampion works: replicas of one account share one version chain.
- Each device also has a random, local **device id**. It's used only to register for push and to skip waking the device that made the change.
- The web app, served from the deployment, defaults the server URL to its own origin.
- The web app keeps the key in IndexedDB. The risk that a cross-site-scripting bug could read it is reduced by a strict Content-Security-Policy with no third-party scripts.
- **A device can run local-only**, with no key and no sync at all. Onboarding (Welcome) offers three choices: **Create new** (generates the key), **Join** (scan or paste an existing key) and **Use on this device only**. Sync can be turned on later from Settings ("Turn on sync": create a new key or join), and "Turn off sync on this device" keeps the tasks and makes the device local-only again. A device is therefore in one of three states: welcome (nothing chosen), local, or synced. The state is device configuration, not synced data.
- Create new uploads this device's tasks (the server is empty, so there is no question). **Joining a key whose server already has tasks, from a device that has its own, asks for one of three choices:** merge (keep both; lists with the same name combine), keep this device's tasks (the server and every other device end up with only these, with a warning), or keep the server's tasks (this device's are discarded). All of it, including the probe of what the server holds, lives in the shared core (`probe_remote`, `check_join` and `join`), so the phone behaves identically. A device remembers the client id of the account it last synced with, and re-joining that same account is a plain sync with no question. Design and rationale: [`2026-12-04-local-only-design.md`](2026-12-04-local-only-design.md).
- The secret is stored in Android Keystore / iOS Keychain (flutter_secure_storage), and in IndexedDB on web.
- **Losing every device and the key means the data is unrecoverable by design.** The UI says so, and pushes the user to save the key in a password manager.
- Later (hosted service): password-derived key wrapping and real login sit on top of this. Nothing in v1 should assume a single user per server.

### 8.2 Wake-up push (Signal-style)

**What it is.** After a device uploads a change, the account's other devices get a push with **no content**. It only means "sync now". The device wakes, syncs, decrypts and reschedules reminders. The server learns nothing new: it already sees when an account's version chain changes.

**prio-push** is a small Rust service in this repo. It's the only server code we write.
- It sits between Caddy and the sync server on the `/sync/` path as a pass-through proxy.
- When a request that adds a version succeeds, it pushes to every device registered under that client id, except the sender. The sender is identified by an `X-Prio-Device` header.
- Pushes are coalesced, with at most one per device every few seconds.
- **Registration endpoint:** a device sends `{client id, device id, transport, endpoint}`. It must present a client id the sync server accepts. Registrations are stored in its own SQLite database.

**Transports on Android:**
- **UnifiedPush**, which the owner uses, via a distributor app on the phone such as ntfy.
- **Firebase Cloud Messaging**, for users with Google services.

The app picks UnifiedPush when a distributor is installed and falls back to FCM otherwise. iOS (APNs) comes after v1 with the rest of iOS distribution. Web gets no push: it syncs on focus and every 60 s while open.

**Owner's setup:** a self-hosted **ntfy** server runs in the same docker-compose. Because ntfy is behind Tailscale, wake-ups reach the phone only while Tailscale is connected. Without it, the WorkManager fallback applies. Alternative: point UnifiedPush at the public ntfy.sh, which is safe because pushes carry no content.

**Known later issue (hosted service):** FCM pushes must be sent with the Firebase credentials of whoever built the app. Self-hosters running the official app build will therefore need a shared push gateway run by the project, the way Matrix's Sygnal works. That's out of scope for v1; the owner builds their own app.

### 8.3 Deployment (`deploy/`)
- docker-compose runs `taskchampion-sync-server` (official image, SQLite, data volume), **prio-push**, **ntfy**, and **Caddy**.
- Caddy serves the built web app at `/` and sends `/sync/` through prio-push to the server. Serving everything from one origin means no CORS (spike lesson).
- **Tailscale profile (owner):** `tailscale serve` provides HTTPS on the tailnet name in front of Caddy. Phones need Tailscale connected only when syncing.
- **Public profile (later):** Caddy with a domain and Let's Encrypt.
- The server runs with `--allow-client-id` set to the owner's client id(s).
- **Backups:** the server's SQLite volume is copied nightly, and the client JSON export is available from settings.

### 8.4 Distribution
- **Web:** served by the deployment above. Installable as a PWA.
- **Android:** signed release APK, installed directly. Play or F-Droid later. Minimum Android 8 (API 26); dynamic color on Android 12 and later.
- **iOS:** built and tested in CI in v1. The owner has an Apple Developer Program account. TestFlight, signing and APNs setup come after the Android cut-over.

## 9. Quality bar and testing

- **prio-core** gets unit tests for every domain rule: ordering, subtask rules, list rename/delete, all-day dates across time zones and DST, repeat rules and successor creation, import mapping, and view-model building.
  - **Multi-replica sync tests** run against a real sync server in CI: concurrent edits, offline completion of the same repeating task (exactly one successor), concurrent reorder, and rename plus offline add.
- **Web:** Playwright end-to-end tests in Chromium, Firefox and WebKit, including sync with the CLI and persistence across reload.
- **Mobile:** Flutter widget tests, plus an integration test on the Android emulator (CI) and the iOS simulator (macOS CI). This mirrors the spike's iOS job, which passed.
- **CI** runs on every PR and gates merges.
- **Performance target:** 5,000 tasks including completed history. Opening a list takes under 100 ms on a mid-range phone, and scrolling stays smooth.

## 10. Calls made by the designer (owner should check)

1. Name-based list membership (`project` = name) over id-based. It stays Taskwarrior-native, at the cost of the rename-while-offline edge case in §7.
2. List and meta records stored as TaskChampion records with custom statuses.
3. Details stored in `prio.details`, not annotations.
4. Date-only tasks store their date in `prio.allday` (authoritative) and mirror it as local noon in `scheduled` (was `due`; amended in phase 2).
5. Date-only reminders default to 9:00 and can be turned off. Unverified whether Google notifies for date-only tasks; match Google if the owner knows.
6. Prio creates repeat successors itself (deterministic UUIDv5, rrule crate, local time zone) rather than using TaskChampion's iterative tasks, which use UTC on WASM.
7. Web reminders only while a tab is open.
8. List names unique, unlike Google (§7.1).
9. Subtask completion, move and delete cascade; malformed links show at the top level (§7.2).
10. Undo syncs as a normal edit (§7.2).
11. Timed tasks are absolute instants (§7.4).
12. Late reminders under 1 h old fire immediately, marked late (§6).
13. prio-push implemented as a proxy on `/sync/` (§8.2), and the owner's ntfy self-hosted behind Tailscale.

14. The phase-2 design's calls (`2026-12-03-phase2-web-design.md` §10) also apply.

**Decided by the owner:** Android is the switching phone, and iOS distribution comes later. Wake-up push is in v1, supporting FCM and UnifiedPush, with the owner using ntfy. Import uses Takeout during development and the Google Tasks API at cut-over.

## 11. Left to the builder

- Web component library and styling approach. The bar is visual parity with Google Tasks web; MUI with a custom theme is a reasonable default.
- Fractional-index algorithm and encoding.
- State management in Flutter and React (thin, since view models come from the core).
- Engine command/event API shape and binding codegen details.
- CI layout and caching.
- Exact Caddy and `tailscale serve` config.

## 12. Build order

Each phase gets its own implementation plan.

1. **Reset and core:** remove legacy code; set up the Cargo workspace and CI.
   - **Early task:** prove every Google repeat option maps to an RRULE and computes correct next dates, natively and in WASM, including across DST: every N days; every N weeks on chosen weekdays; monthly by day-of-month or by "Nth weekday"; yearly; ends on a date; ends after N times.
   - If any option can't be expressed, stop and raise it.
   - Then build prio-core (domain, engine, view models, Takeout import, export) with the full test suite, and the prio-cli dev tool.
2. **Web app:** full Google Tasks web parity on the core.
3. **Mobile app:** Android with notifications, background sync and pairing by QR. iOS builds and tests in CI.
4. **Deploy, push and cut-over:** docker-compose with the Tailscale profile; prio-push with UnifiedPush and FCM; ntfy; backups; Takeout cut-over of the owner's data (the Google Tasks API import was dropped on 2026-12-07; see [`2026-12-07-takeout-import-fixes-design.md`](2026-12-07-takeout-import-fixes-design.md)). **The owner switches.**
5. Later, in order to be decided: agent CLI/API; Taskwarrior power features (tags, filters, views, dependencies); hosted multi-user service.

## 13. What the spike proved (branch `spike/stack`)

- prio-core on TaskChampion 3.2.0 synced between two native replicas through a real sync server (automated test).
- Web: the WASM core with IndexedDB synced with the native CLI and survived reloads in Chromium, Firefox and WebKit. Bundle: 1.15 MB raw / 341 KB gzipped. Building `ring` for WASM needs clang (available from the Android NDK).
- Android: Flutter + flutter_rust_bridge 2.13.0, pinned on both sides, synced with the CLI and web and survived a force-stop. Release APK is 19 MB for arm64 (Rust library 3.7 MB).
- iOS (GitHub macOS runner): integration test on the simulator synced with the CLI; release build succeeded (20 MB).
- Lessons for production: the engine must serialize calls (§5.2); the web must be served same-origin with the server (no CORS); frb versions must be pinned.
