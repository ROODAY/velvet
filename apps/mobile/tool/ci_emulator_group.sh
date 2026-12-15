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
  integration | smoke-reminders | sync-a | sync-b | accounts | instant-sync | workers | perf) ;;
  *) echo "unknown group: $GROUP" >&2; exit 2 ;;
esac

# A freshly booted emulator relaunches running activities for a minute or two
# (overlay restarts while system packages update); a relaunch mid-test hangs
# `flutter test`. Wait for it to settle first.
tool/wait_device_settled.sh 2>&1 | tee -a "$LOGS/test.log"

# pipefail keeps the commands' exit status through the tee.
{
  case "$GROUP" in
    # The whole directory (tests that need the CLI skip without a key; perf
    # only runs in its own group).
    integration)
      run 1500 flutter test -r expanded integration_test --dart-define=SYNC_URL=http://10.0.2.2:8080
      ;;
    smoke-reminders)
      scenario 600 smoke
      scenario 900 reminders
      ;;
    # The scenarios of `tool/e2e.sh sync`, in three parts of about the same
    # length: sync-a is seven `flutter test` runs of short tests, sync-b five
    # runs with longer waits (a server restart, a force-stop, a zone change),
    # accounts the sign-in scenarios (a revoked session and a force-stop, a
    # key rotation). The first scenario of a group also pays
    # for the Gradle warm-up.
    sync-a)
      scenario 900 create_join_local_modes
      scenario 420 both_directions_with_cli
      scenario 420 server_upload_and_switch
      ;;
    sync-b)
      scenario 420 completed_repeating_one_successor
      scenario 600 persists_across_force_stop
      scenario 480 offline_then_online
      scenario 420 tz_change_replans
      ;;
    accounts)
      scenario 900 signin_codes_and_signout
      scenario 600 rotation_with_cli
      ;;
    # Instant sync through a local ntfy: the scenario starts the container and
    # installs the ntfy app; it takes the debug app built before the emulator.
    instant-sync)
      VELVET_APK=build/app/outputs/flutter-apk/app-debug.apk scenario 900 instant_sync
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
