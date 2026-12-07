# Handoff: Prio after phase 3 (start of phase 4: push, API import, public profile)

Written 2026-12-04, at the end of phase 3, and updated 2026-12-07, after phase 3 was merged, deployed and checked on the owner's phone. This is the reference for all of phase 4. **The next session's concrete work list is [`handoff-next.md`](handoff-next.md): start there.**

## What Prio is
Unchanged from `handoff-phase3.md`: Prio replaces Google Tasks as the owner's daily task app, a faithful clone of its look, feel and behaviour, on TaskChampion, with end-to-end encrypted self-hosted sync. Goals from the owner: self-host first; later an agent API/CLI; later a hosted service at about $1 a month. Phase 3 delivered the Android app. Phase 4 is v1 spec §12 step 4 (deploy, push and cut-over), minus what phase 3 already deployed.

## Where the work stands
- **Phase 3 is merged into `main`**, through PRs #14, #15 and #16. `main` is at `b26b2d6`, or later.
- **Deployed** on 2026-12-07, tailnet-only, at https://prio.rooday.com:
  - `prio-web` serves the web app;
  - `prio-sync` runs `taskchampion-sync-server` 0.7.1 at `/sync`, behind Traefik on `intimidator`;
  - the compose file is `intimidator/prio.yaml` in the owner's `docker-compose` repo (ROODAY/docker-compose#97, merged);
  - the README's "Deployment (owner's server)" section records it.
- **Live devices on the owner's real account:**
  - the web app in the owner's Chrome;
  - the owner's Pixel 10a, with the signed release APK, joined by QR;
  - the CLI on the dev machine (data dir `%APPDATA%\prio-cli`).

  The sync key is in the owner's password manager. Never ask for it, and never type it into a page or field.
- **The account is empty.** The owner's Google Tasks data hasn't been imported yet. That's the cut-over, item 1 of `handoff-next.md`.
- **CI is turned off** (`gh workflow disable CI`) while the org's Actions minutes are out. Run the checks locally before merging (README → Development). The iOS job is manual-only, and **iOS work is deferred until the owner says otherwise**.
- Signed APKs are built locally:
  - the keystore is `%USERPROFILE%\.prio
elease.jks`;
  - `apps/mobile/android/key.properties` lives in the worktree and is git-ignored;
  - the owner has both backed up.

## Authority documents (read in this order)
1. `docs/superpowers/specs/2026-12-03-prio-v1-design.md`: §8.1 (pairing), §8.2 (wake-up push), §8.3 (deployment), §8.4 (distribution), §7.3 (import), §12 (build order). Binding.
2. `docs/superpowers/specs/2026-12-04-phase3-android-design.md`: what phase 3 did and, in its non-goals, what it left for phase 4. §6 is the deployment that exists.
3. `docs/superpowers/specs/2026-12-03-phase2-web-design.md` and `2026-12-04-local-only-design.md`: amend v1; bind every client.
4. `docs/superpowers/phase2-differences.md` and `docs/superpowers/phase3-differences.md`: deliberate differences from Google on web and phone.
5. `docs/superpowers/plans/2026-12-03-phase1-followups.md`: all deferred findings; "Deferred in phase 3" is new.
6. `docs/superpowers/plans/2026-12-04-phase3-android.md`: the plan format model; Task 14 is the deployment record.
7. `apps/mobile/README.md` (release builds and signing) and `deploy/web/README.md` (the image).

## What exists
- **`crates/prio-core`**: all business logic, unchanged in concept. Includes the Takeout import (`ImportGoogle`) and JSON export; reminder policy (`reminders::plan`, `prune_shown`, `reminder_key`); join/check_join; time-zone following.
- **`crates/prio-cli`** (`prio`): dev CLI and the second device in sync tests. It has `key-generate`, `key-set`, `join`, `sync`, import and export.
- **`crates/prio-wasm`** and **`apps/web`**: the web app. Web gets no push: it syncs on focus and every 60 s while open.
- **`apps/mobile`**: Android app with local-only and synced modes, QR pairing, background reminders (WorkManager plus exact alarms) and background sync about every 15 minutes in synced mode. Release APK build and signing are documented in its README; CI builds the APK debug-signed.
- **`deploy/web`**: the web app image with the CSP response header, wasm MIME type and cache rules. The `/sync` route and `taskchampion-sync-server` run behind the owner's Traefik, not Caddy.
- **Not built yet:** prio-push, ntfy, FCM or UnifiedPush support in the app, the Google Tasks API import, any public deployment profile, the agent API.

## Phase-4 scope

Each section says what the v1 spec defines (with section numbers) and what is **Open**. Do not invent answers; ask the owner (see `superpowers:brainstorming`).

### 1. prio-push (v1 spec §8.2, §8.3, §12 item 13)
Defined (§8.2): a small Rust service in this repo, the only server code written. It sits between the front proxy and the sync server on the `/sync/` path as a pass-through proxy. When a request that adds a version succeeds, it pushes a content-free "sync now" to every device registered under that client id except the sender (identified by an `X-Prio-Device` header). Pushes are coalesced, at most one per device every few seconds. The registration endpoint takes `{client id, device id, transport, endpoint}`, must be presented a client id the sync server accepts, and stores registrations in its own SQLite database. §8.3: docker-compose runs it next to the sync server, ntfy and the front proxy. §12 item 13: implemented as a proxy on `/sync/`. §8.1: nothing should assume a single user per server.

Open:
- Adapting the spec's Caddy-in-front layout to the owner's real front end, Traefik on intimidator (phase 3's compose file routes `/sync` straight to the sync server): where prio-push slots in.
- The mechanics the spec leaves out: how it detects a successful "add version" request in `taskchampion-sync-server`'s HTTP API, and how it checks that a client id is accepted.
- Registration abuse limits and dropping dead endpoints.
- `X-Prio-Device` is not sent by the app or CLI yet; the Rust sync client may need to add it.

### 2. ntfy and UnifiedPush (v1 spec §8.2 "Transports on Android" and "Owner's setup", §8.3)
Defined: UnifiedPush, via a distributor app on the phone such as ntfy, is the owner's transport. The owner self-hosts ntfy in the same docker-compose; the alternative is the public ntfy.sh, which is safe because pushes carry no content. Because the self-hosted ntfy is behind Tailscale, wake-ups reach the phone only while Tailscale is connected; otherwise the WorkManager fallback (built in phase 3) applies. The app picks UnifiedPush when a distributor is installed and falls back to FCM otherwise.

Open:
- Topic naming and how a topic is registered with prio-push.
- The Flutter UnifiedPush integration: a push should run the same sync-then-replan path as the 15-minute worker in `apps/mobile/lib/src/background/`.
- Settings UI for the transport.

### 3. FCM (v1 spec §8.2, §8.4)
Defined: FCM is the fallback transport for users with Google services (§8.2). Known later issue (§8.2): FCM pushes must be sent with the Firebase credentials of whoever built the app, so self-hosters of an official build would need a project-run gateway like Matrix's Sygnal. Out of scope for v1; the owner builds their own app. iOS (APNs) comes after v1 (§8.2, §8.4).

Open:
- The Firebase project and its `google-services.json` (none exists; keep it out of the repo).
- Whether the owner wants FCM built now, since they use UnifiedPush.

### 4. Google Tasks API import (§7.3, §12 item 4)

**Superseded** by [`specs/2026-12-07-takeout-import-fixes-design.md`](specs/2026-12-07-takeout-import-fixes-design.md): the API import was dropped on 2026-12-07.
Defined: for the one-time cut-over. The owner creates an OAuth client once, and the **CLI runs the import**. It preserves subtasks (`parent`) and order (`position`), which the Takeout file does not carry (Takeout has no subtask links, manual order or repeat rules). Import lives in prio-core so every client uses the same code. It is idempotent: each Prio uuid is a UUIDv5 of the Google task id, so re-running, or running it after a Takeout import, updates tasks in place without duplicates. Takeout import exists (core, CLI, web, phone).

Open:
- Repeat rules: the Tasks API exposes no recurrence, so repeating tasks import as one-offs unless the owner's data says otherwise. Whether the owner wants a manual fix-up list, is not decided.
- How the API's deadline/date fields map onto `scheduled` and `prio.deadline` (phase-2 spec §5; the spec says to check against a fresh Takeout of the test account). Use the test Google account only, never the owner's main account, until the owner chooses the cut-over time.
- OAuth flow type for a CLI (loopback redirect or device flow) and where the refresh token is stored.
- Whether the first import of the owner's real data happens before or after phase 4's deploy (phase 3's Task 14 step 6 leaves a Takeout import on the web to the owner's choice).

### 5. The public profile (v1 spec §8.3, §8.1)
Defined: the `deploy/` directory holds the docker-compose files (§8.3), with a Tailscale profile for the owner and a "public profile (later)": Caddy with a domain and Let's Encrypt. The server runs with `--allow-client-id` set to the owner's client id(s). §8.1: later, for the hosted service, password-derived key wrapping and real login sit on top of the v1 key. The web image already sends the CSP header; the public profile must keep it.

Open:
- Whether "public" means the owner's server on a public domain, or the hosted multi-user service (the $1/month goal), or both.
- Account creation, client-id allow-listing at scale, abuse limits, backups and pricing for a hosted service: undefined.
- Phase 3 put the compose file in the owner's separate `docker-compose` repo (intimidator already runs Traefik), not in `deploy/`; whether to bring it into `deploy/` as §8.3 says.
- SharedWorker version skew after a web deploy (followups doc).

### 6. Later (v1 §12 item 5), not phase 4 unless the owner says
Agent CLI/API, Taskwarrior power features (tags, filters, views, dependencies), hosted multi-user service.

## Phase-3 leftovers (status 2026-12-07)
- **Done:** the deployment (Task 14), the signed APK, the end-to-end check on the Pixel, and the unsigned commits (re-signed and merged).
  - The end-to-end check covered: sync both ways between web, phone and CLI; a timed reminder firing; Mark completed from the notification; offline then back online; QR pairing with the camera.
- **Pixel perf run, done.** Opening a list passes. `scroll_smooth` misses its 5% jank budget by a little. Numbers are in the follow-ups list; the fix is in `handoff-next.md`.
- **Not yet checked on a real device:**
  - importing a Takeout file through the system picker;
  - creating a key against a server from the app's own screen.

## Emulator caveats
- AVD `Medium_Phone_API_36.0`, `emulator/emulator.exe -avd Medium_Phone_API_36.0`. The host is `10.0.2.2` from inside it. Watch for ANR/CPU hangs: if it hangs, force-stop or reboot rather than wait.
- **After an emulator reboot the storage-threshold setting resets**, and low-storage checks can block installs or tests until it is set again. Re-apply both after every reboot, before running `tool/e2e.sh`:
  - `adb shell settings put global sys_storage_threshold_percentage 1`
  - `adb shell settings put global sys_storage_threshold_max_bytes 104857600`
- Google Tasks is observable on the emulator via the Play Store app, signed in with the throwaway test account only.
- Goldens are Windows-only. Docker isn't on the Windows PATH: use it through WSL (`wsl -e docker ...`). That's how the first `prio-web` image was built and pushed while CI is off.

## How to run everything
- Rust: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; sync tests need `PRIO_SYNC_URL`.
- Web: see the root README. Mobile: the root README's "Mobile app (Android)" section and `apps/mobile/README.md`; `flutter analyze` and `flutter test --exclude-tags golden` from `apps/mobile`.

## Deferred items
All in `docs/superpowers/plans/2026-12-03-phase1-followups.md`; "Deferred in phase 3" is grouped by area (Rust bridge, mobile UI, reminders and background, sync, performance, web image and CI, docs and tests). Deliberate differences from Google: `phase3-differences.md`.

## Standing rules (from the owner)
- **Subagents** are dispatched with `model: "sonnet"`; the driving session stays on Opus. Give them self-contained briefs.
- **Commit signing.** If signing fails, retry once, then `git -c commit.gpgsign=false commit`; never `--no-verify`, never change git config, don't push unsigned commits; report base and list.
- **Privacy.** `Tasks.json` in the primary checkout is the owner's real Takeout: gitignored, never commit it or anything derived. Synthetic fixtures only. Never use the owner's main Google account; the test account only.
- **Process.** Internals lean Taskwarrior and the UX follows Google Tasks exactly. Pushing and merging are the owner's call.
