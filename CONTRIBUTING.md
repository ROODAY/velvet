# Contributing to Prio

Thanks for your interest. Prio is mainly built by one person, so open an issue before starting anything large. That way we can agree on the approach before you spend time on it.

## Licensing

Prio is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only).

Before a contribution can be merged, you need to agree to the [Contributor License Agreement](CLA.md). You keep the copyright in your work. The agreement lets the maintainer also offer Prio under other terms, such as a paid hosted service. Tick the CLA box in the pull request template; you only do this once.

## Making a change

- Build and run the checks described under [Development](#development), for the parts you touched: Rust, web or Android.
- Keep pull requests focused: one change per PR, with tests for behaviour changes.
- The user experience follows Google Tasks closely. Where Prio deliberately differs, it is recorded in `docs/superpowers/phase2-differences.md` (web) and `phase3-differences.md` (Android). Please don't change look or behaviour without discussing it first.
- Never commit real personal data, such as a Google Takeout export, a sync key, or a keystore. Tests use synthetic fixtures only.

## Layout

```
crates/prio-core     Rust. Domain rules + engine over TaskChampion. The only place business logic lives.
crates/prio-wasm     Thin wasm-bindgen wrapper (IndexedDB storage).
crates/prio-cli      Thin CLI (SQLite storage).
apps/mobile          Flutter app (Android).
apps/web             React + TypeScript + Vite.
deploy/              Self-hosting stack (Docker Compose + Caddy); deploy/web is the web app image.
docs/                Self-hosting guide, screenshots, design and plans.
```

## Development

CI runs on every push and pull request (`.github/workflows/ci.yml`). Run the checks below locally before opening a PR: the Rust commands here, the web checks (see [Web app](#web-app)), and for the Android app `flutter analyze`, `flutter test`, and the emulator suite (see [Mobile app](#mobile-app-android)). Changes to core, sync, the server or a client's UI also get the manual pass in [docs/testing/manual-regression.md](docs/testing/manual-regression.md), recorded in the PR.

```sh
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo build -p prio-server && cargo test --workspace
```

The sync tests (prio-core, the CLI and the mobile bridge) each start their own prio-server from `target/debug/prio-server` (or `PRIO_SERVER_BIN`), with throwaway accounts in a temporary data directory, so build it first: `cargo build -p prio-server`. Without the binary they print a "skipping" line and pass, so a missing build looks like a green run; `cargo test --workspace -- --nocapture` shows the lines (cargo hides the output of passing tests). With a non-empty `CI` they fail instead. prio-server's compatibility test also needs the stock server: `cargo install taskchampion-sync-server --version 0.7.1 --locked`.

Building for wasm32 needs clang. On Windows, put the Android NDK's `llvm/prebuilt/windows-x86_64/bin` on `PATH` and set `CC_wasm32_unknown_unknown=clang` and `AR_wasm32_unknown_unknown=llvm-ar`. On Ubuntu, `apt-get install clang llvm`.

## Web app

Prerequisites: Rust (the pinned toolchain installs itself), `wasm-pack`, Node 22+, and clang for the wasm build (see above).

1. Start a sync server: `cargo build -p prio-server`, then `LISTEN=127.0.0.1:8080 DATA_DIR=<tmp> WEB_URL=http://web.test ALLOW_ANY_CLIENT=true target/debug/prio-server` (`ALLOW_ANY_CLIENT` opens the bare-key route the web app still uses; tests only).
2. From `apps/web`, `npm ci`, then either:
   - `npm run dev`: Vite dev server, proxying `/sync` to the sync server, or
   - `npm run build && npm run preview`: the production build. The proxy target defaults to `http://127.0.0.1:8080`; set `PRIO_SYNC_TARGET` to use another server.

   Open the printed URL. `build` runs `wasm-pack` first, so it needs the clang setup.
3. Pair with the CLI (the web app and the CLI must share a sync key):
   - CLI first: `prio key-generate <origin>/sync` (for example `http://127.0.0.1:5173/sync`), then paste the key under "Join with existing key" in the web app.
   - Web first: "Create new key" in the web app, then `prio key-set -` and paste the key on stdin. Then `prio sync`.
   - `prio join <key|-> [--merge | --keep-local | --keep-server]` is for the first sync of a device that already has tasks. It checks both sides first. If both have tasks it refuses to continue until you pick a flag: `--merge` keeps both, `--keep-local` replaces the server's tasks (and your other devices') with this device's, `--keep-server` discards this device's tasks. When no question is needed the flag is optional. It saves the key only after the join succeeds, in every mode, so a failed join leaves no key and can be retried. `prio sync` refuses a key from a different account than the device last synced with; use `join` to switch accounts. A plain `prio sync` on a never-synced device is a merge without the list fix-ups, so use `join` there.

Tests, from `apps/web`:

- `npm test`: vitest unit tests. `npm run lint` and `npm run typecheck` are part of the check.
- `npm run e2e`: Playwright in Chromium, Firefox and WebKit (`npx playwright install` once). It builds the app, starts its own prio-server on 127.0.0.1:8080 (`cargo build -p prio-server` first; `PRIO_SERVER_BIN` overrides the binary, and `PRIO_SYNC_TARGET` points it at an already running prio-server instead), and uses the `prio` CLI binary (`cargo build -p prio-cli` first). Port 4173 must be free or already serving this build.
- The `visual` project compares Chromium screenshots with the baselines in `e2e/__screenshots__/`. It runs by default only on Windows outside CI, or anywhere with `PRIO_VISUAL=1`. To regenerate after an intended UI change: `npx playwright test --project=visual --update-snapshots`, then review the changed images.

## Mobile app (Android)

Prerequisites: Flutter 3.38.6 stable (the version CI uses), the Android SDK with an emulator image, and Rust.

1. Start a sync server on the host: `cargo build -p prio-server`, then `LISTEN=127.0.0.1:8080 DATA_DIR=<tmp> WEB_URL=http://web.test ALLOW_ANY_CLIENT=true target/debug/prio-server`. The emulator reaches the host at `10.0.2.2:8080`, so a key whose server URL is `http://10.0.2.2:8080` works on the emulator.
2. Start an emulator (or plug in a device), then from `apps/mobile`: `flutter run`.
3. Sync, truthfully, because a key embeds its server URL and the debug build allows cleartext HTTP only to `10.0.2.2`:
   - **Single device on the emulator:** choose "Create new key" in the app and enter the server URL `http://10.0.2.2:8080`. This syncs the emulator with the local server only.
   - **Cross-device checks against a local server:** run `bash tool/e2e.sh <scenario>` (for example `smoke`). It is a test harness, not a pairing method: it generates its own CLI key and gives the phone `10.0.2.2` through the test-only `SYNC_URL` define.
   - **Real pairing between devices** (scan the QR in the web Settings, or "Join with existing key", or `prio key-set -` / `prio join` on the CLI) needs a server URL every device can reach, such as a [self-hosted](docs/self-hosting.md) `https://tasks.example.com/sync`.
4. Tests, from `apps/mobile`: `flutter analyze` and `flutter test --exclude-tags golden`. The golden screenshots are generated on Windows only (`flutter test --tags golden`; CI excludes them). On-device scenarios run through `bash tool/e2e.sh <scenario>` (for example `smoke`) against a running emulator and a sync server on 8080.

Release builds, signing and installing the APK are in [`apps/mobile/README.md`](apps/mobile/README.md). Where the app deliberately differs from Google Tasks: [`docs/superpowers/phase3-differences.md`](docs/superpowers/phase3-differences.md).

## Screenshots

The README and the website use the light and dark screenshots in `docs/images/`. They show only a synthetic demo set. Regenerate them on Windows after a visible UI change, and look at every image before committing it:

- **Web** (`web-board_*.png`): from `apps/web`, `npm run capture`. It builds the e2e version of the app (wasm tools as above), starts a sync server on 127.0.0.1:8099 if none answers there, seeds the demo tasks and takes the pictures (`e2e/marketing.capture.ts`).
- **Phone** (`phone-home_*.png`): from `apps/mobile`, `flutter test --tags marketing --update-goldens` (`test/goldens/marketing_golden_test.dart`).

## Releases

There is one version for the whole app: `version` in `apps/mobile/pubspec.yaml` (`X.Y.Z+build`). To release, bump it, merge, then tag `main` as `vX.Y.Z` and push the tag. The tag makes CI publish the web image (tags are listed in [`deploy/web/README.md`](deploy/web/README.md)). The signed Android APKs are built and attached to the GitHub release by hand. The full steps are in [`apps/mobile/README.md`](apps/mobile/README.md), under "Each release".

When a release changes what self-hosters run, update the image tags in `deploy/docker-compose.yml` in the same PR or right after it.

## Maintenance

- **Image updates in deployments:** the web image's tags are semver, so a deployment that pins `X.Y.Z` can let a tool such as Renovate propose the bumps.
- **Sync server upgrades:** read the [TaskChampion release notes](https://github.com/GothenburgBitFactory/taskchampion-sync-server/releases) before upgrading the sync server. A change to the sync protocol must reach `prio-core` (and a release of the apps) before the server moves, in `deploy/docker-compose.yml` and in any deployment.
