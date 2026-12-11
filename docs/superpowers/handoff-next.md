# Handoff: next session

Written 2026-12-07, updated 2026-12-10 after A (#19) merged and again when accounts plan 1 (the server) was done, for the next agent, who starts with a clean context. It covers where things stand and the next items. **The owner chose D (accounts) next, then billing.** D is designed and split into five plans; **plan 1 (the server) is done; plan 2 (core and CLI) is next** (see D). Confirm with the owner before switching to another item. [`handoff-phase4.md`](handoff-phase4.md) is the older full reference (authority documents and standing rules). The specs named below are the authority for each item.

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
  - **Compose PR ROODAY/docker-compose#110** (prio-web 0.3.1) is merged.
  - **The owner is holding the next compose update until D is done,** so the deployment still runs 0.3.1 and there's one account move.
- **The owner's data is in Prio.** The Takeout cut-over is done. The import carries lists, subtasks, stars, times and deadlines. Claude re-created the repeats with the CLI and checked the result against Google read-only in Chrome. The default list carries Google's name ("Inbox"; #10).
  - Devices: the CLI on this machine (`%APPDATA%\prio-cli`, already on the new URL), the web app, and the Pixel (signed 0.3.1).
  - **Never handle the sync key.** Don't print it, ask for it, or type it anywhere. The owner runs anything that prints it in their own terminal, not through `!`.
- **CI is green and faster (#6, #17):**
  - Emulator groups run in parallel and take about 9–16 min each.
  - On PRs, the emulator job runs only when the app changed.
  - Caches are saved on main only.
  - A fresh emulator waits to settle before testing (`apps/mobile/tool/wait_device_settled.sh`). Without that wait, a test hangs on a cold boot. The cause is in the script's header comment.
  - The owner gave a standing OK to merge PRs that are green and were tested locally or are safe. Otherwise, ask.
  - A token without the `workflow` scope can't merge PRs that change `.github/workflows`. The owner can merge those, or run `gh auth refresh -h github.com -s workflow`.
- **Also merged this session:**
  - #11: `prio key-info` (and a URL command that `prio server` replaced in A).
  - #13: polish. Plurals, "Last synced …", `prio sync` reporting sent changes, `mounted` checks, large-text overflow, stale-notification cleanup, and the scroll perf test judged on the median of 5 runs.
  - #12: README and `docs/self-hosting.md` (Caddy).
  - #14 and #16: the instant-sync and server-URL designs.
  - #15: prio-push.
- **Merged 2026-12-10:** #19, A (server URL as a per-device setting, server moves, safe uploads). Not released yet; it ships with D.
- **Done 2026-12-10, PR #22 (branch `feat/accounts-server`, CI green, not merged yet):** D's plan 1, the server (`crates/prio-server`, which replaces `crates/prio-push`). Details under D.
- **iOS is deferred** until the owner says otherwise.

### Tools on this machine
- **Docker** runs only inside WSL: `wsl -e docker ...`. The WSL VM shuts down a couple of minutes after the last `wsl` process exits, which stops every container; keep a `wsl -e sleep <seconds>` running in the background during long container work.
- **The owner's Pixel** is reachable over `adb` when plugged in and unlocked (serial `<adb-serial>`). It has a second profile that `adb` can't reach, so pass `--user 0` to `adb install` and `pm`.
- **Emulators:**
  - `Medium_Phone_API_36.0` (AVD folder `Medium_Phone.avd`) for everyday work. It has 4 GB RAM since 2026-12-10; the old config is backed up next to it as `config.ini.bak-2026-12-10`.
  - `prio-ci-34` (API 34, google_apis, x86_64, pixel_6, 2 GB, 2 cores, swiftshader) matches CI exactly. Use it to reproduce CI-only emulator failures, cold-booted with `-wipe-data`. It's how this session's hang was found.
- **Local wasm build:** LLVM is installed (winget). In Git Bash: `export PATH="/c/Program Files/LLVM/bin:$PATH" CC_wasm32_unknown_unknown=clang AR_wasm32_unknown_unknown=llvm-ar`, then `npm run wasm` in `apps/web`.
- **Checkout:** the owner's main checkout is `C:\Users\<you>\Code\Prio-Client`, on `main` tracking `public` (since 2026-12-10; the `prio-main` worktree is gone). Do branch work in a worktree per branch under `C:\Users\<you>\Code\worktrees\`, made from it, and remove it once merged.
- **Keystore:** `C:\Users\<you>\.prio\release.jks`. The signing config is the worktree's git-ignored `apps/mobile/android/key.properties`. If it's missing, ask the owner.

## Next items

The owner's order: **D, then billing.** B and C are independent and can come later.

### A. Server URL as a per-device setting (done, merged as #19)
**Spec:** [`specs/2026-12-07-server-url-setting-design.md`](specs/2026-12-07-server-url-setting-design.md). **Plan:** [`plans/2026-12-10-server-url-setting.md`](plans/2026-12-10-server-url-setting.md). 
Done:
- Each device stores its server address next to its key. Keys stay `prio1:` (item D replaces them), and a key's URL only fills in the server field.
- CLI: `prio server [url] [--upload]`, `key-generate [--server]`, `key-set`, `key-info`, `join [--server]`. `key-url` is gone.
- Web and Android: Settings → Sync → Server → Change → Check, with the recovery offers. The QR and link are `prio://join?server=<url>&key=<key>`.
- Phones and the CLI follow a `301`/`308` server move on their own; the web app can't. [`docs/self-hosting.md`](../self-hosting.md) → "Moving your server".

**Owner rollout:** the owner holds their compose update until D is done, so there's one account move. When it's deployed, existing devices fill their server from their key and keep syncing with no action.

### B. Instant sync, phone side and deployment
**Spec:** [`specs/2026-12-07-instant-sync-design.md`](specs/2026-12-07-instant-sync-design.md).

**State:** the server half, `crates/prio-push`, is merged (#15), and its image is published. D's plan 1 renamed it to `crates/prio-server` (image `ghcr.io/rooday/prio-server`), which now serves the sync protocol itself and keys push registrations to sessions; the phone side should build on that. The owner approved:
- the `unifiedpush` Flutter plugin;
- `axum`, `tracing` and `tracing-subscriber`;
- self-hosted ntfy (ntfy.sh must also work for other users).

**Left to do:**
1. **Phone:** the "Instant sync" row in Settings → Sync, registration, the `/d/<device-id>` sync URL (built on the stored server URL from A), and running the worker's sync-then-replan on a push. Add the spec's e2e scenario.
2. **`docs/self-hosting.md`** and `deploy/docker-compose.yml`: Caddy routes `/sync/*` to prio-push, and ntfy is optional. Neither covers push yet.
3. **Owner's compose PR** (ROODAY/docker-compose):
   - prio-push takes over the sync router and forwards to the sync server;
   - ntfy gets its own service and tailnet name.

   The owner merges it and sets `.env` values. The 05:00 auto-deploy fails the whole host if a required variable is unset; see `intimidator/systemd/README.md` in that repo.
4. **The owner installs the ntfy Android app** and points it at their ntfy server.

**For B, cross-origin web sync.** The web CSP is `connect-src 'self'` and taskchampion-sync-server sends no CORS headers, so the web app can only sync with a server at its own address. The plan:
- list the allowed sync origins in the web deploy config (the CSP);
- add CORS headers in prio-push, which sits in front of the sync server in B, or in Caddy or Traefik;
- otherwise keep the strict CSP, because the web app holds the key and the decrypted tasks.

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

### D. Accounts: username and password (in progress, then billing)
**Spec:** [`specs/2026-12-10-accounts-design.md`](specs/2026-12-10-accounts-design.md) (the brainstorm's answers are in it). **Plan 1:** [`plans/2026-12-10-accounts-1-server.md`](plans/2026-12-10-accounts-1-server.md); its "The five plans" list is the order:

1. **The server: done** (PR #22, branch `feat/accounts-server`). If #22 isn't merged when plan 2 starts, branch plan 2 from `feat/accounts-server` and rebase onto `main` once it merges.
2. **Core and CLI: next.** Account API client, key forms (24 words, raw string, legacy `prio1:`), key formats 1/2, key check, the session sync URL `<server>/s/<token>`, `PrioError::SignedOut`, conflict-checked rejoin (also in A's server-move flow, replacing Merge there), zxcvbn, every CLI command in the spec, the rare-case test that pins option 3's known miss, and moving prio-core's test setups to prio-server with seeded accounts. Write its plan from the spec first.
3. Web: onboarding, pairing, Settings → Account/Devices, strength meter, signed-out and moved states, the `#/signup`, `#/reset` and `#/verify` routes the server's links point to.
4. Android: as web, plus QR scanning and `tool/e2e.sh` scenarios.
5. Deployment and migration: compose, Caddyfile, `docs/self-hosting.md`, a migration rehearsal on throwaway data, the owner's compose PR, release.

**What plan 1 built** (`crates/prio-server`, image `ghcr.io/rooday/prio-server`, operator docs in [`deploy/server/README.md`](../../deploy/server/README.md)):
- The TaskChampion sync protocol in-process (upstream `taskchampion-sync-server-core` 0.7.1) on its own SQLite storage in upstream's schema and file name, so a stock server's data directory opens as is. No separate sync server.
- Two sync routes behind a gate: the session route `<prefix>/s/<token>/v1/client/*` (the apps), and the plain route `<prefix>/v1/client/*` for Taskwarrior, open per account by the Allow Taskwarrior switch.
- `prio-server.sqlite3`: accounts (Argon2id passwords), device sessions and scoped agent tokens, invites, email links, pairing grants, pending rotations, push registrations keyed to sessions.
- The account API `<prefix>/account/api/*`: signup (`SIGNUP` closed/invite/open, with decoys for taken addresses while confirmation is on), login, sessions, tokens, password change, email verification and reset over SMTP, pairing, key rotation (`rotate/begin|commit|abort`, old id write-blocked meanwhile), account deletion with purge. Rate limits and link lifetimes are operator settings.
- The operator CLI `prio-server admin` (`create-user [--client-id] [--allow-taskwarrior]`, `invite`, `reset-link`, `disable`/`enable`, `delete --yes`, `list`, `orphans`) and an hourly sweeper (decoys, unconfirmed accounts without data, expired registrations).

**Checked end to end (2026-12-10)** against the `prio-server` image running in WSL, with today's (unchanged) clients:
- web: the Playwright suite (521 passed; the one failure, webkit `dnd.spec.ts:111`, is a flake that also fails on the stock server), and driven by hand in Chrome;
- Android: all 13 `tool/e2e.sh` scenarios on the emulator, and driven by hand;
- the migration path (`admin create-user --client-id … --allow-taskwarrior`): both apps sync both ways with the CLI; with Taskwarrior off they show the key as rejected, keep local tasks, retry once a minute without a busy loop, and resume losslessly when it's back on; a key no account owns is refused; a disabled account recovers after `admin enable`.
- Neither app has a push client yet, so the session-only `/push/register` changes nothing for them today.
- For plan 2: `apps/web/e2e/fixtures.ts` silently spawns a stock server when `PRIO_SYNC_TARGET` isn't reachable, so a run aimed at prio-server can quietly test the stock server. Make it fail instead when moving the test setups to prio-server.

**`ALLOW_ANY_CLIENT=true` is a test flag:** the plain route then serves any client id that no account owns (as the stock server did). CI's "prio-core's tests through prio-server" step and the image smoke test use it, and prio-core's tests rely on it until plan 2 moves them to seeded accounts. Never set it in a deployment.

**The deployment is unchanged until plan 5.** The owner's server still runs 0.3.1 with the stock sync server; nothing from D is deployed or released before plan 5's migration and the owner's compose PR.

**Deferred to later plans** (from plan 1's reviews; details in `.superpowers/sdd/2026-12-10-accounts-1-server/progress.md`, which is excluded from git and exists only on this machine):
- **Plan 2/3 (clients):** an invite is used up even when signup then fails with `409 email_taken`; `device_name` and token names are unbounded and may be empty; show what the `pair` scope means (a grant becomes a non-expiring device session, even from an expiring token); offer `rotate/abort` on `423 rotation_in_progress`; a late sync write from a session that a rotation commit revoked gets `401 signed_out` (not `403 wrong_client`), so the client's error mapping must treat it as signed out.
- **Plan 5 (deployment):**
  - the image rename from prio-push loses old push registrations (release note);
  - a client that disconnects after commit can miss a push;
  - `info`'s version and the index page say `0.0.0`;
  - before public open signup: a semaphore on sync writes and Argon2 (memory DoS, up to 512 × 19 MiB), and IPv6 rate-limit keys per /64 rather than per address;
  - the sweeper doesn't remove expired or used rows (tokens, invites, grants) or the push registrations of expired tokens;
  - a failed SMTP send's log line may include the address;
  - a failed purge at commit or delete leaves orphaned data (`admin orphans` lists it);
  - the global `sync_writes` lock pauses every account's writes during a purge;
  - `WEB_URL` is required, which the auto-deploy defaults must cover.
- **Any plan (test hardening):** purge with a snapshot and of an unknown id; `urgency=low`; snapshots over 100 MiB; `ServerError::Other` → 500; signup rate limit, `413`, `TRUST_FORWARDED` end to end, password-check rate limit; rotation with an agent token or a wrong password on commit/abort, abort from a second device; a restart test with a real shutdown; the purge-failure path (500, account kept); the revoke-versus-register race (500); `admin list`'s session count includes expired tokens.

### Known follow-ups (from A)
- **P1 (predates A):** fresh Prio devices can't join snapshot-only histories. Prio never creates one now that the guard exists.
- **Unfinished uploads:** the core keeps a local marker (`upload-pending.json` beside the database; its own IndexedDB on the web). While it's set, only the upload target or "Use the server's tasks" can sync. Rough edges:
  - when the retry finds someone else's data on the target (lost reply or crash right after the upload), the web shows idle and never syncs, and Android shows "Couldn't sync"; neither offers "Use the server's tasks" in place;
  - the marker's directory isn't fsynced after the rename;
  - while the marker is set, every sync probes inside the engine's owner task, so local commands queue behind a slow probe;
  - Android keeps the new address after a refused upload that changed nothing (the web puts the old one back).
- **The moved notice** appears only the next time Settings opens.
- **Other deferred minors** (details in `.superpowers/sdd/2026-12-10-server-url-setting/progress.md`):
  - core: `ServerUrl::parse` accepts `?` and `#`; `check_moved` returns Err when the old base is unreachable;
  - CLI: `prio server --json` prints two JSON documents; a corrupt `server.url` is silently refilled from the key;
  - web: a `clearKey` versus fill-in race; `MismatchOffer` may show a raw error; the unknown-account status doesn't point to Change → Upload;
  - Android: a stale per-isolate prefs cache can let a late move overwrite a newer server; the join form's server field is filled only when empty; background and foreground upload retries may overlap; `tool/e2e.sh` doesn't fail when its second server never starts;
  - wasm: a clippy `collapsible_if` on the wasm target;
  - tests: `engine.rs` tests leave `prio-join-*` dirs in the temp folder.

### Smaller loose ends
- **Release-build check:** the emulator suite runs debug builds. Before a release, install the signed APK on the Pixel and check that a timed reminder fires and that Mark completed works. A release-build `tool/e2e.sh` scenario would automate this.
- **`tool/e2e.sh` on a real phone:** `pm clear` and `pm list` need `--user 0`, and the perf scenario uninstalls a release install.
- **Unchecked on a real device:** importing a Takeout file through the system file picker.
- **Cleanup:** the `prio-ci-34` AVD and the API 34 image take disk space. Ask before deleting them, since they're the CI reproduction setup.

## Standing rules

Same as `handoff-phase4.md` → "Standing rules", plus:
- **Keep `Prio-Client` on `main` and clean;** the owner uses it. `git pull` there is fine. Do branch work in worktrees under `C:\Users\<you>\Code\worktrees\`. Never use Agent `isolation: "worktree"` (it nests inside Prio-Client).
- **Push only to `public`** (github.com/ROODAY/prio), never to `origin` (the archived Prio-App/prio).
- **Commits are signed.** Don't push unsigned commits.
- **New dependencies need the owner's OK.**
- **Never handle the sync key.**
- **Never commit personal details:** real paths, serials, account names, IPs. Use placeholders.
- **The owner's real Google Tasks account is read-only.** Experiments use only the throwaway test account.
