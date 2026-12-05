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
  (cd "$HERE" && timeout 900 flutter test "integration_test/$1" -d "$DEVICE" \
    --dart-define=PRIO_KEY="$KEY" --dart-define=SYNC_URL="${TEST_URL:-$PHONE_URL}" \
    --plain-name "$2")
}

# Every device call is capped, so a wedged emulator fails the run.
adb_() { timeout 60 "$ADB" -s "$DEVICE" "$@"; }
fail() { echo "FAIL: $1" >&2; exit 1; }
  # flutter installs the app for each run and removes it afterwards, so the
  # notification permission is granted from here once it is installed.
  run_granted() {
    ( for _ in $(seq 120); do
        adb_ shell pm grant "$APP_ID" android.permission.POST_NOTIFICATIONS 2> /dev/null &&
          adb_ shell appops set "$APP_ID" SCHEDULE_EXACT_ALARM allow 2> /dev/null && break
        sleep 1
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
    cli show | grep -q "From phone" || { echo "FAIL: 'From phone' not synced to the CLI" >&2; exit 1; }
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
    PID="$(adb_ shell pidof "$APP_ID" | tr -d '
')"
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
    for _ in $(seq 150); do grep -q "E2E-ARMED" "$LOG" && break; sleep 2; done
    grep -q "E2E-ARMED" "$LOG" || { cat "$LOG" >&2; fail "complete_elsewhere never armed"; }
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
        for _ in $(seq 150); do grep -q "E2E-TAP-NOW" "$LOG" && break; sleep 2; done
        grep -q "E2E-TAP-NOW" "$LOG" || { cat "$LOG" >&2; fail "the worker never posted"; }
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
        cli show | sed -n '/^Completed/,$p' | grep -q "Action task" ||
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
  *)
    echo "unknown scenario: $SCENARIO" >&2
    exit 2
    ;;
esac
