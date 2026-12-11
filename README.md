<div align="center">

<img src="apps/web/public/icon-512.png" alt="" width="96" height="96">

# Prio

**Your tasks. Your server.**

A simple, fast to-do app with end-to-end encrypted sync.<br>
Android, web and command line. Self-hosted in minutes. Open source.

[![CI](https://github.com/ROODAY/prio/actions/workflows/ci.yml/badge.svg)](https://github.com/ROODAY/prio/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/ROODAY/prio?label=release)](https://github.com/ROODAY/prio/releases/latest)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)

[Website](https://prio.rooday.com) · [Self-host](docs/self-hosting.md) · [Download](https://github.com/ROODAY/prio/releases/latest) · [Contributing](CONTRIBUTING.md)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/web-board_dark.png">
  <img src="docs/images/web-board_light.png" alt="Prio's web app: three lists side by side, with dates, times, repeats, deadlines, subtasks and stars" height="300">
</picture>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/phone-home_dark.png">
  <img src="docs/images/phone-home_light.png" alt="Prio on Android: the My Tasks list with today's tasks, a repeating task and a trip with subtasks" height="300">
</picture>

</div>

## Why Prio

- **End-to-end encrypted sync.** Your devices encrypt every change with your sync key before it leaves them. The server only stores ciphertext.
- **Self-hosted, no accounts.** One Docker Compose file runs the web app and the sync server behind automatic HTTPS. Devices pair with a server address and a key, often by scanning a QR code.
- **Android, web and command line**, all built on the same Rust core.
- **Works offline.** Every device keeps its own copy of your tasks and syncs when it's back online.
- **Everything a to-do app needs:** dates and times with reminders, repeats, subtasks, stars, deadlines, multiple lists, and light and dark themes.

## Coming from Google Tasks?

Prio is a self-hosted alternative to Google Tasks, and its layout will feel familiar. Import your Google Takeout export (**Settings → Data** in the web app): lists, subtasks, stars and reminder times come along. Google's export doesn't include repeat rules, so the import lists your repeating tasks for you to set up again.

## Get started

### Self-host

On a machine with Docker and a domain pointing at it:

```sh
curl -fsSL -O https://raw.githubusercontent.com/ROODAY/prio/main/deploy/docker-compose.yml \
           -O https://raw.githubusercontent.com/ROODAY/prio/main/deploy/Caddyfile
echo "PRIO_DOMAIN=tasks.example.com" > .env
docker compose up -d
```

Then open `https://tasks.example.com` and choose **Create new key**. The [self-hosting guide](docs/self-hosting.md) covers adding devices, locking the server to your key, backups and upgrades.

### Android

Download `prio-<version>-arm64-v8a.apk` from the [latest release](https://github.com/ROODAY/prio/releases/latest) and install it (other APKs in the release are for older phones). Choose **Join with existing key** and scan the QR code from the web app's **Settings → Show key**. The QR code carries the server address and the key. To change the server later, use **Settings → Sync → Server**.

### Command line

Build it from source with a [Rust toolchain](https://rustup.rs) (the repository pins the version):

```sh
git clone https://github.com/ROODAY/prio && cd prio
cargo install --locked --path crates/prio-cli
```

Set the server address and join your key, reading the key from stdin so it stays out of your shell history:

```sh
prio server https://tasks.example.com/sync
prio key-set -    # paste the key, then Ctrl-D
prio sync
prio show
```

On a device that already has tasks, use `prio join -` instead: it asks before mixing two sets of tasks. `prio server` shows the saved server, and `prio server <url>` changes it after checking the address. `prio --help` lists every command.

## How it works

All of Prio's rules live in one Rust crate, `prio-core`, built on [TaskChampion](https://github.com/GothenburgBitFactory/taskchampion) (the storage and sync engine behind Taskwarrior). The Android app uses it through Flutter, the web app through WebAssembly, and the CLI natively. Devices sync through TaskChampion's [sync server](https://github.com/GothenburgBitFactory/taskchampion-sync-server), which only sees encrypted data.

```
Android --+                           +-- /sync/* --> taskchampion-sync-server
browser --+-- HTTPS --> your domain --+
CLI ------+                           +-- /*      --> prio-web (the web app)
```

## Contributing

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the layout, how to build and test each app, and the release process.

## License

Prio is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only).<br>
Contributions require agreeing to the [Contributor License Agreement](CLA.md).
