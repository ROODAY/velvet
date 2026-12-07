#!/usr/bin/env bash
# One group of the on-device scenarios for the android-emulator CI job.
#   tool/ci_emulator_group.sh <group>
# Run from apps/mobile with the emulator up. Each command has its own timeout
# (the worst cases add up to the job's timeout-minutes in ci.yml). Logs for the
# failure artifact: $RUNNER_TEMP/test.log (the commands' output) and
# $RUNNER_TEMP/logcat.txt (the emulator's log).
set -euo pipefail

GROUP="${1:?usage: tool/ci_emulator_group.sh <group>}"
LOGS="${RUNNER_TEMP:-/tmp}"

: > "$LOGS/test.log"
adb logcat -v time > "$LOGS/logcat.txt" 2>&1 &
LOGCAT=$!
trap 'kill "$LOGCAT" 2> /dev/null || true' EXIT

# <seconds> <command...>
run() { local t="$1"; shift; echo "== $* (timeout ${t}s)"; timeout "$t" "$@"; }
# <seconds> <scenario of tool/e2e.sh>
scenario() { run "$1" tool/e2e.sh "$2"; }

case "$GROUP" in
  integration | smoke-reminders | sync | workers | perf) ;;
  *) echo "unknown group: $GROUP" >&2; exit 2 ;;
esac

# pipefail keeps the commands' exit status through the tee.
{
  case "$GROUP" in
    # The whole directory (tests that need the CLI skip without a key; perf
    # only runs in its own group).
    integration)
      run 900 flutter test -r expanded integration_test --dart-define=SYNC_URL=http://10.0.2.2:8080
      ;;
    smoke-reminders)
      scenario 600 smoke
      scenario 900 reminders
      ;;
    sync)
      scenario 1500 sync
      ;;
    workers)
      for s in worker_syncs worker_foreground action_complete worker_unreachable; do
        scenario 600 "$s"
      done
      ;;
    # Builds three profile apps (control, open, scroll).
    perf)
      scenario 1800 perf
      ;;
  esac
} 2>&1 | tee -a "$LOGS/test.log"
