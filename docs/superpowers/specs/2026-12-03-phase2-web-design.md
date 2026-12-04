# Prio phase 2: Web app design

**Status:** draft for owner approval · **Date:** 2026-12-03 · **Branch:** `phase2-web`
**Builds on:** `2026-12-03-prio-v1-design.md` (the v1 spec). Where this document and the v1 spec differ, this document wins for phase 2, and the v1 spec gets amended to match (§9).

## 1. Intent

Phase 2 delivers the desktop web app: the Google Tasks web experience on the phase-1 Rust core, running in the browser as WASM on IndexedDB, with end-to-end encrypted sync.

**Phase 2 is done when** the web app is proven by automated tests (Playwright in Chromium, Firefox and WebKit, including sync with the `prio` CLI and persistence across reloads) and by a side-by-side check against Google Tasks web. Nobody uses it daily yet: the owner switches only after phase 3 (Android) also works. So phase 2 needs **no deployment, no real data and no live server** beyond the local test sync server.

## 2. Goals, non-goals, anti-goals

**Goals**
- The **same layout and behaviour** as the current Google Tasks web app (tasks.google.com, as observed on 2026-12-03, §4). The owner's words: "overall layout and UX is the same".
- Deadlines, added as a new feature in the core and the web app (§5).
- The three uncheck edge cases left open by phase 1, settled the way Google settles them (§6).
- The Taskwarrior-faithful remap of dates (§5): the task's date becomes `scheduled`, the deadline becomes `due`.

**Non-goals**
- Pixel-perfect visuals. Close is good; exact spacing and font are not required. (The owner's call: "pixel perfect clone doesn't really matter to me.")
- Deployment (`deploy/`, Caddy, Tailscale), prio-push, wake-up push. Those are phase 4.
- The mobile app (phase 3).
- Google features that depend on Google services: **attachments** (Google Drive), Gmail/Docs/Chat-linked tasks, Calendar.
- Data migration from phase-1 storage. Nothing real was ever stored; dev data is re-imported (§5.4).
- **"Clean up old tasks"** (designer's call): its behaviour can't be observed in a fresh account, so phase 2 leaves it out; revisit once the owner's real data is in Prio.

**Anti-goals (failure even if it works)**
- Business rules in TypeScript. The web app renders view models from the core and sends commands; it does no sorting, grouping, date or repeat math of its own (v1 spec §5.2).
- Two browser tabs running two engines on the same IndexedDB at once (§7.3).
- Copying Google's artwork or branding (logo, empty-state illustrations, product name).

## 3. Approaches considered

| | Approach | Trade-off | Verdict |
|---|---|---|---|
| A | Own components + headless helpers (dnd-kit, React Aria), plain CSS | Full pixel control; more hand-written UI | Recommended by the designer for a pixel-exact clone. **Not chosen** once pixel-exactness was dropped |
| B | **React + MUI with a custom theme**, dnd-kit for drag and indent | Many components for free (menus, dialogs, date and time pickers, snackbars); MUI's own look shows through in places | **Chosen by the owner**: layout and UX parity, not pixel parity |
| C | Google's Material Web components | Maintenance mode, poor React fit, not what Google Tasks uses | Rejected |

## 4. What Google Tasks web does today (reference, observed 2026-12-03)

Observed in the throwaway test account (Chrome profile "Test Chrome Profile", account <test-account>) with Claude in Chrome. This replaces the v1 spec's "Web UI" bullets where they differ.

**Shell**
- Top bar: menu button (collapses the sidebar), app logo and name, help, account.
- Sidebar, top to bottom: a **Create** button; **All tasks**; **Starred**; a collapsible **Lists** section where each list has a **checkbox** ("Select task lists to show") and an open-task count; **Create new list**.

**All tasks** is a board: one **card (column) per checked list**, side by side, each showing that list's tasks. Cards have a drag handle on top to reorder lists. Unchecking a list in the sidebar hides its card. Selecting a single list shows just that card.

**Starred** is a single card of starred tasks across lists, with "Add a starred task".

**A list card**
- Header: list name and a ⋮ list menu.
- "Add a task" row at the top. Clicking it opens an **inline editor** for a new task at the top of the list: Title, Details, date chips **Today** / **Tomorrow** / a date-time picker button, and a **repeat** button.
- Task rows: a circle checkbox, the title, and chips under it: the **date chip** (clock icon, e.g. "Today", with a repeat icon when repeating) and the **deadline chip** (target icon, "Due tomorrow"). Subtasks are indented under their parent.
- On hover: ⋮ task menu and a star button.
- **Clicking a task edits it inline** in the card (title, details, date chips, deadline chip with ✕, repeat). There is no separate side details panel in the current web layout.
- **Completed (n)** section at the bottom, collapsed by default. Completed rows show strikethrough, "Completed: Thu, Dec 3", a delete button on hover, and, for a repeating task, a **"Next: Tomorrow"** chip. Completed subtasks show flat, not indented.
- Empty states: "No tasks yet" and "All tasks complete / Nice work!", each with an illustration.
- Snackbar at bottom left with **Undo** after complete, uncomplete and delete ("2 tasks completed", "Task marked uncompleted", "Task completed and will reappear on its next scheduled day").

**Global undo.** Undo is one stack for the whole device, not per list or per card. The snackbar's Undo button and Ctrl+Z (when no text field has focus) both run the same engine command, which reverts the most recent command made anywhere (a complete, a move, a delete, a drag, a list rename), even if its snackbar has gone. It commits the reverse operations, so it syncs like any edit. A cascade (completing a parent that completes its subtasks) is one command and so one undo. What can be undone reaches back to the last sync: TaskChampion keeps the undo points only for operations not yet synced, so after a sync (which runs at least every minute while the tab is visible) there is nothing older to undo. A command the core rejects leaves the state and the undo point unchanged, and undoing a delete or an uncomplete never recreates a repeat successor the person deleted.

**Task ⋮ menu:** Add deadline, Add a subtask, Add attachment (out of scope), Delete, then the lists (move to list, current one checked) and "New list".

**List ⋮ menu:** Sort by **My order / Date / Deadline / Starred recently / Title**; Rename list; Delete list (disabled for the default list: "Default list can't be deleted"); Print list; Delete all completed tasks; Clean up old tasks.

**Create dialog** (sidebar Create button): Add title; date and time (defaults to today, with a time) and an **All day** checkbox; repeat dropdown ("Does not repeat"); description; list dropdown; Save.

**Repeat dialog:** Repeats every N day/week/month/year; Set time; Starts (date); Ends Never / On date / After N occurrences; Cancel / Done.

**Deadline picker:** a date-only month calendar with Cancel / Done. No time, no repeat.

**Rules observed**
- Subtasks cannot repeat: the subtask editor has no repeat button.
- A subtask can be added from the task menu ("Add a subtask").
- **A repeating task's menu has no "Add deadline" and no "Add a subtask"**; it has **Move to top**, Add attachment, Delete and the lists. So repeating tasks can't have deadlines or subtasks.
- "Clean up old tasks" stays disabled even with a freshly completed task, so it targets something older; its exact meaning isn't observable in a fresh account.

**Captured in plan Task 0** (see `prio-reference/checklist.md` and `shortcuts.md`, outside the repo): there is no single-list page (sidebar list rows only toggle cards); keyboard indent is Ctrl+] / Ctrl+[ (not Tab); the list menu also has "Move list to first position"; a subtask's menu has "Unindent"; moving a subtask alone to another list makes it top-level there (confirms §7.8); the Create dialog defaults to the next half hour. Light theme and narrow-window behaviour could not be observed. Originally listed as still to capture: keyboard shortcuts; drag to reorder and indent (including between lists on the board); the date-time picker; "Print list" output; what moving a subtask alone to another list does; the settings page; light theme; narrow-window behaviour; the default time in the Create dialog. None of these change the core rules in §5 and §6, so they don't block core work.

## 5. Dates: the Taskwarrior remap and deadlines

Google now has two dates per task: the **date** ("when I plan to do it", clock chip, can have a time, can repeat, drives reminders) and the **deadline** ("must be done by", target chip, date only). Taskwarrior makes the same split: `scheduled` and `due`. Phase 1 stored Google's date in `due`. Phase 2 remaps it.

### 5.1 Storage (replaces the v1 spec §7 "Date / time" row)

| Concept | Storage | Notes |
|---|---|---|
| Date (when) | `scheduled` timestamp. Date-only: `prio.allday` = `YYYY-MM-DD` (authoritative) and `scheduled` = 12:00 local that day | Same rules phase 1 applied to `due`, moved to `scheduled` |
| Deadline | `prio.deadline` = `YYYY-MM-DD` (authoritative) and `due` = 23:59:59 local that day | Date only, like Google. Mirrored into Taskwarrior's `due` so stock `task` reports and urgency read it correctly |

Designer's calls: the deadline mirror uses end of day (it means "by this day"), while the date mirror keeps local noon (v1 spec rule). The `YYYY-MM-DD` keys stay authoritative, so the mirrors never shift a date across time zones.

### 5.2 Core changes
- **Model:** `Due` becomes the "when" type (rename to `When`, variants `AllDay(NaiveDate)` and `At(DateTime<Utc>)`), stored as above. A new optional `deadline: Option<NaiveDate>` on records, `TaskItem`, `NewTask` and `TaskPatch`.
- **Repeat:** successors are computed from `scheduled`. The core **rejects a deadline on a repeating task**, and rejects making a task with a deadline repeat (Google offers no deadline on repeating tasks, §4).
- **Reminders:** fire from the date (`scheduled`), exactly as phase 1 did from `due`. Deadlines don't create reminders (designer's call; revisit if Google is seen notifying on deadlines).
- **Sorts:** add **Deadline** and **Title** to `SortMode`. "Date" sorts by the date (`scheduled`).
- **Import:** Takeout's `scheduled_time` maps to the date. Takeout and API deadline fields, if present, map to the deadline (to be checked against a fresh Takeout of the test account).
- **Export, CLI:** follow the rename. The CLI gets `--deadline`.
- **Schema:** `prio.schema` goes from 1 to 2.

### 5.3 Views
- The date chip and deadline chip are formatted by the web app from the view model's raw values ("Today", "Tomorrow", "Due tomorrow", weekday names, "Thu, Dec 3"). Formatting relative to today is presentation, not a business rule, and lives in one small TypeScript module with its own tests.

### 5.4 No migration
Phase-1 storage only ever held dev and test data. Phase 2 does not migrate schema 1 data. A client finding schema 1 data reports it and the developer re-imports.

## 6. Repeat and subtask edge cases (settled by observing Google)

1. **Completing a repeating task.** The core still creates the successor immediately (sync-safe, deterministic UUIDv5; v1 spec §7). But the view now shows Google's behaviour:
   - The **successor is hidden** from the open list and from All tasks and Starred until its date arrives (its date is today or earlier in local time). View functions take `today` (a local date) as an input; the web app passes it and re-fetches views at local midnight and on focus, so a successor appears on its day without an edit.
   - The **completed predecessor** shows a **"Next: \<date\>"** chip in the Completed section.
   - The snackbar says the task will reappear on its next scheduled day.
   - The core needs a way to recognise a successor and its predecessor: store `prio.prev` = predecessor uuid on the successor (designer's call; it is also deterministic from UUIDv5, but a stored key is cheaper to index).
2. **Unchecking a completed repeating task** restores it and **deletes its successor**, so only one instance exists, as in Google. Designer's call: the successor is deleted even if it was edited, because it was hidden and Google keeps a single task.
3. **Unchecking a subtask whose parent is completed** reopens the subtask **and promotes it to the top level** (clears `prio.parent`), placed at the top of the list. It stays top-level after the parent is unchecked. This is what Google does.
4. **Subtasks cannot repeat.** The core rejects a repeat rule on a subtask and rejects indenting a repeating task. That makes phase 1's third case (a repeating subtask's successor appearing top-level) impossible. The phase-1 rule "a repeating task can't have subtasks" stays.

The cascade gap from the phase-1 follow-ups (a parent-complete cascade completing a repeating subtask without a successor) disappears with rule 4.

## 7. Web app architecture

### 7.1 Stack
- `apps/web`: React + TypeScript + Vite, **MUI** with a custom theme (Google-like colours, Roboto, Material Symbols icons), **dnd-kit** for drag to reorder and indent, MUI X date and time pickers (MIT tier) unless they can't match Google's pickers closely enough, in which case a small custom picker on MUI primitives.
- **Light and dark themes**, following the system by default, with a theme setting.
- Our own simple empty-state illustrations (not Google's).

### 7.2 `crates/prio-wasm`
A thin wasm-bindgen wrapper over `Engine`, built with `wasm-pack`. Its surface:
- `open(dbName)`; `exec(command)` taking and returning JSON (the core's serde types); view getters `lists()`, `listView(key)`, `allTasks(visibleLists)`, `starred()`, `task(id)`, `reminders(...)`, all JSON; `revision()` and a change callback; `sync(config)` returning an outcome or typed error; key generate, encode and decode.
- TypeScript types for the JSON are generated from the Rust types (e.g. `ts-rs` or `tsify`) so the two can't drift. Builder's choice of tool.

### 7.3 Where the engine runs, and multiple tabs
- The engine runs **off the main thread**, in a worker, so sync and import never stall the page.
- **Exactly one engine per origin at a time.** Two engines on one IndexedDB would corrupt or diverge. The builder picks the mechanism (a SharedWorker; or a dedicated worker per tab with Web Locks leader election and BroadcastChannel to forward commands and change events to the leader). It must work in Chromium, Firefox and WebKit, and a test must open two tabs, edit in both and see both edits in both.
- The page talks to the engine through a small typed RPC client. React state holds only the latest view models; it re-fetches them on each change event.

### 7.4 Sync
- Triggers (v1 spec §5.3, web subset): on open; on tab focus/visibility; about 2 s after the last local edit; every 60 s while visible; a sync button.
- Sync state shows quietly: last synced time, offline indicator, an error state for auth-rejected.
- **Same origin:** the web app always uses its own origin plus a `/sync` prefix as the server URL by default. In dev and tests, the Vite dev and preview servers proxy `/sync/` to the local `taskchampion-sync-server` at `127.0.0.1:8080`. No CORS anywhere (spike lesson). Phase 4's Caddy does the same in production.

### 7.5 First run, pairing and settings
- **First run** (no key stored): a welcome screen with **Create new** (generate a key, show it with a copy button and the "save this in your password manager; losing it and every device loses your data" warning) and **Join** (paste a `prio1:` key).
- The `prio1:` key already encodes the server URL, client id and secret (phase-1 `SyncKey`). **Create new** generates a key whose URL is the page's origin plus `/sync`; **Join** uses the URL inside the key. No separate registration: `taskchampion-sync-server` accepts a new client id on its first sync (phase 4's `--allow-client-id` is a deployment setting).
- **Settings** (a page or dialog from the top bar; the exact place follows Google's settings entry point): sync status and a sync button; show the key (with a QR code, for phase 3's phone to scan) and the warning; reminder default time for date-only tasks (default 9:00, can be turned off); theme; **Import Google Tasks** (upload a Takeout `Tasks.json`); **Export** (download the JSON backup).
- The key lives in IndexedDB (v1 spec §8.1). A strict Content-Security-Policy with no third-party scripts.

### 7.6 Reminders on the web
- Only while a Prio tab is open (v1 spec §10.7). The tab that runs the engine schedules timers from the core's upcoming-reminders view and reschedules on every change event. Notifications use the Notification API, asked for on first need, with a clear in-app prompt.
- Late reminders (under 1 h old, never shown) fire immediately, marked late.
- Clicking a notification focuses the tab and opens the task.

### 7.7 Keyboard and drag
- Keyboard shortcuts copy Google's list exactly (`prio-reference/shortcuts.md`): Enter adds the next task while editing, Ctrl+] and Ctrl+[ indent and outdent, Space completes, plus delete, star, move and navigation.
- Drag to reorder within a list, drag right or left to indent or outdent, drag between list cards on the All tasks board to move a task to another list, and drag cards to reorder lists. Indenting obeys the core's rules (one level, no repeating subtasks).

### 7.8 Moves and list order
- Moving a parent to another list (task menu or drag to another card) moves its subtasks with it (v1 spec §7.2). Moving a subtask alone to another list makes it a top-level task there (confirmed against Google).
- List order is synced (v1 spec §6, phase-1 `MoveList`). The sidebar order and the All tasks card order are the same synced order; dragging a card or a sidebar list reorders it.

### 7.9 Things the web app may decide on its own
Per-device presentation state stays local and doesn't sync: which lists are checked in the sidebar, whether the sidebar and Lists section are collapsed, the theme. (Designer's call; Google may sync some of these, which doesn't matter for one user.)

## 8. Testing and verification

- **Core:** unit tests for every new rule: the remap (storage round trip, time zones, DST), deadlines, the new sorts, hidden successors and the "Next" date, uncheck-deletes-successor, subtask promotion, repeat rejected on subtasks, schema 2. Multi-replica sync tests for the new rules, especially two devices completing and unchecking the same repeating task.
- **prio-wasm:** tests in headless Chrome via `wasm-pack test`.
- **Web:** Playwright in Chromium, Firefox and WebKit:
  - every feature in §4, §5 and §6 end to end;
  - persistence across reload;
  - sync with the `prio` CLI as the second device, both directions, against the local sync server;
  - two tabs at once (§7.3);
  - first-run create and join;
  - import and export;
  - reminders with the clock and Notification API stubbed.
- **Visual check against Google:** the first plan task captures reference screenshots of every screen and state in §4 from the test account with Claude in Chrome, plus the items still to capture, and turns them into a per-screen checklist (saved outside the repo). At the end, the agent compares Prio and Google side by side in Chrome, screen by screen, fixes every gap it can, and hands the owner the finished result with a written list of anything left different and why. The owner does not need to sign off on the comparison itself (owner's call). Playwright screenshot tests then pin Prio's approved look so later changes can't drift silently.
- **Google account rule:** experiments run only in the test account (<test-account>), checked before every change; never in the owner's main account.
- The full check (`cargo fmt`, `clippy -D warnings`, `cargo test` with `PRIO_SYNC_URL`, `wasm-pack test`, the web lint, typecheck, unit tests and Playwright) runs in CI on every PR.

## 9. Amendments to the v1 spec (made in the plan's first task)
There are no other known conflicts with the v1 spec beyond these; where any turns up, this document wins.
- §6 parity list: All tasks board with list checkboxes; Create button and dialog; inline editing instead of a details panel; deadlines; sorts Deadline and Title; Print list; Clean up old tasks; the repeat display rules of §6 here; subtasks can't repeat; unchecking a subtask under a completed parent promotes it.
- §7 data model: the `scheduled`/`due` remap and `prio.deadline`, `prio.prev`, schema 2.
- §10: the designer's calls in this document.

## 10. Calls made by the designer (owner should check)
1. Deadline mirrored into `due` at 23:59:59 local; the date stays at local noon (§5.1).
2. No reminders for deadlines (§5.2).
3. A stored `prio.prev` key links a successor to its predecessor (§6).
4. Unchecking a repeating task deletes its successor even if the successor was edited (§6).
5. A promoted subtask goes to the top of the list (§6).
6. No migration of schema-1 data (§5.4).
7. The engine runs in a worker, with one engine per origin (§7.3).
8. Sidebar list checkboxes, collapse state and theme are per device (§7.9).
9. MUI X pickers unless they can't match Google's closely (§7.1).
10. "Clean up old tasks" left out of phase 2 (§2).
11. Moving a subtask alone to another list makes it top-level there (§7.8).

**Decided by the owner:** the agent fixes visual gaps itself and reports the remaining differences, with no sign-off step; web phase finished when proven in tests (no daily use before Android works); Claude in Chrome with the test profile for web reference, the emulator for mobile phases; copy the current Google web layout including All tasks and Create; MUI, layout and UX parity rather than pixel parity; add deadlines; remap the date to `scheduled` and the deadline to `due`.

## 11. Left to the builder
- The single-engine mechanism (§7.3) and the RPC shape.
- The TS type generation tool.
- Component structure and state management (thin).
- How the theme approximates Google's colours and type scale.
- The plan's task order, as long as the core changes (§5, §6) land before the web features that use them.
