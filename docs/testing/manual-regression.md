# Manual regression pass

The automated suites (`cargo test --workspace`, web `npm test` and `npm run e2e`, `flutter test`, `tool/e2e.sh`) catch most breakage. This pass covers what they can't: how the real apps look and feel, and one walk through every main flow on each client. Run it before merging any change that touches core, sync, the server, or a client's UI. Plans name it in their wrap-up task.

Record each run in the PR description, using the table at the end.

## Rules

- **Never touch real data.** Use a local server, throwaway keys and accounts, temporary CLI data dirs (`--data <tmp>`) and the emulator. Never use the owner's server, CLI data dir, phone or Google account.
- **Fail fast.** If the emulator hangs or a page stops responding, force-stop or reboot instead of waiting, and write down what happened.
- **A failure counts even if it looks unrelated.** Before calling it pre-existing, check it against `main`.

## Setup

1. **Server.** Run it in WSL Docker. Keep `wsl -e sleep 3600` running in another terminal; otherwise the VM idles off and stops the container.
   ```sh
   wsl -e docker build -f deploy/server/Dockerfile -t prio-server:test .
   wsl -e docker run -d --name prio-regress -p 8080:8080 \
     -e ALLOW_ANY_CLIENT=true -e SIGNUP=open -e WEB_URL=http://localhost:5173 \
     -v prio-regress-data:/data prio-server:test
   curl -s http://localhost:8080/    # → "Prio server v…"
   ```
   To clean up afterwards: `wsl -e docker rm -f prio-regress && wsl -e docker volume rm prio-regress-data`.
   `ALLOW_ANY_CLIENT` is there because the web and Android apps sync over the plain route until plans 3 and 4 move them to accounts. Drop it from this page when they do.
2. **CLI.** Build with `cargo build -p prio-cli`, then use `alias prio="target/debug/prio --data $(mktemp -d)"` for each device you simulate.
3. **Web.** In `apps/web`, run `npm run wasm` (it needs the LLVM env from CONTRIBUTING), then `npm run dev`. Open `http://localhost:5173` in a new Chrome tab.
4. **Android.** Start the `Medium_Phone_API_36.0` emulator, then run `flutter run` in `apps/mobile`. The emulator reaches the host at `http://10.0.2.2:8080`.

## A. CLI (accounts)

| ID | Steps | Expected |
|---|---|---|
| A1 | Create a throwaway account. Until plan 3 adds the web signup page, use the account API: `curl -s -X POST http://localhost:8080/account/api/signup -H 'content-type: application/json' -d '{"email":"t1@example.test","password":"<long random>","device_name":"setup"}'`. Then run `prio login --server http://localhost:8080 --email t1@example.test`, give the same password, and press Enter at the key prompt. | The CLI shows 24 words once, then syncs. `prio account` shows the email and this device. |
| A2 | `prio add "CLI one"`, `prio sync`. Then sign in on a second dir (`prio login`) with the same email and the words from A1. | The second dir shows "CLI one". |
| A3 | At the key prompt, enter one changed word, then a valid key of the wrong account. | The changed word gives "these words have a typo: the checksum doesn't match". The wrong key gives "This key doesn't unlock this account's tasks." In both cases no session or key file is saved. |
| A4 | `prio pair` on device 1, then `prio join '<code>'` on a fresh dir. | The code is shown once. The new dir syncs and shows the tasks. |
| A5 | Make an edit offline on device 2. On device 1, run `prio key rotate`. Then run `prio sync` on device 2, followed by `prio login` with the new words. | Device 2 is told it is signed out, then that the key was replaced. The offline edit survives ("1 change from this device was added after the key change."). |
| A6 | `prio devices`, then `prio devices revoke <device 2>`. | Device 2's next sync says "Signed out." |
| A7 | `prio logout`, then `prio show`. | Tasks are still shown locally. Sync asks you to sign in. |
| A8 | `prio taskwarrior on`, then `prio taskwarrior off`. | Both succeed. With the switch off, the plain-route web or Android device is refused. |

## B. Web (Chrome)

| ID | Steps | Expected |
|---|---|---|
| B1 | First load. Create a new key with server `http://localhost:8080`. | Onboarding finishes. "My Tasks" is empty. Sync shows OK. |
| B2 | Add three tasks with Enter. Edit a title and its details inline. Add a date and time. Star one. | Each change shows at once and survives a reload. |
| B3 | Indent with Tab to make a subtask, outdent with Shift-Tab. Drag to reorder. | Order and nesting match what you did, and survive a reload. |
| B4 | Complete a task, then undo it from the snackbar. Delete a task, then undo it. | Both undos restore the task exactly. |
| B5 | Create a repeating task (every week, Mon and Wed). Complete it. | The next instance appears on the right date. |
| B6 | Create a list, rename it, move a task into it, then delete the list (confirm). | The list and its tasks are gone. "My Tasks" is untouched. |
| B7 | Check the Starred view, the All tasks board, the list sort modes (My order, Date, Starred recently, Deadline, Title), and the Completed section with "Delete all completed tasks". | Each works as named. |
| B8 | Sync with the CLI. Run `prio key-set` with the web key and `prio server http://localhost:8080`, add in the CLI and sync, then edit on the web. | Changes flow both ways within one sync. |
| B9 | Settings: switch theme light, dark and system; change the reminder default time; export; import a Google Takeout file (a test file, never a real export). | Each works. The export is valid JSON. |
| B10 | Look at the branding: the browser tab favicon, and the top-bar mark in light and dark themes. | It's the Prio mark: accent top row, faded lower rows, crisp at tab size. |
| B11 | Watch the console for the whole pass (`read_console_messages`). | No errors, and no warnings beyond known ones. |

## C. Android (emulator)

| ID | Steps | Expected |
|---|---|---|
| C1 | Look at the launcher icon. Long-press for the themed icon with Material You themed icons on, if available. | The new Prio icon, unclipped. The themed version is the plain mark. |
| C2 | First run. Create a new key with server `http://10.0.2.2:8080`. | Onboarding finishes. Sync shows OK. |
| C3 | Use the add button's bottom sheet: title, details, date and star. | The task appears at the top of the list. |
| C4 | Swipe to complete, then undo. Drag to reorder. Drag right or left to make or unmake a subtask. | Each works and survives an app restart. |
| C5 | Open the task detail screen. Edit every field, including repeat and move to another list. | All changes persist. |
| C6 | Set a timed task 2 minutes ahead and wait. | The notification shows with the new small icon (the white mark). Tapping it opens the task. |
| C7 | Join the CLI's or the web's key (the same server), then edit on both sides. | Changes flow both ways. |
| C8 | Turn on dark mode, and dynamic colour if supported. | No unreadable text or broken surfaces. |
| C9 | Throughout the pass, watch for ANRs, jank, or CPU stuck high (`adb shell top -n 1`). | None. |

## D. Cross-client

| ID | Steps | Expected |
|---|---|---|
| D1 | Put the web, Android and CLI on one key. Complete a repeating task offline on two of them, then sync both. | Exactly one successor exists. |
| D2 | Rename a list on one client while adding a task to it offline on another. | Both changes survive. |

## Record

Copy this into the PR:

```
Manual regression (docs/testing/manual-regression.md), <date>, <commit>
Server: prio-server <version> in WSL Docker
A1-A8: pass | fail (<id>: <what happened>)
B1-B11: …
C1-C9: …
D1-D2: …
Skipped: <id> (<why>)
```
