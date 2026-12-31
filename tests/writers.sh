#!/usr/bin/env bash
# Compares the commands that change state files with recordings of 0.8.1, the last version that wrote them in shell:
# output, exit code, and every state file after each command.
#   tests/writers.sh                      check this version against tests/writers/
#   tests/writers.sh --record <lbo.sh>    write the recordings again, from the lbo.sh of 0.8.1
# tests/writers/<case>.meant holds the lines that differ on purpose, each group under a "# reason". They must match exactly:
# another difference fails, and so does one that is no longer there.
# ONLY=<case> limits it to one case. Not compared: key order, null and empty values, the order of map links, times,
# owners, `calib` and `telemetry` (0.8.1 left those two to the agent), and error text that does not come from lbo.
set -eu
export LC_ALL=C GIT_CONFIG_GLOBAL=/dev/null LBO_NO_UPDATE_CHECK=1
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) LBO_LOCK
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
export GIT_AUTHOR_DATE="2024-01-01T00:00:00Z" GIT_COMMITTER_DATE="2024-01-01T00:00:00Z"   # so commit ids are the same every time
SKILL=$(cd "$(dirname "$0")/.." && pwd -P); REC=$SKILL/tests/writers; L=$SKILL/scripts/lbo.sh; record=0
case ${1:-} in --record) record=1; L=${2:?usage: tests/writers.sh --record <lbo.sh of 0.8.1>}; mkdir -p "$REC" ;; "") ;; *) echo "usage: tests/writers.sh [--record <lbo.sh>]" >&2; exit 2 ;; esac
T=$(cd "$(mktemp -d)" && pwd -P); trap 'rm -rf "$T"' EXIT
export HOME=$T/user; mkdir -p "$HOME"; NOW=$(date +%s)
export LBO_OWNER_PID=$$   # the recordings have an owner; without this there is one only inside a Claude Code or Codex session

plain() { sed -e "s|$S|STATE|g" -e "s|$LBO_HOME|HOME|g" -e "s|$T|TMP|g" -e 's/([0-9]*m)/(TIME)/' -e 's/until [0-9][0-9]:[0-9][0-9]/until TIME/'; }
NORMAL='def tidy: walk(if type == "number" then (. + 0 | if . > 1500000000 then "TIME" else . end)
  elif type == "object" then (if has("owner") then .owner = "OWNER" else . end | with_entries(select(.value != null and .value != [] and .value != {}))) else . end);
  if type == "object" then del(.calib, .telemetry) else . end | if (type == "object") and (.links | type) == "array" then .links |= sort else . end | tidy'
state() {
  local f
  for f in "$S"/*.json "$S"/*.jsonl "$S"/parked/*.json "$LBO_HOME"/accounts/*.json; do
    [ -f "$f" ] && [ "$(basename "$f")" != repo.json ] || continue
    echo "--- $f"; jq -S -c "$NORMAL" "$f"
  done
  for f in "$S"/drafts/*.request.md; do [ ! -f "$f" ] || { echo "--- $f"; cat "$f"; }; done
}
l() {   # run one lbo command and record what it did
  local rc=0; echo "\$ lbo $*"; "$L" "$@" > "$T/o" 2> "$T/e" || rc=$?
  cat "$T/o"; grep '^lbo: ' "$T/e" | grep -v '^lbo: usage' || true; echo "exit $rc"; state
}
put() { jq . > "$S/$1"; }
commit() { echo "$2" > "$1/$2"; git -C "$1" add "$2"; git -C "$1" commit -qm "$2"; }
integration() { git worktree add -q -b "lbo/$1/integration" "$S/wt/_int" HEAD; }
board() {   # $1 = task rows
  put board.json <<J
{"loop":{"status":"RUN","mode":"auto","runtime":"claude","account":0,"note":"n","mine":1},"feature":{"id":"R02","goal":"g","gate":"WORK","land":"ff","own":{"a":[1,2]}},"tasks":$1,"steps":[],"calib":{"t1":1,"t2":1.5,"t3":1},"telemetry":[],"mine":"kept"}
J
}
ITEMS='{"land":"ff","mine":true,"items":[{"id":"R01","title":"one","status":"DONE","deps":[],"checkpoint":{"after":"x"},"mine":7},{"id":"R02","title":"two","status":"ACTIVE","deps":["R01"],"size":"L"},
 {"id":"R03","title":"three","status":"PENDING","deps":["R02","R01"],"writes":["src/**"]},{"id":"R04","title":"four","status":"PENDING"},{"id":"R05","title":"five","status":"NEEDS_UPDATE","note":"old"}]}'

c_tasks() {
  board '[{"id":"T1","title":"a","status":"READY","est_pct":4,"writes":["src/a.x"],"mine":[1]},{"id":"T2","title":"b","status":"READY","est_pct":2.5,"deps":["T1"],"writes":["src/b.x"]},
   {"id":"T3","title":"c","status":"READY","est_pct":1,"writes":["src/a.x","src/c.x"]},{"id":"T4","title":"d","status":"BLOCKED","writes":["src/d.x"],"wt":"_int","attempts":1},{"id":"T5","title":"e","status":"PAUSED","wt":"_int","writes":["src/e.x"],"handoff":{"next":"x"}},
   {"id":"T6","title":"f","status":"READY","fix":4,"writes":["src/f.x"]},{"id":"T7","title":"g","status":"DONE"},{"id":"T8","title":"h","status":"READY","role":"docs","est_pct":0.3,"writes":["docs/h"]}]'
  l start T9; l start T7; l start T2; l start T1; l start T1; l start T3; l finish T3 DONE; l finish T1 DONE 9.5; l start T3; l finish T3 FAILED 0
  l start T3; l finish T3 READY; l start T2; l finish T2 BLOCKED 1; l start T4; l start T5; l finish T4 PAUSED; l start T5; l finish T5 DONE
  l start T6; l start T6 architect; l start T6 architect; l finish T6 architect DONE 3; l start T6; l finish T6 DONE; l start T8 docs; l finish T8 DONE
  l finish T8 NOPE; l finish T8; l finish T9 DONE; l start
}
c_steps() {
  board '[]'; l start gate verifier; l start R02 validator; l finish gate verifier DONE 1.5; l finish gate verifier DONE; l finish R02 validator READY
  l start R02 analyst; l finish R02 analyst FAILED; l start x nobody; l start plan architect; l start plan2 architect; l start plan3 architect
}
c_ledger() {   # a window that is over, one that is not, and a correction below zero
  board '[{"id":"T1","status":"READY","est_pct":4},{"id":"T2","status":"READY","est_pct":4}]'
  echo "{\"window_start\":$((NOW - 18001)),\"ledger_pct\":80,\"t3_calls\":2,\"resume_at\":null,\"mine\":1}" > "$LBO_HOME/accounts/claude-0.json"; l start T1
  echo "{\"window_start\":$((NOW - 17000)),\"ledger_pct\":1,\"t3_calls\":1,\"resume_at\":null}" > "$LBO_HOME/accounts/claude-0.json"; l finish T1 DONE 0; l start T2
}
c_codex() { board '[{"id":"T1","status":"READY","est_pct":4}]'; jq '.loop.runtime="codex"' "$S/board.json" > "$T/b"; cp "$T/b" "$S/board.json"; l start T1; l finish T1 DONE 5; l start gate verifier; l usage 12.5; }
c_decider() {
  board '[]'; l start q1 decider; l finish q1 decider DONE; mkdir -p "$S/findings"
  printf '\n## Which name?\nmore\n' > "$S/findings/ask-q1.md"; printf 'Decision: use lbo\nLimit: none\n\n# Why\nReasons:\n- it is "short"\nmore\n' > "$S/findings/decision-q1.md"; l finish q1 decider DONE 2
  l start q2 decider; printf 'Decision:   ASK: pay?\nLimit: money\n* costs\n' > "$S/findings/decision-q2.md"; l finish q2 decider DONE; l start q3 decider; l finish q3 decider FAILED
}
c_decide() { board '[]'; l decide a "q?" "yes" "why \"so\""; l decide --by person a q "no ñ" w money; l decide a q; jq '.feature.id=""' "$S/board.json" > "$T/b"; cp "$T/b" "$S/board.json"; l decide b q "ASK: x" w ""; }
c_request() {
  board '[]'; l request "first words"; echo "$ITEMS" | put backlog.json; l request two words; echo x > "$S/drafts/R041.request.md"; l request "after 41"; printf 'from\nstdin\n' > "$T/in"; l request < "$T/in"
  jq '.items += [{"id":"APP-9","title":"x"},{"id":"AB007","title":"y"},{"id":"named","title":"z"}]' "$S/backlog.json" > "$T/b"; cp "$T/b" "$S/backlog.json"; l request "new letters"
  jq '.feature.gate="CLOSED"' "$S/board.json" > "$T/b"; cp "$T/b" "$S/board.json"; l request "after closing"
}
draft() { put "drafts/$1.json"; echo "text" > "$S/reqs/$1.md"; }
c_accept() {
  echo "$ITEMS" | put backlog.json; l accept R10
  draft R06 <<<'{"item":{"id":"R06","title":"six","size":"M","tags":["ui"],"feature":"F-new","mine":{"x":1}},"map":{"features":[{"id":"F-new","name":"New","status":"planned","modules":["m2","m1"]}],"nfr":[{"id":"N1","rule":"fast"}],"links":[{"from":"F-new","to":"F-a","type":"uses"}]},"effects":[{"id":"R01","action":"update","why":"w1"},{"id":"R04","action":"update","why":"w4"},{"id":"R03","action":"reverify","why":"w3"},{"id":"R02","action":"none","why":"nothing"}]}'
  l accept R06; l accept R06
  draft R07 <<<'{"item":{"id":"R07","title":"seven","feature":"F-new","before":"R03","deps":["R01"]},"map":{"features":[{"id":"F-new","name":"Newer","modules":["m0"],"objectives":["O2","O1"]},{"id":"F-3","name":"Three","reqs":["R03"]},{"id":"F-34","reqs":["R03","R04"]}],"nfr":[{"id":"N1","rule":"faster"},{"id":"N0","rule":"safe"}],"links":[{"from":"F-new","to":"F-a","type":"uses"}]}}'; l accept R07
  draft R08 <<<'{"item":{"id":"R08","title":"eight"},"effects":[{"id":"R03","action":"replace","why":"better"},{"id":"R05","action":"remove","why":"gone"}]}'; l accept R08; l accept R08 --confirmed-replace
  draft R09 <<<'{"item":{"id":"R09","title":"nine","before":"R01"}}'; l accept R09
  draft R11 <<<'{"item":{"id":"R11"}}'; l accept R11; draft R12 <<<'{"item":{"id":"R12","title":"t","before":"R04"},"effects":null,"map":null}'; rm "$S/reqs/R12.md"; l accept R12; echo t > "$S/reqs/R12.md"; l accept R12
}
c_map() { l map-seed; echo "$ITEMS" | put backlog.json; l map-seed; l map-seed; l map-set; put drafts/map.json <<<'{"goal":"g","objectives":[{"id":"O1","text":"o"}],"features":[{"id":"F1","name":"n","mine":1}],"mine":2}'; l map-set; cat "$S/map.json.bak" | jq -S -c "$NORMAL"; echo '{"goal":1}' > "$T/m"; l map-set "$T/m"; }
c_gate() {
  echo "$ITEMS" | put backlog.json; board '[{"id":"T1","status":"READY","est_pct":1}]'; l gate; l gate next; l start T1; l finish T1 DONE; l gate skip DOCS; l gate skip REVIEW; l gate skip DOCS; l gate skip LAND
  l start gate verifier; l gate next; l finish gate verifier DONE; for _ in 1 2 3 4 5 6; do l gate next; done
}
c_park() {
  echo "$ITEMS" | put backlog.json; board '[{"id":"T1","status":"READY","est_pct":1}]'; integration R02; commit "$S/wt/_int" new; echo more >> "$S/wt/_int/new"; echo u > "$S/wt/_int/untracked"
  l start T1; l park "too soon"; l finish T1 READY; l park 'needs "a" yes'; l park again; git log --all --format=%s
}
landing() {   # $1 = how it lands
  echo "$ITEMS" | jq '.items[1].status="DONE" | .items[0] |= del(.checkpoint)' | put backlog.json; board '[]'; integration R02; commit "$S/wt/_int" one; commit "$S/wt/_int" two
  echo d > dirty; l land "$@"; rm dirty; l land "$@"; git log --format='%h %s'; git tag -n1; git branch
}
c_land_ff() { landing ff; l land; l rollback R09; l rollback R02 --reset; l rollback R02; git log --format='%h %s'; }
c_land_squash() { landing squash "R02: two"; commit . later; l rollback R02 --reset; l rollback R02 nope; l rollback R02; git log --format=%s; }
c_recover() {
  board '[{"id":"T1","status":"IN_PROGRESS","est_pct":1,"started_at":1700000000,"owner":"999999|x"},{"id":"T2","status":"IN_PROGRESS","est_pct":1,"started_at":1700000000,"owner":"999999|x"},{"id":"T3","status":"IN_PROGRESS","est_pct":1,"started_at":1700000000,"owner":"999999|x","handoff":{"next":"n"}}]'
  jq '.steps=[{"id":"gate","role":"verifier","status":"IN_PROGRESS","started_at":1700000000,"est_pct":1,"owner":"999999|x"}]' "$S/board.json" > "$T/b"; cp "$T/b" "$S/board.json"
  git worktree add -q -b lbo/R02/T1 "$S/wt/T1" HEAD; commit "$S/wt/T1" work; l recover --check; l recover; l recover
}
c_usage() {
  board '[]'; l usage 40; l usage 7.5 codex; l usage abc; l usage 5 nobody
  echo '{"rate_limits":{"five_hour":{"used_percentage":33.5,"resets_at":1900000000}},"context_window":{"used_percentage":21}}' > "$T/in"; l statusline < "$T/in"; echo '{"context_window":{"used_percentage":22}}' > "$T/in"; l statusline < "$T/in"
}

bad=0; n=0; meant=0
for c in $(sed -n 's/^c_\([a-z_]*\)() .*/\1/p' "$0"); do
  [ "${ONLY:-$c}" = "$c" ] || continue
  rm -rf "${T:?}/repo" "${T:?}/home"; git init -q -b main "$T/repo"; cd "$T/repo"; commit . base; export LBO_HOME=$T/home; S=$("$L" path); n=$((n + 1))
  "c_$c" 2>&1 | plain > "$T/$c.txt"
  if [ "$record" = 1 ]; then cp "$T/$c.txt" "$REC/$c.txt"
  else
    diff "$REC/$c.txt" "$T/$c.txt" | grep '^[<>]' > "$T/differs" || true
    grep '^[<>]' "$REC/$c.meant" > "$T/meant" 2>/dev/null || true
    if ! cmp -s "$T/differs" "$T/meant"; then
      bad=$((bad + 1)); echo "DIFFERENT: $c (< 0.8.1, > now), not as in $c.meant:"; diff "$T/meant" "$T/differs" | sed 's/^/  /'
    elif [ -s "$T/meant" ]; then meant=$((meant + 1)); fi
  fi
done
[ "$record" = 0 ] || { echo "recorded $n"; exit 0; }
[ "$n" -gt 0 ] || { echo "no case named ${ONLY:-}" >&2; exit 2; }
echo "$((n - bad - meant)) of $n cases the same as 0.8.1, $meant different on purpose, $bad wrong"; [ "$bad" -eq 0 ]
