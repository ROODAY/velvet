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

Download `prio-<version>-arm64-v8a.apk` from the [latest release](https://github.com/ROODAY/prio/releases/latest) and install it (other APKs in the release are for older phones). Choose **Create account**, **Sign in**, or **Set up with a code** (paste a setup code, or scan its QR code, from **Settings → Account and devices → Set up another device** on a signed-in device). To use another server later, sign out in **Settings → Account and devices** and sign in there.

### Command line

Build it from source with a [Rust toolchain](https://rustup.rs) (the repository pins the version):

```sh
git clone https://github.com/ROODAY/prio && cd prio
cargo install --locked --path crates/prio-cli
```

Sign in to your server. `prio login` asks for your password and then your encryption key (the 24 words, or the 43-character form) in hidden prompts, so neither ends up in your shell history. On a new account, leave the key empty: Prio makes one and shows its 24 words once. Save them in your password manager; without them, nobody can recover your tasks.

```sh
prio login --server https://tasks.example.com/sync --email you@example.com
prio sync
prio show
```

Or skip the typing: run `prio pair` on a signed-in device, then `prio join` on the new one and paste the code. The code carries your key and works once, for 10 minutes. If both the account and this device already have tasks, `prio login` and `prio join` ask how to combine them (`--rejoin`, `--merge`, `--keep-local` or `--keep-server`).

| Command | What it does |
|---|---|
| `prio login [--server <url>] [--email <email>]` | Signs in. `--key-stdin` reads the key from a pipe; `--upload` sends this device's tasks to an account that has none on this server. |
| `prio logout [--remove-data]` | Signs this device out. Its tasks and key stay unless you add `--remove-data`. |
| `prio pair` / `prio join` | Shows a pairing code for another device / sets this device up with one. |
| `prio account` | Shows the server, email, client id, key format and Taskwarrior setting. Never the key. |
| `prio account delete` | Deletes the account and its tasks on the server, after your password. This device keeps its copy; export first with `prio export > tasks.json`. |
| `prio password [--keep <id>]` | Changes the password and signs out every other device and token, except those you keep. |
| `prio devices` / `prio devices revoke <id>` | Lists the account's devices and tokens / signs one out. |
| `prio token create <name> [--scope <scope>] [--expires 30\|90\|YYYY-MM-DD]` / `prio token rm <id>` | Creates an agent token, printed once with the settings an agent needs / removes it. Every token can sync; other scopes are `account:read`, `devices:write`, `tokens:write`, `pair` and `taskwarrior`. |
| `prio key show --yes-show-key [--raw]` | Prints the encryption key: the 24 words, or the 43-character form. |
| `prio key rotate` | Replaces the encryption key and shows the new words. Your other devices are signed out; sign in on each with the new words. Anyone who already synced with the old key keeps what they had, so a new key protects only what comes after. `--abort` cancels a replacement that didn't finish. |
| `prio taskwarrior on\|off` | Lets Taskwarrior sync with the account, and shows its `sync.server.url` and `sync.server.client_id` (the secret comes from `prio key show --raw --yes-show-key`), or cuts it off. |

For scripts and containers, set `PRIO_TOKEN` (an agent token from `prio token create`), `PRIO_KEY` (the key, in either form) and `PRIO_SERVER`; a token without `account:read` also needs the `PRIO_CLIENT_ID` and `PRIO_KEY_FORMAT` that `prio token create` prints. Then only the tasks (and the id of the account they sync with) are saved in the data directory. `prio server` shows the server, and `prio --help` lists every command.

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
