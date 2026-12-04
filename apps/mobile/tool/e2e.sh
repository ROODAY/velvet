#!/usr/bin/env bash
# Host-side driver for the on-device integration tests.
#   tool/e2e.sh <scenario>
# Needs: a running emulator/device (DEVICE, default emulator-5554), a
# taskchampion-sync-server on 127.0.0.1:8080 (the emulator sees it as
# 10.0.2.2:8080), cargo and flutter on PATH.
# The sync key is passed only through --dart-define and is never printed.
set -euo pipefail
set +x

SCENARIO="${1:?usage: tool/e2e.sh <scenario>}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
DEVICE="${DEVICE:-emulator-5554}"
SERVER_URL="${SERVER_URL:-http://127.0.0.1:8080}"
PHONE_URL="${PHONE_URL:-http://10.0.2.2:8080}"
APP_ID=app.prio
ADB="${ADB:-adb}"
# Git Bash would rewrite /sdcard-style arguments for adb.
export MSYS_NO_PATHCONV=1

(cd "$ROOT" && cargo build -q -p prio-cli)
PRIO="$ROOT/target/debug/prio"
[ -x "$PRIO" ] || PRIO="$ROOT/target/debug/prio.exe"

CLI_DIR="$(mktemp -d)"
# Native Windows programs need a Windows-style path.
CLI_DIR="$(cygpath -m "$CLI_DIR" 2>/dev/null || echo "$CLI_DIR")"
trap 'rm -rf "$CLI_DIR"' EXIT

cli() { "$PRIO" --data "$CLI_DIR" "$@"; }

# 1. A fresh key for the host server. The CLI stores it in its data dir.
cli key-generate "$SERVER_URL" > /dev/null
KEY="$(tr -d '[:space:]' < "$CLI_DIR/sync.key")"

# Start the app from a clean store.
"$ADB" -s "$DEVICE" shell pm clear "$APP_ID" > /dev/null 2>&1 || true

# 3. Runs one integration test on the device.
run_test() { # <file> <test name>
  (cd "$HERE" && flutter test "integration_test/$1" -d "$DEVICE" \
    --dart-define=PRIO_KEY="$KEY" --dart-define=SYNC_URL="$PHONE_URL" \
    --plain-name "$2")
}

case "$SCENARIO" in
  smoke)
    # 2. The CLI adds a task and syncs.
    cli add "From CLI" > /dev/null
    cli sync > /dev/null
    run_test smoke_test.dart opens_adds_syncs
    # 4. The phone's task reached the server.
    cli sync > /dev/null
    cli show | grep -q "From phone" || { echo "FAIL: 'From phone' not synced to the CLI" >&2; exit 1; }
    echo "smoke: ok"
    ;;
  *)
    echo "unknown scenario: $SCENARIO" >&2
    exit 2
    ;;
esac
