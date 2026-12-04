# Prio phase 3: Android app and first deployment, design

**Status:** awaiting owner approval · **Date:** 2026-12-04 · **Branch:** `phase3/android` (from `main`)

Builds on, and does not repeat: the v1 spec (`2026-12-03-prio-v1-design.md`), the phase-2 web design (`2026-12-03-phase2-web-design.md`, whose §5 and §6 bind the phone too), the local-only design (`2026-12-04-local-only-design.md`) and the phase-3 handoff (`docs/superpowers/handoff-phase3.md`, whose rulings and "what the phone must do" lists are requirements here). Where this document and the v1 spec disagree, this one wins.

## 1. Intent

The owner leaves Google Tasks once **phone and web both work and sync**. Phase 2 finished the web app. Phase 3 delivers the rest of that condition:

1. The **Android app**: a faithful clone of Google Tasks for Android on the shared Rust core, with real background reminders, background sync and pairing by QR.
2. A **signed release APK** the owner installs on their own phone.
3. A **first deployment** on the owner's always-on server *intimidator*: the sync server and the web app at `https://prio.rooday.com`, reachable over the owner's tailnet, so the phone and the web app really sync through it.

At the end of phase 3 the owner can use Prio daily on phone and web. Phase 4 then adds wake-up push (prio-push, ntfy, FCM), the Google Tasks API import and the public-profile deploy.

## 2. Goals, non-goals, anti-goals

**Goals**
- Google Tasks Android parity in look, feel and behaviour, checked against the real app on the emulator (§7).
- Everything in the handoff's "Rulings from phase 2" and "What the phone must do from the deferred pass".
- Reminders that fire with the app closed, after reboot, across time-zone changes, using the core's reminder policy.
- Background sync every ~15 min (WorkManager) while in synced mode.
- A signed release APK, installed directly (sideloaded).
- iOS builds and its tests pass in GitHub macOS CI (v1 spec §12). No iOS distribution.
- `prio.rooday.com` serving the web app and the sync server on intimidator, deployed from the owner's `docker-compose` repo.

**Non-goals (phase 3)**
- Google Play: no Play Console, app bundle, store listing or Play signing (owner has no developer account yet). Nothing here should block it later.
- Wake-up push, prio-push, ntfy, FCM, UnifiedPush (phase 4).
- The Google Tasks API import (phase 4). The Takeout import exists already.
- iOS distribution (TestFlight), home-screen widgets, tablet layouts, Wear OS.
- A public (internet-facing) deployment profile; Caddy.

**Anti-goals**
- Business rules re-implemented in Dart (dates, recurrence, ordering, reminder policy). Dart formats view-model values; it never computes them.
- Two engines opening the same replica at once (UI and background work).
- The sync key appearing in logs, crash output, screenshots in the repo or plain preferences.
- The phone and web disagreeing about the same data.
- It feeling like a generic Material to-do app rather than Google Tasks for Android.

## 3. Constraints and facts

- Flutter 3.38.6 is installed (`C:\Flutter\flutter`). flutter_rust_bridge **2.13.0, pinned exactly** on both the Rust and Dart side (spike lesson).
- Android minimum API 26; dynamic colour on Android 12+. The emulator is AVD `Medium_Phone_API_36.0`, now with Google Tasks installed and signed in as the throwaway test account **<test-account>** (never the owner's main account).
- `prio-core` native feature uses SQLite storage and HTTPS sync with webpki roots; the spike proved it builds and syncs on Android.
- The repo `Prio-App/prio` is private. Local `main` is ahead of `origin/main`; pushing is the owner's call.
- intimidator's compose (`C:\Users\<you>\Code\docker-compose\intimidator`) runs two Traefiks: `traefik` (public, ports 80/443, network `public`) and `traefik-ts` (inside the `tailscale` container's namespace, network `private`). Private services such as `actual` sit on `private` with `websecure` + `cloudflare` cert-resolver labels, and their `*.rooday.com` DNS A record points at intimidator's tailnet IP (`actual.rooday.com` → `<tailnet-ip>`), so only tailnet devices reach them. Every long-running container has a healthcheck and `autoheal=true`. Hosts fast-forward to `main` daily and `docker compose up -d`; Renovate proposes image updates (new images arrive as PRs).
- Cloudflare DNS for `rooday.com` is edited with a Cloudflare CLI available on this machine.

## 4. Approaches considered

### 4.1 The Dart ↔ Rust bridge (owner picked 1)

| | Approach | Trade-off |
|---|---|---|
| 1 | **Typed frb API**: frb generates Dart classes from the core's Rust types (commands, view models, errors, join modes, reminder plan) | Compile-time checking across the boundary, no hand-kept Dart models. The core's tri-state `TaskPatch` fields need an explicit bridge enum (Keep / Clear / Set), since Dart has no JSON "absent" |
| 2 | JSON commands, mirroring `prio-wasm` (`exec(json) -> json`) | Identical messages on web and phone, but Dart models hand-written or from a second generator, and drift shows at runtime |

**Chosen: 1.** It removes the hand-kept type layer, which is the anti-goal (rules and types drifting per platform).

### 4.2 Wiring the deployment (owner picked 1)

| | Approach | Trade-off |
|---|---|---|
| 1 | **One host, two routes**: `prio.rooday.com/` → web container, `prio.rooday.com/sync` → sync server (prefix stripped), both via Traefik | No CORS; the web CSP stays `connect-src 'self'`; the only shared piece is a Traefik rule |
| 2 | Separate hosts (`prio.` and `sync.`) | Needs a CORS middleware on the sync route and a wider CSP |

**Chosen: 1.** No Caddy: the owner's Traefik is the edge. The web app is a plain static-file container, the sync server the official image, each an independent service.

### 4.3 Getting the web image to intimidator (owner picked 1)
1. **CI publishes `ghcr.io/prio-app/prio-web`** from `main` as a public package; Renovate proposes new versions. **Chosen.**
2. intimidator builds from a checkout (needs repo access and a Rust + wasm + Node toolchain on the host). Rejected.

## 5. The Android app

### 5.1 Layout in the repo
- `apps/mobile`: the Flutter app (Android + iOS; no web/desktop targets).
- `apps/mobile/rust`: crate `prio-mobile`, the thin frb wrapper over `prio-core`. A Cargo workspace member, so `cargo fmt/clippy/test --workspace` covers it.
- Patterns (not code quality) are borrowed from the spike branch `spike/stack` (`apps/mobile`, `rust_builder`, `.github/workflows/spike-ios.yml`).

### 5.2 The bridge (`prio-mobile`)
- **Surface:** the same capability set as `prio-wasm` (§7.2 of the phase-2 design, plus the deferred-pass calls), typed:
  open, `set_tz`, `exec(Command)`, views (`lists`, `list_view`, `starred`, `task`, `reminders`), `revision` and a change-event stream, `sync(key)`, `check_join(key, last_client_id)`, `join(key, last_client_id, mode)`, key generate / check / `key_client_id`, `check_repeat`, `plan_reminders`, `prune_shown`, `reminder_key`. `all_tasks` is included only if the mobile UI needs it.
- **Types:** core types are exposed with frb mirroring where possible. Where a core type doesn't map cleanly (the tri-state `TaskPatch` fields, `Tz`, timestamps), the bridge defines its own type and converts. Errors arrive in Dart as one exception type carrying the core's error kind (`sync_unreachable`, `auth_rejected`, `corrupt`, `invalid_input`, …) and a message.
- **One engine per process.** The bridge holds the engine in a process-wide singleton; `open` is idempotent and returns the existing engine. The UI isolate and any background isolate (WorkManager, notification actions) therefore share one engine and its command queue. Background work run while the app's process is alive uses the live engine; run in a fresh process, it opens it. **All of the app's components run in its one default process**: WorkManager workers, notification-action and boot receivers start (or reuse) that process, and no component may declare its own `android:process`. So there is never a second process with a second engine on the same SQLite file. A test checks the manifest has no `android:process`.
- Phones pass `avoid_snapshots = true` (v1 spec §7.4). Storage: SQLite in the app's private files directory.
- **Joins are exclusive** (handoff): while `join` runs, the app makes no other engine calls; the Dart layer holds back syncs and refuses key changes until it returns.

### 5.3 App state and settings
- Device settings (not synced) in plain app preferences: `mode` (`welcome` | `local` | `synced`), `lastClientId`, date-only reminder time (default 9:00, or off), theme (system / light / dark), the reminder `shown` map.
- The `prio1:` key in flutter_secure_storage (Android Keystore). Never logged; shown only on explicit request with the "save this in a password manager" warning.
- Existing-key installs get `lastClientId` from `key_client_id` (handoff).
- State management is thin: view models come from the core and are re-fetched on each change event (builder's choice of package).

### 5.4 Screens (Google Tasks for Android layout)
The exact look and behaviour follow the real Google Tasks app as observed on the emulator (§7); the v1 spec's "Mobile UI" list is the minimum:
- Starred tab plus one tab per list, with "+ New list"; list order is the synced order (`MoveList`).
- An add button opening a bottom sheet (title, details, date, star).
- **No swipe to complete** (amends the v1 spec's mobile list, after observing Google, 2026-12-04): the list pages are a horizontal pager, so a sideways swipe switches tabs, as in Google Tasks for Android. Completing is by the circle. Long-press drags a row to reorder; drag right/left to indent/outdent. Drag only in "My order"; other sorts are not draggable (ruling 6).
- **Reorder lists:** long-press a list tab to open the "Reorder lists" sheet (drag handles, "Open list" buttons), which sends `MoveList`.
- **Deadlines:** Google Android has them. The detail screen shows "Add deadline" above the date row (hidden for repeating tasks); the add sheet has no deadline control.
- **Notifications** show the task title only, with the actions "Mark completed" and "Reschedule" (Later today 5 PM, Tomorrow, Next week, Custom); tapping opens the task.
- A full task-detail screen. Leaving it by back gesture or navigation **saves** (ruling 3).
- Completed section per list (collapsed by default, "Delete all completed").
- Sorts, list menu (rename, delete with confirmation, sort), task menu (move to list, delete), undo snackbars, as Google has them.
- Dark mode and Android dynamic colour.
- **Fields Google Android lacks but the data has** still show and are editable, using the web's rules, so a task edited on the web is complete on the phone. The builder places them where they fit Google's detail screen best and records it in the differences doc (§7).
- Phase-2 web-only features with no Android counterpart (All tasks board, Print, keyboard shortcuts) are not built.

### 5.5 Onboarding, pairing and settings
- **Welcome** offers the web's three choices: **Create new key**, **Join with existing key**, **Use on this device only**.
- **Create new** generates a key whose server URL is entered by the person, defaulting to `https://prio.rooday.com/sync` (the phone has no origin to default to). It shows the key with copy and the password-manager warning.
- **Join**: scan the QR code from the web Settings, or paste the key. Before joining, the screen shows **the server URL it is about to use** (ruling 5). Then the join flow of the local-only design §5.5: `check_join` ("Checking your key…"; offline shows `sync_unreachable` inline and stops), the three-way dialog when needed (with the extra destructive confirmation for "keep this device's tasks"), `join`, and only then store the key and `lastClientId`, in every mode.
- **Settings:** sync status, last synced, a sync action; show key (QR + text, with warning); "Turn on sync" (local) / "Turn off sync on this device" (synced, keeps tasks, same confirm text as web); reminder time for date-only tasks; theme; Import Google Tasks (Takeout file via the system picker); Export (JSON via the share sheet); notification and exact-alarm permission status with a way to grant them.
- **Local mode:** no network request, no sync error, no "no key" warning, no sync UI.

### 5.6 Sync
- Triggers (v1 spec §5.3): app open and resume; ~2 s after the last local edit (debounced); every 60 s in the foreground; pull to refresh; WorkManager periodic work (~15 min, network required) in synced mode only.
- Sync state shows quietly (last synced, offline indicator, an error state for a rejected key).
- **Unreachable is normal, not an error.** The owner's phone has Tailscale on almost always, but it sometimes drops (e.g. on a profile switch). `sync_unreachable` from any trigger, foreground or background, never shows an error dialog or a notification: the app keeps working locally, the indicator shows "offline" with the last synced time, and edits sync on the next successful attempt (the next trigger, or WorkManager's retry with backoff). Only a rejected key or a corrupt replica surfaces as an error. Tests cover going offline mid-session and coming back.
- After every sync that brought changes, foreground or background: re-plan reminders (§5.7).

### 5.7 Reminders
- **Policy from the core only.** The app gathers the reminders for a window (`reminders(from, to, all_day_minutes)`), runs `plan_reminders(list, now, shown)`, shows each `fire_now` immediately (late ones marked late, as the web words it), records them in `shown`, prunes with `prune_shown`, and schedules one OS notification per `timers` entry. It cancels and re-schedules its own scheduled notifications on every change event, on resume, after background sync, at local midnight, on time-zone change and after the date-only reminder setting changes.
- **Window:** the builder sizes it (e.g. the next 7 days, capped at a few hundred scheduled notifications) so that a periodic background run always re-arms before the window runs out.
- **Scheduling:** local notifications scheduled through AlarmManager. With the "Alarms & reminders" permission (`SCHEDULE_EXACT_ALARM`, which the person grants once; Android 14+ denies it by default to new installs) they are exact and fire in Doze; without it, inexact. The app asks with an in-app explanation the first time a reminder is scheduled, and Settings shows the state. `USE_EXACT_ALARM` is **not** used, so a later Play submission needs no rework. `POST_NOTIFICATIONS` is asked on Android 13+ at first need. The app also offers to exempt itself from battery optimisation (`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` prompt, with an in-app explanation, asked once at first need and shown in Settings), so WorkManager and alarms run on schedule. The owner's phone is a Pixel 10a.
- **Survives reboot and app updates:** scheduled notifications are restored after boot and after `MY_PACKAGE_REPLACED` (re-plan from the core, not a stale copy).
- **Tapping a notification** opens that task's detail screen. Notification actions match what Google Tasks' notifications offer (observed in §7; e.g. "Mark completed"), executed through the shared engine, then synced.
- **Time-zone changes:** `set_tz` with the device's IANA zone on start, on resume and on the platform's time-zone-changed broadcast; then re-plan.
- **Midnight:** views take `today`; the app re-fetches at local midnight and on resume (hidden successors, "Next" chips).

### 5.8 Release build and signing
- Application id **`app.prio`** (iOS bundle id the same). The spike's `app.prio.mobile` is gone from the emulator; the old Kotlin app's id is not reused, so a phone that still has it is unaffected.
- A release keystore generated once, **outside the repo** (default `%USERPROFILE%\.prio\release.jks`), referenced by a gitignored `apps/mobile/android/key.properties`. The owner stores the keystore passwords in 1Password and backs up the keystore; losing it means updates can't install over the existing app.
- `flutter build apk --release --split-per-abi`; the owner's phone takes the `arm64-v8a` APK, installed with `adb install` or by opening the file. Version name/code from `pubspec.yaml`, bumped per release.
- CI builds the release APK **without** the owner's key (debug-signed or unsigned) to prove it builds; the signing key never enters CI in phase 3.
- A short `apps/mobile/README.md` section: building, signing, installing, updating.

## 6. The deployment on intimidator

### 6.1 The web image (`ghcr.io/prio-app/prio-web`)
- A multi-stage Dockerfile in the Prio repo (`deploy/web/` or similar): build the wasm package and the Vite app, then serve `dist/` from a small unprivileged static server (builder's choice; nginx-unprivileged is the default).
- The server sends the **Content-Security-Policy as a response header** (the meta CSP doesn't govern the worker; this pulls the phase-4 item forward), the correct `application/wasm` type, long cache headers for hashed assets and no-cache for `index.html`, SPA fallback, and a health endpoint for the compose healthcheck.
- The image is **public** on GHCR (owner's call): it holds only the built web app. intimidator pulls it with no login, and Renovate reads its tags with no credentials.
- **CI** (new job, on pushes to `main`) builds and pushes the image with sortable version tags Renovate can propose (builder's scheme, e.g. `YYYY.MM.DD-<shortsha>` or semver from a git tag). PRs build the image without pushing.

### 6.2 The compose service (in the owner's `docker-compose` repo)
- A new file `intimidator/prio.yaml`, added to the `include:` list, following the repo's patterns: pinned image tags, the `x-healthcheck` anchor, `autoheal=true`, `restart: unless-stopped`, json-file log limits where the neighbours use them, both services on the `private` network.
  - **`prio-sync`**: the official `taskchampion-sync-server` image from its GitHub project's registry (pinned; the builder confirms the exact image name and how it takes the allowed client id), SQLite data under `${BASE_DOCKER_VOLUME_PATH}/prio-sync`, `--allow-client-id` set to the owner's client id (an env var in intimidator's `.env`, e.g. `PRIO_CLIENT_ID`). Traefik router `Host(\`prio.rooday.com\`) && PathPrefix(\`/sync\`)` with a strip-prefix middleware, `websecure`, `cloudflare` resolver.
  - **`prio-web`**: the GHCR image, router `Host(\`prio.rooday.com\`)` (lower priority than the `/sync` router), same entrypoint and resolver.
- `renovate.json`: add the two images to the appropriate tiers (owner to confirm the tier; default "stateful apps, patch only" for the sync server and "low-risk apps" for the web image).
- Backups: the sync server's data volume joins whatever intimidator already backs up (duplicacy is in the repo); the builder checks and adds it.
- **DNS:** an A record `prio.rooday.com` → intimidator's tailnet IP (`<tailnet-ip>`), DNS only (not proxied), created with the Cloudflare CLI, like `actual.rooday.com`.
- **Client id bootstrap (an owner step):** the owner's real key is created first, before any real data goes in, (web Create on a local dev server, or `prio key-generate --url https://prio.rooday.com/sync`), its client id goes into `.env`, then the stack is deployed. The key itself never goes into the compose repo.
- **Changes to the compose repo go on a branch with a PR.** Merging to its `main` deploys within a day (or now via `update-now.sh`), so merging, pushing and the `.env` step on the host are done with the owner, not autonomously.

### 6.3 Pushes this phase needs
The plan puts the deployment **last, as a gated phase**: everything that needs no push (the app, the APK, the web Dockerfile and its local build) comes first.
Publishing the image needs the Prio repo's `main` pushed to GitHub, and the deploy needs the compose PR merged. Both are shared-branch actions: the agent stops and asks the owner at those points (standing rule), and does not push unsigned commits.

## 7. Parity with Google Tasks for Android

- **First task of the plan:** observe Google Tasks on the emulator (test account only, checked before any change) and capture reference screenshots of every screen and state into `C:\Users\<you>\Code\prio-reference\android\`, outside the repo, with a per-screen `checklist.md`: tabs and list switching, empty states, add sheet (with date/time picker and repeat), task detail, subtasks, swipe and drag behaviour, completed section, list and task menus, sorts, starred, snackbars and undo, settings, notifications (content, actions, tap target, date-only reminder behaviour), dark theme. Where the Android app's behaviour differs from what the web app does with the same data, record it; data rules stay the core's.
- **At the end:** a side-by-side comparison on the emulator, screen by screen; the agent fixes every gap it can and writes `docs/superpowers/phase3-differences.md` listing what remains different and why. No owner sign-off step on the comparison (same as phase 2).

## 8. Testing and verification

- **Rust:** `prio-mobile` gets unit tests for its conversions (tri-state patch, errors, time zones) and for the singleton (second `open` returns the same engine). The existing core suites stay green; `cargo fmt`, `clippy -D warnings` and `cargo test --workspace` cover the new crate.
- **Flutter widget tests** for screens and flows: onboarding's three choices, the join dialog and its confirmations, add sheet, detail screen save-on-back, swipe complete with undo, drag disabled outside My order, settings modes. Whether they run against the real core (frb on the host) or a fake engine behind an interface is the builder's choice, but at least one suite runs against the real core.
- **Integration tests on the Android emulator** (`integration_test`), against a local `taskchampion-sync-server` (the emulator reaches the host at `10.0.2.2:8080`) with the `prio` CLI as the second device:
  - create, join (all three modes) and local-only;
  - sync both ways with the CLI, including a completed repeating task (one successor);
  - persistence across force-stop;
  - reminders: a timed reminder fires as an OS notification with the app in the background, a late one fires marked late after a sync, completing a task elsewhere cancels it after sync, and tapping opens the task;
  - background sync runs from WorkManager (triggered through its test hooks);
  - time-zone change re-plans.
- **Performance:** with 5,000 tasks including history, opening a list takes under 100 ms on the emulator and scrolling stays smooth (v1 spec §9), measured in an integration test.
- **Visual:** golden tests pin approved screens once the comparison (§7) is done. They run on the developer machine like the web's visual project if they prove unstable in CI.
- **Manual end to end at the finish:** the signed APK on the emulator against `https://prio.rooday.com/sync`. This PC is on the tailnet (it reaches `actual.rooday.com`), and the emulator's traffic goes out through the host, so the emulator should reach it too; the plan verifies that early, and if it doesn't hold, the owner's phone is the check and the web app at `https://prio.rooday.com`: pair by QR, edit on each side, see it on the other.
- **CI** (`.github/workflows/ci.yml`): a `mobile` job (frb codegen freshness, `flutter analyze`, `flutter test`, release APK build), an Android emulator job running the integration tests on Linux with KVM, an iOS job on macOS that builds and runs the integration tests on the simulator (pattern from the spike), and the web-image job (§6.1).

## 9. Calls made by the designer (owner should check)
1. Process-wide engine singleton shared by UI and background isolates (§5.2).
2. Exact alarms through `SCHEDULE_EXACT_ALARM` with an in-app ask and inexact fallback; no `USE_EXACT_ALARM` (§5.7).
3. Application id `app.prio` (§5.8).
4. Release keystore at `%USERPROFILE%\.prio\release.jks`, passwords in 1Password, never in CI (§5.8).
5. Create-new on the phone defaults the server URL to `https://prio.rooday.com/sync` (editable) (§5.5).
6. Fields the data has but Google Android lacks still show and are editable on the phone (§5.4).
7. Import and export on the phone, through the system file picker and share sheet (§5.5).
8. The CSP moves to a response header in the web image (§6.1).
9. New compose file `intimidator/prio.yaml`, both services on `private`; Renovate tiers as in §6.2.
10. Image version tags sortable for Renovate; PRs build but don't push (§6.1).
11. Golden tests may run outside CI if unstable there (§8).

**Decided by the owner:** typed frb bridge; one host with `/sync` routed by Traefik, no Caddy; deployment on intimidator at `prio.rooday.com`, tailnet-only like `actual.rooday.com`, DNS set with the Cloudflare CLI; CI publishes the web image to GHCR; a signed APK this phase, no Play Console; Tailscale is on the phone almost always but can drop, so disconnection must be handled gracefully; the phone is a Pixel 10a, and a battery-optimisation prompt is still wanted; the web image is public on GHCR; the old spike app removed from the emulator; Google Tasks on the emulator under the test account as the Android reference.

## 10. Left to the builder
- Flutter state-management and navigation packages; the notification, WorkManager, QR-scanner, secure-storage and dynamic-colour packages (pinned).
- How frb mirrors core types versus bridge-owned types.
- The reminder window size and cap.
- The static server inside the web image and the exact tag scheme.
- CI layout and caching.
- The plan's task order, as long as the reference capture (§7) comes before the screens and the deployment comes after the web image exists.
