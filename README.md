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

`crates/prio-core` and `crates/prio-cli` exist (phase 1). The rest arrive in later phases; see `docs/superpowers/handoff-phase2.md`.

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
