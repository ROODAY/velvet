#!/usr/bin/env bash
# Waits until a freshly booted emulator has settled before the on-device tests.
#   tool/wait_device_settled.sh [quiet seconds, default 30] [max seconds, default 240]
#
# Why: for a minute or two after a cold boot, system packages keep updating and
# the overlay service (idmap2d) restarts. Each restart makes Android relaunch
# the running activities. A relaunch in the middle of a `flutter test` run
# leaves the test waiting forever on the old activity's engine (seen in CI as
# a silent 15-minute hang; reproduced on an API 34 google_apis emulator with
# `wm_on_stop_called ... handleRelaunchActivity` 1.6 s into the first test).
#
# Settled means: boot completed, and no overlay restart or activity relaunch
# logged for <quiet> seconds. Gives up (and carries on) after <max> seconds.
set -uo pipefail

QUIET="${1:-30}"
MAX="${2:-240}"
ADB=(adb ${DEVICE:+-s "$DEVICE"})

until [ "$("${ADB[@]}" shell getprop sys.boot_completed 2> /dev/null | tr -d '\r')" = 1 ]; do
  sleep 2
done

# The newest log line that means "the system just relaunched or is about to".
last_event() {
  "${ADB[@]}" logcat -d -b main -b system -b events 2> /dev/null |
    grep -E "idmap2d|OverlayManager.*idmap|Schedule relaunch activity|handleRelaunchActivity" |
    tail -1
}

start=$SECONDS
seen="$(last_event)"
quiet_since=$SECONDS
while :; do
  sleep 5
  now="$(last_event)"
  if [ "$now" != "$seen" ]; then
    seen="$now"
    quiet_since=$SECONDS
  fi
  if [ $((SECONDS - quiet_since)) -ge "$QUIET" ]; then
    echo "device settled after $((SECONDS - start))s (quiet for ${QUIET}s)"
    exit 0
  fi
  if [ $((SECONDS - start)) -ge "$MAX" ]; then
    echo "::warning::device still relaunching activities after ${MAX}s; running the tests anyway"
    exit 0
  fi
done
