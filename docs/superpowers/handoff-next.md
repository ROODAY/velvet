# Handoff: next session

Written 2026-12-07, updated 2026-12-10 after A (#19) merged and when accounts plan 1 (the server) was done, 2026-12-11 when plan 2 (core and CLI), plan 3 (web) and then plan 4 (Android) were done, 2026-12-12 when plan 5 (deployment and migration) was done, 2026-12-13 after v0.4.0 shipped and the owner migrated, 2026-12-13 again when plan 6 (the cleanup, release 0.5.0) was built on its branch, 2026-12-13 once more when it merged as #28, 2026-12-14 when plan 1 of the hosted service (0.6.0) merged as #30, 2026-12-14 again when instant sync (B, release 0.7.0) was built on `feat/instant-sync`, 2026-12-14 once more when 0.7.0 shipped (tagged, released, deployed, on the owner's Pixel), and 2026-12-15 when the Velvet rename and Taskwarrior data model merged as #36 (not released yet), for the next agent, who starts with a clean context. It covers where things stand and the next items. **D (accounts) and the cleanup are done; the owner chose billing next.** The hosted-service spec is approved and split into three plans; plan 1 is merged; **billing waits on the owner's business setup; instant sync (B) shipped as 0.7.0.** **Prio is now Velvet: start with "Start here" below**, which says what #36 built and what comes next. Confirm with the owner before switching to another item. [`handoff-phase4.md`](handoff-phase4.md) is the older full reference (authority documents and standing rules). The specs named below are the authority for each item.


## Start here: after the Velvet PR (2026-12-15)

**Prio is now Velvet** (velvettasks.app). The rename and the Taskwarrior data model merged as #36 (merge `73fc9a7`), from the owner's brief `C:\Users\<you>\Downloads\velvet-tasks-brief.md` (it stays outside the repo). The brief has been read and reviewed (`reviews/2026-12-14-brief-review.md`); you don't need to re-derive its order, but read its "Top 5 next" and "Open questions" sections. **Nothing from #36 is released yet:** no tag, no images, no APKs, no compose PR, and the owner's server, web app, CLI and Pixel all still run 0.7.0 under the Prio names.

**What #36 built** (spec `specs/2026-12-14-taskwarrior-data-model-design.md`; plans `plans/2026-12-14-velvet-1-rename.md` and `plans/2026-12-14-velvet-2-data-model.md`):
- **Names:**
  - Crates `velvet-core`, `velvet-cli` (binary `velvet`), `velvet-server`, `velvet-wasm`, `velvet-strength` and `velvet-mobile`.
  - The Android app id `app.velvettasks`, and the setup-code scheme `velvettasks://`.
  - Images `velvet-server` and `velvet-web`; server data dir `/var/lib/velvet-server`.
  - The compose service names stay `server` and `web`.
  - Each client moves its old data once on first start: the CLI moves `prio-cli` to `velvet-cli`; the server renames its DB; the web app copies the `prio` IndexedDB into `velvet` and deletes it after verifying.
  - `tool/check-no-prio.sh` (in CI) fails on any new "prio" outside history and migration code.
- **Data model:**
  - Repeats are TaskChampion 3.2.0 iterative `fixed+` tasks (`iter`, `iter_type`, parsed by `text2rrule =0.1.2`, the version TaskChampion pins). A missed repeat skips forward instead of piling up.
  - Velvet's keys are `velvet_<key>` UDAs instead of dotted `prio.<key>`. List and settings records carry `velvet_kind`.
  - The schema-3 migration runs on open and after sync. A stale replica stamps its migration at the epoch, or at its latest unsynced edit, so real edits made elsewhere win.
- **Taskwarrior:**
  - Taskwarrior JSON export and import: `velvet export --taskwarrior`, `velvet import-taskwarrior`, and Settings → Data on web and Android.
  - `velvet taskwarrior` writes an include that hides Velvet records from `task all`, `task export all` and `task tags`. A bare `task export`, `count` or `stats` still counts them; that's per spec.
  - The minimum is **Taskwarrior 3.6**. Legacy `recur` is not supported, except that a list rename or delete includes its templates.
  - `tool/taskwarrior/roundtrip.sh`, plus the CI job `taskwarrior-roundtrip`, prove the round-trip against real TW 3.6.0.
- **Runbook:** `docs/upgrading-from-prio.md`, the owner's step-by-step upgrade from 0.7 with backups first and a rollback. It was rehearsed end to end with real v0.7.0 binaries.

**Next, in order (confirm with the owner first):**
1. **Release Velvet (0.8.0) and migrate the owner. Ask before each step** (tag, release, compose PR, deploy, touching the Pixel):
   - Bump `pubspec.yaml` and the compose pins (they still say 0.7.0, M5), then tag.
   - The owner's compose PR renames the images, mounts the existing volume at `/var/lib/velvet-server` and keeps the ntfy setup (see "State of the world").
   - Then the owner follows `docs/upgrading-from-prio.md` with you. Every 0.7 device syncs first. The owner runs anything that touches the sync key.
   - The Pixel gets a new app (`app.velvettasks`); it is not an update of `app.prio`. Pair it by setup code, then retire the Prio app.
   - Not yours to change: the owner's infrastructure names (`prio.ts.rooday.com`, the compose repo's service names).
2. **Upstream TaskChampion PR (ask first).** A local draft, unpushed and unsigned, adds `Replica::set_time_zone(Option<rrule::Tz>)`, so iterative repeats compute in the user's zone, not UTC.
   - It is in `C:\Users\<you>\Code\worktrees\tc-tz` on branch `iter-timezone` (head `72c7695aa`), with the PR text in an untracked `PR.md`.
   - Its `.cargo/config` symlink breaks cargo on Windows; build it in WSL.
3. **The brief's next items** (brief review, "Top 5 next"; items 1 and 2 are now done):
   - **Microsoft To Do import.** Microsoft retires the app on June 30, 2027.
   - **Basic UI gaps:** Today and upcoming views, search, quick add, priority and tags.
   - **Sync honesty fixes D8–D11:** the web's silent failures and undo, and a confirm before dropping unsynced changes.
   - Still open for the owner: brief-review questions 4–6 (the stock sync server, desktop or iOS first, the brief's own open questions).
4. **Cleanup of the superpowers docs in the repo.** The owner dislikes them there (`docs/superpowers/`); ask how they want it before moving anything.
5. **Billing still waits for the owner** (below, unchanged).

**Follow-ups from #36 (none blocking):**
- Date-typed UDAs are imported as ISO text (M6).
- A completed repeat that has only a deadline shows its successor at once, but the snackbar says "will reappear on its next scheduled day".
- Repeats made in Taskwarrior show no repeat icon in list rows, only the read-only "Repeats: …" line in the editor.
- Accepted limits, listed in #36's body:
  - a fresh device migrating "now" can beat an unsynced 0.7 CLI (the runbook guards this);
  - a successor can show a day early, but only between zone pairs exactly 24h apart;
  - if the web copy of the old IndexedDB fails, `prio` is kept and nothing is said.
- Known flakes: webkit `dnd.spec.ts:111`; Maven Central 429 in the emulator jobs.
- **`android-emulator (instant-sync)` was flaky from its first PR (#34); fixed in #36.** On CI's emulator the launcher hangs: it raises "isn't responding" dialogs, or keeps the input focus itself under the app on screen, and `adb shell input text` went to it instead of the field (answering "Wait" leaves it hung). `e2e.sh`'s `focus_on <package>` now waits for the app to have the input focus (`dumpsys window` `mCurrentFocus`), force-stopping another app's ANR dialog or the home app when either holds it. Use it before any new adb typing. (A keyboard-app theory came first and was wrong; the device log in the `android-logs-*` artifact is where the answer was.) The scenario also prints progress lines now.
- **Possible WebKit race, worth a look:** `account-settings.spec.ts:420` ("a history mismatch: use the server's tasks after a confirmation") failed twice in a row on WebKit in one CI round and passed in every other round. The page read "Synced just now" with **both** tasks still listed after "Replace this device's tasks", so the device's unsynced task survived the replace. Pre-existing code (only renamed in #36). Its trace is in CI run 49593092596's `playwright-report-webkit` artifact (while GitHub keeps it); to reproduce, run the test on WebKit with `--repeat-each`.
- **License:** `about.toml` now accepts **MPL-2.0**, only for `text2rrule` (file-level copyleft, GPL-compatible, no "Incompatible With Secondary Licenses" notice). The owner asked whether it conflicts with a paid hosted service: it doesn't (MPL has no network clause; obligations only cover distributing text2rrule's own files). Still worth a lawyer's look at the whole dependency list before the LLC launch.
- `jq` isn't installed in Git Bash on the owner's machine; use `gh --jq`.

**Working notes from this round:**
- **1Password signing failed for most of the session** ("failed to fill whole buffer"). Commits went in unsigned per CLAUDE.md and were re-signed with `git rebase --exec 'git commit --amend --no-edit -S' <last-signed>` before the push. Check signatures with `git cat-file -p <sha> | grep -c gpgsig`. Don't trust a subagent's claimed base: find the last signed commit yourself.
- **Never run two committing subagents on one branch.** One agent's commit swept in another's staged file.
- **Parity tests need real Taskwarrior.** Run them in WSL: `CARGO_TARGET_DIR=$HOME/velvet-target cargo test -p velvet-core --test iter_parity`. The Docker images are `velvet-tw:3.6.0` and `velvet-tw:3.5`.
- **Playwright time-dependent tests** must use the real clock, since repeats are computed by the core.

## Next: after 0.7.0; billing waits

**Plan 1 (hosted readiness, 0.6.0) merged as #30.** **Spec:** [`specs/2026-12-13-hosted-billing-design.md`](specs/2026-12-13-hosted-billing-design.md) (approved; it covers all three plans). **Plan 1:** [`plans/2026-12-13-hosted-1-readiness.md`](plans/2026-12-13-hosted-1-readiness.md). It built: schema 4 (account `uid`, `pending_purges`), `HASH_CONCURRENCY` and `SYNC_WRITE_BUDGET_MIB` with a 503 `busy` answer, IPv6 /64 rate-limit keys, a sweeper for expired sessions, used links and pending purges, per-client write locks held for the whole write, the cross-account question on the CLI, web and Android ("This device has tasks from another account": Remove or Add; never asked for the same email and server), and license notices with an About section (Source code, Open-source licenses). As of 0.6.0 the versions are 0.6.0 (app `0.6.0+5`).

What's next, in order:
1. **Done: instant sync (B) shipped as 0.7.0** (#34, merge `59967c7`; see "State of the world" and B below).
2. **The smaller themes:** sync robustness and UX bugs, and hygiene (plan 1's deferrals below, the deferred and loose-end lists, the test-suite speed and web download size passes).
3. **Scroll smoothness (C below).**
4. **Billing (plans 2 and 3 of the hosted service) waits** until the owner has an LLC, a business address and a business phone for Stripe (owner, 2026-12-14), so Stripe never shows personal details. Don't start it until the owner says so. When it resumes:
   - **Plan 2, billing on the server:** written from the spec's "Plan 2" section with superpowers:writing-plans. It carries Stripe Managed Payments at $1/month or $10/year (configurable), a 7-day trial in Stripe with no card (require a card if Stripe won't allow that), comps as Stripe coupons, everything off by default for self-hosters; the lapse (30 days read-only, then 30 days with no sync, then the server's data is deleted, with an email at each stage; the account and email are kept; coming back after a deletion is silent and keeps the client id); and a first task that pins what an emptied history answers a device's old base version (spec, "What an emptied history answers").
   - **Stripe test mode:** open Stripe in Chrome and the owner does the account steps (Managed Payments, a test-mode restricted key and webhook secret into a git-ignored env file, the Stripe CLI login). Never handle live keys. Confirm first on Stripe's pages: whether Managed Payments allows a no-card trial, its country coverage and US-seller availability, and whether test mode works before the account is activated with business details (unchecked; if so, testing could start before the LLC).
   - **Plan 3, billing in the clients** (subscribe, status, Manage subscription, donate links for self-hosters), after plan 2.
   - Parked with it: an F-Droid release (ZXing-based scanner in place of `mobile_scanner`; F-Droid has no billing), and whether the Manage subscription and Support Prio links may stay if the app goes to Google Play.

**Deferred from plan 1:**
- The CLI's same-account check reads only `last_account.json` (written by 0.6). A CLI device upgraded from 0.5 that signs in again to the same account after a key replacement is asked once. Asking is the safe default ("Add" keeps the tasks); "Remove" on a device with unsynced changes would drop them.
- The CLI compares emails with ASCII case folding; web and Android also fold non-ASCII.
- The web About test checks `AboutLinks`, not that `SettingsDialog` mounts it.
- (Done in 0.7.0: About shows Version, Build and Server.)
- `ring`'s license file was not hand-checked against cargo-about's output.

**Lessons from plan 1's wrap-up:**
- **The emulator sign-in scenarios aren't in the local full suites.** A change to sign-in needs `apps/mobile/tool/e2e.sh <scenario>` on the emulator (server setup in the script's header); plan 1's CI caught two scenarios that switch accounts on one device. `signin_codes_and_signout`, `server_upload_and_switch` and `rotation_with_cli` cover sign-in.
- **CI flakes seen:** Maven Central `429 Too Many Requests` during the emulator jobs' Gradle build (rerun the failed jobs); WebKit `account-settings.spec.ts:420` once on a slow runner (passed 5/5 locally, main green); webkit `dnd.spec.ts:111` (known).
- **Memory:** this machine runs out with the emulator, vite, a server and a Gradle build at once; Claude Code then stops background jobs. Run one heavy thing at a time, and `./gradlew --stop` after builds. A killed Gradle build can leave cache entries with no `metadata.bin` under `~/.gradle/caches/8.14/transforms`; remove those entries and stop the daemon.
- **Emulator:** passing `-memory` to `emulator` invalidates the saved snapshot and forces a slow cold boot; start it with the AVD's own settings.
- **Chrome extension:** on a page with a password field, the owner's Chrome password-manager menu blocks the extension's automation. Plan 1's web pass used Playwright's Chromium with screenshots instead; say so in the PR.
- **Disk:** each worktree's `target/` and `apps/mobile/build` reach ~40 GB. Remove a worktree once its branch merges. #31 (`[profile.dev] debug = "line-tables-only"`) cuts a fresh `target/debug` to ~4 GB.

Confirm the order with the owner before starting.

## State of the world

- **Released and deployed: v0.7.0** (instant sync, B, #34, merge `59967c7`), 2026-12-14. The signed tag is at the merge; the GitHub release has the three signed APKs, and the images `prio-server` and `prio-web` `0.7.0` are published. The owner's compose PR ROODAY/docker-compose#128 is merged and deployed after a backup (`/mnt/docker/prio-sync.bak-0.6`; `.bak-0.5` is still there too; the owner deletes them). The account database is on schema 5. The Pixel runs 0.7.0 (version code 2006).
  - **The owner's push setup (in #128's `intimidator/prio.yaml`):**
    - `ntfy` (`binwiederhier/ntfy:v2.38.4`, pinned by digest) runs at `https://ntfy.intimidator.ts.rooday.com` through traefik-ts. It's tailnet-only, so open (anyone on the tailnet may publish and read), with an in-memory cache.
    - It uses that name because `*.intimidator.ts.rooday.com` is a wildcard DNS record; `ntfy.ts.rooday.com` doesn't exist.
    - prio-server has `ENDPOINT_HOSTS=ntfy.intimidator.ts.rooday.com`.
    - **Containers on intimidator can't reach tailnet (100.x) addresses**, so prio-server couldn't post to ntfy's tailnet name. `ntfy-relay` (`traefik:v3.8.2`) holds that name as an alias on the `private` network and passes TLS through unopened to `tailscale:443` (traefik-ts), so the real certificate is used. `network-infra.yaml` is untouched.
    - The Pixel's ntfy app has its default server set to that URL, is exempt from battery optimisation, and Prio's Settings → Sync says "On, through ntfy".
  - **Checked on the owner's deployment:** a reminder created on the web for 2 minutes ahead fired on the Pixel with Prio fully closed. ntfy delivered the push to the phone at once, the background engine synced, the exact alarm was set, and the notification posted on time. About shows 0.7.0 (6), Build `59967c7`, Server 0.7.0.
  - **Not checked there:** revoking the Pixel from the web (it would sign the owner's phone out), and the web's live channel through traefik-ts. Both are covered by the local manual pass and CI.
- **Released and deployed: v0.6.0** (hosted service plan 1, #30, merge `671b9dd`): tagged, GitHub release published, the owner's compose PR merged and deployed, and the owner's phone runs it. #31 (smaller debug builds) merged after it.
- **Released: v0.4.0** (2026-12-13), the signed tag on `main` at the merge of #26 (`404359a`). CI published `ghcr.io/rooday/prio-server` and `ghcr.io/rooday/prio-web` as `0.4.0`, `0.4` and `latest`, and the GitHub release has the signed APKs. The signed tag `migrate-from-0.3` marks the last commit whose CLI signs in with a 0.3 key (only the owner's migration needed it).
- **Released: v0.5.0** (plan 6, #28), the signed tag at #28's merge `2b40dab`. The GitHub release has the APKs, and the images are `0.5.0`, `0.5` and `latest`. The owner's compose PR ROODAY/docker-compose#122 (prio-server and prio-web `0.5.0`) is merged; whether it's deployed is the owner's to say, so check before relying on it.
- **Previous release: v0.3.1.** It's tagged on `main`, at the merge of #9.
  - The GitHub release has signed APKs for arm64-v8a, armeabi-v7a and x86_64. They're signed with the same key as the owner's installed app, so they install as updates.
  - CI published `ghcr.io/rooday/prio-web` and `ghcr.io/rooday/prio-push` as `0.3.1`, `0.3` and `latest`.
  - The release process is in `apps/mobile/README.md` → "Each release" and the root README → Deployment:
    1. Bump `pubspec.yaml`. The number after `+` must increase.
    2. Merge.
    3. Push a signed `vX.Y.Z` tag to `origin`. The `android-release` job then builds the APKs from the signing secrets in the repo.
- **The owner's deployment** runs on the owner's server, behind Traefik, and is tailnet-only.
  - **Sync server:** `https://prio.ts.rooday.com/sync`, moved there from `prio.rooday.com` this session with its data intact. `prio.rooday.com` is reserved for the public website. That site is a separate private repo, which another agent is building from its own handoff. It isn't this agent's job.
  - **Web app:** `https://prio.ts.rooday.com`.
  - **Compose PR ROODAY/docker-compose#110** (prio-web 0.3.1) is merged.
  - **Compose PR ROODAY/docker-compose#111** (prio-server and prio-web 0.4.0) is merged and deployed: prio-server runs as `1000:1000` on the old `prio-sync` folder, and the stock sync server is gone. The host is `ssh intimidator` (compose repo `~/docker-compose`); `sudo` there needs the owner, including `intimidator/update-now.sh`. The 0.3 backups and `PRIO_CLIENT_ID` in `intimidator/.env` were removed after the migration. The `prio.yaml` comment that names `PRIO_CLIENT_ID` is now stale (a one-line compose follow-up).
- **The owner's data is in Prio.** The Takeout cut-over is done. The import carries lists, subtasks, stars, times and deadlines. Claude re-created the repeats with the CLI and checked the result against Google read-only in Chrome. The default list carries Google's name ("Inbox"; #10).
  - The owner's account is on key format 2, Allow Taskwarrior off. Devices: the CLI on this machine (`prio 0.4.0` in `~/.cargo/bin`, data in `%APPDATA%\prio-cli`), the web app, and the Pixel 10a (signed 0.4.0). Its exact alarms are allowed, so reminders fire on time there.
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
- **Merged 2026-12-10, PR #22:** D's plan 1, the server (`crates/prio-server`, which replaces `crates/prio-push`). Details under D.
- **iOS is deferred** until the owner says otherwise.

### Tools on this machine
- **Docker** runs only inside WSL: `wsl -e docker ...`. The WSL VM shuts down a couple of minutes after the last `wsl` process exits, which stops every container; keep a `wsl -e sleep <seconds>` running in the background during long container work.
- **The owner's Pixel** is reachable over `adb` when plugged in and unlocked (serial `<adb-serial>`). It has a second profile that `adb` can't reach, so pass `--user 0` to `adb install` and `pm`.
- **Emulators:**
  - `Medium_Phone_API_36.0` (AVD folder `Medium_Phone.avd`) for everyday work. It has 4 GB RAM since 2026-12-10; the old config is backed up next to it as `config.ini.bak-2026-12-10`.
  - `prio-ci-34` (API 34, google_apis, x86_64, pixel_6, 2 GB, 2 cores, swiftshader) matches CI exactly. Use it to reproduce CI-only emulator failures, cold-booted with `-wipe-data`. It's how this session's hang was found.
- **Local wasm build:** LLVM is installed (winget). In Git Bash: `export PATH="/c/Program Files/LLVM/bin:$PATH" CC_wasm32_unknown_unknown=clang AR_wasm32_unknown_unknown=llvm-ar`, then `npm run wasm` in `apps/web`.
- **Checkout:** the owner's main checkout is `C:\Users\<you>\Code\Prio-Client`, on `main` tracking `origin` (the `public` remote is gone since the repo became ROODAY/velvet on 2026-12-15). Do branch work in a worktree per branch under `C:\Users\<you>\Code\worktrees\`, made from it, and remove it once merged.
- **Keystore:** `C:\Users\<you>\.prio\release.jks`. The signing config is the worktree's git-ignored `apps/mobile/android/key.properties`. If it's missing, ask the owner.

## Plan 6: the cleanup after 0.4.0 (release 0.5.0)

**Spec:** [`specs/2026-12-12-cleanup-0.5-design.md`](specs/2026-12-12-cleanup-0.5-design.md). **Plan:** [`plans/2026-12-13-cleanup-0.5.md`](plans/2026-12-13-cleanup-0.5.md). Branch `feat/cleanup-0.5`, worktree `C:\Users\<you>\Code\worktrees\prio-cleanup-0.5`. Tasks 1–12 are done; Task 13 (full suites, the manual pass, the PR, the runbook) is the controller's.

**What plan 6 built:**
- **Taskwarrior as a device.** `prio taskwarrior [--print] [--yes]` makes an agent token named Taskwarrior (`sync` only, never expiring), writes Taskwarrior's three settings to `taskwarrior.rc` in the CLI's data dir and offers to add an `include` line to the taskrc (`$TASKRC` alone when set, else `~/.taskrc`, else `$XDG_CONFIG_HOME/task/taskrc`). Running it again revokes the token it made before. `--print` prints the settings (and updates a local `taskwarrior.rc`); it conflicts with `--json` and `--yes`. The web and Android have **Set up Taskwarrior** (behind the password) in Settings → Account and devices → Taskwarrior, showing the settings with Copy. One `prio_core::taskwarrior` module builds the settings for all three.
- **`sync.server.url` must be `<server>/s/<token>/`, with the trailing slash.** Taskwarrior 3.4.2 drops the last path segment otherwise, and printed `Success!` while syncing nothing against 0.4.0. The server now answers `401 sign_in_required` on `<prefix>/s/v1/client/*`, so that fails loudly. Taskwarrior prints the URL, token included, on every sync and in its errors. Records: [`docs/testing/taskwarrior-3.4.md`](../testing/taskwarrior-3.4.md) (3.4.2 and 3.5.0, `tool/taskwarrior/check.sh`, which runs in WSL).
- **Server:** schema version 3 drops `allow_taskwarrior` and the `taskwarrior` scope, and refuses to upgrade a database with a key-format-1 account (nothing changed, so 0.4 still opens it). 0.4 refuses a version-3 database. The plain route `<prefix>/v1/client/*` is gone: it answers `401 sign_in_required` like a session URL without its token (a `404` would be read by Taskwarrior 3.4 as "no new versions", printing `Success!`). `POST account/api/taskwarrior` and `admin create-user --client-id/--allow-taskwarrior` are gone; `admin list` lost its TASKWARRIOR column. `me` still sends `"allow_taskwarrior": false`, because 0.4 clients' `Me` requires the field (prio-core's `Me` no longer has it; remove it from the server at 1.0).
- **Clients:** key format 1, `prio1:` keys, `prio://join` links and their 0.3 messages are gone from core, wasm, the bridge, the CLI, the web and Android. `PRIO_KEY_FORMAT` is optional (default 2) and read only with `PRIO_CLIENT_ID`; there, `1` is refused with "PRIO_KEY_FORMAT 1 is no longer supported (Prio 0.5); use 2 or leave it unset".
- **A key replacement signs Taskwarrior out**, and its replica no longer matches (`410 Gone`). `prio key rotate` and the web and Android replace screens print the recovery when a Taskwarrior token existed: sync it first if you can, move `~/.task/taskchampion.sqlite3` aside, set it up again, `task sync`. A password change that signs it out says so too.
- **Small fixes:** errors without the "invalid input:" prefix (one `errorText` helper on the web, `errorSentence` on Android); the encryption key field is masked with a show/hide toggle, and a pasted multi-line key keeps its word breaks; the editors grey out Repeat with the reason when the core would refuse it (a task that already repeats is never blocked); Android keeps the other edits after a refused repeat (the second Back saves without the repeat) and has pull to refresh on Starred.
- **Docs:** `docs/self-hosting.md` has "Upgrading from 0.4" and "Taskwarrior" in place of "Upgrading from 0.3"; `deploy/server/README.md`, the README and the manual checklist (A8, B17, C15) follow. The 0.4.0 → 0.5.0 upgrade was rehearsed on throwaway data: [`docs/testing/upgrade-0.4-rehearsal.md`](../testing/upgrade-0.4-rehearsal.md).

**Release 0.5.0 notes** (spec §5; for the PR body and the GitHub release):
- The plain Taskwarrior route and the Allow Taskwarrior switch are gone. Taskwarrior is set up as a device: `prio taskwarrior`, or Set up Taskwarrior in the apps. A Taskwarrior set up the old way fails to sync (`401`) until it's set up again.
- The account API changed: `me`'s `allow_taskwarrior` is always `false` (kept for 0.4 clients, removed at 1.0), `POST account/api/taskwarrior` is gone, and so is the `taskwarrior` token scope.
- 0.3 keys and links, and upgrading from 0.3 directly, are gone: go through 0.4.x first. `PRIO_KEY_FORMAT=1` is no longer accepted.
- The account database moves to schema version 3: 0.4.0 can't open it afterwards. To roll back, restore the backup taken before the upgrade. Every account must be on key format 2 first.

**The owner's 0.5.0 runbook** (Task 13 writes the final version into the PR body; every step is the owner's, in their terminal):
1. `prio account` shows `key format: 2`.
2. Back up `<BASE_DOCKER_VOLUME_PATH>/prio-sync`.
3. Merge, tag `v0.5.0`, then merge the compose PR (prio-server and prio-web `0.5.0`, and the stale `PRIO_CLIENT_ID` comment in `prio.yaml`).
4. Run `bash <host>/update-now.sh`.
5. Check that the CLI, web and Pixel sync.
6. Install the 0.5.0 CLI and APK.

**The manual pass found one bug, fixed on the branch.** On Android the Account screen was a lazy `ListView`: the keyboard for a password prompt shrank it, the Encryption key and Taskwarrior sections were disposed mid-prompt, and a key replacement (or Set up Taskwarrior) finished with nothing shown. It bit whenever a token row pushed those sections low. The screen is now a `SingleChildScrollView` + `Column`, with a widget test that simulates the keyboard. The other `ListView` screens keep their state in their own `State` (inferred, not tested).

**Later, recorded by plan 6:**
- **Squashing migrations at 1.0.** At 1.0 the latest schema becomes the single starting point and the older upgrade steps are deleted. A server below a minimum schema version is then refused with "upgrade through the last 0.x release first". Possible, not now (owner, 2026-12-12). Also at 1.0: drop `"allow_taskwarrior": false` from the server's `me` (`accounts/api.rs`), kept only because 0.4 clients can't parse `me` without it.
- **Idea: repeating tasks with subtasks or deadlines.** Prio keeps Google's rules: a repeating task has no subtasks and no deadline, and a subtask can't repeat. That is a product rule, not a TaskChampion limit, so lifting it is a feature of its own.
- **Still deferred: sign-out reaching other devices faster** (from the owner's migration, below in "Deferred from plan 5"). Plan 6 didn't change it.

**Deferred from plan 6** (minors from its reviews; details in `.superpowers/sdd/2026-12-13-cleanup-0.5/progress.md`, which is excluded from git and exists only on this machine):
- **Local tasks uploaded into a different account** (owner: deferred, 2026-12-13). Signing out keeps the device's tasks; signing in to another account then uploads them there (seen in the manual pass with throwaway accounts). Proposed: remember which account the local data last synced with, and on a sign-in to a different account ask whether to add the tasks to it or remove them from the device (rather than keying local storage per account).
- CI: the `android-emulator (integration)` group's 900 s timeout has little margin. On #28 it timed out just as its tests passed; the re-run took 14 min. Raise the timeout or split the group.
- Server: the `sessions_decoy` index is now vestigial; a long doc line in `rotation.rs`; `api.rs` re-exports `KEY_FORMAT` without a doc.
- Core: the wasm and bridge `taskwarrior_settings` don't check that `client_id` is a UUID. CI must run the wasm browser test `taskwarrior_settings_are_the_cores` (chromedriver mismatch locally).
- CLI: `PRIO_KEY_FORMAT=1` is refused only when `PRIO_CLIENT_ID` is also set (otherwise it's ignored; the README says so); `prio taskwarrior`: the rotate notice is lost when the sessions read fails, and missing on the rejoin-failure and Unknown paths; a crash between creating the token and writing the file orphans the token; the old id is dropped after a non-404 revoke error; `absolute()` is computed twice; `account_cmd.rs` is large (the Taskwarrior block could be its own module).
- Web: the Taskwarrior notice isn't cleared after a key replacement; long lines in `core.ts:672` and `key.spec.ts`; a token is orphaned if `taskwarriorSettings` throws; `rpc.ts`'s `TASKWARRIOR_TOKEN` literal duplicates the core's `TOKEN_NAME`; one e2e test covers two scenarios; `errorText.ts` exports an unused `sentence`; the caret jumps to the end after a multi-line paste mid-text; the disabled Repeat icon's reason isn't `aria-describedby`; no e2e for the Repeat dialog's inline refusal and no unit test for its subtasks branch.
- Android: `SelectableText` lets the Taskwarrior settings be copied outside `copySecret` (as the key and token screens do); `account_screen.dart` is about 660 lines (the panel could be its own file); pasting a multi-line key through the IME's clipboard suggestion or a hardware Ctrl+V still glues the words (rare; tell the owner); Reschedule's `_repeatBlockedFor` catches `Object`; any `invalid_input` on a repeat patch is read as a repeat refusal; the partial-save test doesn't pin that the retry keeps the date; `fake_engine.dart` has a pointless string split.
- Spec calls for the owner to check: tokens made by the web or Android aren't revoked when Taskwarrior is set up again (only the CLI remembers its token); the Taskwarrior token never expires; password managers may offer to save the masked key field (check in the manual pass).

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

### B. Instant sync (built as 0.7.0)
**Spec:** [`specs/2026-12-13-instant-sync-b-design.md`](specs/2026-12-13-instant-sync-b-design.md) (the 2026-12-07 one is superseded). **Plan:** [`plans/2026-12-13-instant-sync-b.md`](plans/2026-12-13-instant-sync-b.md). Shipped as 0.7.0 and deployed (see "State of the world" for the owner's ntfy and relay setup). Tests: server, web, and the Android emulator scenario `instant_sync` in `apps/mobile/tool/e2e.sh`, which has its own CI group.

**Done means (Pixel):** with the app in the background, an edit on the web shows up within seconds, and a reminder set on the web for 2 minutes ahead fires on time; revoking the Pixel from the web shows it signed out within seconds; an open web tab shows a CLI edit within seconds.

**Known follow-ups from B** (none blocks the release):
- `apps/mobile/pubspec.yaml` has `dependency_overrides`: an empty local stub for `unifiedpush_linux` (the real one builds native code on every host) and `unifiedpush_android` pinned to 3.4.1 (3.5.1 needs AGP 9). Revisit when the Android Gradle plugin is upgraded; the override also downgrades a transitive `dbus` (0.8.1 to 0.7.15).
- Android: the Settings row's switch and subtitle can disagree while a change is pending; a push-app start racing a disable can register a distributor that the next start clears; a warm start doesn't repair a server-side registration drop until the daily refresh; a notification action waits forever on a hung sync guard.
- Web: the live-channel flag (`pushInfo`) is cached for the worker's life; the signed-session IndexedDB read repeats on each idle change; the 3 s e2e budget could flake on a slow runner.
- Server: the live-channel count is O(accounts) on connect; a login racing a password reset isn't notified (its stream closes on the liveness check); `prio-server admin` revokes and deletes don't push; a password change can still fail between setting the password and revoking (no transaction, as before); an expired registration inside the coalescing window still gets one push.
- Tests: several are regression guards rather than strict (the goodbye ordering, one time-based absence assert, no `main.dart` lambda tests); the About tests check text loosely.
- Not built, by decision: Google push (FCM) and Apple push, until the Play release and the iOS app.
- **CI's emulator is slow and noisy, and the `instant_sync` scenario is built for it** (it took five CI rounds):
  - Every `ui()` read answers the launcher's "isn't responding" dialog.
  - Text is typed again until the field holds it, because the keyboard can come up 4–9 s after the tap.
  - Fields are cleared with select-all plus delete (`clear_field`), because a run of DEL key events loses some in a Flutter field.
  - The screen dump writes `&` as `&amp;`.
  - Keep these in any new uiautomator steps.
- **Flaky core test:** `signup_for_a_taken_address_looks_identical` (`crates/prio-server/tests/email.rs`, timing) failed once on a loaded runner; a rerun passed.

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

### D. Accounts: username and password (done, and the owner is on 0.4.0; billing is next)
**Spec:** [`specs/2026-12-10-accounts-design.md`](specs/2026-12-10-accounts-design.md) (the brainstorm's answers are in it). **Plan 1:** [`plans/2026-12-10-accounts-1-server.md`](plans/2026-12-10-accounts-1-server.md); its "The five plans" list is the order:

1. **The server: done** (merged as PR #22). Plan 2 branches from `public/main`.
2. **Core and CLI: done** ([plan](plans/2026-12-10-accounts-2-core-cli.md); PR from `feat/accounts-core`). What it built is under "What plan 2 built" below.
3. **Web: done** ([plan](plans/2026-12-11-accounts-3-web.md); PR from `feat/accounts-web`). What it built is under "What plan 3 built" below.
4. **Android: done** ([plan](plans/2026-12-11-accounts-4-android.md); PR from `feat/accounts-android`). What it built is under "What plan 4 built" below.
5. **Deployment and migration: done** ([plan](plans/2026-12-12-accounts-5-deploy.md); PR from `feat/accounts-deploy`). What it did is under "What plan 5 did" below.

**Release 0.4.0 notes** (plan 5; also in its PR body):
- **Accounts:** email and password sign in, a separate encryption key decrypts. Devices are set up with a code from a signed-in device. Settings → Account and devices covers password, devices, agent tokens, the key and Taskwarrior.
- **0.3 keys and links are no longer accepted.** Upgrading a 0.3 server and its devices: [`docs/self-hosting.md#upgrading-from-03`](https://github.com/ROODAY/prio/blob/v0.4.0/docs/self-hosting.md#upgrading-from-03) (as of v0.4.0). One device signs in with a CLI built from the `migrate-from-0.3` tag, and the others are set up from it.
- **prio-push is renamed prio-server** (`ghcr.io/rooday/prio-server`) and now serves sync itself: no separate sync server. Old push registrations are lost; prio-push was never deployed.
- **`ALLOW_ANY_CLIENT` is gone.** A client id no account owns is refused; `admin orphans` lists such data.

**The owner's runbook** (every step is the owner's, in their own terminal; rehearsed on throwaway data in [`docs/testing/migration-0.3-rehearsal.md`](../testing/migration-0.3-rehearsal.md)):
1. Sync every device, then export from the 0.3.1 web app (**Settings → Data → Export**). The export is a plaintext copy of every task that needs no key or server, and 0.4.0 imports it.
2. Merge the compose PR after v0.4.0's images exist.
3. Right away, on the host, from the compose repo's root (pulled to the merge):
   ```sh
   docker stop prio-sync
   sudo cp -a <BASE_DOCKER_VOLUME_PATH>/prio-sync <BASE_DOCKER_VOLUME_PATH>/prio-sync.bak-0.3
   sudo chown -R 1000:1000 <BASE_DOCKER_VOLUME_PATH>/prio-sync
   bash intimidator/update-now.sh
   ```
   The copy is the way back: to undo the upgrade before step 4, revert the compose PR, put the copy back in place of the folder, and run `update-now.sh` again. Delete it once every device syncs on 0.4.0. Stop prio-sync first: its entrypoint chowns the folder back to its own uid (1092) whenever it starts. `update-now.sh` runs `up -d --remove-orphans`, which removes the old container. If the 05:00 auto-deploy runs before the chown, prio-server restart-loops with "unable to open database file" and changes nothing; this step then fixes it.
4. From the compose repo's root: `docker exec prio-server prio-server admin create-user <email> --client-id "$(sed -n 's/^PRIO_CLIENT_ID=//p' intimidator/.env)" --allow-taskwarrior`. Check that `admin orphans` then lists nothing.
5. Open the link it prints and set the password.
6. `cargo install --git https://github.com/ROODAY/prio --tag migrate-from-0.3 prio-cli --locked`, then `prio login --server https://prio.ts.rooday.com/sync --email <email>`.
7. Update the Pixel to 0.4.0, then **Set up with a code** from `prio pair`. The web app the same way.
8. `prio taskwarrior off`.
9. Install the 0.4.0 CLI (`cargo install --git https://github.com/ROODAY/prio --tag v0.4.0 prio-cli --locked`).
10. Once every device syncs on 0.4.0: `prio key rotate`. It moves the account to key format 2 and prints the new words in the owner's terminal. The web app and the Pixel are signed out; on each, **Sign in** with the password and the new words.

**What plan 1 built** (`crates/prio-server`, image `ghcr.io/rooday/prio-server`, operator docs in [`deploy/server/README.md`](../../deploy/server/README.md)):
- The TaskChampion sync protocol in-process (upstream `taskchampion-sync-server-core` 0.7.1) on its own SQLite storage in upstream's schema and file name, so a stock server's data directory opens as is. No separate sync server.
- Two sync routes behind a gate: the session route `<prefix>/s/<token>/v1/client/*` (the apps), and the plain route `<prefix>/v1/client/*` for Taskwarrior, open per account by the Allow Taskwarrior switch.
- `prio-server.sqlite3`: accounts (Argon2id passwords), device sessions and scoped agent tokens, invites, email links, pairing grants, pending rotations, push registrations keyed to sessions.
- The account API `<prefix>/account/api/*`: signup (`SIGNUP` closed/invite/open, with decoys for taken addresses while confirmation is on), login, sessions, tokens, password change, email verification and reset over SMTP, pairing, key rotation (`rotate/begin|commit|abort`, old id write-blocked meanwhile), account deletion with purge. Rate limits and link lifetimes are operator settings.
- The operator CLI `prio-server admin` (`create-user [--client-id] [--allow-taskwarrior]`, `invite`, `reset-link`, `disable`/`enable`, `delete --yes`, `list`, `orphans`) and an hourly sweeper (decoys, unconfirmed accounts without data, expired registrations).

**What plan 2 built:**
- **prio-core:**
  - `key` (24 words via the `bip39` crate, raw base64url, legacy `prio1:`; formats 1 and 2) and `pairing` (`prio://pair?server=&grant=&key=`, plus the legacy `prio://join`);
  - `sync::Session`, `session_url`, `redact` (tokens never reach errors), `check_key`;
  - `PrioError::{SignedOut, WrongKey, RotationInProgress, EmailUnconfirmed, Account}`;
  - `account::AccountApi` for every route;
  - `rejoin` (conflict-checked replay) with `JoinMode::Rejoin` and `Engine::rejoin`. Rejoin refuses an account that holds none of this device's synced tasks, and is refused while an upload is pending.
  - `strength` (zxcvbn, on with `native`, so it also ships in the Android library).
- **Store changes** (owner sign-off asked):
  - every write now stamps `modified` (ruling R6);
  - that turns on TaskChampion's 180-day expiry of deleted tasks on open (ruling R7);
  - repeat chains survive an expired successor.
- **The CLI:** `login`, `logout [--remove-data]`, session `sync [--rejoin|--keep-server]`, `join <code>`, `pair`, `account [delete]`, `password`, `devices [revoke]`, `token create|rm`, `key show`, `key rotate [--abort]`, `taskwarrior on|off`; plus the `PRIO_TOKEN`, `PRIO_KEY`, `PRIO_SERVER`, `PRIO_CLIENT_ID` and `PRIO_KEY_FORMAT` variables.
  - A `prio1:` device signs in with no key prompt and keeps its replica.
  - Rotation keeps the new key in `encryption.key.pending` until the commit's outcome is known.
  - `key-generate`, `key-set` and `key-info` are hidden legacy commands, kept for the web and Android e2e harnesses until plans 3–4.
- **Tests:** every core, CLI and bridge sync test runs against prio-server with seeded accounts.
  - The web fixture and `tool/e2e.sh` start prio-server with `ALLOW_ANY_CLIENT=true`, because the apps still sync over the plain route. Plans 3–4 remove that.
  - The web fixture fails when `PRIO_SYNC_TARGET` isn't a prio-server.
  - CI no longer starts a stock server, except the core job for prio-server's compat test.
- **Brand:** new icon and mark (`docs/brand/`, `tool/icons/render_icons.py`) on Android (launcher, themed layer, notification icon), web (favicons, top bar) and iOS.
- **Manual regression checklist:** [`docs/testing/manual-regression.md`](../testing/manual-regression.md). Run it at the end of each plan and record it in the PR.
- **Taskwarrior format 2:** a format-2 account's plain-route secret is the ASCII bytes of the 43-character string. Taskwarrior v3.4.1 sends `encryption_secret.as_bytes()` (`CmdSync.cpp`; `taskchampion-cpp/src/lib.rs:614`), so `prio taskwarrior on` prints a config that Taskwarrior can use.

**For plans 3–4:**
- **Don't rotate the owner's account before plans 3–4 ship.** `prio key rotate` turns Allow Taskwarrior off, and the web and Android apps sync over that plain route until then.
- The web's `parseJoinInput` matches `prio://` case-sensitively and accepts a server URL with `?`; Rust now refuses both. Align them in plan 3. (Done: plan 3 removed it.)
- The rejoin guard counts tasks, not lists. A device with synced lists but no live tasks could rejoin a different account and lose those lists locally (ruling R12).
- Android now clears its move-check mark when a sync fails, because `check_moved` answers `None` when the server is unreachable.
- The "N changes from this device were added" count counts the tasks and lists that got an edit, not Prio's internal meta record (ruling R8; the owner asked that the number never be higher than expected).
- The 180-day expiry of deleted tasks (ruling R7) is fixed inside TaskChampion, and the owner accepted it. Prio has no trash: a delete is final apart from the Undo snackbar.
- Engine tests still leak one `prio-join-*` and some `prio-wipe3-*` temp dirs per run.

**What plan 3 built:**
- **Server:** `POST account/api/password/check` (device session + password → `204`; the web's "Show encryption key" asks for it), `400 name_invalid` (device and token names are 1–100 characters after trimming, on `signup`, `login`, `pair/redeem` and `tokens`), and an invite survives a signup refused with `409 email_taken`. `Db::take_invite` (dead) is gone.
- **prio-core:**
  - `rotation`: key rotation's server sequence, shared by the CLI and the web (and Android next): `prepare` (sync, bare copy, `rotate/begin`, pull, upload under the new key; a best-effort abort on failure) returns `Prepared { pending, dropped_earlier }` or `PrepareError { stage, error, aborted, dropped_earlier }`; `commit` answers `Committed::{Done, Dropped, Unknown}`; `PendingKey` (redacted `Debug`) and `pending_outcome` settle a pending key by the account's client id.
  - `AccountApi::check_password`; `Engine::clear` (empties the replica: sign out and remove data); `ServerInfo`, `Me`, `SessionInfo`, `Grant` and `Strength` are serializable and exported to TypeScript.
  - `TokenExpiry::through_date`: one rule for a token's expiry date everywhere (the date is the last day the token works, in the device's zone; the CLI changed to match).
- **prio-wasm:** account and session primitives for the worker (session sync, join, rejoin, upload, probe, key check, rotate prepare/commit, pairing codes, key words). The `prio1:` bare-key ops are gone. The strength meter (zxcvbn) is its own lazily loaded wasm, `crates/prio-strength`, fetched only when a password screen asks for it.
- **The web worker** (orchestration in TypeScript, next to the scheduler):
  - Settings keys (IndexedDB `prio-settings`, worker only): `server`, `session` (stored last on sign-in), `account` (`{email, clientId, keyFormat}`), `encryptionKey`, `lastClientId`, `pendingKey`, `mode` (`local`), and `syncKey` (a 0.3.x `prio1:` key, read once to sign in without a key, then deleted; removed in plan 5: nothing reads it, and sign-out with data removal only deletes the slot). The token and the key never reach the page, except Show key (after the password), new key words, a setup code and a new agent token.
  - Sign-in is one pure state machine, `engine/signin.ts` (Vitest-tested with injected deps): the session is held in memory until every step succeeds, and revoked on cancel or failure. Its key comes from, in order: the one given, this account's pending key, a 0.3.x key of this account, the stored key, else a new key (signup, or an account with no data) or the key step. Steps: `password` (a pasted legacy `prio://join` link; removed in plan 5), `key`, `words`, `question`, `upload`, `upload_pending`, `unconfirmed`, `done`.
  - Sync statuses beyond plan 2's: `signed_out`, `email_unconfirmed`, `rotation_in_progress`, `rotation_unfinished`, `disabled`, `moved`. A device whose `lastClientId` differs from its account's client id joins instead of syncing (covers signup with email confirmation).
  - Ops that change the device's sync run one at a time in the worker; one refused because another runs (in any tab) answers the `busy` code.
- **The web UI:** Welcome (Create account, Sign in, Set up with a code, Use on this device only), the strength meter, Settings → Account and devices (password change, sign out with or without the device's data, delete account, devices and tokens with revoke, setup code with QR and countdown, Show and Replace encryption key, cancel an unfinished replacement, Taskwarrior), the signed-out and moved states (a signed-out device can also go local-only or remove its data), and the `#/verify`, `#/reset` and `#/signup` pages the server's links open. Changing server is signing out and signing in elsewhere; the Server → Change row is gone.
- **The moved notice deviates from the spec:** browsers hide a redirect's `Location` from scripts, so the web can't say where Prio moved. After a sync fails as unreachable, the worker checks `GET <server>/` for an opaque redirect, shows "Prio's server has moved. Reload this page to follow it." and stops syncing.
- **Tests:** the web e2e creates one account per test through the worker on a prio-server with `SIGNUP=open` and raised rate limits; `ALLOW_ANY_CLIENT` is gone from the web fixture (it stays for Android's `tool/e2e.sh` until plan 4). A 0.3.x migration test signs a `prio1:` device in (removed in plan 5).

**Plan 1's deferred plan-3 items, done in plan 3:** invites survive `409 email_taken`; names are bounded (`name_invalid`); the web explains the `pair` scope ("A token with pair can set up devices, which is as strong as a device."); `423 rotation_in_progress` offers to cancel the replacement; a late write's `401 signed_out` reads as signed out. Also from "For plans 3–4": the web's `parseJoinInput` is gone: setup codes and legacy `prio://join` links go through the core's parser.

**What plan 4 built** (Android; [plan](plans/2026-12-11-accounts-4-android.md); PR from `feat/accounts-android`):
- **The bridge** (`apps/mobile/rust`): the account API and key forms, pairing codes, strength, and session sync (`sync_session`, `join_session`, `probe_session`, rejoin, upload, key check). Errors carry an optional `code`, as the web's do. The `prio1:` sync, join and probe ops are gone.
- **Sign-in** is one Dart state machine, `account/signin.dart`, a port of the web's `engine/signin.ts` with the same key rules and steps. The session is held in memory until every step succeeds.
- **Session sync** (`account/session_sync.dart`) is shared by the app and the background task. The background never adopts a pending key or writes the account: it reports `rotationUnfinished`, and the app adopts on its next sync. Failures are judged against the adopted session.
- **Storage:** `SecretStore` (Android secure storage) holds the session token, the encryption key, a pending key and a 0.3.x legacy `prio1:` key. The legacy key is read once to sign in without a key, then deleted (removed in plan 5: the slot is only cleaned up on data removal, never read). The preferences hold `serverUrl`, `account`, `lastClientId` and `mode`. A 0.3.x device's sign-in starts at its key's server.
- **Statuses** as the web's: `signedOut`, `emailUnconfirmed`, `rotationInProgress`, `rotationUnfinished`, `disabled`, `moved`, plus `historyMismatch`, `uploadPending` and `unknownAccount` with their offers. A server move is followed through the session route.
- **UI:** Welcome (Create account, Sign in, Set up with a code, Use on this device only), the strength meter, the QR scan for setup codes, and Settings → Account and devices (password change, sign out with or without the device's data, delete account, devices and tokens with revoke, setup code with QR and countdown, Show and Replace encryption key through `prio_core::rotation`, cancel a replacement, Taskwarrior). The Server → Change row is gone. Copying a secret goes through one `copySecret()` helper.
- **Tests:** goldens for Settings on a session and Account and devices; `tool/e2e.sh` runs on accounts (no `ALLOW_ANY_CLIENT`) with the new `signin_codes_and_signout` scenarios and a new `accounts` group in CI.
- **Web e2e:** the 65 s wait in the local-only test is gone. `page.clock` can't reach the worker's 60 s sync timer: with the clock installed and 65 s run, 0 `/sync` requests happened; with a real 65 s wait, 1 did. So an e2e-only `testTick` request (gated on `VITE_E2E`, like `testNow` and `testTz`) runs the timer's callback once.
- **Docs:** the manual checklist's Android section and D now run on accounts (C2, C7, C10-C14, Android in D).

**What plan 5 did** ([plan](plans/2026-12-12-accounts-5-deploy.md)):
- **Deploy files:** `deploy/docker-compose.yml` and the Caddyfile run prio-server (service `server`, `/sync/*` stripped to it, data at `/data`, runs as uid 65532); `docs/self-hosting.md` is rewritten for accounts, with [Upgrading from 0.3](https://github.com/ROODAY/prio/blob/v0.4.0/docs/self-hosting.md#upgrading-from-03) (as of v0.4.0).
- **Legacy removed:** `prio1:` keys and `prio://join` links in core, CLI, wasm, bridge, web and Android (pasting one shows a "Prio 0.3" message); the hidden CLI commands `key-generate`, `key-set` and `key-info`, `--key`/`PRIO_SYNC_KEY` and `sync.key`; `SyncMode::Plain` in the apps; `ALLOW_ANY_CLIENT` in the server, CI and the tests (an old `.env` that sets it is ignored); `prio server <url>` (it points to `prio login --server`). Each client deletes a leftover 0.3 key (`sync.key`, `syncKey`, `prioKey`) after a sign-in and on removing the device's data.
- **Rehearsal:** the 0.3.1 → 0.4 upgrade, run on throwaway data, both the owner's bind-mount setup and the generic named volume, through to the key replacement: [`docs/testing/migration-0.3-rehearsal.md`](../testing/migration-0.3-rehearsal.md).
- **Release prep:** prio-server and prio-cli are `0.4.0` (`info` and the index page read it), the app is `0.4.0+3`.
- **Plan 4's manual-pass follow-ups:** a repeat's successor stays hidden until its date when its predecessor is deleted or gone from the index, not only when completed (un-completing a predecessor deletes its successor, so an open predecessor with an open successor is a stray and shows); the web's time list now works with a real mouse: the editor's click-outside handler treated the list's popper (its own portal) as outside, so a click saved and closed the editor before the time applied (e2e picks a time with `page.mouse`); Android has pull to refresh on a list's tasks on a synced device (not the Starred tab); and `session_sync_test`'s background test no longer depends on today's date.


**Deferred from plan 4** (minors from its reviews; details in `.superpowers/sdd/2026-12-11-accounts-4-android/progress.md`, which is excluded from git and exists only on this machine):
- `tool/e2e.sh` has Windows workarounds: `cli login` runs without `--key-stdin` (it hangs on `CONIN$`; stdin lines are read in the same order), and `PRIO_CODE` is base64url-encoded (`cmd.exe` splits the code at `&`; `e2eCode()` decodes it).
- No bridge test calls `probe_session` directly (the e2e `server_upload_and_switch` scenario does).
- A secret shown on Account (words, setup code) survives while a child page (Change password, Create token) covers it. It clears on Hide or when Account closes.
- A session revoked while a child page of Account is open is noticed on the next notify, not at once.
- An upgraded install keeps its stale `pendingUpload` SharedPreferences entry. Nothing reads it.
- Parked from plan 4's Task 4: the test `FakeEngine`'s sync ignores `failNext`; the `clear()` test doesn't assert the task is present first.

**For plan 4 (Android), as written before it was built:**
- Android needs the same ops as the web: sign-in (the same key rules and steps), pairing by QR, Settings → Account and devices, the statuses above, and key rotation through `prio_core::rotation` (don't re-implement the sequence). Remove `ALLOW_ANY_CLIENT` from `tool/e2e.sh` and from `docs/testing/manual-regression.md` and CONTRIBUTING then.
- The hidden CLI legacy commands (`key-generate`, `key-set`, `key-info`) stay until `tool/e2e.sh` stops using them.
- The rejoin guard still counts tasks, not lists (ruling R12, above).
- Until plan 4, the web and Android can't share an account: the manual pass's section D runs with the web and the CLI.
- Include a task (owner, 2026-12-11): replace `apps/web/e2e/onboarding.spec.ts`'s fixed 65 s wait past the worker's 60 s sync timer with Playwright's `page.clock`.

**Plan 2 checked end to end (2026-12-11)** against the `prio-server` image in WSL (`ALLOW_ANY_CLIENT`, `SIGNUP=open`), following the manual checklist:
- automated: `cargo test --workspace`, clippy and fmt (native and wasm), web unit tests (117) and Playwright on all browsers (522 passed, 4 skipped), `flutter test` (370 passed, 4 skipped);
- CLI by hand: A1–A8 all pass (signup and login, second device, key typo versus wrong key, pair and join with a reused code refused, rotation with the rejoin notice, revoke, logout keeps tasks, Taskwarrior on and off);
- web in Chrome: B1, B2, B4, B10 and B11 by hand; B3, B5–B7 and B9 through the e2e suite. B8 (web and CLI on one key, by hand) was skipped, because reading the key out of the page is off limits for the agent; the web e2e covers that path;
- Android emulator (API 36): all 8 `tool/e2e.sh` scenarios pass, plus C1–C6, C8 and C9 by hand (new launcher and notification icons; the themed-icon layer was not switched on in the launcher, and C7 is covered by `both_directions_with_cli`; onboarding, add, reminder with Mark completed and Reschedule, dark mode, no ANR). Running `sync` in one go used to hang on Windows; `tool/e2e.sh`'s exit trap now stops the second server before deleting its data dir.

**Checked end to end (2026-12-10)** against the `prio-server` image running in WSL, with today's (unchanged) clients:
- web: the Playwright suite (521 passed; the one failure, webkit `dnd.spec.ts:111`, is a flake that also fails on the stock server), and driven by hand in Chrome;
- Android: all 13 `tool/e2e.sh` scenarios on the emulator, and driven by hand;
- the migration path (`admin create-user --client-id … --allow-taskwarrior`): both apps sync both ways with the CLI; with Taskwarrior off they show the key as rejected, keep local tasks, retry once a minute without a busy loop, and resume losslessly when it's back on; a key no account owns is refused; a disabled account recovers after `admin enable`.
- Neither app has a push client yet, so the session-only `/push/register` changes nothing for them today.
- For plan 2: `apps/web/e2e/fixtures.ts` silently spawns a stock server when `PRIO_SYNC_TARGET` isn't reachable, so a run aimed at prio-server can quietly test the stock server. Make it fail instead when moving the test setups to prio-server.

**The deployment changes only when the owner runs the runbook** (in D, above). Until then their server runs 0.3.1 with the stock sync server.

**Deferred to later plans** (from plan 1's reviews; details in `.superpowers/sdd/2026-12-10-accounts-1-server/progress.md`, which is excluded from git and exists only on this machine):
- **Plan 3 (clients; plan 2 did the CLI side of the rest; all done in plan 3):** an invite is used up even when signup then fails with `409 email_taken`; `device_name` and token names are unbounded and may be empty; show what the `pair` scope means (a grant becomes a non-expiring device session, even from an expiring token); offer `rotate/abort` on `423 rotation_in_progress`; a late sync write from a session that a rotation commit revoked gets `401 signed_out` (not `403 wrong_client`), so the client's error mapping must treat it as signed out.
- **Left from plan 1 for later** (plan 5 did the legacy removal, the release note on prio-push's registrations, the version in `info`, and `WEB_URL` in the deploy files):
  - a client that disconnects after commit can miss a push;
  - **before public open signup:** a semaphore on sync writes and Argon2 (memory DoS, up to 512 × 19 MiB), and IPv6 rate-limit keys per /64 rather than per address;
  - the sweeper doesn't remove expired or used rows (tokens, invites, grants) or the push registrations of expired tokens;
  - a failed SMTP send's log line may include the address;
  - a failed purge at commit or delete leaves orphaned data (`admin orphans` lists it);
  - the global `sync_writes` lock pauses every account's writes during a purge;
- **Any plan (test hardening):** purge with a snapshot and of an unknown id; `urgency=low`; snapshots over 100 MiB; `ServerError::Other` → 500; signup rate limit, `413`, `TRUST_FORWARDED` end to end, password-check rate limit; rotation with an agent token or a wrong password on commit/abort, abort from a second device; a restart test with a real shutdown; the purge-failure path (500, account kept); the revoke-versus-register race (500); `admin list`'s session count includes expired tokens.

### Deferred from plan 5
- **Taskwarrior as a device; remove the Allow Taskwarrior switch and the plain route (owner, 2026-12-13).** The owner wants Taskwarrior to just work, with no switch. Today Taskwarrior syncs over the plain route `<prefix>/v1/client/*`, where the client id is the only credential: it can't be revoked short of a key rotation, so the route is off unless the account turns it on (and `prio key rotate` turns it off). Instead, `prio taskwarrior` creates an agent token with the `sync` scope and prints a taskrc whose `sync.server.url` is the session URL `<server>/s/<token>`, so Taskwarrior syncs on the session route like the apps: it is listed in Account and devices, can be revoked, and ends with a password change. Then remove the plain route, `allow_taskwarrior` (server column, `POST account/api/taskwarrior`, `admin create-user --allow-taskwarrior`, the `taskwarrior` scope, rotation's switch-off), `prio taskwarrior on|off`, and the Taskwarrior rows in the web and Android settings. First step: check that a real Taskwarrior 3.4 syncs with a session URL against a local prio-server (inferred, not yet checked: the apps already hand `…/s/<token>` to TaskChampion's own sync client, which Taskwarrior 3 is built on). Costs: after a password change or revoke, Taskwarrior needs a new config from `prio taskwarrior`; a Taskwarrior set up on the plain route stops (the owner has none). The secret stays the format-2 key string. Same server and CLI code as the item below, so the two can be one plan.
- **Remove key format 1 and the 0.3 upgrade path** (ready: the owner ran the runbook on 2026-12-13 and their account is on key format 2): `KeyFormat::Legacy` and its branches in core, server (`key_format` 1 and `admin create-user --client-id`'s format-1 default), wasm and bridge; the two 0.3 error-prefix checks (`KEY_FROM_03`, `LINK_FROM_03`) and the `STALE_03` cleanup constants (CLI `sync.key`, web `syncKey`, Android `prioKey`, with their deletes); `docs/self-hosting.md#upgrading-from-03`, which is where the `migrate-from-0.3` tag is named (the rehearsal record stays as history). Precondition: `prio account` on the owner's CLI shows `key format: 2` (`admin list` has no key-format column; the owner checks it).
- Minors from plan 5's reviews (details in `.superpowers/sdd/2026-12-12-accounts-5-deploy/progress.md`, which is excluded from git and exists only on this machine):
  - deploy: the compose healthcheck has no `start_period`; the SMTP comment doesn't mention escaping `$` as `$$`;
  - web: the stale 0.3 key's delete shares a `try` with the pending-key settle, so a throw there skips the settle until the next sync (Android the same); Android's `chooseLocalOnly` awaits the stale delete before setting local mode, so a secure-storage error blocks "Use on this device only"; no test for a failing stale delete; an upgraded Android install keeps its old prefs keys (nothing reads them);
  - CLI: no join-specific test for the stale-key delete (it shares the login path);
  - server: `sync/api.rs`'s `Option<SyncAccount>` extractor is now always `Some` (dead `None` arm);
  - owner runbook: `sed` passes quotes through if `intimidator/.env` quotes `PRIO_CLIENT_ID` (`create-user` then refuses the id loudly).
- **From the owner's migration (2026-12-13):**
  - The upgrade went as rehearsed: prio-server 0.4.0 opened the old data; the CLI signed in with its 0.3 key, the web and the Pixel were set up with codes, and `prio key rotate` moved the account to format 2 (new client id, `admin orphans` empty). Backups on the host: `/mnt/docker/prio-sync.bak-0.3` and `/mnt/docker/prio-sync.bak-0.3-final` (identical; delete once the owner is happy). `PRIO_CLIENT_ID` in `intimidator/.env` is no longer needed.
  - Sign-out after a rotation, revoke or password change isn't instant on other devices: a device learns it on its next sync. The Pixel still looked signed in when opened. The app syncs on resume and every 60 s (`SyncController.onResume`), so a likely cause (not checked) is the resume sync failing while Tailscale reconnects, then waiting 60 s. Consider a quick retry after an unreachable resume sync, and a push to the device's registration before its session is revoked.
  - The encryption key field (sign in, the key step) shows the words in clear text. Mask it like a password, with a show/hide toggle (web and Android).
- **From plan 5's manual pass** (none caused by plan 5):
  - All clients: prio-core's validation errors reach the UI with the `InvalidInput` Display prefix, e.g. "invalid input: a task with subtasks can't repeat" or "…can't have a deadline" (`crates/prio-core/src/error.rs:5`). Show the message without the prefix (same cause as plan 3's CLI "invalid input: invalid key: …" below).
  - Android: the task detail screen discards the draft on a second Back after a failed save (by design), so a refused repeat loses the other edits made in that visit. Consider keeping the draft, or saying it will be discarded.
  - Android: pull to refresh on the Starred tab (`StarredPage` in `apps/mobile/lib/src/ui/home/list_page.dart`; only list tabs have it). Cheap: the same `RefreshIndicator`, a scrollable empty state, one widget test.
  - Checked on the owner's Pixel after the upgrade (2026-12-13): dynamic colour follows the wallpaper; a timed reminder on the release build fired on the minute (exact alarm) and its Mark completed completed the task and synced; the owner set up the Pixel by scanning a setup code's QR (C10). Still unchecked: the themed icon (the owner's launcher has themed icons off).
  - The server ran natively in the pass, not in WSL Docker; the images are covered by CI's image jobs and the rehearsal.
  - WebKit e2e: `onboarding.spec.ts`'s "second browser with the words" and "set up with a code from another browser" hit the 30 s test timeout under local load (CI passed them). Mark them `test.slow()` if CI ever fails them.
  - CI: the Android Gradle build can fail on Maven Central's `429 Too Many Requests`; a rerun passes (the jobs already use `cache: gradle`; a cold cache still downloads).

### Known follow-ups (from A)
- **P1 (predates A):** fresh Prio devices can't join snapshot-only histories. Prio never creates one now that the guard exists.
- **Unfinished uploads:** the core keeps a local marker (`upload-pending.json` beside the database; its own IndexedDB on the web). While it's set, only the upload target or "Use the server's tasks" can sync. Rough edges:
  - when the retry finds someone else's data on the target (lost reply or crash right after the upload), the web shows idle and never syncs, and Android shows "Couldn't sync"; neither offers "Use the server's tasks" in place;
  - the marker's directory isn't fsynced after the rename;
  - while the marker is set, every sync probes inside the engine's owner task, so local commands queue behind a slow probe;
  - Android keeps the new address after a refused upload that changed nothing (the web puts the old one back).
- **The moved notice** appears only the next time Settings opens.
- **Other deferred minors** (details in `.superpowers/sdd/2026-12-10-server-url-setting/progress.md`):
  - (core and CLI items fixed in plan 2)
  - web: a `clearKey` versus fill-in race; `MismatchOffer` may show a raw error; the unknown-account status doesn't point to Change → Upload;
  - Android: a stale per-isolate prefs cache can let a late move overwrite a newer server; the join form's server field is filled only when empty; background and foreground upload retries may overlap; `tool/e2e.sh` doesn't fail when its second server never starts;

### Deferred from plan 3
Minor items from plan 3's reviews, left for later (details in `.superpowers/sdd/2026-12-11-accounts-3-web/progress.md`, which is excluded from git and exists only on this machine):
- Web: no feature-detect for `AbortSignal.timeout` (`crates/prio-wasm/src/http.rs`); Safari before 16 would read every request as offline.
- Web: non-network JS failures in `FetchHttp` are classed as `SyncUnreachable` (`crates/prio-wasm/src/http.rs`).
- Web: the setup-code countdown assumes 10 minutes; the `pair` reply carries no lifetime, so a server with a shorter `PAIRING_MINUTES` shows too long a countdown (`apps/web/src/account/PairPanel.tsx`; add `expires_in` to the reply).
- Web: `rejectedWhy` skips the `email_verified` plus `info.email_confirmation` and token-scope checks the CLI makes (`apps/web/src/engine/session.ts`).
- Web: `upload_pending` falls back to offering Merge when the `pendingUpload` lookup fails; a failed `serverInfo` hides Create account silently, with no retry (`apps/web/src/settings/SyncPanel.tsx`).
- Web: a duplicate "went through" notice after a failed rejoin and the scheduler's retry; a new tab may replay a held `keySettled`/`applied` as new (`apps/web/src/engine/core.ts`).
- Web tests: no e2e for the rotation's "earlier replacement" notice, the format-1 Taskwarrior message, or the Shell's changes-added snack; no test that `resolveSession`/`uploadSession` delete the pending key; no race test for backing out of a sign-in whose last step lands (`apps/web/src/account/SignInFlow.tsx` `run()`); the `routeSync` tests run on the dedicated-worker fallback, not the SharedWorker (Playwright can't see SharedWorker requests).
- prio-wasm and prio-strength: `parse()` errors include serde's text for non-secret inputs, and the strength inputs may quote the email (`crates/prio-wasm/src/lib.rs`, `crates/prio-strength/src/lib.rs`).
- prio-core: `Committed::Unknown(InvalidInput(OTHER_CLIENT_ID))` is a string sentinel; it could be its own variant (`crates/prio-core/src/rotation.rs`). A bad `key_format` from `me` after an adopt reads as `Unknown`.
- prio-server: `login` checks the device name before the rate limits (harmless; `crates/prio-server/src/accounts/api.rs`).
- Firefox e2e: Playwright's multi-element calls (`allTextContents`, `evaluateAll`) on the Show key words list crash the tab's content process every time (Playwright 1.65, Firefox 159; not on the onboarding words list); `apps/web/e2e/key.spec.ts` reads the words with one `evaluate`. A browser or driver bug, not the app's; recheck after a Playwright update.

**From plan 3's manual pass** (none caused by plan 3):
- Undo does nothing once the sync after an edit has run, about 2 seconds after it (`EDIT_SYNC_DELAY_MS` in `apps/web/src/engine/core.ts`; Android behaves the same). The snackbar still offers it.
- Web: "Delete all completed" shows a repeating task's hidden successor before its time.
- Web: typing straight after Enter in the add row can drop the next task's title (seen with zero-delay synthetic typing).
- Android: in the add sheet, the details icon shows the field but leaves the focus in the title.
- CLI: a bad key reads "invalid input: invalid key: …", one prefix too many.
- Web tests: no provider-level test that `EngineProvider` folds a one-shot `keySettled`/`applied` onto a state it hasn't rendered yet (`apps/web/src/engine/EngineProvider.tsx`).

### Smaller loose ends
- **Web download size pass (owner, 2026-12-11):** plan 3 moved the strength meter into its own lazily loaded wasm. Current sizes (`gzip -9`): main `prio_wasm_bg.wasm` 1,473,026 bytes, `prio_strength_bg.wasm` 976,131 bytes. The strength module costs about +309 KB gzip compared with living inside prio-wasm (it duplicates std, regex and serde_json and keeps its name section). `wasm-opt` has been off since `ec5435e`, with no recorded reason; turning it on needs the Binaryen download, which needs the owner's OK. The pass measures size **and** speed per option (wasm-opt levels, LTO, `opt-level = "s"` / `"z"`, `codegen-units`) on both wasm files, then looks at the React/MUI bundle and whether more screens (Settings, the account dialog, import) can load on demand.
- **Test suite speed pass (owner asked, 2026-12-11):** Playwright runs with `workers: 1` (since `d9e55b9`, reason unrecorded): about 180 tests × 3 browsers run serially, and each test's signup pays Argon2. `apps/web/e2e/migration.spec.ts`'s 2.5 s sleeps are pure waiting (onboarding.spec.ts's 65 s wait is a plan 4 task, below "For plan 4"). Consider parallel workers (check the shared sync server and fixed ports first), one account per file where the tests don't change it, and running fewer of the older UI specs on Firefox and WebKit.
- **Recoverable trash (deferred, owner's idea, 2026-12-11):** deleted tasks recoverable for a while before they expire. That needs Prio's own expiry, with its own window, in place of TaskChampion's fixed 180 days.
- **User-configurable colours (deferred, owner's idea, 2026-12-15):** let people choose the accent colour, and colours or theme in general, on web and Android. The default is Velvet's violet, set in `apps/web/src/theme.ts` and as `seedColor` in `apps/mobile/lib/src/ui/theme.dart`. Android also has a "Wallpaper colors" switch (off by default, shown on Android 12+), so decide there how a chosen accent and wallpaper colours fit together.
- **Licenses (audit 2026-12-11):** nothing blocks a paid hosting-only service. Third-party notices and an in-app licenses page shipped in 0.6.0 (#30). Still open:
  - `mobile_scanner` bundles Google's proprietary ML Kit into the APK (Google's terms, no F-Droid). Consider its unbundled variant or a ZXing-based scanner (parked with the F-Droid release);
  - published images carry GPL base-image parts (glibc, busybox): link to the upstream sources.
- **Reminders on a fresh Android 14+ install fire late** (about 2 minutes on the emulator): the app falls back to `inexactAllowWhileIdle` when exact alarms aren't granted, and Android denies `SCHEDULE_EXACT_ALARM` by default. This predates plan 2. Consider asking for the exact-alarm permission from the reminder UI.
- **Release-build check:** the emulator suite runs debug builds. Before a release, install the signed APK on the Pixel and check that a timed reminder fires and that Mark completed works (done for 0.4.0: create the task with `prio add --date` from the CLI, so nothing on the phone is tapped but the notification). A release-build `tool/e2e.sh` scenario would automate this.
- **`tool/e2e.sh` on a real phone:** `pm clear` and `pm list` need `--user 0`, and the perf scenario uninstalls a release install.
- **Unchecked on a real device:** importing a Takeout file through the system file picker.
- **Cleanup:** the `prio-ci-34` AVD and the API 34 image take disk space. Ask before deleting them, since they're the CI reproduction setup.

## Standing rules

Same as `handoff-phase4.md` → "Standing rules", plus:
- **Keep `Prio-Client` on `main` and clean;** the owner uses it. `git pull` there is fine. Do branch work in worktrees under `C:\Users\<you>\Code\worktrees\`. Never use Agent `isolation: "worktree"` (it nests inside Prio-Client).
- **Push only to `origin`** (github.com/ROODAY/velvet, formerly ROODAY/prio; old URLs redirect), never to `archive` (the archived Prio-App/prio). PRs are squash-merged, and `ci-ok` is a required check on `main`.
- **Commits are signed.** Don't push unsigned commits.
- **New dependencies need the owner's OK.**
- **Never handle the sync key.**
- **Never commit personal details:** real paths, serials, account names, IPs. Use placeholders.
- **The owner's real Google Tasks account is read-only.** Experiments use only the throwaway test account.
