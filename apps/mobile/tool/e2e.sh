#!/usr/bin/env bash
# Host-side driver for the on-device integration tests.
#   tool/e2e.sh <scenario>
# Needs: a running emulator/device (DEVICE, default emulator-5554), a
# prio-server on 127.0.0.1:8080 started with ALLOW_ANY_CLIENT=true (the
# emulator sees it as 10.0.2.2:8080; plan 4 moves this to accounts), cargo and
# flutter on PATH. The scenarios that start a second server use
# target/debug/prio-server (cargo build -p prio-server).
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

# The CLI is the second device. CLI_DATA names its data dir (default CLI_DIR);
# new_account switches to a fresh one with a fresh key.
CLI_DATA="$CLI_DIR"
cli() { "$PRIO" --data "$CLI_DATA" "$@"; }

EXTRA_DEFINES=()
# A fresh account on the server at $1: new CLI data dir, new KEY.
new_account() {
  CLI_DATA="$(mktemp -d)"
  CLI_DATA="$(cygpath -m "$CLI_DATA" 2>/dev/null || echo "$CLI_DATA")"
  EXTRA_DIRS+=("$CLI_DATA")
  cli key-generate --server "${1:-$SERVER_URL}" > /dev/null
  KEY="$(tr -d '[:space:]' < "$CLI_DATA/sync.key")"
}
# A second, empty CLI replica of the current account: what the server holds.
fresh_replica() {
  local d
  d="$(mktemp -d)"; d="$(cygpath -m "$d" 2>/dev/null || echo "$d")"
  EXTRA_DIRS+=("$d")
  printf %s "$KEY" | "$PRIO" --data "$d" key-set - > /dev/null
  "$PRIO" --data "$d" sync > /dev/null
  echo "$d"
}
EXTRA_DIRS=()
# Stop the second server before removing its data dir: on Windows its open
# database can't be deleted, and a failed rm must not end the trap early.
trap '{ [ -z "${SERVER2_PID:-}" ] || { kill "$SERVER2_PID"; wait "$SERVER2_PID"; }; } 2> /dev/null || true; rm -rf "$CLI_DIR" ${EXTRA_DIRS[@]+"${EXTRA_DIRS[@]}"} 2> /dev/null || true; [ -z "${TZ_RESTORE:-}" ] || "$ADB" -s "$DEVICE" shell cmd alarm set-timezone "$TZ_RESTORE" > /dev/null 2>&1 || true' EXIT

# 1. A fresh key for the host server. The CLI stores it in its data dir.
cli key-generate --server "$SERVER_URL" > /dev/null
KEY="$(tr -d '[:space:]' < "$CLI_DIR/sync.key")"

# Start the app from a clean store.
"$ADB" -s "$DEVICE" shell pm clear "$APP_ID" > /dev/null 2>&1 || true

# The script's own stderr, for progress lines that must reach the console
# (and the CI test.log) at once even when a test's output goes to a file.
exec 3>&2

# 3. Runs one integration test on the device.
run_test() { # <file> <test name>
  echo "== $(date -u +%H:%M:%S) $SCENARIO: flutter test $1 --plain-name '$2'" >&3
  # Markers left by an earlier run (the app is not always uninstalled).
  adb_ shell run-as "$APP_ID" sh -c "'rm -f files/e2e-*'" > /dev/null 2>&1 || true
  (cd "$HERE" && timeout 900 flutter test "integration_test/$1" -d "$DEVICE" \
    --dart-define=PRIO_KEY="$KEY" --dart-define=SYNC_URL="${TEST_URL:-$PHONE_URL}" \
    ${EXTRA_DEFINES[@]+"${EXTRA_DEFINES[@]}"} --plain-name "$2")
}

# Like run_test, but a PROFILE build driven by `flutter drive` (`flutter test`
# has no --profile). No --plain-name there: the test is picked by PRIO_PERF_ONLY.
run_profile() { # <file> (extra --dart-define flags in EXTRA_DEFINES)
  (cd "$HERE" && timeout 1500 flutter drive --profile \
    --driver=test_driver/integration_test.dart \
    --target="integration_test/$1" \
    -d "$DEVICE" \
    --dart-define=PRIO_KEY="$KEY" \
    --dart-define=SYNC_URL="${TEST_URL:-$PHONE_URL}" \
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
    # ---- `reminders`: the on-device tests, against the CLI's account. (flutter
    # test removes the app when it ends, so this comes last.)
    stamp() { date -d "$1" +%Y-%m-%dT%H:%M; }
    cli add "E2E late" --date "$(stamp '10 minutes ago')" > /dev/null
    SHOWN="$(cli add "E2E elsewhere shown" --date "$(stamp '1 minute ago')")"
    ELSEWHERE="$(cli add "E2E elsewhere" --date "$(stamp '30 minutes')")"
    cli sync > /dev/null
    run_granted reminders_test.dart timed_reminder_notifies_in_background
    echo "reminders: timed_reminder_notifies_in_background ok"
    run_granted reminders_test.dart tap_opens_task
    echo "reminders: tap_opens_task ok"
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
        # A key for a closed port (the discard port) on the host.
        TEST_URL="http://10.0.2.2:9"
        run_granted background_test.dart unreachable_worker_is_silent
        ;;
    esac
    echo "$SCENARIO: ok"
    ;;
  create_join_local_modes)
    # Each mode against its own account, seeded by the CLI beforehand.
    new_account
    run_test sync_test.dart "create_join_local_modes: create"
    fresh_replica_has() { local d; d="$(fresh_replica)"; "$PRIO" --data "$d" show; }
    grep -q "Phone local" <<< "$(fresh_replica_has)" || fail "create: 'Phone local' not on the server"
    for mode in merge keep_local keep_remote local; do
      new_account
      cli add "CLI one" > /dev/null
      cli add "CLI two" > /dev/null
      cli sync > /dev/null
      run_test sync_test.dart "create_join_local_modes: $mode"
      out="$(fresh_replica_has)"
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
    PS="$ROOT/target/debug/prio-server"
    [ -x "$PS" ] || PS="$ROOT/target/debug/prio-server.exe"
    [ -x "$PS" ] || fail "prio-server not built: cargo build -p prio-server"
    S2_DIR="$(mktemp -d)"; EXTRA_DIRS+=("$S2_DIR")
    S2_WIN="$(cygpath -m "$S2_DIR" 2>/dev/null || echo "$S2_DIR")"
    start_server2() {
      LISTEN=127.0.0.1:8190 DATA_DIR="$S2_WIN" WEB_URL=http://web.test ALLOW_ANY_CLIENT=true "$PS" > "$S2_DIR/server.log" 2>&1 &
      SERVER2_PID=$!
      for _ in $(seq 30); do curl -s -m 2 http://127.0.0.1:8190/ > /dev/null && return 0; sleep 1; done
      fail "the test server did not start"
    }
    stop_server2() {
      kill "$SERVER2_PID" 2> /dev/null || true
      wait "$SERVER2_PID" 2> /dev/null || true
      SERVER2_PID=
      for _ in $(seq 20); do curl -s -m 1 http://127.0.0.1:8190/ > /dev/null || return 0; sleep 1; done
      fail "the test server did not stop"
    }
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
    # A second, empty server (8190) the phone uploads to; 8080 stays up.
    PS="$ROOT/target/debug/prio-server"
    [ -x "$PS" ] || PS="$ROOT/target/debug/prio-server.exe"
    [ -x "$PS" ] || fail "prio-server not built: cargo build -p prio-server"
    S2_DIR="$(mktemp -d)"; EXTRA_DIRS+=("$S2_DIR")
    S2_WIN="$(cygpath -m "$S2_DIR" 2>/dev/null || echo "$S2_DIR")"
    LISTEN=127.0.0.1:8190 DATA_DIR="$S2_WIN" WEB_URL=http://web.test ALLOW_ANY_CLIENT=true "$PS" > "$S2_DIR/server.log" 2>&1 &
    SERVER2_PID=$!
    for _ in $(seq 30); do curl -s -m 2 http://127.0.0.1:8190/ > /dev/null && break; sleep 1; done
    cli add "CLI base" > /dev/null
    cli sync > /dev/null
    LOG="$CLI_DIR/server.log"
    EXTRA_DEFINES=(--dart-define=SERVER2=http://10.0.2.2:8190)
    run_test sync_test.dart server_upload_and_switch > "$LOG" 2>&1 &
    TEST=$!
    wait_marker "$LOG" E2E-PHONE-UPLOADED
    # The phone joined 8080 ("CLI base"), added "Phone A" and uploaded all of
    # it to the second server. A signed-out CLI can't keep the server's tasks
    # over a conflicting history any more (--keep-server needs a session; plan 4
    # restores that case with a signed-in device), so this checks the move: a
    # fresh CLI replica with the same key, pointed at the new server, receives
    # both tasks and its "CLI on new" goes back to the phone.
    CLI_DATA="$(mktemp -d)"
    CLI_DATA="$(cygpath -m "$CLI_DATA" 2>/dev/null || echo "$CLI_DATA")"
    EXTRA_DIRS+=("$CLI_DATA")
    printf %s "$KEY" | cli key-set - > /dev/null
    cli server http://127.0.0.1:8190 > /dev/null
    grep -q "Phone A" <<< "$(cli show)" || { cli show >&2; fail "'Phone A' is not on the new server"; }
    grep -q "CLI base" <<< "$(cli show)" || { cli show >&2; fail "'CLI base' is not on the new server"; }
    cli add "CLI on new" > /dev/null
    cli sync > /dev/null
    wait "$TEST" || { cat "$LOG" >&2; fail "server_upload_and_switch"; }
    echo "server_upload_and_switch: ok"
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
    for sc in create_join_local_modes both_directions_with_cli server_upload_and_switch completed_repeating_one_successor persists_across_force_stop offline_then_online tz_change_replans; do
      "$0" "$sc"
    done
    ;;
  *)
    echo "unknown scenario: $SCENARIO" >&2
    exit 2
    ;;
esac
