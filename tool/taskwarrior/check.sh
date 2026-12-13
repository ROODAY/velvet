#!/usr/bin/env bash
# Checks that a real Taskwarrior 3.x syncs with prio-server over the session
# route `<server>/s/<token>`: both directions, a revoked token, and recovery
# after `prio key rotate`. See docs/testing/taskwarrior-3.4.md.
#
# Usage: PRIO_CHECK_PASSWORD=<throwaway> tool/taskwarrior/check.sh <tag>|local
#   <tag>   runs ghcr.io/rooday/prio-server:<tag> (fresh volume, signup open)
#   local   uses a server already running on the Docker host, with signup
#           open and a fresh account (PRIO_SERVER, TW_SERVER below)
# Env:
#   PRIO_CHECK_PASSWORD  the throwaway account's password (required)
#   PRIO_BIN     the prio CLI (default: target/debug/prio of this repo)
#   DOCKER       the docker command (default: `wsl -e docker`)
#   TW_IMAGE     a Taskwarrior image (default: built from debian:sid's package)
#   KEEP         set to keep the containers, network and volume afterwards
#   PORT         host port for <tag> mode (default 18080)
#   PRIO_SERVER  the server as the CLI sees it (local default: http://127.0.0.1:8080)
#   TW_SERVER    the server as the container sees it
#                (local default: http://host.docker.internal:8080)
# Exits 0 when every check passes. Throwaway data only: a temp --data dir.
set -euo pipefail

tag=${1:?usage: check.sh <prio-server image tag>|local}
pw=${PRIO_CHECK_PASSWORD:?set PRIO_CHECK_PASSWORD to a throwaway password}
case $pw in *[\"\\]*) echo "PRIO_CHECK_PASSWORD can't contain \" or \\" >&2; exit 2 ;; esac
repo=$(cd "$(dirname "$0")/../.." && pwd)
bin=${PRIO_BIN:-$repo/target/debug/prio}
read -ra docker <<< "${DOCKER:-wsl -e docker}"
email=tw-check@example.test
run=prio-tw-$$
net=$run srv=$run-server twc=$run-task vol=$run-data
data=$(mktemp -d)

cleanup() {
  "${docker[@]}" rm -f "$twc" "$srv" > /dev/null 2>&1 || true
  "${docker[@]}" network rm "$net" > /dev/null 2>&1 || true
  "${docker[@]}" volume rm "$vol" > /dev/null 2>&1 || true
  rm -rf "$data"
}
[ -n "${KEEP:-}" ] || trap cleanup EXIT

step() { printf '\n== %s\n' "$*"; }
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
prio() { "$bin" --data "$data" "$@"; }
tw() { MSYS_NO_PATHCONV=1 "${docker[@]}" exec "$twc" sh -c "$1"; }
field() { grep "\"$1\"" | head -1 | cut -d'"' -f4; }
# Writes the three settings to /root/prio.rc: token, client id, key. The
# URL ends in `/`: without it Taskwarrior 3.4 drops the token from the path
# and its sync is a silent no-op (TW_URL_END= reproduces that).
settings() {
  tw "printf '%s\n' 'sync.server.url=$tw_server/s/$1${TW_URL_END-/}' 'sync.server.client_id=$2' 'sync.encryption_secret=$3' > /root/prio.rc"
}
new_token() { prio --json token create Taskwarrior | field token; }
client_id() { prio --json account | field client_id; }
raw_key() { prio key show --raw --yes-show-key; }

"${docker[@]}" network create "$net" > /dev/null
if [ "$tag" = local ]; then
  server=${PRIO_SERVER:-http://127.0.0.1:8080}
  tw_server=${TW_SERVER:-http://host.docker.internal:8080}
else
  port=${PORT:-18080}
  server=http://127.0.0.1:$port
  tw_server=http://$srv:8080
  step "prio-server $tag"
  "${docker[@]}" run -d --name "$srv" --network "$net" -p "127.0.0.1:$port:8080" \
    -e SIGNUP=open -e WEB_URL=http://localhost -v "$vol:/data" \
    "ghcr.io/rooday/prio-server:$tag" > /dev/null
  for _ in $(seq 1 30); do
    curl -fsS "$server/healthz" > /dev/null 2>&1 && break
    sleep 1
  done
fi
curl -fsS "$server/account/api/info"; echo

step "Taskwarrior"
image=${TW_IMAGE:-prio-tw-check:sid}
if [ -z "${TW_IMAGE:-}" ]; then
  printf '%s\n' 'FROM debian:sid' \
    'RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends taskwarrior && rm -rf /var/lib/apt/lists/*' \
    | "${docker[@]}" build -q -t "$image" - > /dev/null
fi
"${docker[@]}" run -d --name "$twc" --network "$net" \
  --add-host=host.docker.internal:host-gateway "$image" sleep infinity > /dev/null
tw 'task --version'

step "Account, a task, a token (Step 2)"
curl -fsS -H 'Content-Type: application/json' \
  -d "{\"email\":\"$email\",\"password\":\"$pw\",\"device_name\":\"signup\"}" \
  "$server/account/api/signup" > /dev/null
# Off a terminal: the password, then an empty key answer (a new key).
printf '%s\n\n' "$pw" | prio login --server "$server" --email "$email" --device-name check > /dev/null
prio add "from prio" > /dev/null
prio sync
token_json=$(prio --json token create Taskwarrior)
token=$(field token <<< "$token_json")
token_id=$(grep '"id"' <<< "$token_json" | head -1 | tr -dc 0-9)
echo "token $token_id"

step "Taskwarrior -> include file, both directions (Step 3)"
settings "$token" "$(client_id)" "$(raw_key)"
tw 'echo "include /root/prio.rc" > /root/.taskrc'
tw 'task sync' || fail "task sync"
tw 'task rc.verbose=nothing list' | grep -q "from prio" || fail "task list lacks 'from prio'"
tw 'task add "from tw" && task sync' || fail "task add/sync"
prio sync
prio show | grep -q "from tw" || fail "prio show lacks 'from tw'"
echo "ok: both directions"

step "Revoked token (Step 4)"
prio devices revoke "$token_id"
if out=$(tw 'task sync' 2>&1); then fail "task sync succeeded with a revoked token: $out"; fi
echo "$out"
grep -q "401" <<< "$out" || fail "no 401 in: $out"
echo "ok: revoked token refused"

step "Key rotation and recovery (Step 5)"
settings "$(new_token)" "$(client_id)" "$(raw_key)"
tw 'task sync' > /dev/null || fail "task sync with a fresh token"
printf '%s\n' "$pw" | prio key rotate --yes > /dev/null 2>&1 || fail "prio key rotate"
settings "$(new_token)" "$(client_id)" "$(raw_key)"
if out=$(tw 'task sync' 2>&1); then
  echo "note: task sync after the rotation succeeded without a reset: $out"
else
  echo "$out"
fi
tw 'mv ~/.task/taskchampion.sqlite3 ~/.task/taskchampion.sqlite3.old && task sync' || fail "task sync on a fresh database"
list=$(tw 'task rc.verbose=nothing list')
grep -q "from prio" <<< "$list" && grep -q "from tw" <<< "$list" || fail "tasks missing after recovery: $list"
tw 'task add "after rotate" && task sync' > /dev/null || fail "task add/sync after recovery"
prio sync
prio show | grep -q "after rotate" || fail "prio show lacks 'after rotate'"
echo "ok: recovered after the rotation"

step "PASS"
