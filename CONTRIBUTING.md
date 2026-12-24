# Contributing to Velvet

Thanks for your interest. Velvet is mainly built by one person, so open an issue before starting anything large. That way we can agree on the approach before you spend time on it.

## Licensing

Velvet is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only).

Before a contribution can be merged, you need to agree to the [Contributor License Agreement](CLA.md). You keep the copyright in your work. The agreement is with Porple LLC, which maintains Velvet, and lets it also offer Velvet under other terms, such as a paid hosted service. Tick the CLA box in the pull request template; you only do this once.

## Making a change

- Build and run the checks described under [Development](#development), for the parts you touched: Rust, web or Android.
- Keep pull requests focused: one change per PR, with tests for behaviour changes.
- The user experience follows Google Tasks closely. Where Velvet deliberately differs, it is recorded in [`docs/differences-from-google-tasks/`](docs/differences-from-google-tasks/) (`web.md` and `android.md`). Please don't change look or behaviour without discussing it first.
- Never commit real personal data, such as a Google Takeout export, a sync key, or a keystore. Tests use synthetic fixtures only.

## Layout

```
crates/velvet-core     Rust. Domain rules + engine over TaskChampion. The only place business logic lives.
crates/velvet-wasm     Thin wasm-bindgen wrapper (IndexedDB storage).
crates/velvet-cli      Thin CLI (SQLite storage).
apps/mobile          Flutter app (Android).
apps/web             React + TypeScript + Vite.
apps/site            The website (Next.js, static HTML).
deploy/              Self-hosting stack (Docker Compose + Caddy); deploy/web is the web app image.
docs/                Self-hosting guide, screenshots, design and plans.
```

## Development

CI runs on every push and pull request (`.github/workflows/ci.yml`). A pull request runs only the jobs that its changes need: [`tool/ci_changes.sh`](tool/ci_changes.sh) holds the rules, and a path it doesn't know runs everything, so give a new folder a rule there. Pushes to `main` run everything. A change to `.github/` alone runs no tests, so start the workflow by hand on the branch (Actions → CI → Run workflow). A new on-device scenario goes in the list in [`apps/mobile/tool/ci_emulator.sh`](apps/mobile/tool/ci_emulator.sh), which divides them over the runners.

Run the checks below locally before opening a PR: the Rust commands here, the web checks (see [Web app](#web-app)), and for the Android app `flutter analyze`, `flutter test`, and the emulator suite (see [Mobile app](#mobile-app-android)). Changes to core, sync, the server or a client's UI also get the manual pass in [docs/testing/manual-regression.md](docs/testing/manual-regression.md), recorded in the PR.

```sh
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo build -p velvet-server && cargo test --workspace
```

The sync tests (velvet-core, the CLI and the mobile bridge) each start their own velvet-server from `target/debug/velvet-server` (or `VELVET_SERVER_BIN`), with throwaway accounts in a temporary data directory, so build it first: `cargo build -p velvet-server`. Without the binary they print a "skipping" line and pass, so a missing build looks like a green run; `cargo test --workspace -- --nocapture` shows the lines (cargo hides the output of passing tests). With a non-empty `CI` they fail instead. velvet-server's compatibility test also needs the stock server: `cargo install taskchampion-sync-server --version 0.7.1 --locked`.

Building for wasm32 needs clang. On Windows, put the Android NDK's `llvm/prebuilt/windows-x86_64/bin` on `PATH` and set `CC_wasm32_unknown_unknown=clang` and `AR_wasm32_unknown_unknown=llvm-ar`. On Ubuntu, `apt-get install clang llvm`.

## Web app

Prerequisites: Rust (the pinned toolchain installs itself), `wasm-pack`, Node (the version in `.node-version`; fnm and similar tools read it), and clang for the wasm build (see above).

1. Start a sync server: `cargo build -p velvet-server`, then `LISTEN=127.0.0.1:8080 DATA_DIR=<tmp> WEB_URL=http://localhost:5173 SIGNUP=open target/debug/velvet-server` (`SIGNUP=open` lets you create throwaway accounts from the web app).
2. From `apps/web`, `npm ci`, then either:
   - `npm run dev`: Vite dev server, proxying `/sync` to the sync server, or
   - `npm run build && npm run preview`: the production build. The proxy target defaults to `http://127.0.0.1:8080`; set `VELVET_SYNC_TARGET` to use another server.

   Open the printed URL. `build` runs `wasm-pack` first, so it needs the clang setup.
3. Create an account in the web app (the server field defaults to `<origin>/sync`). To add the CLI to it: Settings → Account and devices → Set up another device shows a setup code; run `velvet join '<code>'`, then `velvet sync`. Or sign the CLI in with `velvet login --server <origin>/sync --email <email>` and the account's 24 words.
   - `velvet join <code>` and `velvet login` ask how to combine tasks when both the account and the device have some (`--rejoin`, `--merge`, `--keep-local` or `--keep-server`). `--keep-local` replaces the account's tasks (and your other devices') with this device's; `--keep-server` discards this device's tasks.

Tests, from `apps/web`:

- `npm test`: vitest unit tests. `npm run lint` and `npm run typecheck` are part of the check.
- `npm run e2e`: Playwright in Chromium, Firefox and WebKit (`npx playwright install` once). It builds the app and runs two tests at a time (`VELVET_E2E_WORKERS` changes that). Each worker starts its own velvet-server, on 127.0.0.1:8080 and up (`cargo build -p velvet-server` first; `VELVET_SERVER_BIN` overrides the binary, and `VELVET_SYNC_TARGET` points it at an already running velvet-server instead), and uses the `velvet` CLI binary (`cargo build -p velvet-cli` first). Ports 8080 and 8081 must be free, and 4173 and 4174 free or already serving this build. To run the tests of two checkouts at once, give one of them other ports with `VELVET_SYNC_PORT` and `VELVET_E2E_APP_PORT`.
- The `visual` project compares Chromium screenshots with the baselines in `e2e/__screenshots__/`. It runs by default only on Windows outside CI, or anywhere with `VELVET_VISUAL=1`. To regenerate after an intended UI change: `npx playwright test --project=visual --update-snapshots=all` (without `=all`, images that differ only slightly keep their old version), then review the changed images.

## Mobile app (Android)

Prerequisites: Flutter (the version in `apps/mobile/.fvmrc`, which CI uses and fvm reads), the Android SDK with an emulator image, and Rust.

1. Start a sync server on the host: `cargo build -p velvet-server`, then `LISTEN=127.0.0.1:8080 DATA_DIR=<tmp> WEB_URL=http://web.test SIGNUP=open RATE_SIGNUP_PER_HOUR=100000 RATE_LOGIN_PER_MIN=100000 RATE_LOGIN_IP_PER_MIN=100000 RATE_PAIR_PER_MIN=100000 target/debug/velvet-server` (anyone may sign up; the raised limits are for `tool/e2e.sh`, which makes many accounts). The emulator reaches the host at `10.0.2.2:8080`, so sign up on the emulator with the server `http://10.0.2.2:8080`.
2. Start an emulator (or plug in a device), then from `apps/mobile`: `flutter run`. Debug builds are `app.velvettasks.debug`, labelled "Velvet debug", and profile builds `app.velvettasks.profile` ("Velvet profile"). They install beside the released app (`app.velvettasks`) and keep their own data, so testing on your own phone leaves your real tasks alone.
3. Sync, truthfully, because a setup code carries its server URL and the debug build allows cleartext HTTP only to `10.0.2.2`:
   - **Single device on the emulator:** choose "Create account" in the app and enter the server `http://10.0.2.2:8080`. This syncs the emulator with the local server only.
   - **Cross-device checks against a local server:** run `bash tool/e2e.sh <scenario>` (for example `smoke`). It is a test harness, not a pairing method: it signs up its own throwaway accounts, signs the CLI in, and hands the phone a setup code with its server moved to `10.0.2.2`.
   - **Real pairing between devices** ("Set up with a code" in the app, `velvet pair` and `velvet join` on the CLI) needs a server URL every device can reach, such as a [self-hosted](docs/self-hosting.md) `https://tasks.example.com/sync`.
4. Tests, from `apps/mobile`: `flutter analyze` and `flutter test --exclude-tags golden`. The golden screenshots are generated on Windows only (`flutter test --tags golden`; CI excludes them). On-device scenarios run through `bash tool/e2e.sh <scenario>` (for example `smoke`) against a running emulator and a sync server on 8080.

Release builds, signing and installing the APK are in [`apps/mobile/README.md`](apps/mobile/README.md). Where the app deliberately differs from Google Tasks: [`docs/differences-from-google-tasks/android.md`](docs/differences-from-google-tasks/android.md).

## Screenshots

The README and the website use the light and dark screenshots in `docs/images/`. They show only a synthetic demo set. Regenerate them on Windows after a visible UI change, and look at every image before committing it:

- **Web** (`web-board_*.png`): from `apps/web`, `npm run capture`. It builds the e2e version of the app (wasm tools as above), starts a sync server on 127.0.0.1:8099 if none answers there, seeds the demo tasks and takes the pictures (`e2e/marketing.capture.ts`).
- **Phone** (`phone-home_*.png`): from `apps/mobile`, `flutter test --tags marketing --update-goldens` (`test/goldens/marketing_golden_test.dart`).

## Releases

There is one version for the whole app: `version` in `apps/mobile/pubspec.yaml` (`X.Y.Z+build`). To release, bump it, merge, then tag `main` as `vX.Y.Z` and push the tag. The tag makes CI publish the web image (tags are listed in [`deploy/web/README.md`](deploy/web/README.md)). It also builds the signed Android APKs and attaches them to the GitHub release. The full steps are in [`apps/mobile/README.md`](apps/mobile/README.md), under "Each release".

When a release changes what self-hosters run, update the image tags in `deploy/docker-compose.yml` in the same PR or right after it.

## Maintenance

- **Image updates in deployments:** the web image's tags are semver, so a deployment that pins `X.Y.Z` can let a tool such as Renovate propose the bumps.
- **Sync protocol upgrades:** velvet-server embeds TaskChampion's sync server crate. Read the [TaskChampion release notes](https://github.com/GothenburgBitFactory/taskchampion-sync-server/releases) before bumping it. A change to the sync protocol must reach `velvet-core` (and a release of the apps) before the server moves, in `deploy/docker-compose.yml` and in any deployment.
