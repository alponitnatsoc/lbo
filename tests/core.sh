#!/usr/bin/env bash
# Compares `status`, `report` and `stale` with saved recordings of the shell version, on small sample projects.
#   tests/core.sh             check the Rust program (core/target/release/lbo-core, or $LBO_CORE) against the recordings
#   tests/core.sh --shell     check the shell version against the same recordings
#   tests/core.sh --record    write the recordings again from the shell version
# ONLY=status (or report, stale) limits it to one command.
# jq before 1.8 exits 2 on damaged JSON, later versions 5; both are recorded as 5.
# Compared: standard output, exit code, and which logs/*.run records are left. Error text is not compared.
set -eu
export LC_ALL=C GIT_CONFIG_GLOBAL=/dev/null
# In a git hook, git may name the real repository in GIT_DIR and similar variables; the throwaway repos must not use it.
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars)
SKILL=$(cd "$(dirname "$0")/.." && pwd -P); L=$SKILL/scripts/lbo.sh; REC=$SKILL/tests/core
mode=${1:-}; core=${LBO_CORE:-$SKILL/core/target/release/lbo-core}
case $mode in --shell|--record) core="" ;; "") [ -x "$core" ] || { echo "build it first: cargo build --release --locked --manifest-path core/Cargo.toml" >&2; exit 1; } ;; *) echo "usage: tests/core.sh [--shell|--record]" >&2; exit 2 ;; esac
T=$(cd "$(mktemp -d)" && pwd -P); trap 'kill "$live" 2>/dev/null || true; rm -rf "$T"' EXIT
sleep 600 & live=$!; disown
sleep 0 & dead=$!; wait "$dead"
mkdir "$T/repo"; git -C "$T/repo" init -q; cd "$T/repo"
export LBO_NO_UPDATE_CHECK=1

# ---- building blocks: $S is the sample's state folder, $NOW its clock ------------------------------
stamp() { date -r "$1" +%Y%m%d%H%M.%S 2>/dev/null || date -d "@$1" +%Y%m%d%H%M.%S; }
age() { local s=$1; shift; find "$@" -type f -exec touch -t "$(stamp $((NOW - s)))" {} +; }   # seconds, then files or folders
json() { jq --argjson now "$NOW" 'walk(if type == "string" and test("^@[0-9]+$") then $now - (ltrimstr("@") | tonumber) else . end)' > "$S/$1"; }   # "@90" means 90 seconds ago
board() { json board.json; }
backlog() { json backlog.json; }
worktree() {   # $1 name, $2 age of its commit and files in seconds
  mkdir -p "$S/wt/$1"; git -C "$S/wt/$1" init -q; echo x > "$S/wt/$1/f"; git -C "$S/wt/$1" add f
  GIT_AUTHOR_DATE="@$((NOW - $2)) +0000" GIT_COMMITTER_DATE="@$((NOW - $2)) +0000" git -C "$S/wt/$1" -c user.name=t -c user.email=t@t commit -qm x
  age "$2" "$S/wt/$1"
}
run() {   # $1 name, $2 folder, $3 pid, $4 process group, $5 started s ago, $6 usual s or null, $7 last output s ago
  echo out > "$S/logs/$1.log"; age "$7" "$S/logs/$1.log"
  jq -n --arg n "$1" --arg c "$2" --arg l "$S/logs/$1.log" --argjson p "$3" --argjson g "$4" --argjson s $((NOW - $5)) --argjson u "$6" \
    '{pid: $p, pg: $g, name: $n, cmd: "true", cwd: $c, log: $l, start: $s, max: 30, quiet: 5, usual: $u}' > "$S/logs/$1.log.run"
}
LOOP='"loop":{"status":"RUN","mode":"auto","runtime":"claude","account":0,"note":"a note"},"feature":{"id":"R02","gate":"OPEN"}'

# ---- the sample projects ---------------------------------------------------------------------------
c_empty() { :; }
c_no_backlog() {
  board <<<"{$LOOP,\"tasks\":[{\"id\":\"T1\",\"title\":\"one\",\"status\":\"READY\",\"est_pct\":4}]}"; echo hi > "$S/drafts/R09.request.md"
}
c_no_feature() {   # what an older version left behind: feature null, no est_pct, unknown fields
  board <<<'{"loop":{"status":"HALT","mode":"auto","runtime":"codex","account":1,"note":"","autonomy":"decide"},"feature":null,"tasks":[{"id":"T1","status":"DONE","extra":{"a":[1]}}],"steps":[],"telemetry":[]}'
  backlog <<<'{"items":[],"unknown":true}'
}
c_running() {   # one task of each kind of activity, and a step that just started
  worktree T1 7200; worktree T2 30; worktree T5 7200; echo new > "$S/wt/T5/g"; age 60 "$S/wt/T5/g"
  board <<<"{$LOOP,\"tasks\":[
    {\"id\":\"T1\",\"title\":\"just started\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@59\",\"est_pct\":4},
    {\"id\":\"T2\",\"title\":\"recent commit\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@3600\",\"est_pct\":2.5},
    {\"id\":\"T3\",\"title\":\"no start time\",\"status\":\"IN_PROGRESS\",\"est_pct\":1},
    {\"id\":\"T4\",\"title\":\"tab\\tand \\\"quotes\\\" y español\",\"status\":\"BLOCKED\",\"est_pct\":0},
    {\"id\":\"T5\",\"title\":\"recent file\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@1200\",\"est_pct\":4}],
    \"steps\":[{\"id\":\"gate\",\"role\":\"verifier\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@120\",\"est_pct\":1}]}"
}
c_stale() {   # a quiet worktree, a missing one, a shared one, and a quiet role step
  worktree T1 7200; worktree _int 7200
  board <<<"{$LOOP,\"tasks\":[
    {\"id\":\"T1\",\"title\":\"quiet\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@6000\",\"est_pct\":4},
    {\"id\":\"T2\",\"title\":\"no worktree\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@1300\",\"est_pct\":4},
    {\"id\":\"T3\",\"title\":\"serial\",\"wt\":\"_int\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@1199\",\"est_pct\":4},
    {\"id\":\"T4\",\"title\":\"exactly at the limit\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@1200\",\"est_pct\":4}],
    \"steps\":[{\"id\":\"gate\",\"role\":\"verifier\",\"started_at\":\"@7200\",\"est_pct\":1}]}"
}
c_steps() {   # a role step is active while a state folder changes
  worktree _int 7200; echo f > "$S/findings/x.md"; age 100 "$S/findings"
  board <<<"{$LOOP,\"tasks\":[],\"steps\":[{\"id\":\"R02\",\"role\":\"analyst\",\"started_at\":\"@4000\",\"est_pct\":4},{\"id\":\"plan\",\"role\":\"architect\",\"started_at\":\"@10\",\"est_pct\":5.3}]}"
}
c_checks() {   # running (usual time known, unknown, exceeded), without its watchdog, ended, and one in a folder with a similar name
  local t; for t in T1 T2 T3 T4 T5 _int; do worktree $t 7200; done; mkdir "$S/wt/T5x"
  run a "$S/wt/T1" "$live" "$live" 65 60 5; run b "$S/wt/T2/sub" "$live" "$live" 65 null 0; run c "$S/wt/T3" "$live" "$live" 700 61 125
  run d "$S/wt/T4" "$dead" "$live" 50 null 9; run e "$S/wt/T5" "$dead" "$dead" 50 null 9; run f "$S/wt/T5x" "$live" "$live" 50 null 9
  run g "$S/wt/_int" "$live" "$live" 90 60 1; run h "$S/wt/_int" "$live" "$live" 91 60 1; echo '{"pid":' > "$S/logs/bad.log.run"
  board <<<"{$LOOP,\"tasks\":[$(for t in T1 T2 T3 T4 T5; do printf '{"id":"%s","title":"t","status":"IN_PROGRESS","started_at":"@3000","est_pct":4},' $t; done)
    {\"id\":\"T6\",\"title\":\"t\",\"status\":\"READY\",\"est_pct\":1}],\"steps\":[{\"id\":\"gate\",\"role\":\"verifier\",\"started_at\":\"@3000\",\"est_pct\":1}]}"
}
c_orphan() {   # work whose session has ended
  board <<<"{$LOOP,\"tasks\":[{\"id\":\"T1\",\"title\":\"t\",\"status\":\"IN_PROGRESS\",\"started_at\":\"@60\",\"est_pct\":4,\"owner\":\"$dead|Mon Jan 1 00:00:00 2024\"}],
    \"steps\":[{\"id\":\"gate\",\"role\":\"verifier\",\"started_at\":\"@60\",\"est_pct\":1,\"owner\":\"$dead|Mon Jan 1 00:00:00 2024\"}]}"
  backlog <<<'{"items":[{"id":"R02","title":"two","status":"ACTIVE"}]}'
}
c_finished() {   # every kind of backlog item, waiting requests, decisions and skill proposals
  backlog <<<'{"land":"squash","items":[
    {"id":"R01","title":"one","status":"DONE","method":"manual","result":null},
    {"id":"R02","title":"two","status":"DONE","result":{"quota_pct":23,"tasks":5,"retries":0,"blocked":1,"fix_rounds":2,"human_stops":3,"sessions":4},"checkpoint":{"before":"a","after":"b"}},
    {"id":"R03","title":"three","status":"DONE","method":"skill","result":{"quota_pct":7.5,"tasks":2,"other":"x"},"checkpoint":{"after":"c"}},
    {"id":"R04","title":"four","status":"PARKED","parked":{"reason":"needs a \"yes\"","at":1}},
    {"id":"R05","title":"five","status":"PARKED"},
    {"id":"R06","title":"six","status":"ROLLED_BACK","checkpoint":{"after":"d"}},
    {"id":"R07","title":"siete ñ","status":"PENDING"},{"id":"R08","status":"NEEDS_UPDATE"},
    {"id":"R-LONG-NAME","title":"long","status":"DONE","method":"by-hand-and-more","result":{"quota_pct":100}}]}'
  echo a > "$S/drafts/R07.request.md"; echo a > "$S/drafts/R11.request.md"; echo a > "$S/drafts/R10.request.md"; echo a > "$S/drafts/map.request.md"; echo '{}' > "$S/drafts/R12.json"
  cat > "$S/decisions.jsonl" <<'J'
{"at":1,"id":"a","req":"R02","by":"decider","question":"q","decision":"yes","why":"w","limit":"none"}
{"at":2,"id":"b","req":"R02","by":"orchestrator","question":"q","decision":"ASK: free or paid?","why":"w","limit":"none"}
{"at":3,"id":"c","req":"R02","by":"decider","question":"q","decision":"PARK","why":"w","limit":"money"}
{"at":4,"id":"b","req":"R02","by":"person","question":"q","decision":"free","why":"w","limit":"none"}
{"at":5,"id":"a","req":"R02","by":"decider","question":"q","decision":"ASK again","why":"w"}
{"at":6,"id":"d","req":"R02","by":"decider","question":"q","decision":"ASK: which name?","why":"w","limit":"none"}
{"at":7,"id":"d","req":"R02","by":"person","question":"q","decision":"lbo","why":"w","limit":"none"}
J
  printf '# Proposals\n## one\ntext\n## two\n### not one\n' > "$LBO_HOME/skill-proposals.md"
}
c_nothing_finished() { backlog <<<'{"items":[{"id":"R01","title":"one","status":"PENDING"}]}'; : > "$S/decisions.jsonl"; : > "$LBO_HOME/skill-proposals.md"; }
c_bad_board() { echo '{"loop": {"status": "RUN"' > "$S/board.json"; backlog <<<'{"items":[]}'; }
c_empty_board() { : > "$S/board.json"; }
c_bad_backlog() { echo '{"items":[{"id":"R01",]}' > "$S/backlog.json"; echo a > "$S/drafts/R10.request.md"; }
c_bad_decisions() { backlog <<<'{"items":[{"id":"R01","status":"DONE"}]}'; echo '{"id":"a",' > "$S/decisions.jsonl"; }

CASES="empty no_backlog no_feature running stale steps checks orphan finished nothing_finished bad_board empty_board bad_backlog bad_decisions"
bad=0; n=0; meant=0; [ "$mode" != --record ] || mkdir -p "$REC"
for c in $CASES; do
  for cmd in status report stale "stale 5" "stale x"; do
    case $cmd in ${ONLY:-}*) ;; *) continue ;; esac
    export LBO_HOME=$T/home; rm -rf "$LBO_HOME"; S=$(LBO_CORE="" "$L" path); NOW=$(date +%s); "c_$c"
    out=$T/out; f=$REC/$c.$(echo "$cmd" | tr ' ' '-').txt; rc=0
    # shellcheck disable=SC2086
    LBO_NOW=$NOW LBO_CORE=$core "$L" $cmd > "$out" 2>"$T/err" || rc=$?
    { echo "exit $rc"; for r in "$S"/logs/*.run; do [ ! -e "$r" ] || echo "left $(basename "$r")"; done; } >> "$out"
    sed -e "s|$S|STATE|g" -e "s|$LBO_HOME|HOME|g" -e "s|-- -$live|-- -GROUP|g" -e 's/^exit 2$/exit 5/' "$out" > "$out.txt"; n=$((n + 1))
    # On purpose, the Rust program reports an unreadable board as an error where the shell version says all is well.
    if [ -z "$mode" ]; then case "$c $cmd" in "empty_board status"|"empty_board stale"|"empty_board stale 5"|"bad_board stale"|"bad_board stale 5")
      if [ "$(cat "$out.txt")" = "exit 5" ] && grep -q 'board.json is damaged' "$T/err"; then meant=$((meant + 1)); continue; fi ;; esac; fi
    if [ "$mode" = --record ]; then cp "$out.txt" "$f"
    elif ! diff "$f" "$out.txt" > "$T/diff"; then bad=$((bad + 1)); echo "DIFFERENT: $c, lbo.sh $cmd (< recorded, > now)"; sed 's/^/  /' "$T/diff" "$T/err"; fi
  done
done
if [ "$mode" = --record ]; then echo "recorded $n"; exit 0; fi
echo "$((n - bad - meant)) of $n the same as the recordings, $meant different on purpose (unreadable board), $bad wrong"; [ "$bad" -eq 0 ]
