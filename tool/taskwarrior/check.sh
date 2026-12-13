#!/usr/bin/env bash
# Checks that a real Taskwarrior 3.x syncs with prio-server as set up by
# `prio taskwarrior`: both directions, a sync URL without its trailing `/`,
# a revoked token, setting up again, and recovery after `prio key rotate`.
# See docs/testing/taskwarrior-3.4.md.
#
# Run it on Linux or in WSL, next to the Docker engine. The Taskwarrior
# container mounts this script's temp dir at the same path, so the include
# line `prio taskwarrior` writes works in there (a Windows prio writes a
# Windows include path, which a Linux Taskwarrior can't read), and it uses
# the host's network, so the server URL in the file works in there too.
#
# Usage: PRIO_CHECK_PASSWORD=<throwaway> tool/taskwarrior/check.sh <tag>|<image>|local
#   <tag>    runs ghcr.io/rooday/prio-server:<tag> (fresh volume, signup open)
#   <image>  the same with any image, e.g. prio-server:dev (has a `:`)
#   local    uses a server already running on the Docker host, with signup
#            open and a fresh account (PRIO_SERVER below)
# Env:
#   PRIO_CHECK_PASSWORD  the throwaway account's password (required)
#   PRIO_BIN     the Linux prio CLI (default: target/debug/prio of this repo)
#   DOCKER       the docker command (default: docker)
#   TW_IMAGE     a Taskwarrior image (default: built from debian:sid's package)
#   KEEP         set to keep the containers, volume and temp dir afterwards
#   PORT         host port for <tag> and <image> (default 18080)
#   PRIO_SERVER  local mode's server (default: http://127.0.0.1:8080)
# Exits 0 when every check passes. Throwaway data only: a temp --data dir and
# a temp taskrc ($TASKRC), never ~/.taskrc. Taskwarrior prints its sync URL,
# token included; this script shows it as /s/<token>.
set -euo pipefail

arg=${1:?usage: check.sh <tag>|<image>|local}
pw=${PRIO_CHECK_PASSWORD:?set PRIO_CHECK_PASSWORD to a throwaway password}
case $pw in *[\"\\]*) echo "PRIO_CHECK_PASSWORD can't contain \" or \\" >&2; exit 2 ;; esac
[ "$(uname -s)" = Linux ] || { echo "run check.sh on Linux or in WSL (see its header)" >&2; exit 2; }
repo=$(cd "$(dirname "$0")/../.." && pwd)
bin=${PRIO_BIN:-$repo/target/debug/prio}
read -ra docker <<< "${DOCKER:-docker}"
email=tw-check@example.test
run=prio-tw-$$
srv=$run-server twc=$run-task vol=$run-data
work=$(mktemp -d)
data=$work/prio
# Every `prio taskwarrior` here edits this file, and Taskwarrior reads it.
export TASKRC=$work/taskrc

cleanup() {
  "${docker[@]}" rm -f "$twc" "$srv" > /dev/null 2>&1 || true
  "${docker[@]}" volume rm "$vol" > /dev/null 2>&1 || true
  rm -rf "$work"
}
[ -n "${KEEP:-}" ] || trap cleanup EXIT

step() { printf '\n== %s\n' "$*"; }
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
prio() { "$bin" --data "$data" "$@"; }
tw() { "${docker[@]}" exec "$twc" sh -c "$1"; }
# Tokens are 43 characters, so `/s/v1/` (a URL without its token) stays.
redact() { sed -E 's#/s/[A-Za-z0-9_-]{20,}#/s/<token>#g'; }
# `tw`, with stderr too, redacted.
twr() { tw "$1" 2>&1 | redact; }
# The number after `"<name>":` in the JSON on stdin, however it is laid out.
json_num() { tr -d '\n' | sed -nE "s/.*\"$1\"[[:space:]]*:[[:space:]]*([0-9]+).*/\1/p"; }
# `task <$1> sync` must fail with exit code 2 and HTTP status $2.
sync_fails() {
  local out rc
  set +e
  out=$(tw "task $1 sync" 2>&1)
  rc=$?
  set -e
  redact <<< "$out"
  [ "$rc" -ne 0 ] || fail "task sync succeeded; expected $2"
  [ "$rc" -eq 2 ] || fail "task sync exited $rc; expected 2"
  grep -q " $2 " <<< "$out" || fail "no $2 in the output"
}
# Sets Taskwarrior up again (`prio --json taskwarrior --yes`) and prints the
# new token's id.
set_up() {
  local out id
  out=$(prio --json taskwarrior --yes)
  id=$(json_num token_id <<< "$out")
  [ -n "$id" ] || fail "no token_id in: $out"
  echo "$id"
}

if [ "$arg" = local ]; then
  server=${PRIO_SERVER:-http://127.0.0.1:8080}
else
  case $arg in *:*) image=$arg ;; *) image=ghcr.io/rooday/prio-server:$arg ;; esac
  port=${PORT:-18080}
  server=http://127.0.0.1:$port
  step "prio-server $image"
  "${docker[@]}" run -d --name "$srv" -p "127.0.0.1:$port:8080" \
    -e SIGNUP=open -e WEB_URL=http://localhost -v "$vol:/data" "$image" > /dev/null
  for _ in $(seq 1 30); do
    curl -fsS "$server/healthz" > /dev/null 2>&1 && break
    sleep 1
  done
fi
curl -fsS "$server/" || fail "no prio-server at $server"
echo

step "Taskwarrior"
twimage=${TW_IMAGE:-prio-tw-check:sid}
if [ -z "${TW_IMAGE:-}" ]; then
  printf '%s\n' 'FROM debian:sid' \
    'RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends taskwarrior && rm -rf /var/lib/apt/lists/*' \
    | "${docker[@]}" build -q -t "$twimage" - > /dev/null
fi
"${docker[@]}" run -d --name "$twc" --network host -e "TASKRC=$TASKRC" -v "$work:$work" \
  "$twimage" sleep infinity > /dev/null
twver=$(tw 'task --version')
echo "task $twver"

step "Account and a task"
curl -fsS -H 'Content-Type: application/json' \
  -d "{\"email\":\"$email\",\"password\":\"$pw\",\"device_name\":\"signup\"}" \
  "$server/account/api/signup" > /dev/null
# Off a terminal: the password, then an empty key answer (a new key).
printf '%s\n\n' "$pw" | prio login --server "$server" --email "$email" --device-name check > /dev/null
prio add "from prio" > /dev/null
prio sync

step "prio taskwarrior --yes, both directions"
echo '# check.sh' > "$TASKRC"
out=$(prio taskwarrior --yes)
echo "$out"
grep -qx 'Taskwarrior is set up. Run `task sync`.' <<< "$out" || fail "prio taskwarrior said: $out"
grep -qx "include $data/taskwarrior.rc" "$TASKRC" || fail "no include line in $TASKRC"
grep -q '^sync.server.url=.*/s/[^/]*/$' "$data/taskwarrior.rc" || fail "sync.server.url doesn't end in /s/<token>/"
token_id=$(json_num token_id < "$data/taskwarrior.json")
[ -n "$token_id" ] || fail "no token_id in taskwarrior.json"
twr 'task sync' || fail "task sync"
tw 'task rc.verbose=nothing list' | grep -q "from prio" || fail "task list lacks 'from prio'"
twr 'task add "from tw" > /dev/null && task sync' || fail "task add/sync"
prio sync
prio show | grep -q "from tw" || fail "prio show lacks 'from tw'"
echo "ok: both directions"

step "A sync.server.url without the trailing /"
url=$(sed -n 's/^sync.server.url=//p' "$data/taskwarrior.rc")
case $twver in
  3.4.*)
    # 3.4 drops the token and asks for /s/v1/client/...: a 401, not a
    # silent "Success!".
    sync_fails "rc.sync.server.url=${url%/}" 401
    echo "ok: refused with 401 and exit code 2" ;;
  *)
    twr "task rc.sync.server.url=${url%/} sync" || fail "task sync without the /"
    echo "ok: $twver keeps the token without the /" ;;
esac

step "Revoked token"
prio devices revoke "$token_id"
sync_fails "" 401
echo "ok: refused with 401 and exit code 2"

step "Set up again"
token_id=$(set_up)
[ "$(grep -c '^include ' "$TASKRC")" -eq 1 ] || fail "the include line was added twice"
twr 'task sync' || fail "task sync after setting up again"
echo "ok: the new token works"

step "Key rotation and recovery"
out=$(printf '%s\n' "$pw" | prio key rotate --yes 2>&1) || fail "prio key rotate: $out"
grep -q 'Taskwarrior was signed out' <<< "$out" || fail "prio key rotate didn't say Taskwarrior was signed out"
echo "ok: prio key rotate says Taskwarrior was signed out"
token_id=$(set_up)
# The new token, client id and key, but Taskwarrior's replica is the old one.
sync_fails "" 410
echo "ok: the old replica is refused with 410 and exit code 2"
twr 'mv ~/.task/taskchampion.sqlite3 ~/.task/taskchampion.sqlite3.old && task sync' \
  || fail "task sync on a fresh database"
list=$(tw 'task rc.verbose=nothing list')
grep -q "from prio" <<< "$list" && grep -q "from tw" <<< "$list" || fail "tasks missing after recovery: $list"
tw 'task add "after rotate" > /dev/null && task sync' > /dev/null || fail "task add/sync after recovery"
prio sync
prio show | grep -q "after rotate" || fail "prio show lacks 'after rotate'"
echo "ok: recovered after the rotation"

step "PASS"
