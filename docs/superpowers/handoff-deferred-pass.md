# Handoff: the deferred-items pass (before phase 3)

Written 2026-12-04 for the next agent, who starts with a clean context. Read this first.

## Why this pass exists
Phase 2 (the web app) is merged into `main`. Phases 1 and 2 left a list of deferred review findings. The owner wants them worked through **before** phase 3 (the Android app), so the phone is built on a clean core. One new feature joins the pass: **local-only use** (item A below), which the owner raised on 2026-12-04.

When this pass is merged, phase 3 starts from `docs/superpowers/handoff-phase3.md`.

## Where things stand
- Repo: worktree `C:\Users\<you>\Code\worktrees\prio-main`, on `main`. Branch from `main` for this pass (e.g. `deferred-pass`); never work on `main` directly. The primary checkout `C:\Users\<you>\Code\Prio-Client` sits on an old Kotlin branch (`rooday/phase-1`) with local changes: leave it alone.
- Everything on `main` is signed and green:
  - Rust: `cargo fmt --check`, clippy and `cargo test --workspace`.
  - Web: lint, `tsc` and 105 vitest tests.
  - Playwright in Chromium, Firefox and WebKit, plus the Windows-only `visual` screenshot project.
- The source of the list is `docs/superpowers/plans/2026-12-03-phase1-followups.md`: "Deferred minors" (phase 1), "Deferred in phase 2", and "From the final phase-2 review". Some phase-1 entries have since been fixed:
  - T7's cascade was resolved in phase 2;
  - taskchampion was pinned and the CLI data dir set to 0700 in `2bd4dcc`.
  - **Triage first:** check each entry against the code and mark it done, to do, or won't do.

## Authority documents
1. `docs/superpowers/specs/2026-12-03-prio-v1-design.md`, the binding spec. It is amended by:
2. `docs/superpowers/specs/2026-12-03-phase2-web-design.md`, which covers the date remap, deadlines, and the repeat and subtask rules.
3. `docs/superpowers/phase2-differences.md`: deliberate differences from Google. Don't "fix" those.
4. `docs/superpowers/plans/2026-12-03-phase2-web.md`: a model for the plan format, with Global Constraints and per-task tests.

## How to run it
Use the superpowers flow, as in phase 2:
1. Triage the list.
2. Brainstorm item A with the owner. It is a product decision; the rest are mostly mechanical.
3. Write a plan with `superpowers:writing-plans`.
4. Execute with `superpowers:subagent-driven-development`.
5. Run a final whole-branch review.
6. Finish with `superpowers:finishing-a-development-branch`.

Group the small findings into a few tasks by area (core repeat/order, core sync and errors, CLI, web) rather than one task per line.

## The items, in priority order

### A. Local-only use (new; confirm the design with the owner first)
The owner wants Prio to work with **no sync server at all**, for example a phone-only user, while multi-device sync stays a core feature.
- **What already works:**
  - The core (TaskChampion replica) and the CLI work without a server: sync only runs when called with a key.
  - `generateKey` makes a key locally and contacts nothing.
- **What blocks it on the web:** `apps/web/src/app/App.tsx` `Gate` shows `Welcome` until a sync key is stored.
  - A user can get past it today only by creating a key whose server doesn't exist.
  - The sync status then shows failures forever, and background sync keeps retrying.
- **Likely shape** (brainstorm it):
  - **Welcome:** a third choice, "Use on this device only".
  - **Device setting:** "local only" is stored as a device setting distinct from "no key yet".
  - **Sync status:** no sync status icon, and no sync attempts.
  - **Settings:** gains "Turn on sync" (start new or join).
  - **"Forget key on this device"** then leads to local-only, not back to Welcome.
- **Must test:**
  - Turning sync on later with existing local tasks, both "start new" and "join a key that already has data".
  - Two replicas each with a default "My Tasks" list and their own list order must merge without duplicate lists or lost order. TaskChampion merges operations, but Prio's list metadata (`prio.*` meta record, list order) has to be checked.
- **Docs:** update the v1 spec (pairing section §8.1 and onboarding) and `handoff-phase3.md`, so the phone's onboarding offers the same choice.

### B. Behaviour bugs users can hit
- **Reminders and repeats:**
  - Move the reminder policy (5-minute late label, 1-hour late window, 48 h prune of `prio.shown`) from TypeScript into the core; the phone needs the same rules.
  - Fix "a successor's reminder can be up to an hour late" while there.
- **Time zone:** fixed when the web worker starts, so travelling with tabs open keeps the old one. Re-read it on each plan, or on `visibilitychange`.
- **Repeat successors:**
  - `push_successor` reopening an old successor overwrites edits made to it.
  - Completing an already-completed repeating task returns `None` instead of the existing successor (T7).
- **Malformed synced or imported tasks:** a task with a malformed rule or due can't be retitled, because `update_task` re-validates them (T7). This conflicts with "malformed fields ignored, task still shown".
- **Never panic on synced data:** `order::midpoint` recursion is unbounded for very long keys from sync (T5). Cap it or make it iterative.
- **Lists:**
  - A list record named "My Tasks" duplicates My Tasks (T5).
  - `resolve_list` should error on an ambiguous case-insensitive duplicate (T11).
- **Web:**
  - "Move to top" uses display order, not My order.
  - The Starred card is flat (`subtasks: []`), which skews its count.
  - The repeat dialog reports errors after it has closed.
  - The calendar's today ring uses `dayjs()`, not the engine clock.
- **Sync error mapping (T8):**
  - `OutOfSync` should probably be retriable.
  - 404/429 should map to Unreachable, not Storage.
  - Key decoding accepts `http://` with no host.
- **RRULE parsing (T4):**
  - Duplicate parts are accepted silently.
  - `UNTIL` accepts trailing garbage.
  - A foreign UTC `UNTIL` can read one day late.
- **Meta record:** `ensure_meta` with a non-meta record at `META_UUID` calls create on an existing uuid (T6).

### C. Robustness and performance
- Request `navigator.storage.persist()` so the browser doesn't evict the local replica under storage pressure. It's cheap; the spec had it as phase 4, but do it now.
- Engine publishing:
  - Don't publish when a command left the index unchanged (`Index` is `PartialEq`).
  - Avoid the full `Index` clone per publish.
  - `lists()` is O(lists × tasks).
- Subset the Material Symbols font (756 KB) to the icons used.
- Engine message handling (`onChange`, `toErrorBody` and the engine context):
  - `onChange` swallows exceptions from JS listeners;
  - `toErrorBody` doesn't check `kind`;
  - the engine context value isn't memoised.
- Duplicated time-zone helpers (engine vs date labels).
- The sync icon can't tell "never synced" from "synced".
- **Leave for phase 4** (deploy story), but note them in the plan as out of scope:
  - the CSP header for the worker;
  - SharedWorker version skew after a deploy.
- **Out of scope:** touch dragging on the web (large; revisit after the phone).

### D. Tests and tidying
Everything else in the follow-ups doc. Main groups:
- **Repeat and DST:** DST gap and ambiguity, Feb 29, interval > 1, At with COUNT/UNTIL.
- **Order and views:** parent cycles, ties, subtasks under non-MyOrder lists.
- **Undo:** for move, delete, uncomplete and cascaded completion.
- **Two-device convergence:** check ids, not counts.
- **ts-rs:** `T | null | null` for tri-state fields, serde warnings under `--features ts`, `Weekday` typed as a string.
- **Missing e2e:**
  - quick double add;
  - back/forward;
  - ignore-while-typing shortcuts;
  - spring-forward in the date picker;
  - offline with the SharedWorker;
  - `ListCard` size.
- **Accessibility:** card count `aria`, an `h1`.
- **Stale names and doc comments.**

## Standing rules (from the owner; binding)
- **Subagents:** always `model: "sonnet"`. The driving session stays on opus and writes self-contained briefs.
- **Commit signing:**
  - Commits are signed via 1Password. If signing fails, retry once, then commit with `git -c commit.gpgsign=false commit ...`.
  - Never `--no-verify`, never change git config.
  - **Don't push unsigned commits.**
  - Record the base SHA (last signed commit). In the final report, list the unsigned commits and give `git rebase --exec 'git commit --amend --no-edit -S' <base-sha>`.
  - Commit messages end with the `Co-Authored-By` trailer the harness gives.
- **Ask first:** pushing to `origin` or merging to `main` is the owner's call.
- **Privacy:**
  - Never open or use `C:\Users\<you>\Code\Prio-Client\Tasks.json` (the owner's real data). Synthetic fixtures only.
  - Never send personal details to external services.
- **Google reference:** Google Tasks checks happen only in the **Test Chrome Profile** (account <test-account>), never the owner's main account. Its window is maximised and can't be resized by the tool. To see another width, inject a same-origin `<iframe src="/tasks/">` of the wanted width into the tasks.google.com tab, measure inside it, then remove it.
- **Stage carefully:** stage only the files you changed (`git add <paths>`); the repo has untracked scratch dirs.

## Environment (Windows)
- **Rust:** `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- **Sync-server tests:**
  - Start `~/.cargo/bin/taskchampion-sync-server --listen 127.0.0.1:8080 --data-dir <tmpdir>` in the background and set `PRIO_SYNC_URL=http://127.0.0.1:8080`.
  - One may already be running on 8080: check before starting another.
- **WASM, and any web e2e run** (Playwright builds the app):
  - Put `C:/Users/<you>/AppData/Local/Android/Sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/windows-x86_64/bin` first on PATH.
  - Set `CC_wasm32_unknown_unknown=clang` and `AR_wasm32_unknown_unknown=llvm-ar`.
- **Core wasm tests:**
  - `wasm-pack test --headless --chrome crates/prio-core --no-default-features --features web,test-support`;
  - `wasm-pack test --headless --chrome crates/prio-wasm`.
- **Web** (`apps/web`):
  - `npm run lint`, `npx tsc -b`, `npx vitest run`;
  - `npx playwright test` for all three browsers plus `visual` on Windows. The full run takes about 20 minutes, so run it in the background.
- **Screenshot baselines:**
  - The visual project uses a tight per-pixel threshold (0.01), so any intended UI change needs `npx playwright test --project=visual --update-snapshots=all`.
  - Review the changed images before committing.
- **Python output:** stdout is cp1252; write UTF-8 files directly instead of printing non-ASCII.
