#!/usr/bin/env bash
# Decides which CI jobs a change needs. Prints one `<name>=true|false` line per output of the `changes` job in
# .github/workflows/ci.yml.
#   tool/ci_changes.sh < paths              the rules, on a list of changed paths
#   tool/ci_changes.sh --diff <base> <head> the same for what differs between two commits
#   tool/ci_changes.sh --all                everything (pushes to main, manual runs)
#   tool/ci_changes.sh --selftest           checks the rules
# When in doubt it runs everything: a path that no rule knows, an empty list, a diff that fails.
set -euo pipefail

OUTPUTS=(core licenses web server web_image mobile app site)

# The outputs that the path $1 needs, or `all`, or nothing.
needs() {
  case "$1" in
    # The generated notices and what they are made from.
    apps/web/public/licenses-rust.txt) echo core licenses web ;;
    apps/mobile/assets/licenses-rust.txt) echo core licenses mobile app ;;
    tool/licenses/* | about.toml) echo core licenses ;;
    # The website shows the screenshots.
    docs/images/*) echo site ;;
    # Before the *.md rule: the images copy these folders whole, but documentation changes nothing in them.
    *.md | docs/* | .github/* | LICENSE) ;;
    Cargo.toml | Cargo.lock | rust-toolchain.toml | .cargo/*) echo all ;;
    # A crate's manifest can change the dependencies, so the notices too.
    crates/*/Cargo.toml | apps/mobile/rust/Cargo.toml) echo all ;;
    crates/velvet-core/*) echo core web server mobile app ;;
    crates/*) echo core web server app ;;
    # A member of the Cargo workspace.
    apps/mobile/rust/*) echo core server mobile app ;;
    apps/mobile/*) echo mobile app ;;
    # What the image's own checks depend on: the CSP, the build and its dependencies.
    apps/web/index.html | apps/web/vite.config.ts | apps/web/package.json | apps/web/package-lock.json) echo web web_image ;;
    apps/web/*) echo web ;;
    apps/site/*) echo site ;;
    .node-version) echo web site ;;
    deploy/web/*) echo web_image ;;
    deploy/server/* | tool/taskwarrior/*) echo server ;;
    .dockerignore) echo server web_image ;;
    *) echo all ;;
  esac
}

print_all() { local o; for o in "${OUTPUTS[@]}"; do echo "$o=true"; done; }

# Reads paths, one per line.
rules() {
  local path found=' ' any= o
  while IFS= read -r path || [ -n "$path" ]; do
    [ -n "$path" ] || continue
    any=1
    found+="$(needs "$path") "
  done
  if [ -z "$any" ] || [[ "${found//$'\n'/ }" == *" all "* ]]; then print_all; return; fi
  for o in "${OUTPUTS[@]}"; do
    if [[ "$found" == *" $o "* ]]; then echo "$o=true"; else echo "$o=false"; fi
  done
}

diff_rules() { # <base> <head>
  local changed
  # Without --no-renames, code moved into docs/ would look like documentation. quotePath: plain names, not "\303".
  changed="$(git -c core.quotePath=false diff --name-only --no-renames "$1" "$2")" || { print_all; return; }
  echo "$changed" >&2
  rules <<< "$changed"
}

selftest() {
  local bad=0
  check() { # <what> <expected true outputs> <actual lines>
    local got
    got="$(sed -n 's/=true$//p' <<< "$3" | paste -sd' ' -)"
    [ "$got" = "$2" ] || { echo "self-test: $1: expected '$2', got '$got'" >&2; bad=1; }
  }
  local all="${OUTPUTS[*]}"
  on() { check "$1" "$2" "$(printf '%b' "$1" | rules)"; }
  on '' "$all"
  on 'docs/a.png\n' ''
  on 'README.md\n.github/workflows/ci.yml\n' ''
  on 'crates/velvet-server/README.md\n' ''
  on 'new-folder/x.rs\n' "$all"
  on 'docs/a.md\nnew-file\n' "$all"
  on 'Cargo.lock\n' "$all"
  on 'crates/velvet-cli/Cargo.toml\n' "$all"
  on 'crates/velvet-core/src/lib.rs\n' 'core web server mobile app'
  on 'crates/velvet-server/src/lib.rs\n' 'core web server app'
  on 'apps/mobile/lib/main.dart\n' 'mobile app'
  on 'apps/mobile/rust/src/lib.rs\n' 'core server mobile app'
  on 'apps/web/src/main.tsx\n' 'web'
  on 'apps/web/index.html\n' 'web web_image'
  on '.node-version\n' 'web site'
  on 'apps/site/src/links.ts\n' 'site'
  on 'apps/site/README.md\n' ''
  on 'docs/images/web-board_dark.png\n' 'site'
  on 'apps/mobile/.fvmrc\n' 'mobile app'
  on 'apps/web/src/a.ts\napps/mobile/lib/b.dart\n' 'web mobile app'
  on 'apps/web/public/licenses-rust.txt\n' 'core licenses web'
  on 'deploy/web/nginx.conf\n' 'web_image'
  on 'deploy/server/Dockerfile\n' 'server'
  on 'tool/taskwarrior/roundtrip.sh\n' 'server'
  on 'tool/licenses/generate.sh\n' 'core licenses'
  on 'tool/ci_changes.sh\n' "$all"
  # No newline at the end of the list.
  on 'apps/web/src/a.ts' 'web'

  # Code moved into docs/ is a change to the code.
  local repo
  repo="$(mktemp -d)"
  (
    cd "$repo"
    git init -q
    g() { git -c user.name=t -c user.email=t@example.test -c commit.gpgsign=false "$@"; }
    mkdir -p apps/web/src docs
    seq 50 > apps/web/src/a.ts
    g add . && g commit -qm 1
    git mv apps/web/src/a.ts docs/a.ts
    g commit -qm 2
  )
  check 'a move into docs/' web "$(cd "$repo" && diff_rules HEAD^ HEAD 2> /dev/null)"
  check 'a diff that fails' "$all" "$(cd "$repo" && diff_rules no-such-commit HEAD 2> /dev/null)"
  rm -rf "$repo"
  [ "$bad" = 0 ] || exit 1
  echo "ci_changes: self-test ok"
}

case "${1:-}" in
  --selftest) selftest ;;
  --all) print_all ;;
  --diff) diff_rules "$2" "$3" ;;
  '') rules ;;
  *) echo "usage: tool/ci_changes.sh [--all | --diff <base> <head> | --selftest]" >&2; exit 2 ;;
esac
