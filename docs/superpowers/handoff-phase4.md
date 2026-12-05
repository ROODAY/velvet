# Handoff: Prio after phase 3 (start of phase 4: push, API import, public profile)

Written 2026-12-04, at the end of phase 3, for the next agent, who starts with a clean context. Read this first, then the specs it points to.

## What Prio is
Unchanged from `handoff-phase3.md`: Prio replaces Google Tasks as the owner's daily task app, a faithful clone of its look, feel and behaviour, on TaskChampion, with end-to-end encrypted self-hosted sync. Goals from the owner: self-host first; later an agent API/CLI; later a hosted service at about $1 a month. Phase 3 delivered the Android app. Phase 4 is v1 spec §12 step 4 (deploy, push and cut-over), minus what phase 3 already deployed.

## Where the work stands
- Phase 3 is on branch `phase3/android` (worktree `C:\Users\<you>\Code\worktrees\prio-main`), **not merged or pushed**. Several of its commits are **unsigned** (1Password was locked); the re-sign base and the commit list are in the phase-3 final report. Re-sign with `git rebase --exec 'git commit --amend --no-edit -S' <base-sha>`, then push. Pushing and merging are the owner's call.
- The primary checkout `C:\Users\<you>\Code\Prio-Client` sits on an old Kotlin branch with local changes. Leave it alone.
- Phase 3 built `apps/mobile` (Flutter, flutter_rust_bridge 2.13.0, Rust bridge crate in `apps/mobile/rust`), the web image (`deploy/web/`, published to `ghcr.io/prio-app/prio-web` by CI) and a compose file for the owner's server `intimidator` (in the owner's separate `docker-compose` repo; local branch `prio`, owner pushes it).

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

Where the docs do not define something it is listed as **Open**. Do not invent answers; ask the owner (see `superpowers:brainstorming`).

### 1. prio-push (v1 spec §8.2, §8.3, §12 item 13)
Defined: a small Rust service in this repo, the only server code written. It is a pass-through proxy on `/sync/` between the front proxy and `taskchampion-sync-server`. When a request that adds a version succeeds, it pushes a content-free "sync now" to every device registered under that client id except the sender (identified by an `X-Prio-Device` header). Pushes are coalesced, at most one per device every few seconds. A registration endpoint takes `{client id, device id, transport, endpoint}`, requires a client id the sync server accepts, and stores registrations in its own SQLite database. Nothing in v1 should assume a single user per server.

Open:
- How prio-push recognises a "request that adds a version" (the sync server's HTTP API and the exact path/status) and how it validates a client id against the sync server (probe request, shared allow-list, or the `--allow-client-id` value). Needs a look at `taskchampion-sync-server`'s protocol.
- Where it sits given the owner's real front end is Traefik on intimidator, not Caddy (the spec was written for Caddy): a Traefik route to prio-push with the sync server behind it, or a different arrangement.
- Registration authentication beyond "presents an accepted client id", rate limits, and how stale endpoints are dropped (for example when ntfy or FCM reports them gone).
- Whether `X-Prio-Device` is sent by phase 3's client already (it is not: the app and CLI send no such header; the Rust sync client may need to add it).

### 2. ntfy and UnifiedPush (§8.2 "Owner's setup", §8.3)
Defined: the owner uses UnifiedPush through a distributor app on the phone such as ntfy. A self-hosted ntfy runs in the same compose project. Because ntfy sits behind Tailscale, wake-ups reach the phone only while Tailscale is connected; otherwise the WorkManager fallback (already built) applies. Alternative: point UnifiedPush at the public ntfy.sh, safe because pushes carry no content. The app picks UnifiedPush when a distributor is installed and falls back to FCM otherwise.

Open:
- Self-hosted ntfy on the tailnet or public ntfy.sh as the default for the owner (spec lists both).
- Topic naming and secrecy: how a topic is derived per device and registered with prio-push.
- The Flutter UnifiedPush integration (package choice, background isolate handling of a push, interplay with the existing worker in `apps/mobile/lib/src/background/`): a push should trigger the same sync-then-replan path the 15-minute worker uses.
- Settings UI for choosing a transport (Google Tasks has nothing like it; follow Material conventions and the phase-3 settings structure).

### 3. FCM (§8.2)
Defined: FCM for users with Google services, as the fallback transport. The known later issue: FCM pushes must be sent with the Firebase credentials of whoever built the app, so self-hosters of the official build would need a project-run push gateway (like Matrix's Sygnal). Out of scope for v1; the owner builds their own app.

Open:
- Whether phase 4 does FCM at all for the owner (they use UnifiedPush) or only prepares for it. Needs a Firebase project and `google-services.json` outside the repo; none exists.
- The gateway design for the hosted service (relates to the $1/month goal).
- iOS (APNs) is explicitly after v1 and after the Android cut-over; the owner has an Apple Developer Program account.

### 4. Google Tasks API import (§7.3, §12 item 4)
Defined: for the one-time cut-over. The owner creates an OAuth client once, and the **CLI runs the import**. It preserves subtasks (`parent`) and order (`position`), which the Takeout file does not carry (Takeout has no subtask links, manual order or repeat rules). Import lives in prio-core so every client uses the same code. It is idempotent: each Prio uuid is a UUIDv5 of the Google task id, so re-running, or running it after a Takeout import, updates tasks in place without duplicates. Takeout import exists (core, CLI, web, phone).

Open:
- Repeat rules: the Tasks API exposes no recurrence, so repeating tasks import as one-offs unless the owner's data says otherwise. Whether the owner wants a manual fix-up list, is not decided.
- How the API's deadline/date fields map onto `scheduled` and `prio.deadline` (phase-2 spec §5; the spec says to check against a fresh Takeout of the test account). Use the test Google account only, never the owner's main account, until the owner chooses the cut-over time.
- OAuth flow type for a CLI (loopback redirect or device flow) and where the refresh token is stored.
- Whether the first import of the owner's real data happens before or after phase 4's deploy (phase 3's Task 14 step 6 leaves a Takeout import on the web to the owner's choice).

### 5. The public profile (§8.3, v1 §1 later items)
Defined: "Caddy with a domain and Let's Encrypt", as a later profile next to the Tailscale one. The server runs with `--allow-client-id` set to the owner's client id(s) in the owner's profile. The web app already sends the CSP header; the public profile must keep it. Hosted multi-user service: password-derived key wrapping and real login sit on top of v1 (§8.1), nothing in v1 should assume one user per server.

Open:
- Whether the public profile means the owner's own server on a public domain, or the hosted multi-user service (the $1/month goal), or both. The docs treat it only as "Caddy with a domain and Let's Encrypt".
- Account creation, client-id allow-listing at scale, abuse limits, backups and pricing for a hosted service: all undefined.
- Whether the compose files move into this repo's `deploy/` (spec §8.3 says so) or stay in the owner's `docker-compose` repo (what phase 3 did, because intimidator already runs Traefik).
- SharedWorker version skew after a web deploy (open in the followups doc).

### 6. Later (v1 §12 item 5), not phase 4 unless the owner says
Agent CLI/API, Taskwarrior power features (tags, filters, views, dependencies), hosted multi-user service.

## Owner-gated phase-3 leftovers
Check each; some may be done by the time you read this.
- **Task 14 (deployment).** The compose file for `prio.rooday.com` is prepared on a local branch `prio` in the owner's `docker-compose` repo, unpushed. Owner steps: push and merge it, make the GHCR package `prio-web` public, generate the owner's client id (`prio key-generate`) and put `PRIO_CLIENT_ID` in intimidator's `.env`, create the DNS record, deploy with `bash ./intimidator/update-now.sh`, then the end-to-end check (phone joins by QR, edits both ways, a timed reminder fires on the phone, Tailscale off/on). The README's "Deployment (owner's server)" section is written after deploy; if it is absent, the deploy has not happened.
- **Signed APK.** Needs the owner's release keystore (default `%USERPROFILE%\.prio\release.jks`, `android/key.properties`; steps in `apps/mobile/README.md`). Until then builds are debug-signed and must not be distributed. Back the keystore up.
- **Pixel perf run.** `integration_test/perf_test.dart` asserts raster/jank bounds only on a physical device; the emulator's software renderer has a floor above them, so it only prints. Run it once on the owner's Pixel and tighten or adjust the bounds from the numbers.
- **Unsigned commits.** See above: re-sign, then push.
- **Not verified on the emulator:** QR scanning (camera), importing a Takeout through the system picker, and creating a key against a server through the UI. Verify these on the Pixel.

## Emulator caveats
- AVD `Medium_Phone_API_36.0`, `emulator/emulator.exe -avd Medium_Phone_API_36.0`. The host is `10.0.2.2` from inside it. Watch for ANR/CPU hangs: if it hangs, force-stop or reboot rather than wait.
- **After an emulator reboot the storage-threshold setting resets**, and low-storage checks can block installs or tests until it is set again. Re-apply the setting after every reboot before running `tool/e2e.sh`. (The exact command is not recorded in the repo; if it is not in the shell history, ask the owner.)
- Google Tasks is observable on the emulator via the Play Store app, signed in with the throwaway test account only.
- Goldens are Windows-only; docker is not installed on this machine (the web image is verified in CI).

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
