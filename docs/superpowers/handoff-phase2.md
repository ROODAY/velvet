# Handoff: Prio after phase 1 (start of phase 2)

Written 2026-12-03 for the next agent, who starts with a clean context. Read this first, then the spec.

## What Prio is
Prio replaces Google Tasks as the owner's daily task app. It aims to be a faithful clone of the Google Tasks look, feel and behaviour on Android, desktop web and later iOS, with end-to-end encrypted multi-device sync that the owner hosts themselves.

Internally it follows Taskwarrior: it is built on TaskChampion, and each Google "list" is a Taskwarrior `project`. Later it gains Taskwarrior power features, an agent-facing CLI/API, and a ~$1/month hosted service.

The owner won't switch off Google Tasks until **web and phone both work and sync**.

## Authority documents (read in this order)
1. `docs/superpowers/specs/2026-12-03-prio-v1-design.md`. This is the binding spec.
   - **Phase 2 essentials:** §6, the Google Tasks parity feature list (the phase-2 checklist), and §5.2/§5.3, the engine and sync triggers.
   - **Also note:** §8.1 (sync key and pairing), §9 (testing bar: Playwright in Chromium, Firefox and WebKit), §10 (designer calls the owner accepted), and §13 (what the spike proved).
2. `docs/superpowers/plans/2026-12-03-phase1-core.md`. The phase-1 plan, as a model for the format of the next plan.
3. `docs/superpowers/plans/2026-12-03-phase1-followups.md`. Deferred minor findings, plus three behaviours that **phase 2 must decide** because the UI checkbox triggers them:
   - unchecking a completed repeating task (its successor stays open);
   - unchecking a subtask under a completed parent;
   - a repeating subtask's successor showing at the top level while its parent is completed.

## State of the repo
- **Branch and checkouts:**
  - `main` on `git@github.com:Prio-App/prio.git` (private) holds all of phase 1, pushed and signed.
  - A worktree on `main` is at `C:\Users\<you>\Code\worktrees\prio-main`. Branch from there; don't work on `main` directly.
  - The primary checkout `C:\Users\<you>\Code\Prio-Client` sits on the old Kotlin branch `rooday/phase-1`, with one uncommitted line-ending change. Leave it alone.
  - The old Kotlin/Automerge app is archived at tag `legacy-kotlin-automerge`, and the owner is fine with it being overwritten.
- **`crates/prio-core`** is the only home for business logic. It provides:
  - **Domain:** model, records, repeat rules (own successor logic, rrule crate), index and views, a store with list and task commands, and undo.
  - **Sync:** encrypted sync via taskchampion-sync-server, with sync keys of the form `prio1:` + base64url JSON, a 32-byte secret, and redacted `Debug`.
  - **Engine actor:** serialized commands, `Arc<Index>` snapshots that never wait, and change subscriptions.
  - **Data in and out:** idempotent Google Takeout/API JSON import, and JSON export.
  - **Platforms:** the `native` feature (sqlite, tokio) and the `web` feature (IndexedDB). It's tested natively and in headless Chrome via `wasm-pack`.
  - **Performance at 5,000 tasks:** reopen 24 ms, list view 1.3 ms, add task 20 ms.
- **`crates/prio-cli`** builds the dev CLI `prio`, with these commands:
  - lists and tasks: `lists`, `show`, `add`, `edit`, `done`, `mv`;
  - sync keys and sync: `key-generate`, `key-set -` (reads stdin), `sync`;
  - data: `import-google`, `export`, `reminders`.

  Use it as the second device in sync tests.
- **Not built yet:** `crates/prio-wasm` (the wasm-bindgen wrapper), `apps/web`, `apps/mobile`, `deploy/` and prio-push.
- **Spike code to borrow from:** branch `spike/stack` (worktree `C:\Users\<you>\Code\worktrees\prio-spike`) has a working `crates/prio-wasm`, `apps/web` (Vite + React, plus `spike-check.mjs`, a Playwright check across the 3 browsers), `apps/mobile` (Flutter + frb 2.13.0) and an iOS CI workflow. It's throwaway: borrow its patterns, not its code quality.

## Phase 2: the web app
According to spec §12, phase 2 is **full Google Tasks web parity on the core**: React + TypeScript + Vite, running the core as WASM on IndexedDB.

Steps:
1. Brainstorm only what's genuinely open with the owner. Most decisions are already in the spec.
2. Write the phase-2 plan with `superpowers:writing-plans`.
3. Execute it with `superpowers:subagent-driven-development`.

Things to settle in the plan:
- The prio-wasm API surface over `Engine`: commands, a snapshot or view getter, a change subscription, and sync.
- When sync runs (§5.3).
- The pairing UI for the sync key.
- Serving same-origin with the sync server, so there's no CORS (a spike lesson).
- Web reminders, which only work while a tab is open (§10.7).
- The three follow-up behaviours above.

### Testing and visual parity
The owner wants it verified to work, with no bugs and visual parity with Google Tasks. **The owner said to use the emulator for all tests.**
- **Tools on this machine:**
  - Android SDK at `C:\Users\<you>\AppData\Local\Android\Sdk`.
  - `adb` at `platform-tools/adb.exe`.
  - The AVD `Medium_Phone_API_36.0` (android-36, `google_apis_playstore` x86_64 image), started with `emulator/emulator.exe -avd Medium_Phone_API_36.0`.
  - Driving it: `adb shell input tap|swipe|text`, `adb exec-out screencap -p > file.png` (then view the PNG), and `adb shell uiautomator dump` for the layout tree.
- **Reference screenshots of Google Tasks.**
  - **Sources:** the Google Tasks app from the Play Store on the emulator, and tasks.google.com in the emulator's Chrome for the web layout.
  - **Sign-in:** the **owner must sign in once**. Ask them, and suggest a throwaway Google account with sample tasks.
  - **Screens to capture:** the list view, adding a task, task details, the date/time/repeat pickers, the starred view, the completed section, drag reordering, subtasks, list menus and the empty states.
  - Turn the comparisons into a per-screen checklist, and pin the approved look with visual or screenshot tests.
- **Prio web tests:** Playwright in Chromium, Firefox and WebKit (spec §9), including sync with `prio` and persistence across reload. Prio web can also be loaded in the emulator's Chrome for a mobile-web check.
- **Not on this machine:** the iOS simulator (no Mac; iOS runs in GitHub macOS CI). Docker isn't installed.

## Environment notes (Windows dev box)
- **Sync server.**
  - Install and run: `cargo install taskchampion-sync-server`, then `taskchampion-sync-server --listen 127.0.0.1:8080 --data-dir <dir>`.
  - It was run from `C:\Users\<you>\Code\worktrees\prio-spike\.spike-data\server`. The process may no longer be running.
  - Tests read `PRIO_SYNC_URL=http://127.0.0.1:8080`; without it they skip.
- **Full check:** `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && PRIO_SYNC_URL=... cargo test --workspace`.
- **WASM** needs clang. Put `C:/Users/<you>/AppData/Local/Android/Sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/windows-x86_64/bin` first on `PATH` and set `CC_wasm32_unknown_unknown=clang` and `AR_wasm32_unknown_unknown=llvm-ar`. Then run `wasm-pack test --headless --chrome crates/prio-core --no-default-features --features web,test-support`.
- **Unix-only code** (the 0600/0700 file modes) can be compile-checked on Windows by targeting `x86_64-linux-android`, with `CC_x86_64_linux_android=<ndk bin>/x86_64-linux-android24-clang.cmd`.
- **Python** stdout is cp1252, so write UTF-8 files directly instead of printing.
- **CI** is `.github/workflows/ci.yml`, with jobs core, wasm and perf.

## Standing rules (from the owner)
- **Subagents.** Every subagent is dispatched with `model: "sonnet"`; the driving session stays on Opus. Give subagents self-contained, well-scoped briefs.
- **Commit signing.** Commits are signed through 1Password. If signing fails, retry once; if it fails again, commit unsigned with `git -c commit.gpgsign=false commit`, never `--no-verify`, and never change git config. Don't push unsigned commits. Record the base SHA and give the re-sign command in the final report (see the owner's global CLAUDE.md).
- **Privacy.**
  - `C:\Users\<you>\Code\Prio-Client\Tasks.json` is the owner's real Google Takeout (8 lists, 2,316 tasks). It is gitignored.
  - Never commit it or anything derived from it. Use synthetic fixtures only.
  - Local dry runs against it may report aggregate counts only.
  - Never send the owner's personal details to external services.
- **Design and process.** Internals lean Taskwarrior and the UX follows Google Tasks exactly. The owner trusts the agent's judgement on stack and maturity, and prefers maintainable, well-tested code.
- **Pushing.** Pushing to `main` is a shared-branch action, so confirm with the owner unless told otherwise. The owner merged phase 1 straight to main and is fine with that flow.
