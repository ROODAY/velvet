#!/usr/bin/env bash
# The `ci-ok` check of .github/workflows/ci.yml: passes when every needed job passed. A skipped job counts as passed
# only when tool/ci_changes.sh said that the change doesn't need it.
#   tool/ci_ok.sh < needs.json    toJSON(needs) of the ci-ok job
#   tool/ci_ok.sh --selftest
set -euo pipefail

# The output of `changes` that each job runs on. A job that isn't here must never be skipped.
GATES='{
  "core": "core",
  "web": "web", "web-build": "web", "web-e2e": "web",
  "web-image": "web_image",
  "server-image": "server",
  "mobile": "mobile",
  "android-emulator": "app",
  "site": "site"
}'

verdict() {
  jq -e --argjson gates "$GATES" '
    (.changes.outputs // {}) as $out
    | to_entries
    | length > 0 and all(
        .value.result == "success"
        or (.value.result == "skipped" and $gates[.key] != null and $out[$gates[.key]] == "false"))
  ' > /dev/null
}

selftest() {
  local bad=0
  t() { # <pass|fail> <what> <changes result> <web output> <web-e2e result> <workflow-lint result>
    local got=fail
    printf '{"changes":{"result":"%s","outputs":{"web":"%s"}},"web-e2e":{"result":"%s"},"workflow-lint":{"result":"%s"}}' \
      "$3" "$4" "$5" "$6" | verdict && got=pass
    [ "$got" = "$1" ] || { echo "self-test: $2: expected $1, got $got" >&2; bad=1; }
  }
  t pass 'all green' success true success success
  t pass 'skipped by the rules' success false skipped success
  t fail 'skipped although needed (a job before it failed)' success true skipped success
  t fail 'a failure' success true failure success
  t fail 'cancelled' success true cancelled success
  t fail 'a job without a rule was skipped' success false skipped skipped
  t fail 'the rules themselves failed' failure '' skipped success
  ! echo '{}' | verdict || { echo "self-test: no jobs must fail" >&2; bad=1; }
  [ "$bad" = 0 ] || exit 1
  echo "ci_ok: self-test ok"
}

if [ "${1:-}" = --selftest ]; then selftest; exit; fi
needs="$(cat)"
jq -r 'to_entries[] | "\(.key): \(.value.result)"' <<< "$needs"
verdict <<< "$needs" || { echo "::error::a needed job failed, was cancelled, or was skipped without a reason"; exit 1; }
