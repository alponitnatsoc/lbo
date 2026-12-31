#!/usr/bin/env bash
# Tests of the state files that tests/writers.sh cannot make by comparing with 0.8.1: commands at the same time, killed
# commands, damaged and unknown content, two folders, several loops on one account, and the commands added in 0.9.0.
#   tests/state.sh          all of them; ONLY=<name> runs one
# Build the Rust program first: cargo build --release --locked --manifest-path core/Cargo.toml
set -eu
export LC_ALL=C GIT_CONFIG_GLOBAL=/dev/null LBO_NO_UPDATE_CHECK=1
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) LBO_LOCK LBO_NOW
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
SKILL=$(cd "$(dirname "$0")/.." && pwd -P); L=$SKILL/scripts/lbo.sh
export LBO_CORE=${LBO_CORE:-$SKILL/core/target/release/lbo-core}
[ -x "$LBO_CORE" ] || { echo "build it first: cargo build --release --locked --manifest-path core/Cargo.toml" >&2; exit 1; }
T=$(cd "$(mktemp -d)" && pwd -P); trap 'rm -rf "$T"' EXIT
export HOME=$T/user; mkdir -p "$HOME"

bad=0; checks=0
fail() { bad=$((bad + 1)); echo "FAIL $t: $1"; [ ! -s "$T/out" ] || sed 's/^/  | /' "$T/out" | head -5; }
ok() { checks=$((checks + 1)); "$L" "$@" > "$T/out" 2>&1 || fail "lbo $* ended with $?"; }
no() {   # $1 = text the refusal must have; a refused command must change nothing
  local want=$1 rc=0 was; shift; checks=$((checks + 1)); was=$(everything)
  "$L" "$@" > "$T/out" 2>&1 || rc=$?
  [ "$rc" != 0 ] || fail "lbo $* should be refused"
  grep -qF -- "$want" "$T/out" || fail "lbo $* should say: $want"
  [ "$(everything)" = "$was" ] || fail "lbo $* was refused but changed the state"
}
says() { checks=$((checks + 1)); grep -qF -- "$1" "$T/out" || fail "the output should have: $1"; }
is() {   # $1 = file, $2 = a jq condition that must hold
  checks=$((checks + 1)); jq -e "$2" "$1" > /dev/null 2>&1 || { : > "$T/out"; fail "$(basename "$1") does not hold: $2, but is $(jq -c . "$1" 2>&1 | cut -c1-600)"; }
}
same() { checks=$((checks + 1)); [ "$1" = "$2" ] || { : > "$T/out"; fail "$3: expected '$1', got '$2'"; }; }
everything() { (cd "$S" && cat ./*.json ./*.jsonl parked/* drafts/* "$LBO_HOME"/accounts/* 2>/dev/null) || true; }
clean_up_left() {   # nothing of a finished or repaired change may stay behind
  checks=$((checks + 1)); local left; left=$(find "$LBO_HOME" \( -name '.lock' -o -name '.lock.takeover' -o -name '.unfinished.json' -o -name '*.tmp' \) | head -3)
  [ -z "$left" ] || fail "$1 left $left"
}
fresh() {   # a new home, a new repository with one commit, and its state folder in $S
  rm -rf "${T:?}/home" "${T:?}/repo"; export LBO_HOME=$T/home; git init -q -b main "$T/repo"; cd "$T/repo"
  echo a > a; git add a; git commit -qm base; S=$("$L" path); LEDGER=$LBO_HOME/accounts/claude-0.json
}
ITEMS='{"land":"ff","mine":"kept","items":[{"id":"R01","title":"one","writes":["src/**"],"checks":["make test"],"mine":7},{"id":"R02","title":"two","deps":["R01"]},{"id":"R03","title":"three"}]}'
ROWS='[{"id":"T1","title":"a","role":"worker","writes":["src/a.x"],"est_pct":4,"mine":[1]},{"id":"T2","title":"b","role":"worker","writes":["src/b.x"],"est_pct":2,"deps":["T1"]}]'
working() { fresh; ok backlog import "$ITEMS"; ok next R01; ok tasks "$ROWS"; }   # R01 is active with two tasks
closing() { working; ok start T1; ok finish T1 DONE; ok start T2; ok finish T2 DONE; edit board.json '.feature.gate = "CLOSED"'; }
edit() { jq "$2" "$S/$1" > "$T/edit"; cp "$T/edit" "$S/$1"; }

# ---- at the same time ----------------------------------------------------------------------------
t_together() {   # five commands at once, 20 times: every change of every command is there afterwards
  working; local i
  for i in $(seq 1 20); do
    "$L" decide "d$i" q yes why > "$T/p1" 2>&1 &
    "$L" request "wish $i" > "$T/p2" 2>&1 &
    "$L" backlog set R03 "{\"k$i\":$i}" > "$T/p3" 2>&1 &
    "$L" tasks "{\"id\":\"N$i\",\"title\":\"n\",\"role\":\"worker\",\"writes\":[\"n/$i\"]}" > "$T/p4" 2>&1 &
    "$L" feature baseline "test $i" > "$T/p5" 2>&1 &
    wait
  done
  same 20 "$(jq -r .id "$S/decisions.jsonl" | sort -u | grep -c .)" "decisions"
  same 20 "$(cat "$S"/drafts/*.request.md | sort -u | grep -c wish)" "requests"
  is "$S/backlog.json" '[.items[] | select(.id == "R03") | keys[] | select(test("^k[0-9]"))] | length == 20'
  is "$S/board.json" '([.tasks[] | select(.id | startswith("N"))] | length == 20) and (.feature.baseline_fail | length == 20)'
  clean_up_left "five commands at once"
}
t_one_starts() {   # sessions that start the same thing at once: exactly one gets it
  local i n
  for i in 1 2 3 4 5; do
    fresh; ok backlog import "$ITEMS"
    for n in 1 2 3; do ("$L" next R01 > "$T/s$n" 2>&1 && echo won >> "$T/won") & done; wait
    same 1 "$(grep -c won "$T/won")" "sessions that started R01"; rm "$T/won"
    ok tasks "$ROWS"
    for n in 1 2 3; do ("$L" start T1 > "$T/s$n" 2>&1 && echo won >> "$T/won") & done; wait
    same 1 "$(grep -c won "$T/won")" "sessions that started T1"; rm "$T/won"; is "$LEDGER" '.ledger_pct == 4'
  done
}

# ---- killed --------------------------------------------------------------------------------------
draft() {
  mkdir -p "$S/drafts" "$S/reqs"; echo text > "$S/reqs/$1.md"
  jq -n --arg id "$1" '{item: {id: $id, title: "new", feature: "F1"}, map: {features: [{id: "F1", name: "n", status: "planned"}]}, effects: [{id: "R03", action: "update", why: "w"}]}' > "$S/drafts/$1.json"
}
k_accept() { working; draft R09; CMD=(accept R09); }
k_start() { working; CMD=(start T1); }
k_finish() { working; ok start T1; CMD=(finish T1 DONE 9.5); }
k_next() { fresh; ok backlog import "$ITEMS"; CMD=(next R01); }
k_close() { closing; CMD=(close '{"quota_pct":12}'); }
k_park() { working; CMD=(park "needs a yes"); }
picture() {   # the state without its times, to compare a run that was killed with one that was not
  local f; for f in "$S"/*.json "$S"/*.jsonl "$S"/parked/*.json "$LEDGER"; do
    [ -f "$f" ] && [ "$(basename "$f")" != repo.json ] || continue
    echo "$(basename "$f") $(jq -S -c 'walk(if type == "number" and . > 1500000000 then "TIME" elif type == "object" then del(.owner, .base) else . end)' "$f")"
  done
}
t_stopped() {   # stopped after each of its file writes, then run again: the same state as without the stop
  local c n want rc
  for c in accept start finish next close park; do
    "k_$c"; ok "${CMD[@]}"; want=$(picture)
    for n in 1 2 3 4 5; do
      "k_$c"; rc=0; LBO_STOP_AFTER_WRITES=$n "$L" "${CMD[@]}" > "$T/out" 2>&1 || rc=$?
      [ "$rc" != 0 ] || break   # it has fewer writes than that
      same 137 "$rc" "$c stopped after write $n"
      "$L" "${CMD[@]}" > "$T/out" 2>&1 || true   # it may say that it is done already
      same "$want" "$(picture)" "$c stopped after write $n, then run again"; clean_up_left "$c after write $n"
    done
    [ "$n" -gt 3 ] || fail "$c should write at least three files (its journal and two more), stopped at $n"
  done
}
t_killed() {   # kill -9 of the whole command at any moment, then run again
  local c d want done_first=0
  for c in accept start finish next close park; do
    "k_$c"; ok "${CMD[@]}"; want=$(picture)
    for d in 0.01 0.03 0.05 0.07 0.09 0.12 0.16 0.22; do
      "k_$c"; set -m; "$L" "${CMD[@]}" > "$T/out" 2>&1 & pid=$!; set +m
      sleep "$d"; if kill -9 -- "-$pid" 2>/dev/null; then :; else done_first=$((done_first + 1)); fi; wait "$pid" 2>/dev/null || true
      "$L" "${CMD[@]}" > "$T/out" 2>&1 || true
      same "$want" "$(picture)" "$c killed after ${d}s, then run again"; clean_up_left "$c killed after ${d}s"
    done
  done
  [ "$done_first" -lt 48 ] || fail "no command was killed in time"
}
t_dead_lock() {   # what a killed command, also one of 0.8.1, leaves does not stop the next one
  working; sleep 0 & local gone=$!; wait
  ln -s "$gone" "$LBO_HOME/.lock"; ok loop note one; clean_up_left "a dead lock"
  ln -s "$gone" "$LBO_HOME/.lock"; mkdir "$LBO_HOME/.lock.takeover"; ok loop note two; rmdir "$LBO_HOME/.lock.takeover" 2>/dev/null || true
  ln -s "$gone" "$LBO_HOME/.lock"; echo 1 > "$LBO_HOME/.lock.takeover"; ok loop note three; clean_up_left "a takeover file"
  is "$S/board.json" '.loop.note == "three"'
}
# Runs until the file $T/hold is gone, which also happens when this script ends. Its relative name keeps "lbo" out of its command.
HOLD='while [ -e hold ]; do sleep 0.1; done'
t_lock_holder() {   # a lock of the calling lbo command stays; one whose process id another program has now does not count
  working; ln -s "$$" "$LBO_HOME/.lock"; export LBO_LOCK=$$; ok loop note shared; unset LBO_LOCK
  same "$$" "$(readlink "$LBO_HOME/.lock")" "the lock of the caller"; rm -f "$LBO_HOME/.lock"
  : > "$T/hold"; (cd "$T" && exec sh -c "$HOLD") & local other=$!
  ln -s "$other" "$LBO_HOME/.lock"; ok loop note reused; kill -0 "$other" || fail "the other program should still run"
  rm -f "$T/hold"; wait "$other" || true; clean_up_left "a reused process id"; is "$S/board.json" '.loop.note == "reused"'
}
# Commands of the system that answer as a sandbox does: `ps` fails. Process 1 cannot be signalled by a normal user either.
sandboxed() { mkdir -p "$T/sandbox"; printf '#!/bin/sh\necho "ps: Operation not permitted" >&2; exit 1\n' > "$T/sandbox/ps"; chmod +x "$T/sandbox/ps"; PATH=$T/sandbox:$PATH "$@"; }
t_sandbox() {   # what a sandbox does not let lbo ask about counts as alive: its lock, its task and its check stay
  working; ln -s 1 "$LBO_HOME/.lock"; echo '{"rate_limits":{"five_hour":{"used_percentage":33}}}' > "$T/in"; sandboxed ok statusline < "$T/in"
  same 1 "$(readlink "$LBO_HOME/.lock")" "the lock of a process that may not be signalled"; rm -f "$LBO_HOME/.lock"
  ok start T1; edit board.json '.tasks[0].owner = "1|x"'; sandboxed ok recover; is "$S/board.json" '.tasks[0].status == "IN_PROGRESS"'
  local run=$S/logs/R01-x.log.run; : > "$S/logs/R01-x.log"
  jq -n --arg log "$S/logs/R01-x.log" --argjson now "$(date +%s)" '{pid: 1, pg: 1, name: "R01-x", cwd: "/", log: $log, start: $now, max: 30, usual: null}' > "$run"
  ok watch; says "RUNNING R01-x"; [ -f "$run" ] || fail "watch deleted the record of a check that runs"
  ok status; [ -f "$run" ] || fail "status deleted the record of a check that runs"
  sleep 0 & local gone=$!; wait; edit board.json ".tasks[0].owner = \"$gone|x\""; sandboxed ok recover; is "$S/board.json" '.tasks[0].status == "READY"'   # certainly gone
  ok start T1; edit board.json ".tasks[0].owner = \"$$|another start\""; ok recover; is "$S/board.json" '.tasks[0].status == "READY"'   # the number belongs to another program now
}
t_no_kill_program() {   # some small Linux images have no `kill` program: a dead lock is still found
  working; sleep 0 & local gone=$! c; wait; rm -rf "$T/few"; mkdir "$T/few"; for c in sh ps; do ln -s "$(command -v "$c")" "$T/few/$c"; done
  ln -s "$gone" "$LBO_HOME/.lock"; checks=$((checks + 1))
  PATH=$T/few "$LBO_CORE" reading --home "$LBO_HOME" --project "$S" --lane "$S" --root "$T/repo" --runtime claude --used 5 --keep yes -- > "$T/out" 2>&1 || fail "reading ended with $?"
  clean_up_left "a dead lock without a kill program"; is "$LBO_HOME/accounts/claude-0.reading.json" '.used_pct == 5'
}
t_busy() {   # another command writes for long: a waiting loop tries again; any other failure still ends it
  working; mkdir -p "$T/other"; : > "$T/other/hold"; (cd "$T/other" && exec sh -c ": lbo; $HOLD") & local holder=$! i loop rc=0
  ln -s "$holder" "$LBO_HOME/.lock"; LBO_LOCK_WAIT_MS=50 "$L" loop wake > "$T/out" 2>&1 || rc=$?; same 75 "$rc" "the exit code of a busy lock"; rm -f "$LBO_HOME/.lock" "$T/second"
  cat > "$T/session" <<X
#!/bin/sh
if [ -e "$T/second" ]; then exec "$L" loop "done" finished; fi
: > "$T/second"; "$L" loop wait 1700000000 && ln -s "$holder" "$LBO_HOME/.lock"
X
  chmod +x "$T/session"; : > "$T/out"
  LBO_LOCK_WAIT_MS=50 LBO_CMD=$T/session LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 3 > "$T/out" 2>&1 & loop=$!
  for i in $(seq 1 100); do ! grep -q 'trying again' "$T/out" || break; kill -0 "$loop" 2>/dev/null || break; sleep 0.1; done
  rm -f "$LBO_HOME/.lock" "$T/other/hold"; rc=0; wait "$loop" || rc=$?; wait "$holder" || true; same 0 "$rc" "loop.sh while the lock was busy"; is "$S/board.json" '.loop.status == "DONE" and .loop.note == "finished"'
  working; ok loop wait; echo '{"ledger_pct": "a"}' > "$LEDGER"; checks=$((checks + 1)); if LBO_CMD=false LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 3 > "$T/out" 2>&1; then fail "a damaged ledger should end the loop"; fi; says "ledger_pct"
}
t_refused_write() {   # a folder that refuses a file: nothing changes, and other projects go on
  [ "$(id -u)" != 0 ] || return 0   # nothing refuses root
  working; chmod 500 "$LBO_HOME/accounts"; no "cannot write" start T1; ! grep -q IN_PROGRESS "$T/out" || fail "a refused start says that the task runs"
  is "$S/board.json" '.tasks[0].status == "READY"'; clean_up_left "a refused write"
  git init -q -b main "$T/repo/two"; cd "$T/repo/two"; git commit -q --allow-empty -m base; ok status; ok request "a wish"
  cd "$T/repo"; chmod 700 "$LBO_HOME/accounts"; ok start T1; says "T1 IN_PROGRESS"; is "$S/board.json" '.tasks[0].status == "IN_PROGRESS"'
}
t_deleted_project() {   # an interrupted change of a project folder that was deleted since: its other files are finished, the folder stays away
  working; local gone=$S rc=0; LBO_STOP_AFTER_WRITES=1 "$L" start T1 > "$T/out" 2>&1 || rc=$?; same 137 "$rc" "start stopped after its journal"
  is "$LBO_HOME/.unfinished.json" 'keys | length == 2'; rm -rf "$gone"; git init -q -b main "$T/repo/two"; cd "$T/repo/two"; git commit -q --allow-empty -m base
  ok loop note x; same no "$([ -e "$gone" ] && echo yes || echo no)" "the deleted project folder is back"; is "$LEDGER" '.ledger_pct == 4'; clean_up_left "a deleted project"
}

# ---- what is in the files ------------------------------------------------------------------------
t_unknown_fields() {   # fields lbo does not know, at every level, survive every command that writes the file
  working; edit board.json '.mine = 1 | .loop.mine = 2 | .feature.mine = 3 | .tasks[0].deep = {"a": [1, {"b": null}]}'
  jq -n '{features: [{id: "F1", name: "n", mine: 4}], mine: 5, links: [{from: "a", to: "b", mine: 6}]}' > "$S/map.json"
  ok start T1; ok finish T1 DONE 3; ok start T2; ok finish T2 PAUSED; ok handoff T2 '{"next":"x","mine":8}'; ok loop note n; ok feature path parallel; draft R09; ok accept R09
  is "$S/board.json" '.mine == 1 and .loop.mine == 2 and .feature.mine == 3 and .tasks[0].deep.a[0] == 1 and .tasks[0].mine == [1] and .tasks[1].handoff.mine == 8'
  is "$S/backlog.json" '.mine == "kept" and .items[0].mine == 7'
  is "$S/map.json" '.mine == 5 and .features[0].mine == 4 and .links[0].mine == 6'
  ok start T2; ok finish T2 DONE; edit board.json '.feature.gate = "CLOSED"'; ok close; is "$S/archive.jsonl" 'select(.id == "T1") | .mine == [1] and .deep.a[0] == 1'
}
t_wrong_types() {   # the message names the file and the field, and the file stays as it is
  working; edit board.json '.tasks[1].est_pct = "much"'; no 'tasks[1].est_pct' start T1; no 'board.json' start T1
  working; edit board.json '.tasks[0].writes = "src"'; no 'tasks[0].writes' loop note x
  working; edit backlog.json '.items[2].deps = 3'; no 'items[2].deps' backlog requeue R01; no 'backlog.json' backlog requeue R01
  working; echo '{"features": 3}' > "$S/map.json"; draft R09; no 'map.json' accept R09; no 'features' accept R09
  working; echo '{"loop": {' > "$S/board.json"; no 'board.json is damaged' start T1
  working; : > "$S/board.json"; no 'board.json is damaged' loop note x
  working; echo '{"ledger_pct": "a"}' > "$LEDGER"; no 'ledger_pct' start T1; no 'claude-0.json' start T1
}
t_two_folders() {   # a project folder and a lane folder that differ: each file in its own
  fresh; local p=$T/project l=$T/lane; rm -rf "$p" "$l"; mkdir -p "$p/drafts" "$p/reqs" "$l"; mv "$S/board.json" "$l/"
  c() { local w=$1; shift; checks=$((checks + 1)); "$LBO_CORE" "$w" --home "$LBO_HOME" --project "$p" --lane "$l" --root "$T/repo" --tiers "worker=t2" --owner "$$|x" -- "$@" > "$T/out" 2>&1 || fail "lbo-core $w $* ended with $?"; }
  c backlog import "$ITEMS"; c next R01; c tasks "$ROWS"; c handoff T1 '{"next":"x"}'; c start T1; c finish T1 DONE 3; c start T2; c finish T2 DONE; c decide d q yes why; c request words; c map-seed
  S=$p; draft R09; c accept R09; c loop note n; c gate to CLOSED; c close; c status < /dev/null; c next R02; c park why
  same "archive.jsonl backlog.json decisions.jsonl drafts map.json parked reqs" "$(cd "$p" && echo ./* | sed 's|\./||g')" "files in the project folder"
  same "board.json" "$(cd "$l" && echo ./* | sed 's|\./||g')" "files in the lane folder"
  is "$p/backlog.json" '[.items[].status] == ["DONE", "PARKED", "NEEDS_UPDATE", "PENDING"]'
}

# ---- quota ---------------------------------------------------------------------------------------
t_two_loops() {   # two projects wait on one account: the first to wake resets the ledger, the second leaves it alone
  fresh; local a=$S b now; now=$(date +%s); git init -q -b main "$T/repo/two"; cd "$T/repo/two"; git commit -q --allow-empty -m base; b=$("$L" path)
  [ "$a" != "$b" ] || fail "the two projects should have their own state"
  echo "{\"window_start\":$((now - 17000)),\"ledger_pct\":90,\"t3_calls\":2}" > "$LEDGER"
  cd "$T/repo"; ok loop wait $((now + 3600)); cd two; ok loop wait $((now + 3600)); ok loop wake; says "wait "; is "$LEDGER" '.ledger_pct == 90'
  jq ".resume_at = $((now - 5))" "$LEDGER" > "$T/edit"; cp "$T/edit" "$LEDGER"
  cd "$T/repo"; ok loop wake; says "run "; is "$LEDGER" '.ledger_pct == 0 and .resume_at == null'
  ok backlog import "$ITEMS"; ok next R01; ok tasks "$ROWS"; ok start T1; is "$LEDGER" '.ledger_pct == 4'
  cd two; ok loop wake; says "already reset"; is "$LEDGER" '.ledger_pct == 4'; is "$b/board.json" '.loop.status == "RUN" and .loop.wait_until == null'
}
t_windows() {   # a reset that has passed starts a new window once; what was recorded after it stays
  working; local now; now=$(date +%s)
  echo "{\"window_start\":$((now - 10)),\"ledger_pct\":20,\"resume_at\":$((now - 100))}" > "$LEDGER"; ok start T1; is "$LEDGER" '.ledger_pct == 24 and .resume_at == null'
  working; echo "{\"window_start\":$((now - 1000)),\"ledger_pct\":20,\"resume_at\":$((now - 100))}" > "$LEDGER"; ok start T1; is "$LEDGER" '.ledger_pct == 4 and .resume_at == null'
  working; echo "{\"window_start\":$((now - 1000)),\"ledger_pct\":20,\"resume_at\":$((now - 100))}" > "$LEDGER"; ok loop wait; is "$S/board.json" '.loop.status == "WAIT" and .loop.wait_until == null'; ok loop wake; says "wait 960"   # neither the reset that has passed nor the end of the window it closed
}
t_runtimes() {   # a runtime is a name in config.json, with its own ledger
  working; no "unknown runtime 'made-up'" loop runtime made-up
  jq '.runtimes["made-up"] = {plan_scale: 2}' "$LBO_HOME/config.json" > "$T/edit"; cp "$T/edit" "$LBO_HOME/config.json"
  ok loop runtime made-up; ok tasks '{"id":"T3","title":"c","role":"worker","writes":["x"]}'; is "$S/board.json" '.tasks[2].est_pct == 2'   # twice the plan, half the share
  ok start T1; is "$LBO_HOME/accounts/made-up-0.json" '.ledger_pct == 4'; ok finish T1 DONE 5; is "$LBO_HOME/accounts/made-up-0.json" '.ledger_pct == 5'
  same no "$([ -e "$LEDGER" ] && echo yes || echo no)" "a ledger for claude"
  echo '{"at":1900000000,"source":"x"}' > "$LBO_HOME/accounts/made-up-0.reading.json"; ok start T2; ok loop wait; is "$S/board.json" '.loop.status == "WAIT" and .loop.wait_until > 1500000000'   # no reset time in the reading: the ledger's window
  echo '{"context_window":{"used_percentage":22}}' > "$T/in"; ok statusline < "$T/in"; says "5h unknown"
}
t_calibration() {   # finish records estimate and actual, and moves the factor of that tier only
  working; ok start T1; ok finish T1 DONE 8
  is "$S/board.json" '.calib.t2 == 1.3 and (.calib.t1 // 1) == 1 and .telemetry[-1].task == "T1" and .telemetry[-1].est == 4 and .telemetry[-1].actual == 8 and .telemetry[-1].tier == "t2"'
  ok start T2; ok finish T2 READY; is "$S/board.json" '(.telemetry | length) == 1'; ok start T2; ok finish T2 DONE
  is "$S/board.json" '(.telemetry | length) == 2 and .telemetry[-1].actual == null and .calib.t2 == 1.3'
  ok tasks '{"id":"T3","title":"c","role":"worker","writes":["x","y"]}'; is "$S/board.json" '.tasks[2].est_pct == 7.8'   # 4 x 1.5 files x 1.3
  local i; for i in $(seq 1 12); do ok tasks "{\"id\":\"N$i\",\"title\":\"n\",\"role\":\"worker\",\"writes\":[\"n/$i\"]}"; ok start "N$i"; ok finish "N$i" DONE; done
  is "$S/board.json" '[.telemetry[].task] == ["N3", "N4", "N5", "N6", "N7", "N8", "N9", "N10", "N11", "N12"]'   # the last ten
}

# ---- shared files --------------------------------------------------------------------------------
t_shared() {   # may refuse a safe pair, never allow an unsafe one; in both orders
  local a b want first
  while read -r want a b; do
    for first in 1 2; do
      working; ok tasks "[{\"id\":\"A\",\"title\":\"a\",\"role\":\"worker\",\"writes\":[\"$a\"]},{\"id\":\"B\",\"title\":\"b\",\"role\":\"worker\",\"writes\":[\"other\",\"$b\"]}]"
      if [ "$first" = 1 ]; then set -- A B; else set -- B A; fi
      ok start "$1"; if [ "$want" = shared ]; then no "write path" start "$2"; else ok start "$2"; fi
    done
  done <<'P'
shared src/a/** src/a/x.swift
shared src/a src/a/x.swift
shared src/a/ src/a/b/c
shared src/** src/a/**
shared src/a.x src/a.x
shared ** docs/x
shared src/*.x src/a.x
free src/a.x src/b.x
free src/a/** src/b/**
P
}

# ---- the new commands ----------------------------------------------------------------------------
t_next() {
  fresh; no "no backlog yet" next; ok backlog import "$ITEMS"; no "R02 waits on R01" next R02; no "not in the backlog" next R77; ok next
  is "$S/board.json" ".feature | .id == \"R01\" and .base == \"$(git rev-parse HEAD)\" and .land == \"ff\" and .gate == \"WORK\" and .path == \"serial\" and .writes == [\"src/**\"] and .checks == [\"make test\"]"
  is "$S/backlog.json" '[.items[].status] == ["ACTIVE", "PENDING", "PENDING"]'; no "still on the board" next; no "still on the board" next R03
  fresh; ok backlog import "$ITEMS"; edit backlog.json '.items[0].status = "ACTIVE"'; no "already ACTIVE" next R01; ok next; is "$S/board.json" '.feature.id == "R03"'   # two may be ACTIVE
  fresh; ok backlog import "$ITEMS"; ok start R09 analyst; ok next R01; ok finish R09 analyst DONE 2; is "$LEDGER" '.ledger_pct == 2'   # started before any requirement
  closing; ok close; ok start R09 analyst; ok start D1 decider; ok next R03; is "$S/board.json" '[.steps[].id] == ["R09", "D1"]'   # steps for what comes next go on
  no "R03 is still on the board" next R02; ok finish R09 analyst DONE 2; echo 'Decision: yes' > "$S/findings/decision-D1.md"; ok finish D1 decider DONE 1; is "$S/decisions.jsonl" '.id == "D1" and .decision == "yes"'
  working; ok tasks drop T2; ok tasks drop T1; ok start R01 validator; edit board.json '.feature.gate = "CLOSED"'; no "still on the board" next R03   # a step of an open requirement
  fresh; ok backlog import "$ITEMS"; edit backlog.json '.items[2].reverify = ["R01"]'; ok next R03; is "$S/board.json" '.feature.checks == ["make test"]'
}
t_tasks() {
  fresh; ok backlog import "$ITEMS"; no "no active requirement" tasks "$ROWS"; ok next; ok tasks "$ROWS"; is "$S/board.json" '[.tasks[].status] == ["READY", "READY"]'
  no "nothing was saved" tasks '[{"id":"T8","title":"x","writes":["x"]},{"id":"T9","title":"y"}]'; no "it is there twice" tasks '[{"id":"T8","title":"x","writes":["x"]},{"id":"T8","title":"x","writes":["x"]}]'
  no "names a branch" tasks '{"id":"../x","title":"x","writes":["x"]}'; no "cannot wait on T77" tasks '{"id":"T8","title":"x","writes":["x"],"deps":["T77"]}'
  no "a new row is READY" tasks '{"id":"T8","title":"x","writes":["x"],"status":"DONE"}'; no "waits on T1" tasks drop T1; ok tasks drop T2; is "$S/board.json" '[.tasks[].id] == ["T1"]'
  ok start T1; no "already on the board" tasks '{"id":"T1","title":"x","writes":["x"]}'; no "stays on the board" tasks drop T1; ok finish T1 FAILED; ok handoff T1 '{"next":"go on"}'
  ok tasks '{"id":"T1","title":"again","writes":["x"],"role":"worker"}'; is "$S/board.json" '.tasks[0] | .title == "again" and .attempts == 1 and .status == "READY" and .handoff.next == "go on"'
  echo '{"id":"T5","title":"file","writes":["f"],"role":"worker"}' > "$T/in"; ok tasks "$T/in"; sed 's/T5/T6/' "$T/in" > "$T/in2"; ok tasks - < "$T/in2"; is "$S/board.json" '[.tasks[].id] == ["T1", "T5", "T6"]'
}
t_start_finish() {
  working; edit board.json '.tasks[0].fix = 4'; ok start T1 architect; ok finish T1 architect DONE; ok tasks '{"id":"T1","title":"again","writes":["x"],"role":"worker","fix":4}'; ok start T1   # a new row keeps the review
  working; ok start T1; ok finish T1 FAILED; no "T2 waits on unfinished tasks: T1" start T2   # FAILED is not DONE
  working; edit board.json '.tasks[0].fix = 4'; no "fix round 4" start T1; ok start T1 architect; ok finish T1 architect FAILED   # only a DONE review counts
  is "$S/board.json" '.steps == [] and .tasks[0].arch_review != true'; no "fix round 4" start T1
  ok start T1 architect; ok finish T1 architect DONE; is "$S/board.json" '.tasks[0].arch_review == true'; ok start T1
}
t_running_check() {   # a task is not DONE while its check runs; another outcome only warns
  working; ok start T1; git worktree add -q -b t1 "$S/wt/T1"; : > "$T/hold"; local i run=$S/logs/R01-slow.log.run check
  (cd "$S/wt/T1" && exec "$L" exec slow "cd '$T' && $HOLD") > "$T/check" 2>&1 & check=$!
  for i in $(seq 1 300); do ! jq -e .pid "$run" > /dev/null 2>&1 || break; sleep 0.1; done; is "$run" '.pid > 0'
  no "check R01-slow is still running in T1" finish T1 DONE; is "$S/board.json" '.tasks[0].status == "IN_PROGRESS"'
  ok finish T1 PAUSED; says "warning: check R01-slow is still running in T1"
  rm -f "$T/hold"; wait "$check" || true; same 1 "$(grep -cx PASS "$T/check")" "the check that ended"; ok start T1; ok finish T1 DONE
}
t_feature_handoff() {
  fresh; no "no active" feature path parallel; working; ok feature path parallel; ok feature baseline "a test" b; ok feature baseline b c; is "$S/board.json" '.feature.path == "parallel" and .feature.baseline_fail == ["a test", "b", "c"]'
  no "usage" feature path sideways; no "usage" feature baseline; ok handoff T1 '{"next":"go on"}'; is "$S/board.json" '.tasks[0].handoff.next == "go on"'; no "no task T9" handoff T9 '{}'; no "JSON given" handoff T1 '{"next"}'
}
t_loop() {
  working; ok loop halt "why"; is "$S/board.json" '.loop.status == "HALT" and .loop.note == "why"'; ok loop run; is "$S/board.json" '.loop.status == "RUN" and .loop.note == "why"'; ok loop "done" ""; is "$S/board.json" '.loop.status == "DONE"'
  ok loop mode auto; is "$S/board.json" '.loop.mode == "auto"'; no usage loop mode fast; no usage loop; no usage loop wait soon
  local now; now=$(date +%s); ok start T1; ok loop wait; is "$S/board.json" ".loop.status == \"WAIT\" and .loop.wait_until > $((now + 17000)) and .loop.wait_until < $((now + 18100))"   # its own window
  is "$S/board.json" '[.calib[]? | select(. != 1)] == []'   # no real limit was hit, so the estimates stay
  ok loop wait $((now + 60)) --rate-limit; is "$S/board.json" ".loop.wait_until == $((now + 60)) and .calib == {t1: 4, t2: 4, t3: 4}"   # 4% used at the limit: raised, at most to 4
  ok loop halt "the owner said so"; ok loop begin claude halt; is "$S/board.json" '.loop.status == "HALT" and .loop.note == "the owner said so"'   # loop.sh clears only its own halt
  ok loop halt "wrapper halt: x"; ok loop begin claude halt; is "$S/board.json" '.loop.status == "RUN"'
}
t_close() {
  working; no "is at WORK" close; closing; ok close '{"quota_pct":12,"tasks":99}'
  is "$S/backlog.json" '.items[0] | .status == "DONE" and .result.quota_pct == 12 and .result.tasks == 99 and .result.retries == 0'; is "$S/board.json" '.tasks == [] and .loop.status == "DONE"'
  same "T1 T2" "$(jq -r 'select(.feature == "R01" and .closed_at > 1500000000) | .id' "$S/archive.jsonl" | tr '\n' ' ' | sed 's/ $//')" "archived tasks"
  ok close; says "already closed"; same 2 "$(grep -c . "$S/archive.jsonl")" "archived tasks after closing again"; ok next; is "$S/board.json" '.feature.id == "R02"'
  closing; edit board.json '.tasks[0].attempts = 1 | .tasks[1].attempts = 2 | .tasks[0].fix = 1 | .tasks[1].fix = 2'; ok close; is "$S/backlog.json" '.items[0].result | .retries == 3 and .fix_rounds == 2'
  closing; edit board.json '.tasks[1].status = "PAUSED"'; no "unfinished tasks" close
  closing; edit board.json '.loop.autonomy = "decide"'; ok close; is "$S/board.json" '.loop.status == "RUN"'   # unattended, and more can start
}
t_close_ended() {   # closing frees the board; what was rolled back or replaced meanwhile does not become DONE
  local status; for status in ROLLED_BACK REPLACED; do
    closing; edit backlog.json ".items[0].status = \"$status\""; ok close; says "item stays $status"
    is "$S/backlog.json" ".items[0] | .status == \"$status\" and (has(\"result\") | not)"; is "$S/board.json" '.tasks == []'; same 2 "$(grep -c . "$S/archive.jsonl")" "archived tasks"; ok next R03
  done
}
t_backlog() {
  fresh; no "needs a title" backlog import '[{"id":"R01"}]'; no "in the backlog already" backlog import '[{"id":"R01","title":"x"},{"id":"R01","title":"x"}]'; no "PENDING or DONE" backlog import '[{"id":"R01","title":"x","status":"ACTIVE"}]'
  no "land is" backlog import '{"land":"push","items":[]}'; ok backlog import "$ITEMS"; ok backlog import '[{"id":"R04","title":"four","status":"DONE"}]'; is "$S/backlog.json" '(.items | length) == 4 and .land == "ff" and .items[3].status == "DONE"'
  ok backlog set R03 '{"size":"L","checks":["a"]}'; ok backlog set R03 '{"size":null}'; is "$S/backlog.json" '.items[2] | .checks == ["a"] and (has("size") | not)'
  no "'status' is recorded" backlog set R03 '{"status":"DONE"}'; no "'by' is recorded" backlog set R03 '{"by":"R01"}'; no "'before' is recorded" backlog set R03 '{"before":"R01"}'; no "deps" backlog set R03 '{"deps":3}'; no "not in the backlog" backlog set R99 '{"size":"L"}'
  ok backlog project '{"land":"squash"}'; is "$S/backlog.json" '.land == "squash" and .mine == "kept" and (.items | length) == 4'; no "land is" backlog project '{"land":"x"}'; no "items are added" backlog project '{"items":[]}'
  no "only a PARKED" backlog requeue R03; ok next R03; ok park "wait"; is "$S/backlog.json" '.items[2].status == "PARKED"'; no "requeue R03" next R03; ok backlog requeue R03; is "$S/backlog.json" '.items[2] | .status == "PENDING" and (has("parked") | not)'; ok next R03
  fresh; ok backlog import "$ITEMS"; edit backlog.json '.items[2] += {status: "ROLLED_BACK", rolled_back_at: 1700000000, checkpoint: {before: "x"}}'; ok backlog requeue R03; is "$S/backlog.json" '.items[2] | .status == "PENDING" and .checkpoint == null and .rolled_back_at == null'
}
t_park() {   # also before the requirement has a worktree, where park stopped without a word up to 0.8.1
  working; [ ! -d "$S/wt/_int" ] || fail "this needs a requirement without a worktree"; ok park why; says "parked R01: why"; is "$S/board.json" '.feature.id == "" and .tasks == []'
  is "$S/parked/R01.board.json" '[.tasks[].id] == ["T1", "T2"]'; is "$S/backlog.json" '.items[0] | .status == "PARKED" and .parked.reason == "why"'
}
t_park_work() {   # park removes every worktree, so it first keeps what is unfinished in each of them
  working; local w; w=$("$L" wt T1); ok start T1; echo b > "$w/a"; mkdir -p "$w/src"; echo new > "$w/src/a.x"; echo out > "$w/built"; ok finish T1 PAUSED
  git -C "$w" checkout -q --detach; no "nothing was removed" park why; [ -d "$w" ] || fail "a refused park removed a worktree"; git -C "$w" checkout -q lbo/R01/T1
  mkdir -p .git/hooks; printf '#!/bin/sh\nexit 1\n' > .git/hooks/pre-commit; chmod +x .git/hooks/pre-commit; no "git refused" park why; [ -d "$w" ] || fail "a refused park removed a worktree"; rm .git/hooks/pre-commit
  ok park why; says "kept on lbo/R01/T1"; says "not kept from T1 (untracked, e.g. build output): built"; [ ! -d "$w" ] || fail "the worktree should be gone"
  same "WIP T1 (parked): why" "$(git log -1 --format=%s lbo/R01/T1)" "the commit"; same "b new" "$(git show lbo/R01/T1:a | tr '\n' ' ')$(git show lbo/R01/T1:src/a.x)" "the files on the branch"
}
t_park_status() {   # what is done or has landed cannot be parked, and nothing is touched; an ended one only frees the board
  local w status; working; w=$("$L" wt _int); echo b > "$w/a"; edit backlog.json '.items[0].status = "DONE"'; no "nothing to park" park why
  edit backlog.json '.items[0].status = "ACTIVE" | .items[0].checkpoint = {before: "x"}'; no "has landed" park why; same b "$(cat "$w/a")" "the file in the worktree"; same base "$(git log -1 --format=%s lbo/R01/integration)" "the branch"
  for status in REPLACED REMOVED ROLLED_BACK NEEDS_UPDATE; do
    working; edit backlog.json ".items[0].status = \"$status\""; ok park why; says "It stays $status"; is "$S/backlog.json" ".items[0] | .status == \"$status\" and (has(\"parked\") | not)"; is "$S/board.json" '.feature.id == "" and .tasks == []'
  done
  working; for w in one two three; do edit board.json ".mine = \"$w\""; ok park "$w"; ok backlog requeue R01; ok next R01; done   # each earlier board stays
  same "three one two" "$(jq -r .mine "$S/parked/R01.board.json" "$S/parked/R01.board-1.json" "$S/parked/R01.board-2.json" | tr '\n' ' ' | sed 's/ $//')" "the parked boards"
  ok park x; edit backlog.json '.items[0].checkpoint = {before: "x"}'; no "lbo.sh rollback R01" backlog requeue R01   # parked by 0.8.1 after it had landed
}
t_no_program() {   # without the Rust program, a command that needs it fails
  working; local LBO_CORE=$T/none; export LBO_CORE; no "Rust program" loop runtime; no "Rust program" usage 5; no "Rust program" loop run
}
t_revise() {   # accept of a NEEDS_UPDATE item keeps its place and what the draft does not mention
  working; ok park x; draft R09; ok accept R09; is "$S/backlog.json" '.items[2] | .id == "R03" and .status == "NEEDS_UPDATE"'; no "NEEDS_UPDATE" next R03; no "revise it through add" backlog requeue R03
  edit backlog.json '.items[2].mine = "m" | .items[2].size = "L"'; draft R03; edit drafts/R03.json '.effects = [] | .item.title = "revised"'; ok accept R03
  is "$S/backlog.json" '.items[2] | .id == "R03" and .status == "PENDING" and .title == "revised" and .mine == "m" and .size == "L"'; is "$S/backlog.json" '.items | length == 4'
  draft R10; edit drafts/R10.json '.item.id = "R11"'; no "must have item.id R10" accept R10
}

# ---- rollback of merges, next after a requeue, the loop's status between runs ---------------------
put() { mkdir -p "$(dirname "$1/$2")"; printf '%s\n' "$3" > "$1/$2"; git -C "$1" add "$2"; git -C "$1" commit -qm "$4"; }   # $1 = checkout, $2 = file, $3 = content, $4 = message
holds() { checks=$((checks + 1)); [ -e "$1" ] || fail "missing: $1"; }
gone_from() { checks=$((checks + 1)); [ ! -e "$1" ] || fail "should not be there: $1"; }
refs() { git rev-parse HEAD; git status --porcelain; git for-each-ref; git worktree list; }
two_tasks() {   # R01 with two tasks that ran at the same time, both merged into _int
  working; local i=$S/wt/_int; "$L" wt _int > /dev/null; "$L" wt T1 > /dev/null; "$L" wt T2 > /dev/null
  put "$S/wt/T1" src/a.x a t1; put "$S/wt/T2" src/b.x b t2; git -C "$i" merge -q --no-ff -m m1 lbo/R01/T1; git -C "$i" merge -q --no-ff -m m2 lbo/R01/T2
}
undone() { gone_from src/a.x; gone_from src/b.x; same "" "$(git status --porcelain)" "the checkout"; is "$S/backlog.json" '.items[0].status == "ROLLED_BACK"'; }
t_rollback_merges() {
  two_tasks; ok land ff; ok rollback R01; undone; same 'Revert "R01: one"' "$(git log -1 --format=%s)" "the subject"; same "$(git rev-parse 'lbo/R01^{commit}')" "$(git rev-parse HEAD^)" "the commit before the undoing one"
  for i in $(git log -1 --format=%b | grep -oE '[0-9a-f]{40}'); do git merge-base --is-ancestor "$i" HEAD || fail "the message names $i, which is on no branch"; done
  two_tasks; put . late.x later later; git -C "$S/wt/_int" merge -q --no-ff -m "main by hand" main; ok land ff; put . after.x after after; ok rollback R01; undone; holds late.x; holds after.x
  two_tasks; ok land squash "R01 in one"; put . after.x after after; ok rollback R01; undone; holds after.x
}
t_rollback_conflict() {   # refused, and the checkout is as before
  two_tasks; ok land ff; put . src/a.x changed later; local was; was=$(refs); no "conflicts with later work" rollback R01; same "$was" "$(refs)" "branches and checkout"
  [ ! -e .git/REVERT_HEAD ] || fail "a revert is still under way"; same changed "$(cat src/a.x)" "the later work"
  two_tasks; ok land ff; was=$(refs); mkdir -p "$T/hooks"; printf '#!/bin/sh\nexit 1\n' > "$T/hooks/prepare-commit-msg"; chmod +x "$T/hooks/prepare-commit-msg"
  git config core.hooksPath "$T/hooks"; no "could not commit" rollback R01; same "$was" "$(refs)" "after a commit that failed"
}
parked() {   # R01 is parked with T1 merged and T2 not, and starts again. $1 = file changed on main meanwhile, if any
  fresh; mkdir tests; echo 1 > tests/main_test.py; git add tests; git commit -qm tests; ok backlog import "$ITEMS"; ok next R01; ok tasks "$ROWS"
  "$L" wt _int > /dev/null; "$L" wt T1 > /dev/null; put "$S/wt/T1" src/a.x a t1; git -C "$S/wt/_int" merge -q --no-ff -m m1 lbo/R01/T1; "$L" wt T2 > /dev/null; put "$S/wt/T2" src/b.x b t2
  T2=$(git rev-parse lbo/R01/T2); ok park wait; [ -z "${1:-}" ] || put . "$1" main "main moved"; ok backlog requeue R01
}
kept() { checks=$((checks + 1)); [ -n "$(git for-each-ref --contains "$1" refs/heads)" ] || fail "commit $2 is on no branch"; }
t_requeue_moved() {
  local how
  for how in ff squash; do
    parked tests/main_test.py; ok next R01; says "continues on lbo/R01/integration"; says "lbo-old/R01/1/T2"; says "parked/R01.board.json"; gone_from "$S/wt/_next"
    ok wt _int; holds "$S/wt/_int/src/a.x"; same main "$(cat "$S/wt/_int/tests/main_test.py")" "main's change in _int"
    ok testdiff all; ok diff; same "src/a.x" "$(sed -n 's|^+++ b/||p' "$S/findings/R01.diff")" "the files in the diff"
    if [ $how = ff ]; then ok land ff; else ok land squash "R01 done"; fi
    kept "$T2" T2; holds src/a.x; ok rollback R01; gone_from src/a.x; same main "$(cat tests/main_test.py)" "main's change after the rollback ($how)"
  done
}
t_requeue_unmoved() {
  parked; ok next R01; says "with its earlier work"; ok wt T1; same "$(git rev-parse lbo/R01/integration)" "$(git rev-parse lbo/R01/T1)" "where the new T1 starts"
  ok wt T2; gone_from "$S/wt/T2/src/b.x"; ok land ff; kept "$T2" T2; holds src/a.x
  parked; git branch -D lbo/R01/integration > /dev/null 2>&1; ok next R01; says "starts from the checked-out branch"; kept "$T2" T2; ok wt _int; gone_from "$S/wt/_int/src/a.x"
}
t_requeue_conflict() {
  parked src/a.x; local was; was=$(git rev-parse lbo/R01/integration); ok next R01; says "starts again"; says src/a.x; same "$was" "$(git rev-parse lbo-old/R01/1/integration)" "the old work"
  kept "$T2" T2; same 1 "$(git worktree list | wc -l | tr -d ' ')" "worktrees"; is "$S/board.json" '.feature.id == "R01"'; ok wt _int; same main "$(cat "$S/wt/_int/src/a.x")" "where the new work starts"
  put "$S/wt/_int" src/a.x again again; ok park twice; put . src/a.x more "main moved again"; ok backlog requeue R01; ok next R01; says "lbo-old/R01/2/integration"; same "$was" "$(git rev-parse lbo-old/R01/1/integration)" "the first old work"
}
t_requeue_parked_edits() {   # what `park` saved from a task's worktree outlives the restart and the landing
  parked "" ; ok next R01; ok wt T1; echo edited >> "$S/wt/T1/src/a.x"; ok park again; local wip; wip=$(git rev-parse lbo/R01/T1)
  put . m.x main "main moved"; ok backlog requeue R01; ok next R01; says "lbo-old/R01/2/T1"
  ok wt _int; put "$S/wt/_int" src/c.x c more; ok land ff; kept "$wip" "saved by park"; same "a edited" "$(git show lbo-old/R01/2/T1:src/a.x | tr '\n' ' ' | xargs)" "the saved edit"
}
t_owner_language() {   # `ps` prints dates in the language of the shell; a live session must not look ended from another one
  working; LC_ALL=en_NZ.UTF-8 LBO_OWNER_PID=$$ ok start T1; LC_ALL=C ok recover; is "$S/board.json" '.tasks[0].status == "IN_PROGRESS"'
  LC_ALL=en_NZ.UTF-8 ok recover; is "$S/board.json" '.tasks[0].status == "IN_PROGRESS"'
  local old; old=$(LC_ALL=en_NZ.UTF-8 ps -o lstart= -p $$ | xargs); edit board.json ".tasks[0].owner = \"$$|$old\""   # written by 0.8.1
  LC_ALL=en_NZ.UTF-8 ok recover; is "$S/board.json" '.tasks[0].status == "IN_PROGRESS"'
}
t_requeue_stopped() {   # stopped after the git work and before the state is saved
  local real=$LBO_CORE f
  # shellcheck disable=SC2016
  printf '#!/bin/sh\ncase "$1 $*" in "next "*--check*) ;; "next "*) exit 9 ;; esac\nexec "%s" "$@"\n' "$real" > "$T/stops"; chmod +x "$T/stops"
  for f in tests/main_test.py src/a.x; do
    parked "$f"; LBO_CORE=$T/stops; for _ in 1 2; do if "$L" next > "$T/out" 2>&1; then fail "a stopped next should fail"; fi; done; LBO_CORE=$real
    is "$S/backlog.json" '.items[0].status == "PENDING"'; is "$S/board.json" '.feature.id == ""'; ok next; says "ACTIVE R01"; kept "$T2" T2; ok wt _int; ok land ff
  done
}
t_requeue_git_fails() {   # git refuses halfway: `next` fails, nothing is lost, and it works once the cause is gone
  local was
  parked tests/main_test.py; git worktree add -q "$T/repo/../left" lbo/R01/T2; was=$(refs); no "lbo/R01/T2 is checked out in" next R01; same "$was" "$(refs)" "with a leftover worktree"; git worktree remove --force "$T/left"; ok next R01; kept "$T2" T2
  parked src/a.x; git branch lbo-old; was=$(refs); no "could not rename" next R01; same "$was" "$(refs)" "after a rename that failed"; git branch -D lbo-old > /dev/null; ok next R01; kept "$T2" T2
  parked; git branch lbo-old; no "could not rename" next R01; kept "$T2" T2; git rev-parse -q --verify lbo/R01/T2 > /dev/null || fail "T2 lost its branch"; git branch -D lbo-old > /dev/null; ok next R01; says "lbo-old/R01/1/T2"
  parked tests/main_test.py; : > .git/refs/heads/lbo/R01/integration.lock; no "could not move" next R01; gone_from "$S/wt/_next"; rm .git/refs/heads/lbo/R01/integration.lock; ok next R01; kept "$T2" T2
  parked tests/main_test.py; : > .git/refs/heads/lbo/R01/T1.lock; no "could not delete" next R01; rm .git/refs/heads/lbo/R01/T1.lock; ok next R01; kept "$T2" T2
  parked tests/main_test.py; mkdir -p "$S/wt/_next"; echo x > "$S/wt/_next/x"; ok next R01; gone_from "$S/wt/_next"
  parked tests/main_test.py; was=$(refs); checks=$((checks + 1)); if GIT_COMMITTER_NAME='' GIT_COMMITTER_EMAIL='' "$L" next R01 > "$T/out" 2>&1; then fail "a merge without a committer should fail"; fi; says "could not bring"; same "$was" "$(refs)" "after a merge that failed"; ok next R01
}
t_loop_between_runs() {
  fresh; ok backlog import "$ITEMS"; ok loop "done" nothing; ok loop begin claude decide; is "$S/board.json" '.loop | .status == "RUN" and .autonomy == "decide" and .note == ""'
  ok loop halt "ask first"; ok loop begin claude decide; is "$S/board.json" '.loop | .status == "HALT" and .note == "ask first"'
  edit backlog.json '.items |= map(.status = "PARKED")'; ok loop "done" nothing; ok loop begin claude decide; is "$S/board.json" '.loop | .status == "DONE" and .note == "nothing"'
  ok request "a wish"; ok loop begin claude halt; is "$S/board.json" '.loop.status == "DONE"'; ok loop begin claude decide; is "$S/board.json" '.loop.status == "RUN"'
  ok loop mode auto; is "$S/board.json" '.loop.autonomy == "decide"'; ok loop mode interactive; is "$S/board.json" '.loop | .mode == "interactive" and .autonomy == "halt"'
}
t_loop_script() {   # the real loop.sh, with a stand-in for the session
  fresh; ok backlog import "$ITEMS"; ok backlog project '{"land":"squash"}'; echo '{"objectives":["o"]}' > "$S/map.json"; ok loop "done" nothing
  # shellcheck disable=SC2016
  printf '#!/bin/sh\njq -r .loop.autonomy "%s/board.json" > "%s/ran"\n"%s" loop done finished\n' "$S" "$T" "$L" > "$T/session"; chmod +x "$T/session"
  checks=$((checks + 1)); LBO_CMD=$T/session LBO_SLEEP_CMD=: LBO_POLL_S=1 "$SKILL/scripts/loop.sh" claude 1 --unattended > "$T/out" 2>&1 || true
  same decide "$(cat "$T/ran" 2>/dev/null)" "autonomy in the session that loop.sh starts after DONE"
}
t_loop_codex_git() {   # Codex keeps .git read-only unless it is named: without it no session can commit
  fresh; ok backlog import "$ITEMS"; mkdir -p "$T/bin"
  # shellcheck disable=SC2016
  printf '#!/bin/sh\nprintf "%%s\\n" "$@" > "%s/args"\n"%s" loop done finished\n' "$T" "$L" > "$T/bin/codex"; chmod +x "$T/bin/codex"
  local git; git=$(git rev-parse --path-format=absolute --git-common-dir)
  git worktree add -q "$T/linked" -b linked
  for d in . "$T/linked"; do
    rm -f "$T/args"; ok loop run again; checks=$((checks + 1))
    (cd "$d" && PATH=$T/bin:$PATH LBO_CMD='' LBO_SLEEP_CMD=: LBO_POLL_S=1 "$SKILL/scripts/loop.sh" codex 1) > "$T/out" 2>&1 || true
    grep -A1 -x -e --add-dir "$T/args" 2>/dev/null | grep -qxF "$git" || fail "codex started in $d may not write $git"
    grep -A1 -x -e --add-dir "$T/args" 2>/dev/null | grep -qxF "$LBO_HOME" || fail "codex started in $d may not write the state"
  done
  git worktree remove --force "$T/linked"
}
FREE='[{"id":"A","title":"a","role":"worker","writes":["a"],"est_pct":4},{"id":"B","title":"b","role":"worker","writes":["b"],"est_pct":4},{"id":"C","title":"c","role":"worker","writes":["c"],"est_pct":4}]'
apart() { fresh; ok backlog import "$ITEMS"; ok next R01; ok tasks "$FREE"; }   # three tasks that can run at the same time
setting() { jq "$1" "$LBO_HOME/config.json" > "$T/edit"; cp "$T/edit" "$LBO_HOME/config.json"; }
ledger() { echo "{\"window_start\":$(($(date +%s) - ${2:-1000})),\"ledger_pct\":$1,\"resume_at\":${3:-null}}" > "$LEDGER"; }   # $1 = used, $2 = age of the window in seconds
reading() { echo "{\"used_pct\":$1,\"at\":$(($(date +%s) - ${2:-60})),\"resets_at\":${3:-null}}" > "$LBO_HOME/accounts/claude-0.reading.json"; }   # $1 = used, $2 = its age
later() { no "was not started" start "$@"; local rc=0; "$L" start "$@" > "$T/out" 2>&1 || rc=$?; same 75 "$rc" "the exit code of start without room"; "$L" start "$@" > "$T/out" 2>&1 || true; }
t_start_limit() {   # max_parallel counts tasks and role steps together; what ended makes room
  apart; ok start A; ok start gate verifier; later B; says "2 of 2 agents run already (A gate/verifier)"; says "lbo.sh recover"; later R03 analyst
  ok finish gate verifier DONE; ok start B; later C; ok finish A READY; ok start C
  setting 'del(.runtimes.claude.max_parallel)'; ok start A; ok start gate verifier; ok start R03 analyst
  local i; for i in 1 2 3 4 5; do   # two at the same moment with room for one, by the limit and by the quota
    apart; if [ "$i" -gt 2 ]; then ledger 85; else ok start C; fi; rm -f "$T/won"
    for n in A B; do ("$L" start "$n" > "$T/s$n" 2>&1 && echo won >> "$T/won") & done; wait
    same 1 "$(grep -c won "$T/won")" "starts at once with room for one"; is "$S/board.json" "[.tasks[] | select(.status == \"IN_PROGRESS\")] | length == $((i > 2 ? 1 : 2))"
  done
}
t_start_quota() {   # used + running work that is not in that figure + this estimate stays within 100 - reserve_pct
  apart; ledger 86; ok start A; is "$LEDGER" '.ledger_pct == 90'; later B; says "needs 4% and 0% is free"; says "90% (ledger"; says "lbo.sh usage <pct>"; says "lbo.sh loop wait"
  ok usage 80; ok start B   # a figure of the person counts, plus A: 80 + 4 + 4
  apart; ledger 20; ok start A; reading 83; later B; says "Used: 87% (measured 83% 1m"; says "Running here: A."; reading 82; ok start B
  apart; ledger 20; reading 95 700; ok start A; ledger 95; reading 5 700; later B   # over 10 minutes old: the ledger counts
  ledger 95; reading 5; ok start B
  apart; echo '{"at":1700000000,"ctx_pct":5}' > "$LBO_HOME/accounts/claude-0.reading.json"; ledger 95; later A
  apart; setting 'del(.reserve_pct)'; ledger 86.1; later A; ledger 86; ok start A   # the documented default
  apart; setting '.reserve_pct = 0'; ledger 96; ok start A; later gate verifier
}
t_start_new_window() {   # a window or reset that has passed never refuses, and work that runs on counts in the new one
  local now; now=$(date +%s)
  apart; ledger 99 18001; ok start A; is "$LEDGER" '.ledger_pct == 4'
  apart; ledger 99 1000 $((now - 100)); ok start A; is "$LEDGER" '.ledger_pct == 4 and .resume_at == null'
  apart; reading 99 60 $((now - 10)); ok start A
  apart; reading 99 200; ledger 99 1000 $((now - 100)); ok start A   # the person gave it before the reset
  apart; reading 99 50; ledger 99 1000 $((now - 100)); later A       # and here after it
  apart; ledger 3 17990; edit board.json '.tasks[0].est_pct = 87'; ok start A; export LBO_NOW=$((now + 20)); later B; says "Used: 87% (ledger"; ok finish A DONE; later B; says "Used: 87% (ledger"   # also when it ends without a figure
  apart; ledger 3 17990; ok start A; LBO_NOW=$((now + 20)); ok finish A DONE 9; is "$LEDGER" '.ledger_pct == 9'
  apart; ledger 3 17990; ok start A; LBO_NOW=$((now + 20)) ok finish A DONE; LBO_NOW=$((now + 86400)) ok start B; is "$LEDGER" '.ledger_pct == 4'   # it does not count for ever
  unset LBO_NOW
}
t_start_closing() {   # from VERIFY to LAND the reserve may be used, by what the requirement needs to land and nothing else
  local g; apart; ledger 92; later gate verifier
  for g in VERIFY REVIEW DOCS LAND; do
    apart; edit board.json ".feature.gate = \"$g\""; ledger 92
    ok start A; ok start R01 security; ok finish R01 security DONE; later B; says "the reserve included"; ledger 92; later R03 analyst; later R01 validator
  done
  for g in WORK TESTS CLOSED; do apart; edit board.json ".feature.gate = \"$g\""; ledger 92; later A; later gate verifier; done
}
t_start_again() {   # a second run adds its estimate to that of the first in the ledger, but the first is not counted as running work too
  local how; for how in READY BLOCKED PAUSED; do
    apart; ledger 82; ok start A; ok finish A "$how"; is "$LEDGER" '.ledger_pct == 86'; ok start A; is "$LEDGER" '.ledger_pct == 90'
    apart; ledger 50; reading 86; ok start A; ok finish A "$how"; [ "$how" != PAUSED ] || ok handoff A '{"next":"x"}'; ok start A
  done
}
big() { no "split it" start "$@"; local rc=0; "$L" start "$@" > "$T/out" 2>&1 || rc=$?; same 1 "$rc" "the exit code for work that never fits"; checks=$((checks + 1)); ! grep -q "loop wait" "$T/out" || fail "waiting does not help here"; }
t_start_too_big() {   # what an empty window cannot hold is not "later": split it
  apart; edit board.json '.tasks[0].est_pct = 92'; big A; ledger 50; big A
  apart; edit board.json '.tasks[0].est_pct = 90'; ok start A; apart; edit board.json '.tasks[0].est_pct = 101 | .feature.gate = "VERIFY"'; big A
}
t_start_after_reset() {   # a figure from before a reset does not count after it, however the reset was noticed
  local now; now=$(date +%s)
  apart; ledger 99 1000 $((now - 100)); reading 99 200; ok start gate verifier
  apart; ledger 99 1000 $((now - 100)); reading 99 200; ok start A; ok start B; is "$LEDGER" ".last_reset == $((now - 100))"
  apart; ledger 99 18100; reading 99 200; ok start A; ok start B
  apart; echo "{\"window_start\":$((now - 50)),\"ledger_pct\":4,\"resume_at\":$((now - 100))}" > "$LEDGER"; reading 99 200; ok start A; ok start B
  apart; ledger 50; ok usage 95; later A; ok loop wait $((now + 100)); LBO_NOW=$((now + 101)) ok loop wake; says "has reset"; LBO_NOW=$((now + 102)) ok start A
  apart; ledger 50; ok usage 95; ok loop wait $((now + 100)); ok loop run; LBO_NOW=$((now + 102)) ok start A; LBO_NOW=$((now + 103)) ok start gate verifier
}
t_start_measured_reset() {   # a measured reset that has passed ends the ledger's window, which began later than the real one
  local now; now=$(date +%s)
  apart; ledger 88 3600; reading 40 900 $((now - 60)); ok start A; is "$LEDGER" '.ledger_pct == 4 and .resume_at == null'; ok start B; is "$LEDGER" '.ledger_pct == 8'
  apart; ledger 88 3600; reading 40 9000 $((now - 7200)); later A   # that reset was before the ledger's window
  apart; ledger 88 3600 $((now + 86400)); reading 40 900 $((now - 60)); later A; is "$LEDGER" ".resume_at == $((now + 86400))"   # a longer limit is still waited for
}
t_start_waits() {   # refused, waited, woken, started
  local now; now=$(date +%s); apart; ledger 88; later A; ok loop wait; is "$S/board.json" '.loop.status == "WAIT"'
  LBO_NOW=$((now + 17100)) ok loop wake; says "has reset"; LBO_NOW=$((now + 17101)) ok start A; is "$LEDGER" '.ledger_pct == 4'
}
t_start_message() {   # what a refusal tells the session to do can be done
  apart; ok start A; ok start B; no "lbo.sh finish <id> <status>" start R01 decider; ok finish A PAUSED; ok start R01 decider
  apart; ledger 88; later A; says "only a figure the person read"
}
t_start_reserve_other() {   # the reserve is for the active requirement, not for another backlog item
  apart; edit board.json '.feature.gate = "VERIFY"'; ledger 91; later R03 architect; ok start R01 architect; ok start F9 diagnostician
}

# ---- the person's figure: at <seconds> moves the clock, shows <pct> asks what start counts as used ------------------
at() { export LBO_NOW=$((NOW + $1)); }
used() { apart; NOW=$(date +%s); at 0; setting 'del(.runtimes.claude.max_parallel)'; ok tasks '{"id":"PROBE","title":"p","role":"worker","writes":["p"],"est_pct":90}'; }
shows() { no "Used: $1% (" start PROBE; }
t_usage_keeps() {   # it corrects a wrong ledger, too high or too low, until the window ends
  used; ledger 88; ok usage 30; ok start A; at 660; shows 34; ok start B; shows 38; is "$LEDGER" '.ledger_pct == 96'
  at 17100; ok start C; is "$LEDGER" '.ledger_pct == 12'   # the ledger's window has ended, and the figure with it; A and B still run
  used; ledger 20; ok usage 93; at 660; later A
  used; ledger 100; ok usage 20; ok start A; at 660; shows 24; ok start B   # a real limit made it 100
  unset LBO_NOW
}
t_usage_finish() {   # work that ran when the figure was given counts in full, whatever it is finished with
  local how want
  while read -r want how; do
    used; ledger 10; ok start A; ok usage 50; at 660; shows 54
    # shellcheck disable=SC2086
    ok finish A $how; shows "$want"; ok start B; shows $((want + 4)); ok finish B DONE 7; shows $((want + 7))
  done <<'P'
59 DONE 9
54 DONE
50 READY 0
50 DONE 0
54 READY
P
  used; ledger 10; ok start A; ok usage 50; at 700; ok usage 20; at 1400; shows 24; ok finish A DONE 6; shows 26   # the second figure replaces the first
  used; ledger 30 17990; ok start A; at 20; ok usage 50; at 660; shows 54; ok finish A DONE 9; shows 59; is "$LEDGER" '.ledger_pct == 9'   # begun in an earlier window
  unset LBO_NOW
}
t_usage_projects() {   # what other projects run on the account counts too
  used; ledger 10; local a=$S b; ok start A
  git init -q -b main "$T/repo/two"; cd "$T/repo/two"; git commit -q --allow-empty -m base; b=$("$L" path); S=$b; ok backlog import "$ITEMS"; ok next R01; ok tasks "$FREE"; ok start A
  cd "$T/repo"; S=$a; ok usage 50; is "$LBO_HOME/accounts/claude-0.reading.json" '.ledger_pct == 18 and .running_pct == 8'; at 660; shows 58
  cd two; S=$b; ok finish A DONE 1; ok start B; cd ..; S=$a; shows 59   # 50 + A here 4 + 1 + B there 4
  used; ledger 80; ok start A; a=$S; git init -q -b main "$T/repo/two"; cd "$T/repo/two"; git commit -q --allow-empty -m base; S=$("$L" path); ok backlog import "$ITEMS"; ok next R01; ok tasks "$FREE"; ok start A; later B   # by the ledger, without a figure
  cd "$T/repo"; unset LBO_NOW
}
t_usage_newer() {   # the newest reading wins, and keeps counting like the person's figure
  used; ledger 88; ok usage 30; at 60; echo "{\"rate_limits\":{\"five_hour\":{\"used_percentage\":70,\"resets_at\":$((NOW + 9000))}},\"context_window\":{\"used_percentage\":5}}" > "$T/in"; ok statusline < "$T/in"; shows 70
  at 100; echo '{"context_window":{"used_percentage":6}}' > "$T/in"; ok statusline < "$T/in"; at 800; shows 70; ok start A; shows 74; at 9001; ok start B; is "$LEDGER" '.ledger_pct == 8'
  used; ledger 20; edit board.json '.loop.runtime = "codex"'; ok usage 30 codex; at 60; mkdir -p "$T/cx/sessions/1/1/1"
  echo "{\"payload\":{\"type\":\"token_count\",\"rate_limits\":{\"primary\":{\"used_percent\":60,\"resets_at\":$((NOW + 9000))}}}}" > "$T/cx/sessions/1/1/1/rollout-1.jsonl"; CODEX_HOME=$T/cx ok usage codex; at 800; shows 60
  unset LBO_NOW
}
t_usage_reset() {   # the reset time is optional, must be ahead, and ends the figure and the ledger's window
  used; local wrong; ledger 20; ok usage 50; for wrong in 300 $((NOW - 5)) $((NOW + 5 * 3600 + 301)) $((NOW + 9 * 86400)); do no "seconds since 1970" usage 40 "$wrong"; done   # a weekly reset is not one either
  no "usage: lbo.sh usage" usage 40 codex $((NOW + 3600)); no "usage: lbo.sh usage" usage 40 $((NOW + 3600)) codex x
  no "unknown runtime 'nobody'" usage 40 nobody; ok usage 40 $((NOW + 3600)) codex; is "$LBO_HOME/accounts/codex-0.reading.json" ".used_pct == 40 and .resets_at == $((NOW + 3600))"
  ok usage 89 $((NOW + 3600)); later A; ok loop wait; is "$S/board.json" ".loop.wait_until == $((NOW + 3600))"; ok loop run; at 3599; later A; at 3601; ok start A; is "$LEDGER" '.ledger_pct == 4'
  used; ledger 20 17000; ok usage 60 $((NOW + 7200)); at 3000; ok start A; shows 64; at 7300; shows 4; says "Running here: A."   # the ledger's window ends first: the figure goes on to its own reset
  unset LBO_NOW
}
t_usage_no_window() {   # with no window in the ledger the figure ends 5 hours after it was given at the latest
  used; ok usage 86; at 660; ok start A; shows 90; at 17999; later B; at 18000; shows 4; ok start B
  unset LBO_NOW
}
t_usage_limit() {   # a real limit after a figure wins until the reset, and a figure after the limit wins over it
  used; ledger 40; ok usage 30; at 60; ok loop wait $((NOW + 3600)) --rate-limit; ok loop run; later A; at 1000; later A; at 3601; ok start A
  used; ledger 40; ok usage 30; at 1000; ok loop wait --rate-limit; ok loop run; later A; at 2000; later A; ok usage 20; ok start A; at 3000; shows "$(jq '20 + ([.tasks[] | select(.id == "A") | .est_pct] | add)' "$S/board.json")"
  used; ok loop wait $((NOW + 3600)) --rate-limit; later A   # with no figure and an empty ledger
  unset LBO_NOW
}
t_usage_after_reset() {   # the first figure after a reset closes the old window for good
  used; ledger 88 3600; reading 40 900 $((NOW - 60)); ok usage 3; is "$LEDGER" ".ledger_pct == 0 and .last_reset == $((NOW - 60))"; ok start A; shows 7; at 700; shows 7; ok start B
  used; ok usage 40 $((NOW + 60)); ok start A; at 61; ok usage 3; ok finish A DONE 6; at 800; shows 9   # A ran across the reset
  used; ledger 88 1000; ok loop wait; at 3000; ok usage 5 $((NOW + 20000)); is "$LEDGER" '.ledger_pct == 0 and .resume_at == null'; ok loop wake; says "run "; ok start A; shows 9   # nobody noticed the reset; the figure shows it, and waiting is over
  unset LBO_NOW
}
t_usage_guessed_reset() {   # a reset that is given replaces one that was guessed, but not a longer limit
  used; ledger 88 1000; ok loop wait; ok usage 70 $((NOW + 2400)); ok loop run; ok start A; at 2500; ok start B; is "$LEDGER" '.ledger_pct == 8'
  used; ledger 88 1000; ok loop wait; ok usage 95 $((NOW + 2400)); ok loop wait; is "$S/board.json" ".loop.wait_until == $((NOW + 2400))"
  used; ledger 88 17000; ok loop wait; ok usage 95 $((NOW + 2400)); ok loop wake; says "run "; later A; ok loop wait; at 1100; ok loop wake; says "wait 1360"; at 2401; ok loop wake; says "has reset"; ok start A   # the window waited for is over, and the new one is full until its own reset
  used; ledger 88 1000; ok loop wait $((NOW + 86400)); ok usage 95 $((NOW + 2400)); is "$LEDGER" ".resume_at == $((NOW + 86400))"; ok loop wait; is "$S/board.json" ".loop.wait_until == $((NOW + 86400))"
  unset LBO_NOW
}
t_usage_early_end() {   # the figure's own reset ends the window, not the 5 hours the ledger counted
  used; ledger 40 17000; ok usage 40 $((NOW + 9000)); ok start A; ok finish A DONE 30; at 900; shows 70; at 1100; shows 70; at 8999; shows 70; at 9001; ok start B
  used; ledger 40 17000; ok start A; ok usage 40 $((NOW + 9000)); at 1100; shows 44
  used; ledger 40 1000; ok usage 40 $((NOW + 17200)); ok start A; ok finish A DONE 30; at 17100; shows 70   # the ledger's window began a little before the real one
  unset LBO_NOW
}
t_usage_high_no_reset() {   # with nothing else known, a high figure is waited for, not tried again every 15 minutes
  used; ok usage 95; later A; ok loop wait; is "$S/board.json" ".loop.wait_until == $((NOW + 18000))"; ok loop wake; at 961; ok loop wake; says "wait "; at 962; later A; at 18000; ok loop wake; says "has reset"; ok start A
  used; ok loop wait --rate-limit; says "unknown"; ok loop wake; says "wait 960"; at 961; ok loop wake; says "has reset"; ok start A   # a real limit without a time is tried again
  used; ok loop wait --rate-limit; ok loop wake; ok usage 95; at 961; ok loop wake; says "wait "; later A
  unset LBO_NOW
}
t_usage_first_minutes() {   # what ended since the figure counts at once, also in other projects
  used; ledger 20; ok usage 82; ok start A; ok finish A DONE 8; shows 90; later B
  used; ledger 20; local a=$S; git init -q -b main "$T/repo/two"; cd "$T/repo/two"; git commit -q --allow-empty -m base; S=$("$L" path); ok backlog import "$ITEMS"; ok next R01; ok tasks "$FREE"
  ok usage 80; ok start A; ok start B; cd "$T/repo"; S=$a; shows 88; later A
  unset LBO_NOW
}
t_usage_rescale() {   # a real limit raises the estimates by what `start` counted, not by the ledger alone
  used; ledger 20; ok usage 93; ok loop wait $((NOW + 3600)) --rate-limit; says "still counted 93% used"; is "$S/board.json" '.calib.t2 == 1.075'; ok loop wait $((NOW + 3600)) --rate-limit; is "$S/board.json" '.calib.t2 == 1.075'
  used; ledger 20; ok loop wait $((NOW + 3600)) --rate-limit; is "$S/board.json" '.calib.t2 == 4'; unset LBO_NOW
}
t_usage_runtime() {   # work is counted where it began, so the runtime changes only when nothing runs
  apart; ok start A; no "work runs on claude" loop runtime codex; says "lbo.sh recover"; ok loop runtime claude; ok finish A DONE 6; is "$LEDGER" '.ledger_pct == 6'; ok loop runtime codex; ok start B; is "$LBO_HOME/accounts/codex-0.json" '.ledger_pct == 4'; is "$LEDGER" '.ledger_pct == 6'
}
t_usage_shown() {   # `usage` says until when a figure counts, and dash shows what `start` counts
  local at; used; ledger 88; at=$(jq -rn "$((NOW + 17000)) | localtime | strftime(\"%H:%M\")"); ok usage 30; says "30% used, counts until $at"; says "resets earlier"
  at=$(jq -rn "$((NOW + 3600)) | localtime | strftime(\"%H:%M\")"); ok usage 30 $((NOW + 3600)); says "counts until $at"; ok start A; ok dash --once; says "quota     34% of the 5-hour window"; unset LBO_NOW
}
t_decider_alone() {   # an approval covers the branch as it is when the Decider ends, so nothing may be added while it reads
  fresh; mkdir tests; printf 'one\ntwo\n' > tests/a; git add .; git commit -qm t; ok backlog import "$ITEMS"; ok next R01; ok wt _int; local w=$S/wt/_int
  ok tasks '[{"id":"A","title":"a","role":"worker","wt":"_int","writes":["tests/a"],"est_pct":1},{"id":"B","title":"b","role":"worker","wt":"_int","writes":["tests/a"],"est_pct":1},{"id":"C","title":"c","role":"worker","writes":["c"],"est_pct":1}]'
  ok start A; printf 'ONE\ntwo\n' > "$w/tests/a"; git -C "$w" commit -qam A; no "TEST CHANGES: 1" testdiff; ok finish A DONE; ok start R01-testdiff decider
  no "the Decider reads" start B; no "the Decider reads" start R01 merger; ok start C
  mkdir -p "$S/findings"; printf 'Decision: APPROVE\nLimit: none\n\nfine\n' > "$S/findings/decision-R01-testdiff.md"; ok finish R01-testdiff decider DONE; ok testdiff all; says "none new"
  ok start B; printf 'ONE\nTWO\n' > "$w/tests/a"; git -C "$w" commit -qam B; no "tests/a: two" testdiff all
}

ran=0
for t in $(sed -n 's/^t_\([a-z_]*\)() .*/\1/p' "$0"); do
  [ "${ONLY:-$t}" = "$t" ] || continue
  ran=$((ran + 1)); was=$bad; "t_$t"; [ "$bad" != "$was" ] || echo "ok   $t"
done
[ "$ran" -gt 0 ] || { echo "no test named ${ONLY:-}" >&2; exit 2; }
echo "$ran tests with $checks checks, $bad failed"; [ "$bad" -eq 0 ]
