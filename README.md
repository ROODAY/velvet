<div align="center">

<img src="apps/web/public/icon-512.png" alt="" width="96" height="96">

# Velvet

**Your tasks. Your server.**

A simple to-do app for your phone and browser that works with Taskwarrior.<br>
End-to-end encrypted sync. Self-hosted in minutes. Open source.

[![CI](https://github.com/porplehq/velvet/actions/workflows/ci.yml/badge.svg)](https://github.com/porplehq/velvet/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/porplehq/velvet?label=release)](https://github.com/porplehq/velvet/releases/latest)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)

[Website](https://velvettasks.app) · [Self-host](docs/self-hosting.md) · [Download](https://github.com/porplehq/velvet/releases/latest) · [Contributing](CONTRIBUTING.md)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/web-board_dark.png">
  <img src="docs/images/web-board_light.png" alt="Velvet's web app: three lists side by side, with dates, times, repeats, deadlines, subtasks and stars" height="300">
</picture>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/phone-home_dark.png">
  <img src="docs/images/phone-home_light.png" alt="Velvet on Android: the My Tasks list with today's tasks, a repeating task and a trip with subtasks" height="300">
</picture>

</div>

## Why Velvet

[Taskwarrior](https://taskwarrior.org) is powerful, but it lives in a terminal. Apps like Google Tasks are on every device, but your data sits on someone else's server. Velvet gives you a simple app for phone and browser, with encrypted sync you can host yourself, that works with Taskwarrior.

- **Works with Taskwarrior.** Connect Taskwarrior 3.6 or later [as one more device](docs/self-hosting.md#taskwarrior), and changes sync both ways. Both are built on the same engine, [TaskChampion](https://github.com/GothenburgBitFactory/taskchampion). You don't need Taskwarrior to use Velvet.
- **End-to-end encrypted sync.** Your devices encrypt every change with your encryption key before it leaves them. The server only stores ciphertext.
- **Self-hosted, with accounts.** One Docker Compose file runs the web app and velvet-server behind automatic HTTPS. You sign in with an email and password, and your encryption key stays on your devices. Set up a phone or the CLI with a code or QR code from a signed-in device.
- **Android, web and command line**, all built on the same Rust core.
- **Local first.** Every device keeps its own copy of your tasks, works offline, and syncs when it's back online.
- **Reminders you can't miss.** On Android, a task can keep reminding you, every 5 minutes to every hour, until you mark it done.
- **Home screen widgets** on Android: a list, your agenda, and a button for a new task.
- **Everything a to-do app needs:** dates and times with reminders, repeats, subtasks, priorities, tags, stars, deadlines, search, multiple lists, and light and dark themes.

## Coming from Google Tasks?

Velvet is a self-hosted alternative to Google Tasks, and its layout will feel familiar. Import your Google Takeout export (**Settings → Data** in the web app): lists, subtasks, stars and reminder times come along. Google's export doesn't include repeat rules, so the import lists your repeating tasks for you to set up again.

## Get started

### Self-host

On a machine with Docker and a domain pointing at it:

```sh
curl -fsSL -O https://raw.githubusercontent.com/porplehq/velvet/main/deploy/docker-compose.yml \
           -O https://raw.githubusercontent.com/porplehq/velvet/main/deploy/Caddyfile
echo "VELVET_DOMAIN=tasks.example.com" > .env
docker compose up -d
```

Create your account with `docker compose exec server velvet-server admin create-user you@example.com`, open the link it prints to set a password, then open `https://tasks.example.com` and choose **Sign in**. On other devices choose **Sign in** or **Set up with a code** (from **Settings → Account and devices → Set up another device**). The [self-hosting guide](docs/self-hosting.md) covers signup modes, email, adding devices, backups, [upgrades](docs/self-hosting.md#upgrades) and [Taskwarrior](docs/self-hosting.md#taskwarrior).

### Android

Download `velvet-<version>-arm64-v8a.apk` from the [latest release](https://github.com/porplehq/velvet/releases/latest) and install it (other APKs in the release are for older phones). Choose **Create account**, **Sign in**, or **Set up with a code** (paste a setup code, or scan its QR code, from **Settings → Account and devices → Set up another device** on a signed-in device). To use another server later, sign out in **Settings → Account and devices** and sign in there.

### Command line

Build it from source with a [Rust toolchain](https://rustup.rs) (the repository pins the version):

```sh
git clone https://github.com/porplehq/velvet && cd velvet
cargo install --locked --path crates/velvet-cli
```

Sign in to your server. `velvet login` asks for your password and then your encryption key (the 24 words, or the 43-character form) in hidden prompts, so neither ends up in your shell history. On a new account, leave the key empty: Velvet makes one and shows its 24 words once. Save them in your password manager; without them, nobody can recover your tasks.

```sh
velvet login --server https://tasks.example.com/sync --email you@example.com
velvet sync
velvet show
```

Or skip the typing: run `velvet pair` on a signed-in device, then `velvet join` on the new one and paste the code. The code carries your key and works once, for 10 minutes. If both the account and this device already have tasks, `velvet login` and `velvet join` ask how to combine them (`--rejoin`, `--merge` or `--keep-server`). If this device last synced with a different account, they first ask what to do with its tasks (add them to the new account, remove them from this device, or cancel); without a terminal, pass `--add-local-tasks` or `--remove-local-tasks`, or the command refuses before anything is uploaded.

| Command | What it does |
|---|---|
| `velvet login [--server <url>] [--email <email>]` | Signs in. `--key-stdin` reads the key from a pipe; `--upload` sends this device's tasks to an account that has none on this server. `--add-local-tasks` / `--remove-local-tasks` answer the question about tasks from another account (`velvet join` takes them too). |
| `velvet logout [--remove-data]` | Signs this device out. Its tasks and key stay unless you add `--remove-data`. |
| `velvet pair` / `velvet join` | Shows a pairing code for another device / sets this device up with one. |
| `velvet account` | Shows the server, email, client id and key format. Never the key. |
| `velvet account delete` | Deletes the account and its tasks on the server, after your password. This device keeps its copy; export first with `velvet export > tasks.json`. |
| `velvet restore <file>` | Brings a `velvet export` backup back into an empty data directory that isn't signed in (`--data <folder>` picks one). Then sign in with `velvet login`. |
| `velvet password [--keep <id>]` | Changes the password and signs out every other device and token, except those you keep. |
| `velvet devices` / `velvet devices revoke <id>` | Lists the account's devices and tokens / signs one out. |
| `velvet token create <name> [--scope <scope>] [--expires 30\|90\|YYYY-MM-DD]` / `velvet token rm <id>` | Creates an agent token, printed once with the settings an agent needs / removes it. Every token can sync; other scopes are `account:read`, `devices:write`, `tokens:write` and `pair`. |
| `velvet key show --yes-show-key [--raw]` | Prints the encryption key: the 24 words, or the 43-character form. |
| `velvet key rotate` | Replaces the encryption key and shows the new words. Your other devices and tokens are signed out, Taskwarrior too; sign in on each with the new words. Anyone who already synced with the old key keeps what they had, so a new key protects only what comes after. `--abort` cancels a replacement that didn't finish. |
| `velvet taskwarrior [--print] [--yes]` | Sets Taskwarrior (3.6 or later) up as a device: a token that can only sync, its settings in `taskwarrior.rc` in the data directory, and an `include` line for it in your taskrc (`--yes` adds it without asking). `--print` prints the settings instead, for a Taskwarrior elsewhere (or in WSL, when this `velvet` runs on Windows); a `taskwarrior.rc` already in the data directory is updated too, so it keeps working. Every run, `--print` included, makes a new token and removes the previous run's, which signs out the Taskwarrior that used it. See [Taskwarrior](docs/self-hosting.md#taskwarrior). |

For scripts and containers, set `VELVET_TOKEN` (an agent token from `velvet token create`), `VELVET_KEY` (the key, in either form) and `VELVET_SERVER`; a token without `account:read` also needs the `VELVET_CLIENT_ID` that `velvet token create` prints. `VELVET_KEY_FORMAT` is optional: `2` is the only format. It is read only when the account comes from `VELVET_CLIENT_ID`, and a value other than `2` is refused then. Then only the tasks (and the id of the account they sync with) are saved in the data directory. `velvet server` shows the server, and `velvet --help` lists every command.

## How it works

All of Velvet's rules live in one Rust crate, `velvet-core`, built on [TaskChampion](https://github.com/GothenburgBitFactory/taskchampion) (the storage and sync engine behind Taskwarrior). The Android app uses it through Flutter, the web app through WebAssembly, and the CLI natively. Devices sync through velvet-server, which speaks TaskChampion's sync protocol and only sees encrypted data.

```
Android --+                           +-- /sync/* --> velvet-server
browser --+-- HTTPS --> your domain --+
CLI ------+                           +-- /*      --> velvet-web (the web app)
```

## Roadmap

Not all of Taskwarrior's features are in Velvet's apps yet. Velvet keeps that data intact, so you can still use it from Taskwarrior.

- **Next:** quick add, Today and Upcoming views
- **Later:** dependencies, annotations, filters and urgency, an iOS app

## Contributing

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for the layout, how to build and test each app, and the release process.

## License

Velvet is an independent project. It isn't affiliated with or endorsed by the Taskwarrior project or Google.

Copyright © 2026 Porple LLC.<br>
Velvet is licensed under the [GNU Affero General Public License v3.0](LICENSE) (AGPL-3.0-only).<br>
Contributions require agreeing to the [Contributor License Agreement](CLA.md).

### Third-party licenses

- Rust crates: [web app](apps/web/public/licenses-rust.txt) (WebAssembly) and [Android app](apps/mobile/assets/licenses-rust.txt). Both files are generated by `tool/licenses/generate.sh` ([cargo-about](https://github.com/EmbarkStudios/cargo-about) 0.9.3), and CI fails if they are out of date.
- JavaScript packages: the web build writes `licenses-npm.txt` next to the app (Settings, About, links to both files). The Android app's Dart and Flutter packages appear in Settings, About, Open-source licenses.
- The Android app's QR scanner (`mobile_scanner`) bundles Google's ML Kit barcode scanning, which is proprietary software under [Google's terms](https://developers.google.com/ml-kit/terms), not an open-source license.
- Docker images are built on these upstream images, each under its own licenses: [`rust`](https://github.com/rust-lang/docker-rust) (build stage only), [`gcr.io/distroless/cc-debian12`](https://github.com/GoogleContainerTools/distroless) (the server image; Debian packages, see [their copyright files](https://www.debian.org/legal/licenses/)), and [`nginxinc/nginx-unprivileged`](https://github.com/nginx/docker-nginx-unprivileged) (the web image; nginx and Alpine Linux).
