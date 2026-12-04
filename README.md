# Prio

Prio is a to-do app the owner controls end to end. It replaces Google Tasks as a daily driver: a faithful clone of the Google Tasks experience on Android, iOS and desktop web, with multi-device sync, self-hosted. Internals follow Taskwarrior (TaskChampion); the user experience follows Google Tasks.

The earlier Kotlin/Automerge Android app is archived at git tag `legacy-kotlin-automerge`.

## Layout

```
crates/prio-core     Rust. Domain rules + engine over TaskChampion. The only place business logic lives.
crates/prio-wasm     Thin wasm-bindgen wrapper (IndexedDB storage).
crates/prio-cli      Thin dev/admin CLI (SQLite storage).
apps/mobile          Flutter app (Android + iOS).
apps/web             React + TypeScript + Vite.
deploy/              docker-compose: taskchampion-sync-server + Caddy.
docs/                Design and plans.
```

`crates/prio-core`, `crates/prio-cli` (phase 1), `crates/prio-wasm` and `apps/web` (phase 2) exist. The rest arrive in later phases; see `docs/superpowers/handoff-phase3.md`.

A phase-1 CLI data dir (schema 1) is rejected with "schema 1 data: re-import" and must be re-imported.

## Development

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
