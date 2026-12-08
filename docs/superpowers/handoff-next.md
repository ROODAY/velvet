# Handoff: next session

Written 2026-12-07 at the end of a session, for the next agent, who starts with a clean context. It covers where things stand and the candidate next items. **The owner picks which item comes next:** ask before you start one. [`handoff-phase4.md`](handoff-phase4.md) is the older full reference (authority documents and standing rules). The specs named below are the authority for each item.

## State of the world

- **Released: v0.3.1.** It's tagged on `main`, at the merge of #9.
  - The GitHub release has signed APKs for arm64-v8a, armeabi-v7a and x86_64. They're signed with the same key as the owner's installed app, so they install as updates.
  - CI published `ghcr.io/rooday/prio-web` and `ghcr.io/rooday/prio-push` as `0.3.1`, `0.3` and `latest`.
  - The release process is in `apps/mobile/README.md` → "Each release" and the root README → Deployment:
    1. Bump `pubspec.yaml`. The number after `+` must increase.
    2. Merge.
    3. Push a signed `vX.Y.Z` tag to `public`. The `android-release` job then builds the APKs from the signing secrets in the repo.
- **The owner's deployment** runs on the owner's server, behind Traefik, and is tailnet-only.
  - **Sync server:** `https://prio.ts.rooday.com/sync`, moved there from `prio.rooday.com` this session with its data intact. `prio.rooday.com` is reserved for the public website. That site is a separate private repo, which another agent is building from its own handoff. It isn't this agent's job.
  - **Web app:** `https://prio.ts.rooday.com`.
  - **Compose PR ROODAY/docker-compose#110** (prio-web 0.3.0 → 0.3.1, which brings the favicon) is open. **The owner merges it.** Check whether it has been merged.
- **The owner's data is in Prio.** The Takeout cut-over is done. The import carries lists, subtasks, stars, times and deadlines. Claude re-created the repeats with the CLI and checked the result against Google read-only in Chrome. The default list carries Google's name ("Inbox"; #10).
  - Devices: the CLI on this machine (`%APPDATA%\prio-cli`, already moved to the new URL with `prio key-url`), the web app, and the Pixel (signed 0.3.1).
  - **Never handle the sync key.** Don't print it, ask for it, or type it anywhere. The owner runs anything that prints it in their own terminal, not through `!`.
- **CI is green and faster (#6, #17):**
  - Emulator groups run in parallel and take about 9–16 min each.
  - On PRs, the emulator job runs only when the app changed.
  - Caches are saved on main only.
  - A fresh emulator waits to settle before testing (`apps/mobile/tool/wait_device_settled.sh`). Without that wait, a test hangs on a cold boot. The cause is in the script's header comment.
  - The owner gave a standing OK to merge PRs that are green and were tested locally or are safe. Otherwise, ask.
  - A token without the `workflow` scope can't merge PRs that change `.github/workflows`. The owner can merge those, or run `gh auth refresh -h github.com -s workflow`.
- **Also merged this session:**
  - #11: `prio key-info` and `prio key-url`.
  - #13: polish. Plurals, "Last synced …", `prio sync` reporting sent changes, `mounted` checks, large-text overflow, stale-notification cleanup, and the scroll perf test judged on the median of 5 runs.
  - #12: README and `docs/self-hosting.md` (Caddy).
  - #14 and #16: the instant-sync and server-URL designs.
  - #15: prio-push.
- **iOS is deferred** until the owner says otherwise.

### Tools on this machine
- **Docker** runs only inside WSL: `wsl -e docker ...`.
- **The owner's Pixel** is reachable over `adb` when plugged in and unlocked (serial `<adb-serial>`). It has a second profile that `adb` can't reach, so pass `--user 0` to `adb install` and `pm`.
- **Emulators:**
  - `Medium_Phone_API_36.0` for everyday work.
  - `prio-ci-34` (API 34, google_apis, x86_64, pixel_6, 2 GB, 2 cores, swiftshader) matches CI exactly. Use it to reproduce CI-only emulator failures, cold-booted with `-wipe-data`. It's how this session's hang was found.
- **Keystore:** `C:\Users\<you>\.prio\release.jks`. The signing config is the worktree's git-ignored `apps/mobile/android/key.properties`. If it's missing, ask the owner.

## Candidate next items (owner chooses)

Suggested order, with reasons. Confirm with the owner first.

### A. Server URL as a per-device setting (half-built, paused)
**Spec:** [`specs/2026-12-07-server-url-setting-design.md`](specs/2026-12-07-server-url-setting-design.md), merged as #16.

**Why:** today the server URL is baked into the sync key. Moving servers this session forced a new key, a new password-manager entry and a re-join on every device. After the change:
- the key is only the account;
- each device has a server URL setting;
- a "Change server" flow checks the new address first;
- "this server doesn't have your account" replaces a misleading "Offline";
- the QR carries both the address and the key;
- existing devices migrate on update.

The owner said old `prio1:` keys need no long-term support, because they're the only user. Still, migrate their devices without a re-join.

**Also in scope:** the join screens show a spinner and "Downloading your tasks… This can take a few seconds for a large account." The owner's join takes 10–15 s. Measured: download takes under 1 s; the time goes to applying about 3,000 tasks. TaskChampion reports no progress, so no progress bar.

**State:** uncommitted, unreviewed work in the worktree `C:\Users\<you>\Code\worktrees\prio-server-url` (branch `feat/server-url`):
- core only, 8 files under `crates/prio-core`, about +400/−90;
- 47 commits behind `main`.

Read it before deciding whether to keep it. Rebasing onto `main` is fine; starting over from the spec is fine too.

**Do it before B:** the phone's instant-sync URL rewrite (`<sync url>/d/<device-id>`) builds on wherever the sync URL lives.

### B. Instant sync, phone side and deployment
**Spec:** [`specs/2026-12-07-instant-sync-design.md`](specs/2026-12-07-instant-sync-design.md).

**State:** the server half, `crates/prio-push`, is merged (#15), and its image is published. The owner approved:
- the `unifiedpush` Flutter plugin;
- `axum`, `tracing` and `tracing-subscriber`;
- self-hosted ntfy (ntfy.sh must also work for other users).

**Left to do:**
1. **Phone:** the "Instant sync" row in Settings → Sync, registration, the `/d/<device-id>` sync URL, and running the worker's sync-then-replan on a push. Add the spec's e2e scenario.
2. **`docs/self-hosting.md`** and `deploy/docker-compose.yml`: Caddy routes `/sync/*` to prio-push, and ntfy is optional. Neither covers push yet.
3. **Owner's compose PR** (ROODAY/docker-compose):
   - prio-push takes over the sync router and forwards to the sync server;
   - ntfy gets its own service and tailnet name.

   The owner merges it and sets `.env` values. The 05:00 auto-deploy fails the whole host if a required variable is unset; see `intimidator/systemd/README.md` in that repo.
4. **The owner installs the ntfy Android app** and points it at their ntfy server.

**Done means:** on the Pixel, with the app in the background, an edit on the web shows up within seconds, and a reminder set on the web for 2 minutes ahead fires on time.

### C. Scroll smoothness
**The miss:**
- The perf test runs the scroll 5 times and judges the median run.
- On the Pixel, the median had 68 of 568 frames over 16 ms (12%), against a 5% budget; runs ranged from 43 to 106. This is a real miss, not noise.

**What's known:**
- The cost is laying out each row's text as it scrolls in, about 3 ms per row.
- The list structure is cheap.
- No single row widget is to blame: removing keys, background, star, icons or ink changed nothing.

**Next step:** a DevTools timeline trace against a profile build on the Pixel, before changing code. The likely fix is laying out upcoming rows ahead of time, which needs its own small design. Drag-to-reorder and indent must keep working.

**Warning:** a profile build replaces the signed release app and wipes its data. The data is on the server, so nothing is lost, but tell the owner first. Afterwards:
- reinstall the release APK from the v0.3.1 release;
- the owner rejoins by scanning the web's Settings QR.

To re-measure, run this from `apps/mobile`:

```
flutter drive --profile --driver=test_driver/integration_test.dart --target=integration_test/perf_test.dart -d <serial> --dart-define=PRIO_KEY=unused --dart-define=SYNC_URL=http://127.0.0.1:1 --dart-define=PRIO_PERF=true --dart-define=PRIO_EMULATOR=false --dart-define=PRIO_PERF_ONLY=scroll
```

### D. Accounts: username and password (design only, later)
The owner finds a sync key unfriendly and wants username/password eventually, and the same flow for the self-hosted and hosted service. Agreed direction, not designed yet:
- a random data key, wrapped by an Argon2id key derived from the password (Bitwarden-style);
- never derive the encryption key from the password directly, because the server operator could brute-force weak passwords;
- sign-in enforced in prio-push.

It needs its own brainstorm once billing is closer. A doesn't block it.

### Smaller loose ends
- **Release-build check:** the emulator suite runs debug builds. Before a release, install the signed APK on the Pixel and check that a timed reminder fires and that Mark completed works. A release-build `tool/e2e.sh` scenario would automate this.
- **`tool/e2e.sh` on a real phone:** `pm clear` and `pm list` need `--user 0`, and the perf scenario uninstalls a release install.
- **Unchecked on a real device:** importing a Takeout file through the system file picker.
- **Cleanup:** the `prio-ci-34` AVD and the API 34 image take disk space. Ask before deleting them, since they're the CI reproduction setup.

## Standing rules

Same as `handoff-phase4.md` → "Standing rules", plus:
- **Work in worktrees** under `C:\Users\<you>\Code\worktrees\`. `prio-main` tracks `public/main`. Never use Agent `isolation: "worktree"`.
- **Never touch the primary checkout** `C:\Users\<you>\Code\Prio-Client`.
- **Push only to `public`** (github.com/ROODAY/prio), never to `origin` (the archived Prio-App/prio).
- **Commits are signed.** Don't push unsigned commits.
- **New dependencies need the owner's OK.**
- **Never handle the sync key.**
- **Never commit personal details:** real paths, serials, account names, IPs. Use placeholders.
- **The owner's real Google Tasks account is read-only.** Experiments use only the throwaway test account.
