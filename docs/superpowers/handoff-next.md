# Handoff: next session (Google Tasks API import, instant sync, polish, releases)

Written 2026-12-07 for the next agent, who starts with a clean context. This document covers what to do next, in order. [`handoff-phase4.md`](handoff-phase4.md) is the full phase-4 reference, with the authority documents, what exists and the open questions per area. Read this first, then that, then the spec sections each item names.

## State of the world (2026-12-07)

- **Phases 1–3 are merged into `main` and deployed.** The web app runs at https://prio.rooday.com and the sync server at `/sync`. It's tailnet-only, behind Traefik on the owner's server `intimidator`.
  - The owner's real account has three devices: the owner's Chrome, their Pixel 10a (signed release APK) and the CLI on this machine (`%APPDATA%\prio-cli`).
  - The account holds no tasks yet.
  - The sync key is in the owner's password manager. **Never ask for it, print it, or type it into a page or field.** Only the owner pastes it, or scans it as a QR code.
- **The repo is `ROODAY/prio`, public, AGPL-3.0-only, with a CLA** (`CLA.md`, `CONTRIBUTING.md`). It moved from the private `Prio-App/prio` on 2026-12-07, with its history rewritten: personal details were scrubbed and commit emails set to GitHub noreply addresses. `Prio-App/prio` is archived and private, the old PRs and branches are kept there. Never commit personal details: real paths, device serials, account names, IPs.
- **CI is on again:** public repos get free Actions minutes on standard runners. The `ios` job stays manual-only (iOS is deferred). Still run the relevant checks locally before opening a PR; the emulator job is slow (up to about 2.5 h) and has not been green on GitHub yet. Its memory fix is unverified, so watch the first run. The local checks:
  - Rust: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Sync tests also need `PRIO_SYNC_URL`.
  - Web: `npm run lint`, `npm run typecheck`, `npm test` and, for UI changes, `npm run e2e` (root README → "Web app").
  - Mobile:
    - `flutter analyze` and `flutter test --exclude-tags golden` from `apps/mobile`;
    - `flutter test --tags golden` for UI changes (Windows only);
    - for app-behaviour changes, the emulator suite: `flutter test integration_test`, then the `tool/e2e.sh` scenarios. See the root README → "Mobile app".
  - Run the emulator suite with a hang watcher: fail fast on ANRs.
  - **Also test release builds on the phone** (see "Release-only bugs" below).
- **iOS is deferred** until the owner says otherwise: no iOS builds, tests or fixes.
- **Merging:** the owner has been approving merges one PR at a time in chat. Open a PR, say what was verified locally, and merge only when the owner says to. Commits must be signed (the user's global instructions cover a locked 1Password).

### Tools on this machine
- **Docker** runs only inside WSL: `wsl -e docker ...`. The `prio-web` image is published from there while CI is off (README → Deployment).
- **The owner's Pixel** is reachable over `adb` when plugged in (serial `<adb-serial>`, Android 17). The phone has a second profile (user 11) that `adb` can't access, so pass `--user 0` to `adb install` and `pm` commands.
- **Emulator:** `Medium_Phone_API_36.0` (see the caveats in `handoff-phase4.md`).
- **Cloudflare CLI:** `cf`, for the `rooday.com` zone. Confirm any DNS change with the owner first.
- **Keystore:** `C:\Users\<you>\.prio\release.jks`. The signing config is the worktree's git-ignored `apps/mobile/android/key.properties`. If that file is missing (a new worktree), ask the owner to recreate it from their password manager.

## 1. Google Tasks API import (the cut-over)

**Why first:** the owner switches off Google Tasks only once their real data is in Prio. The Takeout import already exists in core, CLI, web and phone, but Takeout carries no subtasks, manual order or repeat rules.

**Defined** (v1 spec §7.3; `handoff-phase4.md` §4):
- The import lives in `prio-core`, next to the Takeout importer in `crates/prio-core/src/import_google.rs`. The CLI runs it.
- It keeps `parent` (subtasks) and `position` (order).
- It's idempotent. Each task's uuid is `Uuid::new_v5(PRIO_NAMESPACE, "google:{id}")` and each list's is `"google-list:{id}"`, as the Takeout import already does. Re-runs, and a run after a Takeout import, update in place.
- Repeat rules can't be imported; the owner re-creates them by hand.

**Ask the owner before building** (use `superpowers:brainstorming`; these change what gets built):
- **OAuth:** which flow for a CLI (loopback redirect or device code), and where the refresh token lives. The owner creates the Google Cloud OAuth client; never commit its secret. A read-only scope (`tasks.readonly`) is enough.
- **Repeats:** whether to print a "re-create these repeats" list, since the API has no recurrence field.
- **Cut-over:** when to run it on the real account, which is the owner's call. Until then, use **only the throwaway test Google account** (see the memory note on the test account; never the owner's main account).

**Verify before relying on it:**
- **Idempotency between Takeout and API:** check against the test account that Takeout task ids equal API task ids. If they differ, "API after Takeout" would duplicate tasks.
- **Date fields:** check how the API's `due` maps onto `scheduled` and `prio.deadline` (phase-2 spec §5). Compare with a fresh Takeout of the test account.

**Done means:**
- an import of the test account matches Google: lists, order, subtasks, starred, completed and dates;
- a re-run changes nothing;
- the web and phone show the result after a sync.

## 2. Instant sync (push)

**Why:** today the phone syncs when the app opens and about every 15 minutes in the background (WorkManager), and the web syncs every 60 s while open. A reminder set on the web can reach the phone up to 15 minutes late.

**Defined** (v1 spec §8.2, §8.3, §12 item 13; `handoff-phase4.md` §1–2):
- **prio-push**, a small Rust service in this repo, sits on `/sync/` as a pass-through proxy in front of `taskchampion-sync-server`.
  - After a successful "add version" request, it sends a content-free "sync now" to every other device registered under that client id.
  - The sender is identified by an `X-Prio-Device` header.
  - It coalesces pushes to at most one per device every few seconds.
  - Registrations are kept in its own SQLite database.
- **Transport:** UnifiedPush through **ntfy**, self-hosted in the same compose file. The public ntfy.sh is also safe, because pushes carry no content. FCM is not needed for the owner (`handoff-phase4.md` §3), so skip it unless the owner asks.
- **On the phone,** a push runs the same sync-then-replan path as the 15-minute worker (`apps/mobile/lib/src/background/`).

**Fits the real deployment like this:** today the Traefik router `prio-sync` (`Host(prio.rooday.com) && PathPrefix(/sync)`, with prefix stripped, priority 200) points at the sync server. prio-push takes over that router and forwards to `prio-sync`. ntfy needs its own route and tailnet name. These are compose changes in the owner's `docker-compose` repo: a PR the owner merges, plus `.env` values the owner sets. Remember the 05:00 auto-deploy fails the whole host if a required variable is unset (`intimidator/systemd/README.md` there).

**Open (ask or decide with the owner):**
- How prio-push detects a successful add-version request in the sync server's HTTP API.
- How it confirms a client id is allowed.
- Topic naming and registration.
- Dropping dead endpoints, and abuse limits.
- Adding `X-Prio-Device` to the Rust sync client (TaskChampion's HTTP client may need a wrapper).
- The Settings UI for the transport.

Wake-ups reach the phone only while Tailscale is connected; the 15-minute worker stays as the fallback.

**Done means:** an edit on the web or CLI shows up on the phone within seconds while the app is in the background, and a reminder set on the web fires on the phone on time.

## 3. Scroll smoothness and polish bugs

**Scroll smoothness, the one perf miss.**
- On the Pixel (120 Hz, profile build), `scroll_smooth` had 30, 37 and 39 of about 560 frames over 16 ms (5.4–6.9%), against a 5% budget.
- Average build was 3.5–3.8 ms and raster 2.2–2.5 ms, with the worst build at 18–28 ms. So it's occasional spikes, most likely rows built mid-scroll.
- Profile with DevTools on the phone before changing anything. The lazy list must keep drag-to-reorder and indent (`reorderable_tasks.dart` and its lazy-list rulings in the follow-ups list).
- To re-measure:

  ```
  flutter drive --profile --driver=test_driver/integration_test.dart --target=integration_test/perf_test.dart -d <serial> --dart-define=PRIO_KEY=unused --dart-define=SYNC_URL=http://127.0.0.1:1 --dart-define=PRIO_PERF=true --dart-define=PRIO_EMULATOR=false --dart-define=PRIO_PERF_ONLY=scroll
  ```
- **Warning:** a profile build on the owner's phone replaces the signed release app and clears its data. Afterwards, reinstall the release APK; the owner joins again by scanning the web Settings QR. Tell the owner before you start.

**Release-only bugs.** The emulator suite runs debug builds, which missed a release-only failure: the resource shrinker removed the notification icon (fixed in #15). Before a release, install the signed release APK on the Pixel and check that a timed reminder fires and that Mark completed works. Consider adding that to `tool/e2e.sh` as a release-build scenario.

**Bugs and rough edges seen during the 2026-12-07 testing:**
- The tab label says "1 active tasks", with the wrong plural (`home_screen.dart`).
- Offline, the status line reads "Offline · synced just now". "Last synced …" would read better.
- `prio sync` printed "synced (no changes)" right after pushing a local add. It reports only incoming changes; make it say when local changes were sent (`crates/prio-cli`).
- `tool/e2e.sh` on a real phone:
  - `pm clear` and `pm list` fail when a second profile exists (use `--user 0`);
  - the perf scenario uninstalls a release install.
- Right after a cold emulator boot, one `flutter test integration_test` run had 1 failure that two re-runs didn't reproduce. It's unidentified, because only the log's tail was kept. Keep full logs next time.
- **Still unchecked on a real device:** importing a Takeout file through the system file picker, and "Create new key" against a server from the app's own screen.

**Older polish items worth doing in the same pass** (details in `plans/2026-12-03-phase1-followups.md` → "Deferred in phase 3"):
- reminders re-fired by the system at boot miss the "Late:" prefix;
- the date dialog's time row overflows at 2× text;
- the calendar rows clip at large text;
- the `mounted` checks missing after awaits;
- notifications older than 48 h aren't cleaned up.

Leave the rest of that list unless the owner asks.

## 4. Releases (version bump and publishing)

- **Version bump:** already in `apps/mobile/README.md` → "Each release". Bump `version` in `pubspec.yaml`; the number after `+` is the Android versionCode and must increase. Every build so far is `0.3.0+1`, so the first published release must be at least `+2`.
- **To add to that README:** how to publish.
  - Build with `flutter build apk --release --split-per-abi`; `app-arm64-v8a-release.apk` is the Pixel's.
  - Publish it as a GitHub release on this repo, `ROODAY/prio`, which is public. Old org releases are in the archived `Prio-App/releases`.

    ```
    gh release upload v<version> -R ROODAY/prio <apk>   # or gh release create v<version> ... if the release doesn't exist yet --title "Prio Android <version>" --notes "..."
    ```
  - No Actions minutes are needed. The owner can then install from the release page, or have Obtainium track it.
  - Publishing is an outward step: confirm with the owner first.
- **Release tags drive everything** (README → Deployment → Releases): bump `pubspec.yaml`, merge, then tag `vX.Y.Z` and push the tag to `public`. CI publishes `ghcr.io/rooday/prio-web:X.Y.Z`; attach the APK to that tag's GitHub release; Renovate in the owner's `docker-compose` repo then proposes the image bump. `v0.3.0` is the first release tag.

## Standing rules

Same as `handoff-phase4.md` → "Standing rules", plus:
- iOS is deferred.
- Don't trigger CI.
- Never handle the sync key.
- Keep the owner's real Google data out of the repo. The primary checkout `C:\Users\<you>\Code\Prio-Client` (with the real `Tasks.json`) is never touched.
- Work in the worktree `C:\Users\<you>\Code\worktrees\prio-main`, branching from `main`.
