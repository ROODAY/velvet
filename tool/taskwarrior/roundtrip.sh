#!/usr/bin/env bash
# Round-trips Velvet's data model through a real Taskwarrior 3.6: what Velvet
# writes, `task` reads, and the other way round, over a local velvet-server.
# Every check prints `ok <name>` or `FAIL <name>`; the script exits non-zero
# when any failed. Builds on check.sh (see there for the setup this repeats).
#
# The checks:
#   - every field of the data model, plus priority, tags, an annotation,
#     keep reminding, depends, wait, until, start and a UDA: written in
#     Velvet, `task export` shows the whole map; written with `task`,
#     Velvet's raw backup (`velvet export`) shows it and nothing else changed;
#   - repeats: made in Velvet and completed in Taskwarrior, made in
#     Taskwarrior and completed in Velvet, completed on both sides before a
#     sync: one successor each time;
#   - `task all`, `task export all` and `task tags` hide Velvet's records;
#   - a list record that Taskwarrior completed is repaired by Velvet;
#   - a list renamed with the guide's commands: the modified (pending) list
#     record stays out of `task next`, `task list` and the other reports;
#   - a date changed with `task modify` shows in `velvet show`;
#   - tags added and removed on each side, and renamed and deleted in Velvet;
#   - a priority of the user's own (uda.priority.values), kept by Velvet;
#   - a subtask is a `depends` entry, in the same keys Taskwarrior 3.6 writes;
#   - `velvet taskwarrior` merges the user's own report.all.filter, and
#     refuses Taskwarrior 3.5.
#
# Run it on Linux or in WSL, next to the Docker engine (as check.sh).
# Usage: VELVET_CHECK_PASSWORD=<throwaway> tool/taskwarrior/roundtrip.sh <tag>|<image>
#   <tag>    runs ghcr.io/porplehq/velvet-sync:<tag> (fresh volume, signup open)
#   <image>  the same with any image, e.g. velvet-server:dev (has a `:`)
# Env:
#   VELVET_CHECK_PASSWORD  the throwaway account's password (required)
#   VELVET_BIN   the Linux velvet CLI (default: target/debug/velvet of this repo)
#   DOCKER       the docker command (default: docker)
#   TW_IMAGE     Taskwarrior 3.6 (default velvet-tw:3.6.0, built from upstream's
#                docker/task.dockerfile at tag v3.6.0 when missing)
#   TW_OLD_IMAGE Taskwarrior 3.5 for the refusal (default velvet-tw:3.5, built
#                from tag v3.5.0 when missing)
#   KEEP         set to keep the containers, volume and temp dir afterwards
#   PORT         host port for the server (default 18081)
# Needs docker, git, curl, jq and python3. Throwaway data only: a temp
# --data dir and a temp taskrc, never ~/.taskrc.
set -uo pipefail

arg=${1:?usage: roundtrip.sh <tag>|<image>}
pw=${VELVET_CHECK_PASSWORD:?set VELVET_CHECK_PASSWORD to a throwaway password}
case $pw in *[\"\\]*) echo "VELVET_CHECK_PASSWORD can't contain \" or \\" >&2; exit 2 ;; esac
[ "$(uname -s)" = Linux ] || { echo "run roundtrip.sh on Linux or in WSL (see its header)" >&2; exit 2; }
repo=$(cd "$(dirname "$0")/../.." && pwd)
bin=${VELVET_BIN:-$repo/target/debug/velvet}
read -ra docker <<< "${DOCKER:-docker}"
email=tw-roundtrip@example.test
run=velvet-rt-$$
srv=$run-server twc=$run-task vol=$run-data
work=$(mktemp -d)
data=$work/velvet
export TASKRC=$work/taskrc
failed=0

cleanup() {
  "${docker[@]}" rm -f "$twc" "$srv" > /dev/null 2>&1 || true
  "${docker[@]}" volume rm "$vol" > /dev/null 2>&1 || true
  rm -rf "$work"
}
[ -n "${KEEP:-}" ] || trap cleanup EXIT

step() { printf '\n== %s\n' "$*"; }
die() { printf 'FAIL setup: %s\n' "$*" >&2; exit 1; }
ok() { echo "ok $1"; }
bad() { printf 'FAIL %s%s\n' "$1" "${2:+: $2}"; failed=1; }
# expect <name> <expected> <actual>
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "expected [$2], got [$3]"; fi; }
# has <name> <text> <needle>: ok when the text contains the needle.
has() { if grep -qF -- "$3" <<< "$2"; then ok "$1"; else bad "$1" "no [$3] in [$2]"; fi; }
lacks() { if grep -qF -- "$3" <<< "$2"; then bad "$1" "[$3] is in [$2]"; else ok "$1"; fi; }

velvet() { "$bin" --data "$data" "$@"; }
# Runs the shell command $1 in the Taskwarrior container.
tw() { "${docker[@]}" exec "$twc" sh -c "$1"; }
# `task <args>`. Arguments are plain words, or contain spaces.
t() { local a; a=$(printf ' %q' "$@"); tw "task$a"; }
vsync() { velvet sync > /dev/null || bad "velvet sync"; }
tsync() { tw 'task sync' > /dev/null || bad "task sync"; }
# After Velvet wrote something, and after Taskwarrior did.
v2t() { vsync; tsync; }
t2v() { tsync; vsync; }
# The raw map of the record $1 as Velvet stores it (`velvet export`).
vraw() { velvet export | jq -S --arg u "$1" '.records[] | select(.uuid == $u) | .data'; }
# The statuses, sorted, of the tasks titled $1, in Velvet and in Taskwarrior.
v_statuses() { velvet export | jq -r --arg d "$1" '[.records[].data | select(.description == $d) | .status] | sort | join(",")'; }
t_statuses() { t export | jq -r --arg d "$1" '[.[] | select(.description == $d) | .status] | sort | join(",")'; }
v_uuids() { velvet export | jq -r --arg d "$1" '[.records[] | select(.data.description == $d) | .uuid] | sort | join(",")'; }
t_uuids() { t export | jq -r --arg d "$1" '[.[] | select(.description == $d) | .uuid] | sort | join(",")'; }
# The tags, sorted, of the task $1 (titled $2) in Velvet, and of the task $1 in
# Taskwarrior.
v_tags() { velvet --json search "$2" --all | jq -r --arg u "$1" '.groups[] | (.open + .completed)[].task | select(.id == $u) | .tags | sort | join(",")'; }
t_tags() { t "uuid:$1" export | jq -r '.[0].tags // [] | sort | join(",")'; }
# The titles, sorted, that Taskwarrior finds by the tag $1.
t_tagged() { t "+$1" export | jq -r 'map(.description) | sort | join(",")'; }
# The keys whose values differ between the raw maps in files $1 and $2,
# ignoring `modified`, with annotation timestamps folded to N.
changed() {
  python3 -I - "$1" "$2" << 'PY'
import json, re, sys
a, b = (json.load(open(p)) for p in sys.argv[1:3])
fold = lambda k: re.sub(r"^annotation_\d+$", "annotation_N", k)
keys = {k for k in set(a) | set(b) if k != "modified" and a.get(k) != b.get(k)}
print(" ".join(sorted({fold(k) for k in keys})))
PY
}
# Compares a raw map (file $1) with `task export` of the same task (file $2):
# Taskwarrior must show exactly what Velvet stored, in its own notation.
vs_export() {
  python3 -I - "$1" "$2" << 'PY'
import json, sys, datetime
raw = json.load(open(sys.argv[1]))
exp = json.load(open(sys.argv[2]))[0]
fmt = lambda s: datetime.datetime.fromtimestamp(int(s), datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
dates = {"entry", "scheduled", "due", "wait", "until", "start", "end"}
want, tags, notes = {}, [], []
for k, v in raw.items():
    if k == "modified" or k.startswith("dep_"):
        continue
    if k in dates:
        want[k] = fmt(v)
    elif k.startswith("tag_"):
        tags.append(k[4:])
    elif k.startswith("annotation_"):
        notes.append({"entry": fmt(k[11:]), "description": v})
    elif k == "depends":
        want["depends"] = sorted(v.split(","))
    elif k in ("iter_count", "velvet_nag"):
        want[k] = int(v)
    else:
        want[k] = v
if tags:
    want["tags"] = sorted(tags)
if notes:
    want["annotations"] = sorted(notes, key=lambda n: n["entry"])
got = {k: v for k, v in exp.items() if k not in ("id", "urgency", "modified", "uuid")}
if "tags" in got:
    got["tags"] = sorted(got["tags"])
if "depends" in got:
    got["depends"] = sorted(got["depends"])
if got != want:
    print("velvet wrote", json.dumps(want, sort_keys=True))
    print("task shows  ", json.dumps(got, sort_keys=True))
    sys.exit(1)
PY
}
# check_export <name> <uuid>: the raw map of <uuid> in Velvet against `task export`.
check_export() {
  local out
  vraw "$2" > "$work/raw.json"
  t "uuid:$2" export > "$work/exp.json"
  if out=$(vs_export "$work/raw.json" "$work/exp.json" 2>&1); then ok "$1"; else bad "$1" "$out"; fi
}
# after_change <name> <expected keys> <uuid> <shell snippet>: runs the
# snippet (it must sync both sides), and checks that exactly the expected
# keys of the raw map changed.
after_change() {
  local n=$1 want=$2 u=$3
  vraw "$u" > "$work/before.json"
  eval "$4" > /dev/null || bad "$n" "the command failed"
  vraw "$u" > "$work/after.json"
  expect "$n" "$want" "$(changed "$work/before.json" "$work/after.json")"
}
# The Docker image $2 (Taskwarrior $1), built from upstream's Dockerfile
# unless it exists. A git-URL build context doesn't work (the Dockerfile
# runs `git clean`), so it is cloned first.
tw_image() {
  "${docker[@]}" image inspect "$2" > /dev/null 2>&1 && return 0
  local src=$work/tw-$1
  git clone -q --depth 1 --branch "v$1" https://github.com/GothenburgBitFactory/taskwarrior.git "$src" \
    && "${docker[@]}" build -q -f "$src/docker/task.dockerfile" -t "$2" "$src" > /dev/null \
    || die "building $2 from upstream v$1"
  rm -rf "$src"
}
# A `task` for the host's PATH that runs Taskwarrior image $2 (`velvet
# taskwarrior` runs `task --version` and `task _get`). Prints its dir.
task_shim() {
  local d=$work/shim-$1
  mkdir -p "$d"
  printf '#!/bin/sh\nexec %s run --rm -i --network host -e TASKRC %s -v %s:%s %s task "$@"\n' \
    "${docker[*]}" "${tzmount[*]}" "$work" "$work" "$2" > "$d/task"
  chmod +x "$d/task"
  echo "$d"
}

step "velvet-server $arg"
case $arg in *:*) image=$arg ;; *) image=ghcr.io/porplehq/velvet-sync:$arg ;; esac
port=${PORT:-18081}
server=http://127.0.0.1:$port
"${docker[@]}" run -d --name "$srv" -p "127.0.0.1:$port:8080" \
  -e SIGNUP=open -e WEB_URL=http://localhost -v "$vol:/data" "$image" > /dev/null || die "starting $image"
for _ in $(seq 1 30); do
  curl -fsS "$server/healthz" > /dev/null 2>&1 && break
  sleep 1
done
curl -fsS "$server/" > /dev/null || die "no velvet-server at $server"

step "Taskwarrior"
twimage=${TW_IMAGE:-velvet-tw:3.6.0}
oldimage=${TW_OLD_IMAGE:-velvet-tw:3.5}
[ -n "${TW_IMAGE:-}" ] || tw_image 3.6.0 "$twimage"
[ -n "${TW_OLD_IMAGE:-}" ] || tw_image 3.5.0 "$oldimage"
# Taskwarrior and Velvet must agree on the time zone: Velvet reads the host's
# (/etc/localtime), so the container gets the same file.
tzmount=()
[ ! -e /etc/localtime ] || tzmount=(-v /etc/localtime:/etc/localtime:ro)
# `zzz` is a user-defined attribute, for the UDA check; `later` is a priority
# of the user's own.
printf '%s\n' 'confirmation=off' 'verbose=nothing' 'uda.zzz.type=string' 'uda.zzz.label=Zzz' \
  'uda.priority.values=H,M,later,L,' > "$TASKRC"
"${docker[@]}" run -d --name "$twc" --network host -e "TASKRC=$TASKRC" -v "$work:$work" "${tzmount[@]}" \
  "$twimage" sleep infinity > /dev/null || die "starting $twimage"
echo "task $(tw 'task --version')"
shim=$(task_shim 36 "$twimage")

step "Account, and velvet taskwarrior --yes"
curl -fsS -H 'Content-Type: application/json' \
  -d "{\"email\":\"$email\",\"password\":\"$pw\",\"device_name\":\"signup\"}" \
  "$server/account/api/signup" > /dev/null || die "signup"
printf '%s\n\n' "$pw" | velvet login --server "$server" --email "$email" --device-name roundtrip > /dev/null || die "login"
out=$(PATH=$shim:$PATH velvet taskwarrior --yes 2>&1) || die "velvet taskwarrior: $out"
grep -qx 'Taskwarrior is set up. Run `task sync`.' <<< "$out" || die "velvet taskwarrior said: $out"
lacks "velvet taskwarrior accepts 3.6" "$out" "needs Taskwarrior"
expect "the include hides Velvet's records" "velvet_kind.none:" "$(tw 'task _get rc.report.all.filter')"
expect "the include hides them from task next" "(+PENDING -WAITING limit:page) velvet_kind.none:" "$(tw 'task _get rc.report.next.filter')"

step "Velvet writes, Taskwarrior reads"
velvet list-create Work > /dev/null
T=$(velvet add "Full task" --list Work --details "some details" --date 2026-12-20T09:00 --deadline 2026-12-25 --star)
S=$(velvet add "Sub task" --list Work --parent "$T")
D=$(velvet add "All day" --date 2026-12-21)
W=$(velvet add "Waiter")
R=$(velvet add "Rep v" --date 2026-12-22 --repeat FREQ=DAILY)
N=$(velvet add "Pills" --date 2026-12-22T21:00 --repeat FREQ=DAILY --nag 15 --priority H)
C=$(velvet add "Done in velvet"); velvet done "$C" > /dev/null
X=$(velvet add "Deleted in velvet"); velvet rm "$X" > /dev/null
v2t
check_export "velvet->task: title, details, list, timed date, deadline, star, order" "$T"
check_export "velvet->task: subtask (parent, order and the mirror)" "$S"
check_export "velvet->task: date-only" "$D"
check_export "velvet->task: plain task" "$W"
check_export "velvet->task: repeat (iterative)" "$R"
check_export "velvet->task: keep reminding and priority" "$N"
check_export "velvet->task: completed" "$C"
check_export "velvet->task: deleted" "$X"
expect "velvet->task: the parent depends on its subtask" "$S" "$(t "uuid:$T" export | jq -r '.[0].depends | join(",")')"
expect "velvet->task: star is a tag" "starred" "$(t "uuid:$T" export | jq -r '.[0].tags | join(",")')"
expect "velvet->task: a repeat is iterative" "iterative fixed+" "$(t "uuid:$R" export | jq -r '.[0] | "\(.status) \(.iter_type)"')"
expect "velvet->task: the list is the project" "Work" "$(t "uuid:$T" export | jq -r '.[0].project')"

step "Taskwarrior writes, Velvet reads (one change at a time)"
after_change "task->velvet: description" "description" "$T" 't "uuid:$T" modify "description:Renamed in tw"; t2v'
after_change "task->velvet: priority" "priority" "$T" 't "uuid:$T" modify priority:H; t2v'
# Taskwarrior keeps its own `tags` list too, beside Velvet's tag_<name> keys.
after_change "task->velvet: tag" "tag_home tags" "$T" 't "uuid:$T" modify +home; t2v'
after_change "task->velvet: annotation" "annotation_N" "$T" 't "uuid:$T" annotate "a note"; t2v'
after_change "task->velvet: until" "until" "$T" 't "uuid:$T" modify until:2027-01-15; t2v'
after_change "task->velvet: start" "start" "$T" 't "uuid:$T" start; t2v'
after_change "task->velvet: UDA" "zzz" "$T" 't "uuid:$T" modify zzz:hello; t2v'
after_change "task->velvet: deadline" "due" "$T" 't "uuid:$T" modify due:2026-12-26T23:59:59; t2v'
after_change "task->velvet: date" "scheduled" "$T" 't "uuid:$T" modify scheduled:2026-12-23T08:00; t2v'
after_change "task->velvet: project" "project" "$T" 't "uuid:$T" modify project:Elsewhere; t2v'
after_change "task->velvet: keep reminding" "velvet_nag" "$N" 't "uuid:$N" modify velvet_nag:20; t2v'
expect "task writes keep reminding as whole minutes" "20" "$(vraw "$N" | jq -r .velvet_nag)"
after_change "task->velvet: wait" "wait" "$W" 't "uuid:$W" modify wait:2027-06-01; t2v'
P=$(velvet add "Finish in tw"); Q=$(velvet add "Delete in tw"); v2t
after_change "task->velvet: complete" "end status" "$P" 't "uuid:$P" done; t2v'
after_change "task->velvet: delete" "end status" "$Q" 't "uuid:$Q" delete; t2v'
yes_show=$(velvet show)
lacks "a task waiting until later is hidden from velvet show" "$yes_show" "Waiter"
after_change "task->velvet: a date-only date" "scheduled" "$D" 't "uuid:$D" modify scheduled:2026-12-27; t2v'
has "a date changed in task shows in velvet show" "$(velvet show)" "2026-12-27"
# Velvet edits the task: every key Taskwarrior wrote stays.
after_change "velvet edit keeps every key task wrote" "description" "$T" 'velvet edit "$T" --title "Back in velvet" > /dev/null; v2t'
check_export "task export shows the edited task whole" "$T"
t add "Made in tw" project:Work scheduled:2026-12-24 > /dev/null
t2v
has "a task made in task shows in velvet show" "$(velvet show Work)" "Made in tw"

step "Tags"
G=$(velvet add "Tagged v" --tag errand --tag phone); v2t
check_export "velvet->task: tags" "$G"
expect "velvet->task: task reads the tags" "errand,phone" "$(t_tags "$G")"
after_change "velvet->task: a tag added and one removed" "tag_errand tag_home" "$G" 'velvet edit "$G" --tag home --no-tag errand; v2t'
expect "velvet->task: task reads the changed tags" "home,phone" "$(t_tags "$G")"
expect "velvet->task: task doesn't find the removed tag" "" "$(t_tagged errand)"
after_change "task->velvet: a tag added" "tag_garden tags" "$G" 't "uuid:$G" modify +garden; t2v'
expect "task->velvet: velvet reads the added tag" "garden,home,phone" "$(v_tags "$G" "Tagged v")"
after_change "task->velvet: a tag removed" "tag_garden tags" "$G" 't "uuid:$G" modify -garden; t2v'
expect "task->velvet: velvet doesn't read the removed tag" "home,phone" "$(v_tags "$G" "Tagged v")"
# Taskwarrior's own `tags` list still names phone now: it must not count.
after_change "velvet removes a tag that task has in its list" "tag_phone" "$G" 'velvet edit "$G" --no-tag phone; v2t'
expect "task ignores its old list" "home" "$(t_tags "$G")"
# $T has `home` from Taskwarrior, $G from Velvet; the third is completed.
H=$(velvet add "Tagged done" --tag home); velvet done "$H" > /dev/null; v2t
expect "task finds the tag before the rename" "Back in velvet,Tagged done,Tagged v" "$(t_tagged home)"
velvet tags rename home house > /dev/null || bad "velvet tags rename"
v2t
expect "a tag renamed in velvet: task finds the new name" "Back in velvet,Tagged done,Tagged v" "$(t_tagged house)"
expect "a tag renamed in velvet: task doesn't find the old one" "" "$(t_tagged home)"
check_export "a tag renamed in velvet: task export shows the task whole" "$G"
velvet tags delete house > /dev/null || bad "velvet tags delete"
v2t
expect "a tag deleted in velvet: task doesn't find it" "" "$(t_tagged house)"
expect "a tag deleted in velvet: the star stays" "starred" "$(t_tags "$T")"

step "A priority of the user's own"
after_change "task->velvet: a custom priority" "priority" "$G" 't "uuid:$G" modify priority:later; t2v'
has "velvet show has the custom priority" "$(velvet show)" "Tagged v [later]"
has "velvet search finds the custom priority" "$(velvet search --priority later)" "Tagged v"
after_change "velvet edit keeps the custom priority" "description tag_errand" "$G" 'velvet edit "$G" --title "Own priority" --tag errand; v2t'
expect "velvet->task: task still has the custom priority" "later" "$(t "uuid:$G" export | jq -r '.[0].priority')"
check_export "velvet->task: task export shows it whole" "$G"
# This also keeps the priority column of `task all` narrow, for the checks below.
after_change "velvet replaces the custom priority" "priority" "$G" 'velvet edit "$G" --priority M; v2t'
expect "velvet->task: task has the new priority" "M" "$(t "uuid:$G" export | jq -r '.[0].priority')"

step "Subtasks and depends"
A=$(velvet add "Parent v"); B=$(velvet add "Child v" --parent "$A"); v2t
t add "Dep a" > /dev/null; t add "Dep b" > /dev/null; t2v
Ta=$(t export | jq -r '.[] | select(.description == "Dep a") | .uuid')
Tb=$(t export | jq -r '.[] | select(.description == "Dep b") | .uuid')
t "uuid:$Ta" modify "depends:$Tb" > /dev/null; t2v
# The dependency keys of a Velvet parent and of `task modify depends:`, with
# their uuids folded to U, must be the same set.
shape() {
  vraw "$1" | jq -S 'with_entries(select(.key | test("^(dep_|depends)"))) | with_entries(.key |= sub("[0-9a-f-]{36}"; "U")) | with_entries(.value |= (if . == "x" then . else "U" end))'
}
has "subtask mirror: velvet wrote depends and dep_ keys" "$(shape "$A")" "depends"
expect "subtask mirror: the same keys task 3.6 writes for depends" "$(shape "$Ta")" "$(shape "$A")"
expect "subtask mirror: task export shows the child in depends" "$B" "$(t "uuid:$A" export | jq -r '.[0].depends | join(",")')"
velvet mv "$B" --top > /dev/null
v2t
expect "subtask mirror: un-nesting removes it from depends" "null" "$(t "uuid:$A" export | jq -r '.[0].depends')"

step "Repeats"
# Velvet made it, task completes it.
t "uuid:$R" done > /dev/null; t2v
expect "repeat made in velvet, completed in task: one successor in velvet" "completed,iterative" "$(v_statuses "Rep v")"
expect "repeat made in velvet, completed in task: one successor in task" "completed,iterative" "$(t_statuses "Rep v")"
expect "repeat made in velvet, completed in task: the same records" "$(v_uuids "Rep v")" "$(t_uuids "Rep v")"
t "uuid:$N" done > /dev/null; t2v
expect "completed in task: the next occurrence keeps reminding" "20" \
  "$(velvet export | jq -r '.records[].data | select(.description == "Pills" and .status == "iterative") | .velvet_nag')"
# Task made it ("every monday", which Velvet can't show as its own rule), Velvet completes it.
t add "Rep tw" scheduled:2026-12-21 "iter:every monday" iter_type:fixed+ > /dev/null; t2v
U=$(t export | jq -r '.[] | select(.description == "Rep tw") | .uuid')
velvet done "$U" > /dev/null; v2t
expect "repeat made in task, completed in velvet: one successor in velvet" "completed,iterative" "$(v_statuses "Rep tw")"
expect "repeat made in task, completed in velvet: one successor in task" "completed,iterative" "$(t_statuses "Rep tw")"
expect "repeat made in task, completed in velvet: the same records" "$(v_uuids "Rep tw")" "$(t_uuids "Rep tw")"
# Both complete the same instance before either syncs.
Y=$(velvet add "Rep both" --date 2026-12-23 --repeat FREQ=DAILY); v2t
velvet done "$Y" > /dev/null
t "uuid:$Y" done > /dev/null
vsync; tsync; vsync; tsync
expect "both complete one instance: one successor in velvet" "completed,iterative" "$(v_statuses "Rep both")"
expect "both complete one instance: one successor in task" "completed,iterative" "$(t_statuses "Rep both")"
expect "both complete one instance: the same records" "$(v_uuids "Rep both")" "$(t_uuids "Rep both")"
new=$(v_uuids "Rep both" | tr ',' '\n' | grep -v "^$Y$" | head -n 1)
[ -n "$new" ] && check_export "both complete one instance: the successor in task export" "$new"

step "Hiding Velvet's records"
has "task export (bare) still shows the records, so the filter is what hides them" "$(t export)" "velvet_kind"
# Wide, or a description can wrap within the words looked for.
all=$(t rc.defaultwidth:200 all 2>&1)
has "task all shows tasks" "$all" "Made in"
lacks "task all hides Velvet's records" "$all" "Velvet"
exp_all=$(t export all 2>&1)
has "task export all shows tasks" "$exp_all" "Finish in tw"
lacks "task export all hides Velvet's records" "$exp_all" "velvet_kind"
lacks "task tags hides Velvet's records" "$(t tags 2>&1)" "Velvet"

step "A list record that Taskwarrior completed"
L=$(velvet export | jq -r '.records[] | select(.data.velvet_kind == "list" and .data.velvet_name == "Work") | .uuid')
[ -n "$L" ] || bad "list record" "no list record named Work"
t "uuid:$L" done > /dev/null; t2v
expect "task done on a list record is seen by velvet" "completed" "$(vraw "$L" | jq -r .status)"
lacks "task completed hides the completed list record" "$(t completed 2>&1)" "Velvet list"
expect "the list still shows in velvet" "1" "$(velvet lists | grep -c '^Work\b' | tr -d ' ')"
velvet list-rename Work Work2 > /dev/null; v2t
expect "velvet repairs the list record on its next write" "prio-list" "$(vraw "$L" | jq -r .status)"
expect "the renamed list keeps its name" "Work2" "$(vraw "$L" | jq -r .velvet_name)"
lacks "the list record is hidden again" "$(t export all 2>&1)" "velvet_kind"

step "A list renamed in Taskwarrior (the guide's commands)"
t project.is:Work2 modify project:Work3 > /dev/null
t velvet_kind:list velvet_name.is:Work2 modify velvet_name:Work3 "description:Velvet list: Work3" > /dev/null
expect "task modify makes the list record pending" "pending" "$(t "uuid:$L" export | jq -r '.[0].status')"
for r in next list ls long minimal newest oldest ready unblocked all; do
  lacks "task $r hides the modified list record" "$(t "$r" 2>&1)" "Velvet list"
done
has "task next still shows tasks" "$(t next 2>&1)" "Made in tw"
has "task list still shows tasks" "$(t list 2>&1)" "Made in tw"
t2v
expect "the rename reaches the list record" "Work3|Velvet list: Work3" "$(vraw "$L" | jq -r '"\(.velvet_name)|\(.description)"')"
expect "velvet shows the renamed list once" "1" "$(velvet lists | grep -c '^Work3\b' | tr -d ' ')"

step "velvet taskwarrior with a taskrc filter, and with Taskwarrior 3.5"
before=$(cat "$data/taskwarrior.rc" "$TASKRC" | cksum)
devices=$(velvet devices)
out=$(PATH=$(task_shim 35 "$oldimage"):$PATH velvet taskwarrior --yes 2>&1); rc=$?
expect "3.5: velvet taskwarrior exits non-zero" "1" "$([ "$rc" -ne 0 ] && echo 1 || echo 0)"
has "3.5: it says what is needed" "$out" "Velvet needs Taskwarrior 3.6 or later (found 3.5.0)"
expect "3.5: nothing was written" "$before" "$(cat "$data/taskwarrior.rc" "$TASKRC" | cksum)"
expect "3.5: no token was made" "$devices" "$(velvet devices)"
# The user's own filter, above the include (which is the last line).
{ grep -v '^include \|^# Velvet sync' "$TASKRC"; echo 'report.all.filter=status:pending'; echo 'report.next.filter=+PENDING limit:5'; } > "$work/rc.new"
mv "$work/rc.new" "$TASKRC"
out=$(PATH=$shim:$PATH velvet taskwarrior --yes 2>&1) || bad "velvet taskwarrior with a filter" "$out"
expect "a taskrc filter is kept: (theirs) velvet_kind.none:" "(status:pending) velvet_kind.none:" "$(tw 'task _get rc.report.all.filter')"
expect "a taskrc next filter is kept" "(+PENDING limit:5) velvet_kind.none:" "$(tw 'task _get rc.report.next.filter')"
PATH=$shim:$PATH velvet taskwarrior --yes > /dev/null 2>&1
expect "running it again keeps the same filter" "(status:pending) velvet_kind.none:" "$(tw 'task _get rc.report.all.filter')"
expect "running it again keeps the same next filter" "(+PENDING limit:5) velvet_kind.none:" "$(tw 'task _get rc.report.next.filter')"
expect "running it again keeps one include line" "1" "$(grep -c '^include ' "$TASKRC")"
tsync

step "Result"
if [ "$failed" -eq 0 ]; then echo "PASS"; else echo "FAILED"; fi
exit "$failed"
