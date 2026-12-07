# Prio

Prio is a to-do app the owner controls end to end. It replaces Google Tasks as a daily driver: a faithful clone of the Google Tasks experience on Android, iOS and desktop web, with multi-device sync, self-hosted. Internals follow Taskwarrior (TaskChampion); the user experience follows Google Tasks.

The earlier Kotlin/Automerge Android app is archived at git tag `legacy-kotlin-automerge`.

## Layout

```
crates/prio-core     Rust. Domain rules + engine over TaskChampion. The only place business logic lives.
crates/prio-wasm     Thin wasm-bindgen wrapper (IndexedDB storage).
crates/prio-cli      Thin dev/admin CLI (SQLite storage).
apps/mobile          Flutter app (Android first; iOS builds in CI).
apps/web             React + TypeScript + Vite.
deploy/web           Dockerfile and nginx config for the web app image.
docs/                Design and plans.
```

`crates/prio-core`, `crates/prio-cli` (phase 1), `crates/prio-wasm` and `apps/web` (phase 2), and `apps/mobile` and `deploy/web` (phase 3) exist. The rest (prio-push, wake-up push, the public deploy profile) arrives in phase 4; see `docs/superpowers/handoff-phase4.md`.

A phase-1 CLI data dir (schema 1) is rejected with "schema 1 data: re-import" and must be re-imported.

## Development

CI runs on every push and pull request (`.github/workflows/ci.yml`). The `ios` job runs only when the workflow is started by hand, and iOS is not being worked on for now. Run the checks below locally before opening a PR: the Rust commands here, the web checks (see "Web app"), and for the Android app `flutter analyze`, `flutter test`, and the emulator suite (see "Mobile app").

```sh
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Sync-server tests read `PRIO_SYNC_URL`; they skip locally if it is unset. Run a server with:

```sh
taskchampion-sync-server --listen 127.0.0.1:8080 --data-dir <tmp>
PRIO_SYNC_URL=http://127.0.0.1:8080 cargo test --workspace
```

Building for wasm32 needs clang. On Windows, put the Android NDK's `llvm/prebuilt/windows-x86_64/bin` on `PATH` and set `CC_wasm32_unknown_unknown=clang` and `AR_wasm32_unknown_unknown=llvm-ar`. On Ubuntu, `apt-get install clang llvm`.

## Web app

Prerequisites: Rust (the pinned toolchain installs itself), `wasm-pack`, Node 22+, and clang for the wasm build (see above), plus `cargo install taskchampion-sync-server`.

1. Start a sync server: `taskchampion-sync-server --listen 127.0.0.1:8080 --data-dir <tmp>`.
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
- `npm run e2e`: Playwright in Chromium, Firefox and WebKit (`npx playwright install` once). It builds the app, starts a sync server if none listens on 127.0.0.1:8080, and uses the `prio` CLI binary (`cargo build -p prio-cli` first). Port 4173 must be free or already serving this build.
- The `visual` project compares Chromium screenshots with the baselines in `e2e/__screenshots__/`. It runs by default only on Windows outside CI, or anywhere with `PRIO_VISUAL=1`. To regenerate after an intended UI change: `npx playwright test --project=visual --update-snapshots`, then review the changed images.

## Mobile app (Android)

Prerequisites: Flutter 3.38.6 stable (the version CI uses), the Android SDK with an emulator image, Rust, and `taskchampion-sync-server`.

1. Start a sync server on the host: `taskchampion-sync-server --listen 127.0.0.1:8080 --data-dir <tmp>`. The emulator reaches the host at `10.0.2.2:8080`, so a key whose server URL is `http://10.0.2.2:8080` works on the emulator.
2. Start an emulator (or plug in a device), then from `apps/mobile`: `flutter run`.
3. Sync, truthfully, because a key embeds its server URL and the debug build allows cleartext HTTP only to `10.0.2.2`:
   - **Single device on the emulator:** choose "Create new key" in the app and enter the server URL `http://10.0.2.2:8080`. This syncs the emulator with the local server only.
   - **Cross-device checks against a local server:** run `bash tool/e2e.sh <scenario>` (for example `smoke`). It is a test harness, not a pairing method: it generates its own CLI key and gives the phone `10.0.2.2` through the test-only `SYNC_URL` define.
   - **Real pairing between devices** (scan the QR in the web Settings, or "Join with existing key", or `prio key-set -` / `prio join` on the CLI) needs a server URL every device can reach, such as the deployed `https://prio.rooday.com/sync`.
4. Tests, from `apps/mobile`: `flutter analyze` and `flutter test --exclude-tags golden`. The golden screenshots are generated on Windows only (`flutter test --tags golden`; CI excludes them). On-device scenarios run through `bash tool/e2e.sh <scenario>` (for example `smoke`) against a running emulator and a sync server on 8080.

Release builds, signing and installing the APK are in [`apps/mobile/README.md`](apps/mobile/README.md). Where the app deliberately differs from Google Tasks: [`docs/superpowers/phase3-differences.md`](docs/superpowers/phase3-differences.md).

## Deployment (owner's server)

Prio runs on intimidator, tailnet-only, through Traefik (`traefik-ts`) at **https://prio.rooday.com**. The compose definition is `intimidator/prio.yaml` in the owner's `docker-compose` repo (added by ROODAY/docker-compose#97).

| Service | Image | Route | Data |
|---|---|---|---|
| `prio-sync` | `ghcr.io/gothenburgbitfactory/taskchampion-sync-server:0.7.1` | `prio.rooday.com/sync` (prefix stripped, router priority 200) | `${BASE_DOCKER_VOLUME_PATH}/prio-sync`, backed up by Duplicacy with the rest of `/mnt/docker` |
| `prio-web` | `ghcr.io/rooday/prio-web:<X.Y.Z>` ([`deploy/web/README.md`](deploy/web/README.md)) | everything else on `prio.rooday.com` (priority 100) | none, static files only |

- **DNS:** Cloudflare, `prio.rooday.com` A → `<tailnet-ip>` (intimidator's tailnet IP), DNS only. Off the tailnet the name resolves but nothing answers.
- **Access:** the sync server accepts only `PRIO_CLIENT_ID` from `intimidator/.env`, and compose refuses to start the stack without it. The client id belongs to the key made with `prio key-generate --url https://prio.rooday.com/sync`. The key lives in the owner's password manager; every device joins with it (web Settings shows it as a QR for the phone).
- **Web image - **Releases:** one version for the whole app, `version` in `apps/mobile/pubspec.yaml` (`X.Y.Z+build`). To release: bump it, merge, then tag `main` as `vX.Y.Z` and push the tag (`git tag -s vX.Y.Z -m vX.Y.Z && git push public vX.Y.Z`). CI publishes the web image as `X.Y.Z`, `X.Y` and `latest`, and the signed APK is attached to the GitHub release by hand (see [`apps/mobile/README.md`](apps/mobile/README.md)). Pushes to `main` publish only `main` and `sha-<short>` images, for testing. The compose file pins `X.Y.Z`, and Renovate opens the bump PR. To publish by hand instead, build and push from a machine logged in to GHCR (`docker login ghcr.io` with a token that has `write:packages`): `docker build -f deploy/web/Dockerfile -t ghcr.io/rooday/prio-web:<X.Y.Z> .` from the repository root, then `docker push` that tag.** intimidator's timer deploys the compose repo's `main` daily at 05:00. To deploy at once, run `bash ./intimidator/update-now.sh` on intimidator.
- **Sync server upgrades:** Renovate proposes them. Read the TaskChampion release notes first: a sync-protocol change must reach `prio-core` before the server moves.
- **Android:** the signed release APK is built locally (see [`apps/mobile/README.md`](apps/mobile/README.md)) and installed by hand; there is no store listing.

## License

Prio is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only). You may self-host, modify and share it. If you offer a modified version to others over a network, you must make your modified source available to them. Contributions require agreeing to the [Contributor License Agreement](CLA.md); see [CONTRIBUTING.md](CONTRIBUTING.md).
