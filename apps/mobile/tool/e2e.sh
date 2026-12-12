#!/usr/bin/env bash
# Host-side driver for the on-device integration tests.
#   tool/e2e.sh <scenario>
# Needs: a running emulator/device (DEVICE, default emulator-5554), cargo and
# flutter on PATH, and a prio-server on 127.0.0.1:8080 (the emulator sees it
# as 10.0.2.2:8080) open to signups, with the rate limits raised and without
# ALLOW_ANY_CLIENT:
#   LISTEN=127.0.0.1:8080 DATA_DIR=<dir> WEB_URL=http://web.test SIGNUP=open \
#   RATE_SIGNUP_PER_HOUR=100000 RATE_LOGIN_PER_MIN=100000 \
#   RATE_LOGIN_IP_PER_MIN=100000 RATE_PAIR_PER_MIN=100000 \
#   target/debug/prio-server
# For migration_from_0_3 (it runs `prio-server admin` on it), export that
# DATA_DIR as E2E_SERVER_DATA_DIR: a dedicated name, so a DATA_DIR set for
# some other server is never touched. Without it the scenario is skipped,
# or fails on CI (CI=true). The scenarios that
# start a second server use target/debug/prio-server (cargo build -p
# prio-server).
# Every account is a throwaway one (POST account/api/signup). The CLI, the
# second device, signs in with `prio login`; the phone signs in through the
# app's sign-in machine, with a setup code from `prio pair` or with an email
# and password. Codes, keys, session tokens and the password reach the phone
# only through --dart-define or adb, are never printed, and must not appear
# in the device log (check_logcat, after each scenario).
set -euo pipefail
set +x

SCENARIO="${1:?usage: tool/e2e.sh <scenario>}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
DEVICE="${DEVICE:-emulator-5554}"
SERVER_URL="${SERVER_URL:-http://127.0.0.1:8080}"
PHONE_URL="${PHONE_URL:-http://10.0.2.2:8080}"
# The host server's data dir, for `prio-server admin` (migration_from_0_3).
SERVER_DATA_DIR="${E2E_SERVER_DATA_DIR:-}"
APP_ID=app.prio
ADB="${ADB:-adb}"
# Git Bash would rewrite /sdcard-style arguments for adb.
export MSYS_NO_PATHCONV=1
# The CLI would take it as the account's key.
unset PRIO_KEY PRIO_TOKEN

(cd "$ROOT" && cargo build -q -p prio-cli)
PRIO="$ROOT/target/debug/prio"
[ -x "$PRIO" ] || PRIO="$ROOT/target/debug/prio.exe"
prio_server() {
  PS="$ROOT/target/debug/prio-server"
  [ -x "$PS" ] || PS="$ROOT/target/debug/prio-server.exe"
  [ -x "$PS" ] || fail "prio-server not built: cargo build -p prio-server"
}

CLI_DIR="$(mktemp -d)"
# Native Windows programs need a Windows-style path.
CLI_DIR="$(cygpath -m "$CLI_DIR" 2>/dev/null || echo "$CLI_DIR")"
# This run's secrets, one per line, for check_logcat. Never printed.
SECRETS="$CLI_DIR/secrets"
: > "$SECRETS"
# The password of every account this script makes.
PASSWORD='e2e-correct-horse-battery-staple-41'
secret() { [ -z "$1" ] || printf '%s\n' "$1" >> "$SECRETS"; }
secret "$PASSWORD"

# The CLI is the second device. CLI_DATA names its data dir; new_account
# switches to a fresh one, signed in to a new account.
CLI_DATA="$CLI_DIR"
cli() { "$PRIO" --data "$CLI_DATA" "$@"; }

EXTRA_DIRS=()
# A new temp dir, removed at exit: NEW_DIR. (Not in a $(...): the list
# would not keep it.)
new_dir() {
  NEW_DIR="$(mktemp -d)"
  NEW_DIR="$(cygpath -m "$NEW_DIR" 2>/dev/null || echo "$NEW_DIR")"
  EXTRA_DIRS+=("$NEW_DIR")
}
# Stop the second server before removing its data dir: on Windows its open
# database can't be deleted, and a failed rm must not end the trap early.
trap '{ [ -z "${SERVER2_PID:-}" ] || { kill "$SERVER2_PID"; wait "$SERVER2_PID"; }; } 2> /dev/null || true; rm -rf "$CLI_DIR" ${EXTRA_DIRS[@]+"${EXTRA_DIRS[@]}"} 2> /dev/null || true; [ -z "${TZ_RESTORE:-}" ] || "$ADB" -s "$DEVICE" shell cmd alarm set-timezone "$TZ_RESTORE" > /dev/null 2>&1 || true' EXIT

uuid() {
  cat /proc/sys/kernel/random/uuid 2> /dev/null ||
    printf '%04x%04x-%04x-%04x-%04x-%04x%04x%04x\n' $RANDOM $RANDOM $RANDOM $RANDOM $RANDOM $RANDOM $RANDOM $RANDOM
}
new_email() { echo "t-$(uuid)@example.test"; }
# The string field $1 of the CLI's (pretty) JSON on stdin.
json_field() { sed -n -E "s/^ *\"$1\": *\"([^\"]*)\".*/\1/p" | head -1; }

# Remembers the secrets the CLI at $1 (default CLI_DATA) holds: its key (the
# words and the raw form) and its session token.
remember_cli() {
  local d="${1:-$CLI_DATA}" w r
  [ -f "$d/encryption.key" ] || return 0
  w="$("$PRIO" --data "$d" --json key show --yes-show-key 2> /dev/null | json_field words)" || w=
  r="$("$PRIO" --data "$d" --json key show --yes-show-key --raw 2> /dev/null | json_field raw)" || r=
  secret "$w"
  secret "$r"
  [ ! -f "$d/session.token" ] || secret "$(tr -d '[:space:]' < "$d/session.token")"
}

# A new account on the server at $1 (default SERVER_URL): signed up with
# curl, then the CLI, in a new data dir (CLI_DATA), signed in with a new key.
# Sets EMAIL.
new_account() {
  local server="${1:-$SERVER_URL}"
  new_dir
  CLI_DATA="$NEW_DIR"
  EMAIL="$(new_email)"
  curl -sf -m 30 -X POST "$server/account/api/signup" \
    -H 'content-type: application/json' \
    -d "{\"email\":\"$EMAIL\",\"password\":\"$PASSWORD\",\"device_name\":\"e2e signup\"}" > /dev/null ||
    fail "signup on $server failed (start it with SIGNUP=open and the raised limits, see the header)"
  # No terminal: the prompts read stdin, the password first; the empty key
  # answer makes a new key (the account has no tasks).
  printf '%s\n\n' "$PASSWORD" |
    cli login --server "$server" --email "$EMAIL" > /dev/null 2> "$CLI_DIR/login.err" ||
    { cat "$CLI_DIR/login.err" >&2; fail "prio login on $server failed"; }
  cli sync > /dev/null
  remember_cli
}

# A setup code from the CLI at CLI_DATA (`prio pair`), for its server as the
# host reaches it: HOST_CODE.
host_code() {
  HOST_CODE="$(cli --json pair | json_field code)"
  [ -n "$HOST_CODE" ] || fail "prio pair gave no code"
  secret "$HOST_CODE"
}
# encodeURIComponent, as prio-core's pairing.rs writes the code's server.
url_encode() {
  local s="$1" out='' c i
  for ((i = 0; i < ${#s}; i++)); do
    c="${s:i:1}"
    case "$c" in
      [A-Za-z0-9._~*\'\(\)!-]) out+="$c" ;;
      *) out+="$(printf '%%%02X' "'$c")" ;;
    esac
  done
  printf '%s' "$out"
}
url_decode() { printf '%b' "${1//%/\\x}"; }
# Prints the code $1 with its server moved from $2 to $3 (the server
# parameter decoded, swapped, encoded again).
code_for() {
  local code="$1" from="$2" to="$3" head rest v
  head="${code%%\?*}?"
  rest="${code#*\?}"
  case "$rest" in server=*) ;; *) fail "the code does not start with its server" ;; esac
  v="${rest#server=}"
  rest="${v#*&}"
  v="$(url_decode "${v%%&*}")"
  case "$v" in "$from"*) ;; *) fail "the code's server is not $from" ;; esac
  printf '%s' "${head}server=$(url_encode "$to${v#"$from"}")&$rest"
}
# A setup code for the phone, its server as the phone reaches it: PHONE_CODE.
phone_code() {
  host_code
  PHONE_CODE="$(code_for "$HOST_CODE" "$SERVER_URL" "$PHONE_URL")"
  [ -n "$PHONE_CODE" ] || fail "couldn't move the code to $PHONE_URL"
  secret "$PHONE_CODE"
}
# The setup code the phone left in e2e-code, for the host's server $1 (the
# phone's is $2): PHONE_LEFT.
code_from_phone() { # <host server> <phone server>
  local c
  c="$(adb_ shell run-as "$APP_ID" cat files/e2e-code | tr -d '\r\n')"
  [ -n "$c" ] || fail "the phone left no setup code"
  secret "$c"
  PHONE_LEFT="$(code_for "$c" "$2" "$1")"
  [ -n "$PHONE_LEFT" ] || fail "couldn't move the phone's code to $1"
  secret "$PHONE_LEFT"
}
# Signs a new CLI data dir (CLI_DATA) in with the setup code $1.
cli_join() {
  new_dir
  CLI_DATA="$NEW_DIR"
  printf '%s\n' "$1" | cli join - > /dev/null 2> "$CLI_DIR/join.err" ||
    { cat "$CLI_DIR/join.err" >&2; fail "prio join failed"; }
  remember_cli
}
# A second, empty CLI replica of the current account, joined with a code
# from CLI_DATA: what the server holds. Sets REPLICA (CLI_DATA stays).
fresh_replica() {
  local keep="$CLI_DATA"
  host_code
  cli_join "$HOST_CODE"
  REPLICA="$CLI_DATA"
  CLI_DATA="$keep"
}
# Hands the running test the file e2e-host-<name> holding $2 (marker.dart
# `hostSignal`); written aside first, so the test never reads half of it.
host_signal() { # <name> [content]
  printf '%s' "${2:-}" |
    adb_ shell run-as "$APP_ID" sh -c "'cat > files/e2e-host-tmp && mv files/e2e-host-tmp files/e2e-host-$1'"
}
# Fails the scenario if the device log holds a secret of this run: an
# account's key (words or raw), a session token the CLI holds, a setup code
# or the password. The match is never printed.
check_logcat() {
  local d log
  # The CLIs' keys now too (a rotation replaced one).
  for d in "$CLI_DIR" ${EXTRA_DIRS[@]+"${EXTRA_DIRS[@]}"}; do remember_cli "$d"; done
  log="$CLI_DIR/logcat.txt"
  adb_ logcat -d > "$log" 2> /dev/null || fail "couldn't read the device log"
  # No empty pattern: it would match every line.
  sed -i '/^$/d' "$SECRETS"
  if grep -F -q -f "$SECRETS" "$log"; then
    rm -f "$log"
    fail "the device log holds a secret of this run (a key, a session token, a setup code or the password)"
  fi
  rm -f "$log"
}

# Start the app from a clean store, and the device log from empty.
"$ADB" -s "$DEVICE" shell pm clear "$APP_ID" > /dev/null 2>&1 || true
"$ADB" -s "$DEVICE" logcat -c > /dev/null 2>&1 || true

# The script's own stderr, for progress lines that must reach the console
# (and the CI test.log) at once even when a test's output goes to a file.
exec 3>&2

# How the phone signs in, for each run_test: PHONE_SIGNIN=code (a new setup
# code from CLI_DATA in PRIO_CODE) or none; with PHONE_EMAIL, PRIO_EMAIL and
# PRIO_PASSWORD too (for a test that signs up or in by itself).
PHONE_SIGNIN=code
PHONE_EMAIL=
EXTRA_DEFINES=()

# 3. Runs one integration test on the device.
run_test() { # <file> <test name>
  echo "== $(date -u +%H:%M:%S) $SCENARIO: flutter test $1 --plain-name '$2'" >&3
  # Markers left by an earlier run (the app is not always uninstalled).
  adb_ shell run-as "$APP_ID" sh -c "'rm -f files/e2e-*'" > /dev/null 2>&1 || true
  local defs=(--dart-define=PRIO_E2E=true --dart-define=SYNC_URL="$PHONE_URL")
  if [ "$PHONE_SIGNIN" = code ]; then
    phone_code
    # base64url: on Windows `flutter` is a batch file, and cmd.exe would
    # split the code's `&`s into commands (support.dart e2eCode decodes it).
    local enc
    enc="$(printf '%s' "$PHONE_CODE" | base64 | tr -d '\n=' | tr '+/' '-_')"
    secret "$enc"
    defs+=(--dart-define=PRIO_CODE="$enc")
  fi
  [ -z "$PHONE_EMAIL" ] ||
    defs+=(--dart-define=PRIO_EMAIL="$PHONE_EMAIL" --dart-define=PRIO_PASSWORD="$PASSWORD")
  (cd "$HERE" && timeout 900 flutter test "integration_test/$1" -d "$DEVICE" \
    "${defs[@]}" ${EXTRA_DEFINES[@]+"${EXTRA_DEFINES[@]}"} --plain-name "$2")
}

# Like run_test, but a PROFILE build driven by `flutter drive` (`flutter test`
# has no --profile). No --plain-name there: the test is picked by PRIO_PERF_ONLY.
# The perf tests run local only: no account.
run_profile() { # <file> (extra --dart-define flags in EXTRA_DEFINES)
  (cd "$HERE" && timeout 1500 flutter drive --profile \
    --driver=test_driver/integration_test.dart \
    --target="integration_test/$1" \
    -d "$DEVICE" \
    --dart-define=SYNC_URL="$PHONE_URL" \
    ${EXTRA_DEFINES[@]+"${EXTRA_DEFINES[@]}"})
}

# Every device call is capped, so a wedged emulator fails the run.
adb_() { timeout 60 "$ADB" -s "$DEVICE" "$@"; }
fail() { echo "FAIL: $1" >&2; exit 1; }
# Kills the `flutter test` runner of a test file (and its dart processes),
# so it cannot clean up (uninstall the app) when the app dies. Matches on the
# command line; a job's pid is not enough on Windows, where the runner is a
# native process outside the shell's tree.
kill_runner() { # <test file>
  if command -v powershell.exe > /dev/null 2>&1; then
    powershell.exe -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object { \$_.CommandLine -match 'flutter_tools' -and \$_.CommandLine -match '$1' } | ForEach-Object { Stop-Process -Id \$_.ProcessId -Force }" > /dev/null 2>&1 || true
  else
    pkill -KILL -f "flutter_tools.*$1" 2> /dev/null || true
  fi
}
# Waits (up to 5 minutes) for a marker from the test (integration_test/marker.dart):
# a line in its log, or the file e2e-<name> it creates in the app's files
# directory. On the CI runner the log line arrived only when the test ended, so
# the file, read over adb, is what the host usually sees first.
wait_marker() { # <log> <marker, E2E-NAME>
  for _ in $(seq 150); do
    grep -q "$2" "$1" && return 0
    adb_ shell run-as "$APP_ID" ls "files/e2e-${2#E2E-}" > /dev/null 2>&1 && return 0
    sleep 2
  done
  cat "$1" >&2; fail "never saw $2"
}
  # flutter installs the app for each run and removes it afterwards, so the
  # notification permission is granted from here once it is installed. It is
  # checked every two seconds for the whole run and granted again only when
  # missing: a grant that lands while the install is still settling can be
  # lost, which left a test waiting on a permission that never came. (Setting
  # the alarm app-op again when it is already allowed is not harmless: exact
  # alarms then went missing.)
  run_granted() {
    ( for _ in $(seq 300); do
        local p a
        p="$(adb_ shell dumpsys package "$APP_ID" 2> /dev/null)" || p=
        grep -q "POST_NOTIFICATIONS: granted=true" <<< "$p" ||
          adb_ shell pm grant "$APP_ID" android.permission.POST_NOTIFICATIONS > /dev/null 2>&1 || true
        a="$(adb_ shell appops get "$APP_ID" SCHEDULE_EXACT_ALARM 2> /dev/null)" || a=
        grep -q "SCHEDULE_EXACT_ALARM: allow" <<< "$a" ||
          adb_ shell appops set "$APP_ID" SCHEDULE_EXACT_ALARM allow > /dev/null 2>&1 || true
        sleep 2
      done ) &
    local g=$!
    run_test "$@"
    kill "$g" 2> /dev/null || true
  }
  # Titles of the notifications app.prio has in the shade right now.
  shade() {
    adb_ shell dumpsys notification --noredact |
      awk '/NotificationRecord/ { p = ($0 ~ /pkg=app\.prio/) } p && /android\.title=/ { print }'
  }
  # Matching on captured output: `grep -q` closing a pipe early would fail
  # the pipeline under pipefail.
  in_shade() { local t; t="$(shade)"; grep -q "$1" <<< "$t"; }
  in_ui() { local t; t="$(ui)"; grep -q "$1" <<< "$t"; }
  # uiautomator now and then has no root node (an animation is running).
  ui() {
    for _ in 1 2 3 4 5; do
      if adb_ shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1; then
        adb_ exec-out cat /sdcard/ui.xml
        return 0
      fi
      sleep 1
    done
    return 1
  }
  # Taps the centre of the first node whose attribute $1 equals $2.
  tap_node() {
    local b
    b="$(ui | grep -o "$1=\"$2\"[^>]*bounds=\"[^\"]*\"" | head -1 |
      sed -E 's/.*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]"/\1 \2 \3 \4/')"
    [ -n "$b" ] || return 1
    set -- $b
    adb_ shell input tap $(( ($1 + $3) / 2 )) $(( ($2 + $4) / 2 ))
  }
  # Opens the shade with the app's notification group expanded.
  open_shade() {
    adb_ shell cmd statusbar expand-notifications
    sleep 3
    tap_node resource-id android:id/expand_button || true
    sleep 2
  }


# Starts a second server (8190, so the one on 8080 stays up) on the data dir
# S2_WIN, open to signups like the host's; fails at once when it never
# answers.
S2_DIR=
start_server2() {
  prio_server
  if [ -z "$S2_DIR" ]; then
    S2_DIR="$(mktemp -d)"; EXTRA_DIRS+=("$S2_DIR")
    S2_WIN="$(cygpath -m "$S2_DIR" 2>/dev/null || echo "$S2_DIR")"
  fi
  LISTEN=127.0.0.1:8190 DATA_DIR="$S2_WIN" WEB_URL=http://web.test SIGNUP=open \
    RATE_SIGNUP_PER_HOUR=100000 RATE_LOGIN_PER_MIN=100000 \
    RATE_LOGIN_IP_PER_MIN=100000 RATE_PAIR_PER_MIN=100000 \
    "$PS" >> "$S2_DIR/server.log" 2>&1 &
  SERVER2_PID=$!
  for _ in $(seq 30); do
    curl -s -m 2 http://127.0.0.1:8190/ | grep -q '^Prio server v' && return 0
    sleep 1
  done
  cat "$S2_DIR/server.log" >&2
  fail "the second server (8190) never answered"
}
stop_server2() {
  kill "$SERVER2_PID" 2> /dev/null || true
  wait "$SERVER2_PID" 2> /dev/null || true
  SERVER2_PID=
  for _ in $(seq 20); do curl -s -m 1 http://127.0.0.1:8190/ > /dev/null || return 0; sleep 1; done
  fail "the second server did not stop"
}

# The account the scenario starts with (the CLI's), for those that use one.
case "$SCENARIO" in
  sync | perf | reminders_shade | persists_across_force_stop | tz_change_replans | offline_then_online | migration_from_0_3) ;;
  *) new_account ;;
esac

case "$SCENARIO" in
  smoke)
    # 2. The CLI adds a task and syncs.
    cli add "From CLI" > /dev/null
    cli sync > /dev/null
    run_test smoke_test.dart opens_adds_syncs
    # 4. The phone's task reached the server.
    cli sync > /dev/null
    grep -q "From phone" <<< "$(cli show)" || { echo "FAIL: 'From phone' not synced to the CLI" >&2; exit 1; }
    echo "smoke: ok"
    ;;
  reminders | reminders_shade)
    fail() { echo "FAIL: $1" >&2; exit 1; }

    if [ "$SCENARIO" = reminders_shade ]; then
    # ---- `reminders_shade`: an OPTIONAL MANUAL tool, not part of any check
    # (the on-device tests in integration_test/reminders_test.dart cover the
    # same ground deterministically). It drives the notification shade through uiautomator,
    # so it is sensitive to a slow emulator): the real app, seeded with three tasks due 60 s after start,
    # notifications and exact alarms allowed (the in-app prompts are covered
    # by widget tests).
    (cd "$HERE" && flutter build apk --debug --target-platform android-x64 \
      --dart-define=PRIO_SEED=true --dart-define=PRIO_SEED_SOON=60 > /dev/null)
    APK="$HERE/build/app/outputs/flutter-apk/app-debug.apk"
    # The emulator is short of storage: replace, don't overwrite.
    adb_ uninstall "$APP_ID" > /dev/null 2>&1 || true
    adb_ install -r "$(cygpath -m "$APK" 2>/dev/null || echo "$APK")" > /dev/null
    adb_ shell pm clear "$APP_ID" > /dev/null
    adb_ shell pm grant "$APP_ID" android.permission.POST_NOTIFICATIONS
    adb_ shell appops set "$APP_ID" SCHEDULE_EXACT_ALARM allow
    adb_ shell am start -n "$APP_ID/.MainActivity" > /dev/null
    sleep 20
    # The first scheduled timed reminder asks about battery optimisation.
    for _ in $(seq 10); do tap_node content-desc "Not now" && break; sleep 2; done
    in_ui 'content-desc="Battery"' && fail "the battery prompt is still up"
    sleep 1
    adb_ shell input keyevent HOME

    # A timed reminder fires with the app in the background.
    for _ in $(seq 60); do in_shade "Soon tap" && break; sleep 2; done
    in_shade "Soon tap" || fail "no 'Soon tap' notification in the shade"
    echo "reminders: timed_reminder_notifies_in_background ok"

    # Tapping a notification opens that task.
    opened=
    for _ in 1 2 3; do
      open_shade
      tap_node text "Soon tap" || fail "'Soon tap' not found in the shade"
      sleep 3
      if in_ui 'text="Soon tap"' && in_ui 'content-desc="Add subtasks"'; then opened=1; break; fi
      adb_ shell input keyevent HOME
      sleep 1
    done
    [ -n "$opened" ] || fail "tapping the notification did not open the task"
    echo "reminders: tap_opens_task ok"

    # "Mark completed" with the app's process gone (the background handler).
    adb_ shell input keyevent HOME
    sleep 1
    PID="$(adb_ shell pidof "$APP_ID" | tr -d '\r\n')"
    [ -z "$PID" ] || adb_ shell run-as "$APP_ID" kill -9 $PID > /dev/null 2>&1 || true
    sleep 2
    open_shade
    # Expand the "Soon done" row, then its action.
    tap_node text "Soon done" || fail "'Soon done' not found in the shade"
    sleep 1.5
    tap_node text "Mark completed" || fail "no 'Mark completed' action"
    sleep 6
    if in_shade "Soon done"; then fail "'Soon done' is still in the shade"; fi
    adb_ shell cmd statusbar collapse
    adb_ shell am start -n "$APP_ID/.MainActivity" > /dev/null
    sleep 8
    in_ui 'content-desc="Completed (2)"' || fail "'Soon done' was not completed"
    echo "reminders: mark_completed ok"

    exit 0
    fi
    # ---- `reminders`: the on-device tests; those that sync sign in to the
    # CLI's account with a setup code. (flutter
    # test removes the app when it ends, so this comes last.)
    stamp() { date -d "$1" +%Y-%m-%dT%H:%M; }
    cli add "E2E late" --date "$(stamp '10 minutes ago')" > /dev/null
    SHOWN="$(cli add "E2E elsewhere shown" --date "$(stamp '1 minute ago')")"
    ELSEWHERE="$(cli add "E2E elsewhere" --date "$(stamp '30 minutes')")"
    cli sync > /dev/null
    # The first two need no account: no setup code.
    PHONE_SIGNIN=none
    run_granted reminders_test.dart timed_reminder_notifies_in_background
    echo "reminders: timed_reminder_notifies_in_background ok"
    run_granted reminders_test.dart tap_opens_task
    echo "reminders: tap_opens_task ok"
    PHONE_SIGNIN=code
    # A task that came late through a sync fires at once, marked late.
    run_granted reminders_test.dart late_after_sync
    echo "reminders: late_after_sync ok"
    # Completed elsewhere: armed, then cancelled after the next sync. The test
    # prints a marker once armed; only then does the CLI complete the task.
    LOG="$CLI_DIR/elsewhere.log"
    run_granted reminders_test.dart complete_elsewhere_cancels > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-ARMED
    cli done "$ELSEWHERE" > /dev/null
    cli done "$SHOWN" > /dev/null
    cli sync > /dev/null
    wait "$TEST" || { cat "$LOG" >&2; fail "complete_elsewhere_cancels"; }
    echo "reminders: complete_elsewhere_cancels ok"
    echo "reminders: ok"
    ;;
  worker_syncs | worker_foreground | worker_tap | action_complete | worker_unreachable)
    # The background sync and the notification action, on the device.
    stamp() { date -d "$1" +%Y-%m-%dT%H:%M; }
    case "$SCENARIO" in
      worker_syncs)
        cli add "Worker task" > /dev/null
        cli add "Worker late" --date "$(stamp '10 minutes ago')" > /dev/null
        cli sync > /dev/null
        run_granted background_test.dart worker_syncs_and_replans
        ;;
      worker_foreground)
        cli add "Worker task" > /dev/null
        cli sync > /dev/null
        run_granted background_test.dart worker_while_foreground_shares_engine
        ;;
      worker_tap)
        # After a worker run with the app open, tapping the notification in
        # the shade still opens the task (the foreground tap callback was not
        # replaced). Needs a responsive emulator: it drives the shade.
        cli add "Worker task" > /dev/null
        cli add "Worker late" --date "$(stamp '10 minutes ago')" > /dev/null
        cli sync > /dev/null
        LOG="$CLI_DIR/tap.log"
        run_granted background_test.dart tap_after_worker_opens_task > "$LOG" 2>&1 &
        TEST=$!
        wait_marker "$LOG" E2E-TAP-NOW
        for _ in 1 2 3; do
          open_shade
          tap_node text "Late: Worker late" || true
          sleep 4
          kill -0 "$TEST" 2> /dev/null || break
        done
        wait "$TEST" || { cat "$LOG" >&2; fail "tap_after_worker_opens_task"; }
        ;;
      action_complete)
        cli add "Action task" > /dev/null
        cli sync > /dev/null
        run_granted background_test.dart action_mark_completed_completes_and_syncs
        # The completion reached the server.
        cli sync > /dev/null
        grep -q "Action task" <<< "$(cli show | sed -n '/^Completed/,$p')" ||
          fail "'Action task' was not completed on the server"
        ;;
      worker_unreachable)
        # The test signs in, then points the server setting at a closed port
        # (the discard port) on the host.
        run_granted background_test.dart unreachable_worker_is_silent
        ;;
    esac
    echo "$SCENARIO: ok"
    ;;
  create_join_local_modes)
    # create: the phone signs up a new account by itself and leaves a setup
    # code (e2e-code); the host's CLI joins with it and finds the task.
    PHONE_SIGNIN=none
    PHONE_EMAIL="$(new_email)"
    LOG="$CLI_DIR/create.log"
    run_test sync_test.dart "create_join_local_modes: create" > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-CODE-READY
    code_from_phone "$SERVER_URL" "$PHONE_URL"
    cli_join "$PHONE_LEFT"
    host_signal JOINED
    wait "$TEST" || { cat "$LOG" >&2; fail "create_join_local_modes: create"; }
    grep -q "Phone local" <<< "$(cli show)" || fail "create: 'Phone local' not on the server"
    echo "create_join_local_modes: create ok"
    PHONE_EMAIL=
    # The others: each against its own account, seeded by the CLI beforehand.
    for mode in merge keep_local keep_remote local; do
      new_account
      cli add "CLI one" > /dev/null
      cli add "CLI two" > /dev/null
      cli sync > /dev/null
      PHONE_SIGNIN=code
      [ "$mode" != local ] || PHONE_SIGNIN=none
      run_test sync_test.dart "create_join_local_modes: $mode"
      fresh_replica
      out="$("$PRIO" --data "$REPLICA" show)"
      case "$mode" in
        merge)
          for t in "CLI one" "CLI two" "Phone local"; do
            grep -q "$t" <<< "$out" || fail "merge: '$t' missing on the server"
          done ;;
        keep_local)
          grep -q "Phone local" <<< "$out" || fail "keep_local: 'Phone local' missing"
          ! grep -q "CLI one" <<< "$out" || fail "keep_local: the old tasks are still on the server" ;;
        keep_remote)
          grep -q "CLI one" <<< "$out" && grep -q "CLI two" <<< "$out" ||
            fail "keep_remote: the server's tasks changed"
          ! grep -q "Phone local" <<< "$out" || fail "keep_remote: the phone's task was uploaded" ;;
        local)
          ! grep -q "Phone only" <<< "$out" || fail "local mode uploaded a task" ;;
      esac
      echo "create_join_local_modes: $mode ok"
    done
    echo "create_join_local_modes: ok"
    ;;
  both_directions_with_cli)
    cli add "CLI A" > /dev/null
    cli sync > /dev/null
    LOG="$CLI_DIR/both.log"
    run_test sync_test.dart both_directions_with_cli > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-PHONE-PUSHED
    cli sync > /dev/null
    grep -q "Phone B" <<< "$(cli show)" || fail "'Phone B' did not reach the CLI"
    cli add "CLI C" > /dev/null
    cli done "$(cli show | awk '/CLI A/ { print $1 }')" >&2
    cli sync >&2
    wait "$TEST" || {
      cat "$LOG" >&2
      echo "--- the CLI's view after its last sync:" >&2
      cli show >&2
      fail "both_directions_with_cli"
    }
    echo "both_directions_with_cli: ok"
    ;;
  completed_repeating_one_successor)
    stamp() { date -d "$1" +%Y-%m-%d; }
    ID="$(cli add "Repeater" --date "$(stamp '2 days ago')" --repeat FREQ=DAILY)"
    cli sync > /dev/null
    # Offline: no sync after this.
    cli done "$ID" > /dev/null
    LOG="$CLI_DIR/repeat.log"
    run_test sync_test.dart completed_repeating_one_successor > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-PHONE-COMPLETED
    cli sync > /dev/null
    OPEN="$(cli show | awk '/^Completed/ { exit } { print }' | grep -c "Repeater" || true)"
    [ "$OPEN" = 1 ] || { cli show >&2; fail "expected one open Repeater, got $OPEN"; }
    wait "$TEST" || { cat "$LOG" >&2; fail "completed_repeating_one_successor"; }
    echo "completed_repeating_one_successor: ok"
    ;;
  persists_across_force_stop)
    # The test adds a task and waits; the host kills the test runner first (so
    # it cannot uninstall the app on its way out) and then the app. The second
    # run finds the same build installed and asserts the task is there.
    PHONE_SIGNIN=none
    LOG="$CLI_DIR/persist.log"
    run_test sync_test.dart "persists_across_force_stop: add" > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-PERSIST-ADDED
    kill_runner sync_test.dart
    kill "$TEST" 2> /dev/null || true
    # Let the runner be gone before the app dies, or it would clean up.
    sleep 3
    adb_ shell am force-stop "$APP_ID"
    sleep 2
    adb_ shell pidof "$APP_ID" > /dev/null && fail "the app survived force-stop"
    # The same build is reinstalled over the old one; free cache space so a
    # short-of-storage device does not fall back to uninstalling first.
    adb_ shell pm trim-caches 1G > /dev/null 2>&1 || true
    run_test sync_test.dart "persists_across_force_stop: check" ||
      fail "the task did not survive force-stop"
    echo "persists_across_force_stop: ok"
    ;;
  offline_then_online)
    # The host runs its own server (8190) so the one on 8080 stays up.
    start_server2
    SERVER_URL=http://127.0.0.1:8190
    PHONE_URL=http://10.0.2.2:8190
    new_account "$SERVER_URL"
    cli add "Offline base" > /dev/null
    cli sync > /dev/null
    LOG="$CLI_DIR/offline.log"
    run_granted sync_test.dart "offline_then_online_syncs_pending_edits: offline" > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-ONLINE
    stop_server2
    wait_marker "$LOG" E2E-EDITED-OFFLINE
    start_server2
    wait "$TEST" || { cat "$LOG" >&2; fail "offline_then_online"; }
    grep -q E2E-SYNCED-ONLINE "$LOG" || fail "the app never synced after the server returned"
    cli sync > /dev/null
    grep -q "Offline edit" <<< "$(cli show)" || fail "'Offline edit' did not reach the CLI"
    echo "offline_then_online: ok"
    ;;
  server_upload_and_switch)
    # A second, empty server (8190); 8080 stays up. The phone signs in to the
    # CLI's account on 8080 ("CLI base"), adds "Phone A", signs out, signs up
    # on 8190 with a new account (PHONE_EMAIL) and uploads its tasks there,
    # then leaves a setup code for it. The host's CLI joins with it, finds
    # both tasks and adds "CLI on new", which must reach the phone.
    start_server2
    cli add "CLI base" > /dev/null
    cli sync > /dev/null
    PHONE_EMAIL="$(new_email)"
    LOG="$CLI_DIR/server.log"
    EXTRA_DEFINES=(--dart-define=SERVER2=http://10.0.2.2:8190)
    run_test sync_test.dart server_upload_and_switch > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-PHONE-UPLOADED
    code_from_phone http://127.0.0.1:8190 http://10.0.2.2:8190
    cli_join "$PHONE_LEFT"
    grep -q "Phone A" <<< "$(cli show)" || { cli show >&2; fail "'Phone A' is not on the new server"; }
    grep -q "CLI base" <<< "$(cli show)" || { cli show >&2; fail "'CLI base' is not on the new server"; }
    cli add "CLI on new" > /dev/null
    cli sync > /dev/null
    wait "$TEST" || { cat "$LOG" >&2; fail "server_upload_and_switch"; }
    echo "server_upload_and_switch: ok"
    ;;
  signin_codes_and_signout)
    # The phone signs in with a code and adds "Phone signed"; the CLI sees
    # it, then revokes the phone's session; the phone reads signed out at
    # its next sync and signs in again with the password only (PHONE_EMAIL).
    # A second sign-up there stops at its words step, where the host kills
    # the app; the next run finds the first account, not a new one.
    PHONE_EMAIL="$EMAIL"
    LOG="$CLI_DIR/signout.log"
    run_test sync_test.dart "signin_codes_and_signout: sign in" > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-PHONE-ADDED
    cli sync > /dev/null
    grep -q "Phone signed" <<< "$(cli show)" || fail "'Phone signed' did not reach the CLI"
    # The phone's session: its device name (support.dart e2eDeviceName).
    PHONE_ID="$(cli --json devices | awk '
      /^  \{/ { id = ""; name = "" }
      /"id":/ { id = $0; gsub(/[^0-9]/, "", id) }
      /"name":/ { name = $0 }
      /^  \}/ { if (name ~ /^ *"name": "Prio e2e phone",?$/) print id }')"
    [ "$(grep -c . <<< "$PHONE_ID")" = 1 ] ||
      { cli devices >&2; fail "expected one session of the phone in prio devices"; }
    cli devices revoke "$PHONE_ID" > /dev/null
    host_signal REVOKED
    wait_marker "$LOG" E2E-AT-WORDS
    # As persists_across_force_stop: the runner first, so it can't uninstall.
    kill_runner sync_test.dart
    kill "$TEST" 2> /dev/null || true
    sleep 3
    adb_ shell am force-stop "$APP_ID"
    sleep 2
    adb_ shell pidof "$APP_ID" > /dev/null && fail "the app survived force-stop"
    adb_ shell pm trim-caches 1G > /dev/null 2>&1 || true
    grep -q "E2E-TEST end" "$LOG" && { cat "$LOG" >&2; fail "the first run ended before the kill"; }
    PHONE_SIGNIN=none
    run_test sync_test.dart "signin_codes_and_signout: after kill" ||
      fail "the phone holds the half-made account"
    echo "signin_codes_and_signout: ok"
    ;;
  rotation_with_cli)
    # The phone signs in, then stops syncing and adds "Phone offline edit";
    # the CLI replaces the key (signing the phone out) and hands the phone a
    # new code, with which it signs in again and adds its edit (a rejoin).
    LOG="$CLI_DIR/rotation.log"
    run_test sync_test.dart rotation_with_cli > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-EDITED
    # No terminal: `--yes` confirms and stdin's line is the password.
    printf '%s\n' "$PASSWORD" | cli key rotate --yes > /dev/null 2> "$CLI_DIR/rotate.err" ||
      { cat "$CLI_DIR/rotate.err" >&2; fail "prio key rotate failed"; }
    remember_cli
    phone_code
    host_signal CODE "$PHONE_CODE"
    wait_marker "$LOG" E2E-REJOINED
    cli sync > /dev/null
    grep -q "Phone offline edit" <<< "$(cli show)" ||
      { cli show >&2; fail "the phone's offline edit did not reach the CLI"; }
    wait "$TEST" || { cat "$LOG" >&2; fail "rotation_with_cli"; }
    echo "rotation_with_cli: ok"
    ;;
  migration_from_0_3)
    # A 0.3.x device: a bare prio1: key (the hidden key-generate) synced by
    # the CLI on the plain route, made an account by the operator (`admin
    # create-user --client-id`) with its password set through the link.
    if [ -z "$SERVER_DATA_DIR" ]; then
      [ "${CI:-}" != true ] || fail "migration_from_0_3: E2E_SERVER_DATA_DIR is not set"
      echo "migration_from_0_3: skipped (export the host server's DATA_DIR as E2E_SERVER_DATA_DIR to run it)"
      exit 0
    fi
    prio_server
    new_dir
    CLI_DATA="$NEW_DIR"
    LEGACY_KEY="$(cli key-generate --server "$SERVER_URL" | grep -o 'prio1:[A-Za-z0-9_-]*' | head -1)" || LEGACY_KEY=
    [ -n "$LEGACY_KEY" ] || fail "key-generate printed no key"
    secret "$LEGACY_KEY"
    CID="$(cli --json key-info | json_field client_id)"
    [ -n "$CID" ] || fail "key-info gave no client id"
    EMAIL="$(new_email)"
    CREATED="$(DATA_DIR="$SERVER_DATA_DIR" WEB_URL=http://web.test "$PS" admin create-user "$EMAIL" --client-id "$CID" --allow-taskwarrior)" ||
      fail "admin create-user failed"
    RESET="$(sed -n -E 's/.*#\/reset\?token=([A-Za-z0-9_-]+).*/\1/p' <<< "$CREATED")"
    [ -n "$RESET" ] || fail "admin create-user printed no set-password link"
    secret "$RESET"
    # -o: a file, not /dev/null (a native curl on Windows can't open that
    # path with MSYS_NO_PATHCONV set).
    STATUS="$(curl -s -m 30 -o "$CLI_DIR/reset.out" -w '%{http_code}' -X POST "$SERVER_URL/account/api/reset/confirm" \
      -H 'content-type: application/json' \
      -d "{\"token\":\"$RESET\",\"new_password\":\"$PASSWORD\"}")" || STATUS=
    [ "$STATUS" = 204 ] || fail "setting the password answered $STATUS"
    cli add "From 0.3" > /dev/null
    cli sync > /dev/null
    PHONE_SIGNIN=none
    PHONE_EMAIL="$EMAIL"
    EXTRA_DEFINES=(--dart-define=PRIO_LEGACY_KEY="$LEGACY_KEY" --dart-define=PRIO_LEGACY_CLIENT="$CID")
    run_test sync_test.dart migration_from_0_3 || fail "migration_from_0_3"
    # The 0.3.x CLI signs in too: its key file is the key, so stdin holds
    # only the password.
    printf '%s\n' "$PASSWORD" |
      cli login --server "$SERVER_URL" --email "$EMAIL" > /dev/null 2> "$CLI_DIR/login.err" ||
      { cat "$CLI_DIR/login.err" >&2; fail "prio login with the 0.3.x key failed"; }
    remember_cli
    cli sync > /dev/null
    out="$(cli show)"
    grep -q "Made offline" <<< "$out" || { echo "$out" >&2; fail "the phone's task did not reach the CLI"; }
    grep -q "From 0.3" <<< "$out" || { echo "$out" >&2; fail "'From 0.3' is gone"; }
    echo "migration_from_0_3: ok"
    ;;
  tz_change_replans)
    NOW_TZ="$(adb_ shell getprop persist.sys.timezone | tr -d '\r\n')"
    # No property: use the zone `date` reports if it is an IANA name, else
    # UTC. Something is always restored.
    if [ -z "$NOW_TZ" ]; then
      NOW_TZ="$(adb_ shell date +%Z | tr -d '\r\n')"
      case "$NOW_TZ" in */*) ;; *) NOW_TZ=UTC ;; esac
    fi
    TARGET=Asia/Tokyo
    [ "$NOW_TZ" != "$TARGET" ] || TARGET=America/New_York
    TZ_RESTORE="$NOW_TZ"
    PHONE_SIGNIN=none
    EXTRA_DEFINES=(--dart-define=TZ_TARGET="$TARGET")
    LOG="$CLI_DIR/tz.log"
    run_granted sync_test.dart tz_change_replans > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-TZ-READY
    adb_ shell cmd alarm set-timezone "$TARGET" > /dev/null
    sleep 3
    # Resume: leave the app and come back.
    adb_ shell input keyevent HOME
    sleep 1
    adb_ shell monkey -p "$APP_ID" -c android.intent.category.LAUNCHER 1 > /dev/null 2>&1 || true
    wait "$TEST" || { cat "$LOG" >&2; fail "tz_change_replans"; }
    adb_ shell cmd alarm set-timezone "$NOW_TZ" > /dev/null
    TZ_RESTORE=
    echo "tz_change_replans: ok"
    ;;
  perf)
    # Profile mode: debug numbers are not meaningful.
    # Both run even if the first fails, so every number is printed.
    rc=0
    # An emulator's software renderer has a raster floor: the test skips its
    # raster/jank assertions there and prints the control's floor instead.
    EMU=false
    [ "$(adb_ shell getprop ro.kernel.qemu | tr -d '\r\n')" = 1 ] && EMU=true
    PERF=(--dart-define=PRIO_PERF=true --dart-define=PRIO_EMULATOR=$EMU)
    EXTRA_DEFINES=("${PERF[@]}")
    run_profile perf_control_test.dart || true
    EXTRA_DEFINES=("${PERF[@]}" --dart-define=PRIO_PERF_ONLY=open)
    run_profile perf_test.dart || rc=1
    EXTRA_DEFINES=("${PERF[@]}" --dart-define=PRIO_PERF_ONLY=scroll)
    run_profile perf_test.dart || rc=1
    [ "$rc" = 0 ] || fail "perf budgets missed (see the E2E-PERF lines)"
    echo "perf: ok"
    ;;
  sync)
    for sc in create_join_local_modes both_directions_with_cli server_upload_and_switch completed_repeating_one_successor persists_across_force_stop offline_then_online tz_change_replans signin_codes_and_signout rotation_with_cli migration_from_0_3; do
      "$0" "$sc"
    done
    ;;
  *)
    echo "unknown scenario: $SCENARIO" >&2
    exit 2
    ;;
esac

[ "$SCENARIO" = sync ] || check_logcat
