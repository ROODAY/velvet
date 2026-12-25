#!/usr/bin/env bash
# Fails when a tracked file still uses the old product name "Prio". Run from anywhere in the repo:
#   tool/check-no-prio.sh
# The pattern matches the name as a word or as a prefix before punctuation or a capital (prio-, prio_,
# prio., prio:, prio/, PRIO_, PrioWasm) but not the English words prior, priority, prioritize.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

PATTERN='(?<![A-Za-z])(?:[Pp]rio(?![a-z])|PRIO(?![A-Z]))|(?<=[a-z])Prio(?![a-z])'

# Self-test of the pattern: every "bad" sample must match, every "ok" sample must not.
selftest() {
  local s
  for s in prio prio-list prio.details prio_sync PRIO_TOKEN PrioWasm "Prio 0.3" prio://x "x.prio1:" "prio/x" isPrio; do
    printf '%s\n' "$s" | grep -q -P "$PATTERN" || { echo "self-test: '$s' should match" >&2; exit 2; }
  done
  for s in prior priority Priority prioritize PRIORITY prioritise unprioritized; do
    printf '%s\n' "$s" | grep -q -P "$PATTERN" && { echo "self-test: '$s' should not match" >&2; exit 2; }
  done
  return 0
}
selftest

# Allowlist: "path regex|||text regex". A hit is allowed only when both match. Reason per group.
ALLOW=(
  # The CI step and the eol rule that name this script.
  '^(\.gitattributes|\.github/workflows/ci\.yml)$|||check-no-prio'
  # History and the upgrade guide describe the old name on purpose.
  '^docs/differences-from-google-tasks/|||.'
  '^docs/upgrading-from-prio\.md$|||.'
  # Generated third-party text; only an unchangeable upstream name could appear here.
  '(^|/)(Cargo\.lock|package-lock\.json|pubspec\.lock)$|||.'
  # Frozen data format: task data keys (prio.<key>), list/meta record markers, backup format id.
  '^crates/velvet-core/src/(keys|record|pairing|rejoin|views|export|reminders)\.rs$|||prio-(list|meta|export)'
  # The round-trip suite checks the frozen list record status after Velvet repairs it.
  '^tool/taskwarrior/roundtrip\.sh$|||"prio-list"'
  # Refusing 0.7's (schema 2) settings takes its schema key; the tests write what 0.7 wrote.
  '^crates/velvet-core/src/keys\.rs$|||"prio\.schema";'
  '^crates/velvet-core/src/store/mod\.rs$|||"prio\.[a-z_]+"'
  # The frozen namespace uuid is derived from this URL.
  '^crates/velvet-core/src/keys\.rs$|||prio\.app/ns'
  # Persisted wipe markers and backup suffix (files on users disks) and their temp dirs in tests.
  '^crates/velvet-core/src/engine\.rs$|||prio-wipe'
  '^crates/velvet-cli/(src|tests)/[a-z_]+\.rs$|||prio-wipe'
  # Legacy migration code and tests: data folder, database file, IndexedDB names, localStorage keys.
  '^crates/velvet-cli/(src|tests)/(files|main)\.rs$|||migrate_from_prio|prio-cli|Prio|prio folder|prio_folder'
  '^crates/velvet-server/(src/accounts/db\.rs|src/lib\.rs|tests/db_rename\.rs)$|||prio-server\.sqlite3|Prio'
  '^apps/web/src/engine/legacyDb(\.test)?\.ts$|||.'
  '^apps/web/e2e/legacy-db\.spec\.ts$|||.'
  '^apps/web/src/(lib/migrateKey(\.test)?|state/prefs|reminders/shown(\.test)?)\.ts$|||prio\.(prefs|shown)|Prio-era'
  # `velvet taskwarrior` replaces the include line Prio 0.7 wrote (`# Prio sync`, `.../prio-cli/taskwarrior.rc`).
  '^crates/velvet-cli/(src/(taskrc|account_cmd)|tests/taskwarrior)\.rs$|||prio-cli|Prio|prio_include|PRIO_INCLUDE|prio taskwarrior'
  # Old-code refusal: the prio:// scheme check, its message, and the rejected prio1:/prio2: key prefixes.
  '^crates/velvet-(core|cli)/src/(key|pairing|account_cmd)\.rs$|||prio://|PRIO://|prio[12]:|PRIO1:|from Prio|old_prio_code|made by Prio'
  '^apps/mobile/(lib|test)/.*\.dart$|||prio[12]:|Prio 0\.4'
  # Historical upgrade notes (Prio 0.3/0.4) and the owner's old compose volume name.
  '^docs/self-hosting\.md$|||prio-server 0\.4|prio key rotate|upgrading-from-prio'
  '^deploy/server/README\.md$|||Prio 0\.3|prio-server 0\.4|prio key rotate'
  '^docs/testing/migration-0\.3-rehearsal\.md$|||prioKey|prio_sync-data'
  '^deploy/docker-compose\.yml$|||name: prio|prio_sync-data|upgrading-from-prio'
  # The owner's real keystore path and alias.
  '^apps/mobile/README\.md$|||\.prio|alias prio|keyAlias=prio'
)

bad=0
while IFS= read -r hit; do
  path=${hit%%:*}
  rest=${hit#*:}
  text=${rest#*:}
  ok=0
  for rule in "${ALLOW[@]}"; do
    pre=${rule%%|||*}
    pat=${rule#*|||}
    if [[ $path =~ $pre ]] && printf '%s\n' "$text" | grep -q -E "$pat"; then ok=1; break; fi
  done
  if [[ $ok -eq 0 ]]; then echo "$hit"; bad=1; fi
done < <(
  # git grep exits 1 when nothing matches (fine) and 2 or more on a real error.
  rc=0
  git grep -n -I -P "$PATTERN" -- . ':!tool/check-no-prio.sh' || rc=$?
  if [[ $rc -ge 2 ]]; then echo "check-no-prio: git grep failed (status $rc)" >&2; echo "GREP-ERROR:0:git grep failed"; fi
)

if [[ $bad -ne 0 ]]; then
  echo "check-no-prio: leftover Prio names above. Rename them, or allowlist them in tool/check-no-prio.sh with a reason." >&2
  exit 1
fi
echo "check-no-prio: ok"
