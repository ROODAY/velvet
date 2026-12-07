# Handoff: Prio after phase 2 (start of phase 3, the Android app)

Written 2026-12-03 and updated 2026-12-04, after the deferred-items pass was merged, for the next agent, who starts with a clean context. Read this first, then the spec.

> **Status (2026-12-07): phase 3 is complete, merged and deployed.** This document is history. Start from [`handoff-next.md`](handoff-next.md), then [`handoff-phase4.md`](handoff-phase4.md).

## What Prio is
Unchanged from `handoff-phase2.md`: Prio replaces Google Tasks as the owner's daily task app, a faithful clone of its look, feel and behaviour, on TaskChampion, with end-to-end encrypted self-hosted sync. Each Google "list" is a Taskwarrior `project`. The owner won't switch off Google Tasks until **web and phone both work and sync**. Web is now done; the phone is next.

## Where the work stands
- Phase 2 (the web app) is **complete and merged into `main`**. Branch phase 3 from `main`; don't work on `main` directly.
- **The deferred-items pass is done** (`docs/superpowers/handoff-deferred-pass.md`, plan `plans/2026-12-04-deferred-pass.md`). It added local-only use and the three-way join (design: `specs/2026-12-04-local-only-design.md`), the reminder policy in the core, time-zone following, stricter RRULE parsing and the other fixes in `plans/2026-12-03-phase1-followups.md`. It is **merged into `main`** (fast-forward, head `bb73317`), and phase 3 can start. All its commits are signed. Local `main` is ahead of `origin/main`; pushing is the owner's call.
- The old Kotlin/Automerge app is archived at tag `legacy-kotlin-automerge`. The primary checkout `C:\Users\<you>\Code\Prio-Client` still sits on an old Kotlin branch (`rooday/phase-1`) with local changes. Leave it alone.

## Authority documents (read in this order)
1. `docs/superpowers/specs/2026-12-03-prio-v1-design.md`, the binding spec. For phase 3: §4 (the stack decision), §5 (architecture, engine, sync triggers), §6 ("Mobile UI"), §7 (data model), §8.1/§8.2 (pairing, wake-up push), §9 (testing), §12 (build order), §13 (what the spike proved).
2. `docs/superpowers/specs/2026-12-03-phase2-web-design.md`, which amends the v1 spec: the date remap, deadlines, the repeat and subtask rules (§5, §6). **It binds the mobile app too.**
3. `docs/superpowers/phase2-differences.md`: what the web app deliberately does differently from Google.
4. `docs/superpowers/plans/2026-12-03-phase1-followups.md`: deferred findings, now including phase 2's.
5. `docs/superpowers/plans/2026-12-03-phase2-web.md`: the phase-2 plan, as a model for the phase-3 plan format.

## What exists
- **`crates/prio-core`** is the only home for business logic. Phase 2 added:
  - schema 2: the Google date is stored in `scheduled` (`When` type: `AllDay` or `At`), the deadline in `prio.deadline` (mirrored into `due`);
  - deadlines, and the `Deadline` and `Title` sorts;
  - view functions that take `today` (hidden successors, the "Next" date);
  - subtask promotion, no repeating subtasks, uncheck-deletes-successor;
  - tri-state `TaskPatch` over JSON (absent = unchanged, `null` = clear, value = set);
  - a phase-1 CLI data dir (schema 1) is rejected with "schema 1 data: re-import" and must be re-imported.
- **`crates/prio-wasm`**: the wasm-bindgen wrapper over the engine (IndexedDB). TypeScript types are generated with ts-rs into `apps/web/src/core/generated` (CI checks they are fresh). Phase 3's Dart bridge should wrap the same `Engine` API in the same JSON-command style where that fits.
- **`crates/prio-cli`**: the dev CLI `prio` (also the second device in sync tests). It now has `--deadline`.
- **`apps/web`**: React 19, Vite, MUI, dnd-kit. The engine runs in a SharedWorker (with a dedicated-worker plus Web Locks fallback for browsers without SharedWorker). The app has the Google-style board, cards, inline editing, Create dialog, menus, pickers, drag and keyboard, welcome and pairing, settings (key with QR, import, export, reminders, theme), sync status and tab-open reminders. It was compared with Google Tasks in two rounds.
- **Tests:** Rust unit and sync tests, wasm tests in headless Chrome, vitest, Playwright in Chromium, Firefox and WebKit, and a Chromium-only visual project with screenshot baselines. About 400 e2e tests.
- **CI** (`.github/workflows/ci.yml`): jobs `core`, `wasm`, `perf` and `web` (generated-types freshness, lint, typecheck, vitest, build, e2e).
- **Not built yet:** `apps/mobile`, `deploy/`, prio-push.

## How to run everything
See the README for the web app. In short, from the worktree root:
- Rust: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. With a sync server on 8080 and `PRIO_SYNC_URL=http://127.0.0.1:8080`, the sync tests run instead of skipping.
- Sync server: `~/.cargo/bin/taskchampion-sync-server --listen 127.0.0.1:8080 --data-dir <tmp>`.
- WASM needs clang: put `C:/Users/<you>/AppData/Local/Android/Sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/windows-x86_64/bin` first on `PATH` and set `CC_wasm32_unknown_unknown=clang`, `AR_wasm32_unknown_unknown=llvm-ar`. Core wasm test: `wasm-pack test --headless --chrome crates/prio-core --no-default-features --features web,test-support`.
- Web, from `apps/web`: `npm ci`, `npm run lint`, `npm run typecheck`, `npm test`, `npm run e2e` (needs the `prio` binary: `cargo build -p prio-cli`; make sure nothing else is on port 4173), `npm run dev`, `npm run build && npm run preview`. The visual project runs on Windows outside CI; `npx playwright test --project=visual --update-snapshots` regenerates its baselines.
- Unix-only code can be compile-checked on Windows by targeting `x86_64-linux-android` with `CC_x86_64_linux_android=<ndk bin>/x86_64-linux-android24-clang.cmd`.
- Python stdout is cp1252: write UTF-8 files directly.

## Rulings from phase 2 that phase 3 must honour
The mobile app must behave the same as the web app, because they share one data set. Business rules live in the core, so most of these come for free; the points below are where the UI has to follow.

1. **The date remap and deadlines** (phase-2 spec §5). Google's date is `scheduled`; the deadline is a date-only `prio.deadline` (mirrored to `due` at 23:59:59 local). The `YYYY-MM-DD` keys are authoritative, so no time-zone shift can move a date. Reminders fire from the date only; deadlines never create reminders. A repeating task cannot have a deadline. Format chips ("Today", "Due tomorrow") in the UI from the view model's raw values; do no date math of your own beyond that.
2. **Repeat and subtask rules** (§6).
   - Completing a repeating task creates its successor immediately, but the view hides it until its date is today or earlier (views take `today`; re-fetch at local midnight and on resume). The completed predecessor shows a "Next: <date>" chip.
   - Unchecking a completed repeating task deletes the successor.
   - Unchecking a subtask under a completed parent reopens it and promotes it to the top level.
   - Subtasks cannot repeat, and a repeating task cannot be indented or have subtasks.
3. **Esc saves.** In the inline editor, Esc is "Exit edit mode" and saves, like Shift+Enter and click-outside (Google edits are live). On mobile, leaving the editor by back gesture or navigation should save the same way.
4. **Reminders "Off" only affects date-only reminders.** The setting is the time of day for all-day tasks (default 9:00, can be off). Reminders for tasks with a time are not affected. Late reminders (under 1 h old, never shown) fire immediately, marked late.
5. **The foreign-key warning.** When a key's server URL differs from the current origin's `/sync` (web), the app warns on Join and in Settings, without blocking, since the web CSP only allows the same origin. Mobile has no such limit, but pairing from a QR should still show the server URL it is about to use.
6. **My-order-only moves.** Drag, the keyboard move shortcuts and "Move to top" apply only in "My order"; other sorts show rows as non-draggable. Moving a parent moves its subtasks; moving a subtask alone to another list makes it top-level there.
7. **Key handling.** The `prio1:` key is `{server URL, client id, 32-byte secret}`. It is never logged (`Debug` is redacted; tests check stderr and logs), shown only on explicit request with the "save this in a password manager" warning, and stored in the platform secret store (Android Keystore through flutter_secure_storage; IndexedDB on web). Settings shows it with a QR code, which is what phase 3's phone scans to pair.
8. **No single-list route; list order is synced.** The sidebar order and the All tasks card order are the same synced order (`MoveList`).
9. **Mobile layout vs web.** The web board follows Google's: cards side by side, 300 to 680 px wide, scrolling sideways when they don't fit. The mobile layout follows the v1 spec's "Mobile UI" section, not the web one.

## What the phone must do from the deferred pass
- **Onboarding offers the same three choices as the web Welcome screen:** create a new key, join with an existing key, and use the phone only. Settings has "Turn on sync" (create or join) and "Turn off sync on this device" (keeps the tasks). Joining goes through the core, exposed over flutter_rust_bridge: `check_join(cfg, last_client_id)` returns whether the person must be asked; `join(cfg, last_client_id, mode)` with `mode` one of `Merge`, `KeepLocal`, `KeepRemote` (the mode is ignored when no question was needed, and a retry passes the same mode and `last_client_id`). The probe of the server never writes to the real replica. The dialog texts and the extra confirmation for "keep this device's tasks" are in the design, §5.4. Store the key (and `lastClientId`) only after `join` succeeds, in every mode, as the web and the CLI do. A failed keep-the-server join may already have emptied the replica, but the previous mode and no key stay in place; a retry with the same mode and `last_client_id` converges. (Design §5.5's old "store the key first" exception is superseded.) `check_join` probes the server, so offline it fails with the `SyncUnreachable` error (kind `sync_unreachable`): show it inline and do not start the join. A join is one engine message that may wipe and reopen storage: make no other engine calls while it runs (the web worker refuses `clearKey`, `setLocalOnly` and `setKey` meanwhile and holds back syncs).
- **Repeat validation:** before a repeat dialog closes, call the core's `repeat::check_schedule(rule, when, deadline)` (WASM `checkRepeat(rule, when, deadline)`). It refuses an invalid rule, a task without a date, and a task with a deadline, with the same errors the save would give, so the refusal shows in the dialog instead of at save.
- **Reminder planning:** `reminders::plan(list, now, shown)` (WASM `planReminders`) takes the reminders of any window, the current time and the `shown` map (key to fire time in ms), and returns `fire_now` (each with `reminder`, `key`, `late`) and `timers` (each with `reminder`, `in_ms`). Record each `fire_now` key as shown, arm a timer per entry, and clear `shown` entries with `reminders::prune_shown(shown, now)` (WASM `pruneShown`). `reminders::reminder_key(reminder)` gives the key of one showing.
- **The phone stores `mode` (`welcome`, `local` or `synced`) and `lastClientId` in its settings.** The key stays in the secret store. `lastClientId` is not secret; keep it when sync is turned off, set it after each successful join or sync, and give installs that already have a key the client id from the key (`keyClientId`).
- **No sync in local mode:** no network request, no sync error, no "no key" warning.
- **Reminders use the core's policy** (`prio_core::reminders`: `plan`, `prune_shown`, `reminder_key`; late window 1 hour, a reminder over 5 minutes old is labelled late, 48 hours of "shown" memory). Do not reimplement it: the plan says what to fire now and what to arm a timer for.
- **Time-zone changes:** call `Engine::set_tz` when the device zone changes (on resume and on the platform's zone-change broadcast). It rebuilds the views for the new zone; "today", reminders and the dates of new tasks follow it.
- The CLI has the same join: `prio join <key|-> [--merge|--keep-local|--keep-server]`; it is the quickest way to test the phone against.

## Known gaps and deferred items
- Everything deferred is in `docs/superpowers/plans/2026-12-03-phase1-followups.md`. It has a "Resolved in phase 2" section, a "Deferred in phase 2" section grouped by area, and a "Deferred from the deferred pass" section. The last covers:
  - a timed repeat created inside a DST gap staying at the shifted time;
  - the calendar-today e2e being unable to separate the page and engine clocks;
  - the has-subtasks repeat refusal surfacing only at save;
  - the 65 s local-mode e2e.
- A cosmetic leftover: `repeat.rs` `next_when` builds its RRULE text with a literal newline inside `format!` rather than `
`. It behaves correctly; tidy it when next in that file.
- Differences from Google that remain on the web are in `docs/superpowers/phase2-differences.md`. Google's light theme was checked through Gmail's Tasks panel, and its narrow-window board was measured. The mobile phase has the Android emulator, so it can observe Google Tasks on Android directly.
- Web reminders only fire while a Prio tab is open. Real background reminders and wake-up push are phase 3 (reminders, background sync) and phase 4 (prio-push).
- There is no touch dragging on the web yet.
- Phase 4 must send a Content-Security-Policy header (the meta CSP does not govern the worker).

## What phase 3 should start with
The v1 spec, §4, chose **approach A**: "Shared Rust core on TaskChampion + Flutter (Android, iOS) + React web". §12 gives phase 3 as: "**Mobile app:** Android with notifications, background sync and pairing by QR. iOS builds and tests in CI." The repo layout in §5 says `apps/mobile` is a "Flutter app (Android + iOS). Its rust/ crate is a thin flutter_rust_bridge wrapper." The spike (§13) proved Flutter with flutter_rust_bridge **2.13.0, pinned on both sides**, synced with the CLI and web and survived a force-stop. The Mobile UI is in §6: Starred tab plus one tab per list with "+ New list", an add button opening a bottom sheet, swipe to complete, drag to reorder and indent, a full task-detail screen, dark mode and Android dynamic color. Android minimum is API 26.

Steps:
1. Brainstorm only what is genuinely open with the owner. Most decisions are in the spec. Open points likely include how the phone observes Google Tasks for parity and the Android reminder and background-sync design (§5.3, WorkManager about every 15 min).
2. Write the phase-3 plan with `superpowers:writing-plans`, using the phase-2 plan as a format model.
3. Execute it with `superpowers:subagent-driven-development`.
4. Borrow patterns from the spike branch `spike/stack` (worktree `C:\Users\<you>\Code\worktrees\prio-spike`): `apps/mobile` (Flutter + frb 2.13.0) and the iOS CI workflow. It is throwaway code; take the patterns, not the quality.

## Emulator and testing notes
- The owner said to use the emulator for all tests. Android SDK at `C:\Users\<you>\AppData\Local\Android\Sdk`, `adb` at `platform-tools/adb.exe`, AVD `Medium_Phone_API_36.0` (android-36, `google_apis_playstore` x86_64), started with `emulator/emulator.exe -avd Medium_Phone_API_36.0`.
- Driving it: `adb shell input tap|swipe|text`, `adb exec-out screencap -p > file.png` (then view the PNG), `adb shell uiautomator dump` for the layout tree.
- Google Tasks reference: the Play Store app on the emulator, signed in with the throwaway test Google account only (never the owner's main account); see the memory note on the test account. For phase 2 the reference screenshots and checklists are in `prio-reference/` outside the repo (`checklist.md`, `shortcuts.md`).
- Not on this machine: the iOS simulator (iOS runs in GitHub macOS CI). Docker is not installed.
- Pair the emulator with the web app or CLI by key (the spec's QR flow), and test sync both ways.

## Standing rules (from the owner)
- **Subagents.** Every subagent is dispatched with `model: "sonnet"`; the driving session stays on Opus. Give subagents self-contained, well-scoped briefs.
- **Commit signing.** Commits are signed through 1Password. If signing fails, retry once; if it fails again, commit unsigned with `git -c commit.gpgsign=false commit`, never `--no-verify`, never change git config, and don't push unsigned commits. Report the unsigned commits and their base in the final report (see the owner's global CLAUDE.md).
- **Privacy.** `C:\Users\<you>\Code\Prio-Client\Tasks.json` is the owner's real Google Takeout. It is gitignored; never commit it or anything derived from it. Use synthetic fixtures only, and never send personal details to external services.
- **Design and process.** Internals lean Taskwarrior and the UX follows Google Tasks exactly. The owner trusts the agent's judgement on stack and maturity, and prefers maintainable, well-tested code.
- **Pushing.** Pushing to `main` is a shared-branch action; confirm with the owner unless told otherwise.
