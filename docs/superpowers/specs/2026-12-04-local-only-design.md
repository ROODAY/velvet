# Local-only use and joining with existing data: design

Written 2026-12-04 with the owner. Item A of the deferred-items pass (`docs/superpowers/handoff-deferred-pass.md`). This document amends the v1 spec (`2026-12-03-prio-v1-design.md`), §8.1 and onboarding.

## 1. Intent

Prio must work fully on one device with **no sync server at all**. The typical case is someone who only uses their phone. Multi-device sync stays a core feature that the person can turn on later. When they do, any tasks already on the device must be handled the way they choose, never silently lost or duplicated.

## 2. Goals, non-goals, anti-goals

**Goals**
- A device can run "local only" from first launch: no key, no sync attempts, and no sync error or "no key" warning anywhere.
- Sync can be turned on later from Settings, with the same two choices as Welcome: create a new key, or join with an existing one.
- **Turning sync on with a new key** uploads this device's tasks. The server is empty, so there is no question to ask.
- **Joining a key whose server already has tasks, from a device that also has tasks**, asks the person to choose one of three options:
  1. **Merge**: keep both.
  2. **Keep this device's tasks**: the server, and so every other device on the next sync, ends up with only this device's tasks. The person sees a clear warning that this wipes the tasks on their other devices.
  3. **Keep the server's tasks**: this device's tasks are discarded, and the server's are downloaded.
- Turning sync off on a device ("Turn off sync on this device", the renamed "Forget key on this device") makes it local-only and keeps its tasks. It no longer returns to Welcome.
- All of the join and merge logic lives in the shared Rust core, so the phone (phase 3) gets identical behaviour.

**Non-goals**
- Several local-only devices being merged together in some smarter way. The owner judged this unlikely, and the three options cover it.
- Changing a device from one key to a different key in a single step. Turning sync off and then joining another key covers it.
- Server-side deletion of an account.

**Anti-goals** (failures even if it technically works)
- Any path that loses tasks without the person having picked an option that says so.
- "Keep the server's tasks" uploading deletions of this device's tasks. They were never on the server, and must not leave traces there.
- A merge that shows two lists with the same name, or that reshuffles the account's existing list order because one device joined.
- A local-only device that shows sync failures, retries in the background, or contacts any server.

## 3. How it works today (facts the design builds on)

- **Core and CLI:**
  - Both already work without a server. Sync runs only when called with a key.
  - `SyncKey::generate` contacts nothing.
  - `Store::sync` (`crates/prio-core/src/store/mod.rs`) runs `Replica::sync`, which rebases this device's unsynced operations onto the server's.
- **My Tasks** is the meta record at the fixed `META_UUID` (`keys.rs`). It holds My Tasks' name, order and sort. Every replica creates it in `ensure_meta`, so two replicas never produce two My Tasks (TaskChampion's transform drops a Create that meets a Create of the same uuid).
- **How the meta fields merge:** per property, by **operation timestamp** (`server/op.rs` `transform`: the later Update wins). It isn't rebase order.
  - Hazard: `ensure_meta` on a fresh device writes default values with fresh timestamps. A plain first sync can therefore overwrite the account's customised My Tasks name, order and sort for **every** device.
  - §5.3 avoids this by writing the server's meta values locally before the first real sync.
- **Synced history:**
  - After a sync, TaskChampion keeps only operations newer than its `base_version`.
  - Records that were synced to one account carry no pending operations. Syncing that replica against a *different* account would therefore never upload them, and its `base_version` belongs to the other account's version chain.
- **Lists:**
  - Lists are keyed by name. A task stores its list name, and `views::entries` collapses records whose names match (case-insensitive and trimmed).
  - Among duplicate list records, the **lowest uuid** supplies order and sort. So a merge already shows one "Work" list, but which device's order and sort win is arbitrary.
  - The test `sync_multi.rs::concurrent_same_list_name_collapses` covers the collapse.
- **Web:**
  - `App.tsx` `Gate` shows `Welcome` while `keyInfo` is null.
  - The worker (`apps/web/src/engine/core.ts`) keeps the key in IndexedDB (store key `syncKey`). Its sync scheduler reports `nokey` when there is no key, and the top bar shows `nokey` as a cloud-off icon.
  - `clearKey` deletes the key and sets `nokey`.
  - `generateKey` uses `${origin}/sync`.

## 4. Approaches considered

1. **Chosen: all of it in the shared core, checking the server with a throwaway copy.**
   - When joining, the core syncs the key into a temporary in-memory replica to see what the server holds, then applies the chosen option to the real replica.
   - It is always right.
   - Cost: the server's data downloads twice on join, which is fine at to-do-list sizes.
   - The phone gets the same behaviour.
2. **The same, but a cheaper server check: "has any version ever been uploaded?"**
   - Rejected: it gives the wrong answer for an account that has synced but holds no tasks (only the meta record, or only deleted tasks), and the person would then be asked about merging with nothing.
3. **Only in the web app (TypeScript), using the existing core operations.**
   - Rejected: the phone would need its own copy of the same tricky logic, which is exactly what this pass is trying to avoid.

## 5. Design

### 5.1 Device sync mode

Each device is in one of three states. This is device configuration, not synced data.

| State | Meaning | Web storage |
|---|---|---|
| `welcome` | First launch: nothing chosen yet | no `syncKey`, no `mode` |
| `local` | Local only | `mode = "local"`, no `syncKey` |
| `synced` | Has a key | `syncKey` present (`mode` ignored or cleared) |

- **Last account (my call):** the device also remembers `lastClientId`, the client id of the account its replica last synced with. It is not secret.
  - It is kept when sync is turned off.
  - It is set after each successful join or sync.
  - Existing installs with a key set it from their key on first start.
  - The core's join takes it as an input.

- **How existing installs read:** an existing install with a key reads as `synced`. An existing install with no key reads as `welcome`, which is today's behaviour.
- **Changing state:**
  - Welcome's "Use on this device only" sets `local`.
  - "Turn off sync on this device" deletes the key and sets `local`.
- **On the phone (phase 3):** the same three states, stored with the app's settings. The key itself stays in the secret store.

### 5.2 Core API (new)

The names are suggestions; the shapes are what matters.

- **`probe_remote(cfg: &SyncConfig) -> Result<RemoteSummary>`**
  - Syncs the key into a **bare** in-memory `Replica`: not `Store::open`, and no `ensure_meta`. A probe therefore never commits operations, so it never uploads anything, not even to an empty account.
  - It reports:
    - `has_data`;
    - the server's meta values (My Tasks name, order and sort), or none;
    - the server's record uuids;
    - the server's list entries (names, normalised, and orders), including names that exist only on tasks.
    - It may also report counts for the UI.
  - It must never touch the real replica.
  - It's a standalone function: it needs no `Store`.
- **`Store::has_local_data() -> bool`**: whether this replica holds any user data.
- **"Has data"** means at least one task or list record that isn't deleted. Completed tasks count. The meta record, and a meta-only replica, don't count.
- **`Store::join(cfg, mode: JoinMode) -> Result<SyncOutcome>`**, where `JoinMode` is `Merge | KeepLocal | KeepRemote`. Section 5.3 describes each mode.
- **Engine:** `Engine::join(...)` and `Engine::probe_remote(...)` expose these through the engine, the same way `Engine::sync` exposes `Store::sync`, so the index republishes.
- **WASM:** `prio-wasm` exposes both.
- **Errors:**
  - These use the existing sync error mapping (unreachable, rejected and so on).
  - A failure part-way must leave the device's tasks intact. If the merge or delete steps fail after a successful sync, the local data still holds the union, and nothing is lost.

### 5.3 The three join modes

**This device's own records** are the local task and list records whose uuids are **not** among the server's record uuids (from the probe), excluding `META_UUID`. Every rule below uses this definition, never "everything local". That makes the rules safe for a device turning sync back on with the same key, and for retrying a join that stopped part-way. "Has local data" in the dialog condition means "has own records with data".

**Same account: no question** (my call).
- If `lastClientId` equals the key's client id, this replica already belongs to the account. The join is a plain `sync`, which merges anything made while sync was off.
- A device that turns sync off and back on with the same key therefore never sees the dialog.

**Different account: start the history fresh first** (my call).
- If the replica has synced before with another account (`lastClientId` set and different), its records have no pending operations, and its `base_version` belongs to the other account's version chain.
- Before Merge or KeepLocal, the core must rebuild it into fresh storage, keeping every record's uuid and data as new unsynced operations, so that everything uploads.
- KeepRemote needs no rebuild: it discards the storage anyway.

**Meta before the first sync** (my call). In every mode except KeepLocal, when the server has meta values, write them into the local meta record **before** the first real sync. Their fresh timestamps then win, so no device ever receives this device's defaults. This covers Merge, and the plain sync when this device has no data.

**Merge**
1. Write the server's meta values locally, as described above.
2. **Fix-up, committed as one operation batch with no undo point, before the sync.** The aim is that the account's layout wins:
   - **Duplicate list records:** for each of this device's own list records whose normalised name (as in `views::norm_name`) matches a server list entry, including names that exist only on tasks, **hard-delete** this device's record (a TaskChampion `Delete`). Its tasks are already in the right list, because tasks are keyed by list name. Soft-deleted server list records don't count as matches.
   - **Lists only on this device:** they keep their records. Their order is reassigned to come after the server's last ordered list, keeping their relative order.
3. `sync`.
4. Tasks from both sides in a merged list keep their own order keys and may interleave. That's acceptable.

**Keep the server's tasks**
1. Discard this device's replica storage entirely, so that **no** operations from it are uploaded. Deleting each task would upload deletions; that is not allowed.
   - On the web: clear or recreate the TaskChampion IndexedDB stores.
   - On SQLite: replace the database file.
   - The builder picks the mechanism. It may need an engine-level "reset" that reopens storage.
2. Then `sync` from empty. `ensure_meta`'s default values must not beat the server's meta. Either skip `ensure_meta` until after this first sync, or write the server's meta values from the probe first.
3. Undo history from before the reset is gone, which is fine.

**Keep this device's tasks**
1. Rebuild into fresh storage if needed (different account, above).
2. **Hard-delete** (a TaskChampion `Delete`) every record in the probe's server uuid set except `META_UUID`, including ones that are already soft-deleted. Then write this device's meta values again, so that their timestamps are fresh. Commit all of this before the sync.
   - These deletes target uuids this replica doesn't hold yet. The builder must check that a `Delete` of an unknown uuid is recorded and uploaded, and still wins over the server's Create and Updates after the transform. If it doesn't, do it in two rounds instead: sync, then delete, then sync again. A retry is safe either way, because the server uuid set comes from the probe.
3. `sync`.
4. Hard deletes win over concurrent edits on other devices. That matches the option's warning.

The UI warns before this mode runs (§5.5).

**Server or device empty: no question.**
- If `probe_remote` says the server has no data, the join is a plain `sync`.
- If this device has no own records with data (for example a fresh install joining from Welcome), the join is a plain `sync`, with the server's meta written first. Nothing would be lost, so there is no question.
- So the three-way question appears **only when both sides have data**.

**Creating a new key** never probes: the client id is fresh, so the server is empty, and it's a plain `sync`.

### 5.4 Web app

- **`Gate`**
  - `welcome` → `Welcome`. `local` or `synced` → the board.
  - Today's `keyInfo === null → Welcome` check becomes mode-aware.
- **Welcome**
  - A third button, "Use on this device only". It sets `local` and opens the board.
  - "Create new key" and "Join with existing key" work as today, except that Join runs the join flow (§5.5) instead of just storing the key.
- **Worker**
  - New state `local` replaces `nokey` in `SyncState`. The builder may keep the old name in the wire type if renaming is noisy, but the UI must treat it as local-only.
  - In `local` the scheduler never syncs: no focus or interval syncs, no edit-triggered syncs, and no `sync` call reaches the network.
  - New ops: `setLocalOnly`, `probeRemote(key)` and `join(key, mode)`. `clearKey` now also sets `mode = "local"`.
- **Top bar:** in `local` there is no sync icon at all.
- **Settings**
  - **`local`:** a "Sync" section with "Turn on sync", leading to the same Create and Join choices as Welcome.
  - **`synced`:** shows the key as today, and the "Forget key on this device" button becomes "Turn off sync on this device". Its confirm text is "Tasks stay on this device and on the server. This device stops syncing until you turn sync on again with your key."
- **Request persistent storage:** `navigator.storage.persist()` is item C of the same pass. It matters more for local-only devices, whose only copy is in the browser. It's tracked in the plan, not here.

### 5.5 The join flow (Welcome Join and Settings "Turn on sync → Join")

1. **The person pastes the key.** It's validated as today, including the foreign-server warning.
2. **"Checking your key…"**
   - Calls `probeRemote`.
   - Errors are shown inline: unreachable, rejected key and so on.
3. **If both the server and this device have data,** a dialog: "This key already has tasks. What should happen to the tasks on this device?"
   - **Merge (default):** "Keep both. Lists with the same name are combined."
   - **Keep this device's tasks:** "Replace the tasks on the server with this device's. Your other devices will lose their tasks the next time they sync." Choosing it shows a second, destructive-styled confirmation.
   - **Keep the server's tasks:** "Remove this device's tasks and use the ones from the server."
   - **Cancel:** abandons the join. No key is stored and the mode is unchanged.
4. **Otherwise,** no dialog.
5. **Storing the key:**
   - The key is stored only after the join succeeds. If the join fails, the device stays in its previous mode with its tasks.
   - Exception (superseded): this section once said to store the key first for a `KeepRemote` that had wiped local storage. The web and the CLI store it only after success in every mode; a failed `KeepRemote` leaves an emptied replica and a retry converges.

### 5.6 CLI (my call; owner to check)

The CLI already works without a key.
- A new `prio join <key> [--merge | --keep-local | --keep-server]`:
  - It probes.
  - If both sides have data and no mode flag was given, it exits with an error naming the three flags.
  - Otherwise it runs the join and stores the key, like `key-set`.
- `key-set` and `sync` are unchanged. `sync` on a never-synced replica is effectively a merge without the fix-up, which is today's behaviour. The README says to use `join` for the first sync with existing data.

### 5.7 Docs to update

- **v1 spec §8.1:** devices can be local-only. "Create new" and "Join" happen at first launch or later from Settings. The three-way join choice. "Turn off sync" keeps tasks.
- **v1 spec onboarding (§6 or §8.1 wherever Welcome is described):** the third choice.
- **`docs/superpowers/handoff-phase3.md`:** the phone's onboarding and settings offer the same states and the join flow, using the core API.
- **`docs/superpowers/phase2-differences.md`**, if Google has no equivalent. Google is always signed-in, so local-only is a deliberate difference.

## 6. Tests required

**Core** (native; against the local sync server where marked, following `tests/sync_multi.rs`):
- `has_local_data` is false for a fresh or meta-only replica and for a replica with only deleted tasks. It is true with one task, one completed task, or one list.
- **`probe_remote`** (sync server):
  - It reports no data for a new key, data after another device uploads a task, and no data after that task is deleted and synced.
  - It never changes the real replica.
- **Turning on sync with a new key and existing local tasks** (sync server): a second device joining afterwards sees all of them, with the same ids, list order and My Tasks name.
- **Merge** (sync server):
  - Local "My Tasks" and "Work", plus "Home" only on this device; the server has "My Tasks" (renamed, say "Inbox") and "Work" in its own order.
  - After the merge, both devices show:
    - one "Work";
    - the server's My Tasks name and sort;
    - the server's list order, with "Home" after it;
    - every task from both sides, checked by id;
    - no duplicate lists.
  - It also holds after a third sync round, so nothing flips back.
- **Keep the server's tasks** (sync server):
  - This device ends up with exactly the server's task ids.
  - Another device that syncs afterwards sees no deletions or extra versions for this device's discarded uuids. They were never uploaded.
- **Keep this device's tasks** (sync server):
  - Afterwards the server holds exactly this device's task and list ids and meta values.
  - Another, already-synced device loses its tasks after its next sync.
- **Both sides empty** (or one side): no question is needed; the CLI `join` without a flag succeeds.
- **A failure part-way** (server unreachable during the join's sync): no local task is lost, and retrying the join gives the same end state.
- **Turning sync off and back on with the same key,** with a task created while off: no question, the task uploads, and nothing else changes.
- **Switching accounts:** a device synced with account X turns sync off and joins account Y (which has data) with Merge. Y then holds all of the device's tasks, including the ones it had synced to X.
- **A customised My Tasks name on the server survives** a fresh device's join, whatever the operation timestamps.
- **The probe uploads nothing:** a new account is still empty on the server after `probe_remote`.

**Web (vitest and Playwright):**
- "Use on this device only" leads to the board with no sync icon. A reload keeps it local. No network request goes to `/sync` while local; check this with Playwright request interception.
- Turning on sync from Settings with a new key uploads; a second browser context joining sees the tasks.
- Joining with data on both sides shows the three choices. Each choice gives the expected task set; Keep this device's also shows the extra confirmation. Cancel stores no key.
- "Turn off sync on this device" keeps the tasks, shows the board in local mode and removes the sync icon.
- The visual baselines are updated for any changed screens: Welcome, Settings and the top bar.

**CLI:** `join` without a flag errors when both sides have data, and each flag gives the expected result.

## 7. Calls made by the designer (owner should check)

- **Merge:** the server's list order and My Tasks settings win; lists only on this device go at the end; this device's duplicate list records are deleted. Approved in conversation.
- **"Forget key on this device"** is renamed "Turn off sync on this device", and leads to local-only. Approved in conversation.
- **The three-way question appears only when both sides have data.** If this device is empty, joining just syncs. If the server is empty, it just uploads.
- **Merge is the default** in the dialog. "Keep this device's tasks" needs a second confirmation.
- **The key is stored only after a successful join**, except once a `KeepRemote` has wiped local storage.
- **CLI:** a new `join` command with mode flags (§5.6). `sync` is unchanged.
- **"Has data"** counts completed tasks and lists, not deleted ones or the meta record.
- **This device's own records** are its records whose uuids aren't on the server. A device whose `lastClientId` matches the key just syncs, with no question. A device moving to a different account has its history rebuilt so that everything uploads.
- **The account's meta values** (from the probe) are written locally before the first sync, in every mode except "Keep this device's tasks".
- **The probe** uses a bare replica that never writes to the server. A mistyped key that decodes to an unused account looks like an empty account, so the join uploads to it. The empty board makes this visible on a fresh device, and the key format has no checksum.
- **Hard deletes:** duplicate list records in Merge and every server record in "Keep this device's tasks" are hard-deleted (TaskChampion `Delete`), not soft-deleted.

## 8. Left to the builder

- The exact names in the core, WASM, worker and RPC APIs.
- The storage-reset mechanism for `KeepRemote` on IndexedDB and SQLite, and whether it needs the engine to reopen.
- Whether `SyncState.status` is renamed from `nokey` to `local`.
- Copy wording beyond the strings given here.
