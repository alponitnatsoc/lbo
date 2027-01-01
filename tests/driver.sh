#!/usr/bin/env bash
# Project exclusion, recovery, and quota and progress boundaries with local stand-ins.
set -eu
export LC_ALL=C GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 LBO_NO_UPDATE_CHECK=1
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) LBO_LOCK LBO_NOW LBO_SKILL_DIR LBO_LOOP_SESSION
SKILL=$(cd "$(dirname "$0")/.." && pwd -P)
export L=$SKILL/scripts/lbo.sh LBO_CORE=${LBO_CORE:-$SKILL/core/target/release/lbo-core}
[ -x "$LBO_CORE" ] || { echo "driver: build lbo-core before running this suite" >&2; exit 1; }
T=$(cd "$(mktemp -d)" && pwd -P); export T
parent=
trap 'touch "$T/release"; if [ -n "$parent" ]; then kill -TERM "$parent" 2>/dev/null || true; wait "$parent" 2>/dev/null || true; fi; rm -rf "$T"' EXIT
export HOME=$T/user LBO_HOME=$T/home CLAUDE_CONFIG_DIR=$T/user/.claude CODEX_HOME=$T/user/.codex
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
export LBO_POLL_S=1 LBO_SLEEP_CMD=true LBO_CMD=$T/session
mkdir -p "$HOME" "$T/bin"
git init -q -b main "$T/repo"; cd "$T/repo"; git commit -qm base --allow-empty
S=$("$L" path); export S
LOOP=$SKILL/scripts/loop.sh
fail() { echo "driver: $*" >&2; cat "$T/out" >&2; exit 1; }
run() {
  local expected=$1 rc=0; shift
  "$LOOP" "$@" > "$T/out" 2>&1 || rc=$?
  [ "$rc" = "$expected" ] || fail "wanted exit $expected but got $rc"
}
status() { jq -er "$1" "$S/board.json" > /dev/null || fail "board should match $1"; }
contains() { grep -qF "$1" "$T/out" || fail "missing output: $1"; }

cat > "$T/session" <<'SH'
#!/bin/sh
set -eu
echo "$LBO_OWNER_PID" >> "$T/turns"
n=$(wc -l < "$T/turns" | tr -d ' ')
case $n in
  1) "$L" loop note "another note"
     "$L" start T1; "$L" finish T1 BLOCKED ;;
  2) git branch lbo/test/task "$(git commit-tree 'HEAD^{tree}' -p HEAD -m 'first change')" ;;
  3|5) "$L" loop note "another note $$" ;;
  4) "$L" start T1; "$L" finish T1 DONE ;;
  6) exec "$L" loop done finished ;;
esac
SH
chmod +x "$T/session"
"$L" backlog import '{"land":"ff","items":[{"id":"R01","title":"one","checks":["true"]}]}' > /dev/null
"$L" next R01 >/dev/null
"$L" tasks '[{"id":"T1","title":"one","writes":["a"]}]' >/dev/null
run 0 claude 6
contains 'DONE finished'
status '.loop.status == "DONE" and .loop.mode == "interactive" and .tasks[0].status == "DONE"'

cat > "$T/session" <<'SH'
#!/bin/sh
set -eu
echo queried >> "$T/notes"
"$L" loop note "note $$"
[ "$(wc -l < "$T/notes" | tr -d ' ')" != 1 ]
SH
"$L" loop run >/dev/null
run 1 claude 6
contains '2 unchanged'
[ "$(wc -l < "$T/notes" | tr -d ' ')" = 2 ] || fail "notes extended the driver run"

# WAIT is a successful quota transition even if the model CLI exits unsuccessfully.
date +%s > "$T/clock"
cat > "$T/nap" <<'SH'
#!/bin/sh
at=$(cat "$T/clock")
echo $((at + $1)) > "$T/clock"
SH
chmod +x "$T/nap"
cat > "$T/session" <<'SH'
#!/bin/sh
set -eu
echo wait >> "$T/waits"
if [ "$(wc -l < "$T/waits" | tr -d ' ')" = 4 ]; then exec "$L" loop done "quota finished"; fi
"$L" loop wait "$(($(cat "$T/clock") + 1))"
exit 1
SH
LBO_CLOCK_CMD="cat $T/clock" LBO_SLEEP_CMD=$T/nap run 0 claude 4
contains 'DONE quota finished'
[ "$(grep -c 'usage window used up, waiting' "$T/out")" = 3 ] || fail "a quota wait spent a failed turn"

# A second driver must leave the active driver's marker and autonomy intact. A killed parent's
# session stays exclusive until it leaves, then an abandoned reservation is recovered on restart.
cat > "$T/session" <<'SH'
#!/bin/sh
set -eu
"$L" start T2
touch "$T/began"
for i in $(seq 100); do [ ! -e "$T/release" ] || exit 0; sleep 0.1; done
exit 1
SH
"$L" tasks '[{"id":"T2","title":"two","writes":["b"]}]' >/dev/null
echo '{"objectives":["ship"]}' > "$S/map.json"
"$L" loop run >/dev/null
"$LOOP" claude 1 --unattended > "$T/first" 2>&1 & parent=$!
for _ in $(seq 100); do [ ! -e "$T/began" ] || break; sleep 0.1; done
[ -e "$T/began" ] || fail "first driver never started its session"
marker=$(cat "$S/logs/loop-driver"); [ "${marker%%|*}" = "$parent" ] || fail "wrong driver marker"
run 2 claude 1
contains 'another lbo-loop already works on this project'
[ "$(cat "$S/logs/loop-driver")" = "$marker" ] || fail "second driver changed the marker"
status '.loop.mode == "auto" and .loop.autonomy == "decide"'
kill -KILL "$parent"; wait "$parent" 2>/dev/null || true; parent=
run 2 claude 1
contains 'another lbo-loop already works on this project'
touch "$T/release"
for _ in $(seq 100); do
  if perl -MFcntl=:flock -e 'open my $f, ">>", $ARGV[0] or die $!; exit(flock($f, LOCK_EX | LOCK_NB) ? 0 : 1)' "$S/logs/loop-driver.lock"; then break; fi
  sleep 0.1
done
cat > "$T/session" <<'SH'
#!/bin/sh
exec "$L" loop done recovered
SH
run 0 claude 1
contains 'loop: recovered T2 (its session ended): READY'
status '.loop.mode == "interactive" and .loop.autonomy == "halt" and (.tasks[] | select(.id == "T2").status == "READY")'
[ ! -e "$S/logs/loop-driver" ] || fail "a finished driver left its ownership marker"

# A Codex response releases the provider immediately. If a person halts while quota is
# being read, the relay must leave that decision in place and dispatch no model session.
cat > "$T/bin/claude" <<'SH'
#!/bin/sh
case "$*" in
  "auth status") echo '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"pro"}' ;;
  "-p /usage --output-format json") echo '{"result":"Current session: 1% used"}' ;;
  *) exit 2 ;;
esac
SH
cat > "$T/bin/codex" <<'SH'
#!/bin/sh
set -eu
case $1 in
  login)
    [ "$2" = status ] || exit 2
    case ${T_CODEX_AUTH:-} in
      unavailable) echo 'Error checking login status: private account data' >&2; exit 1 ;;
      signed-out) echo 'Not logged in' >&2; exit 1 ;;
    esac
    echo 'Logged in using ChatGPT' >&2
    ;;
  app-server)
    while IFS= read -r line; do
      case $line in *rateLimits/read*) break ;; esac
    done
    "$L" loop halt "stopped during usage" >/dev/null
    echo '{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":1}}}}'
    cat >/dev/null; touch "$T/server-exited"
    ;;
  *) exit 2 ;;
esac
SH
chmod +x "$T/bin/claude" "$T/bin/codex"
printf '#!/bin/sh\ntouch "$T/ran-unexpectedly"\n' > "$T/session"
"$L" loop run >/dev/null
PATH=$T/bin:$PATH run 0 codex claude 2
contains 'HALT stopped during usage'
[ -e "$T/server-exited" ] && [ ! -e "$T/ran-unexpectedly" ] || fail "quota polling stalled or dispatched after HALT"
status '.loop.status == "HALT"'

# An unavailable preferred provider is skipped before trying to start a session. A direct run
# with a signed-out provider fails with the sign-in command, before taking ownership of the board.
cat > "$T/session" <<'SH'
#!/bin/sh
exec "$L" loop done fallback
SH
"$L" loop run >/dev/null
PATH=$T/bin:$PATH T_CODEX_AUTH=unavailable run 0 codex claude 1
contains 'codex could not confirm authentication (status check failed)'
contains 'claude works now'
contains 'DONE fallback'
! grep -q 'private account data' "$T/out" || fail 'relay exposed provider diagnostics'
"$L" loop run >/dev/null
PATH=$T/bin:$PATH T_CODEX_AUTH=signed-out LBO_CMD='' run 2 codex 1
contains 'codex is not logged in'
contains 'codex login'
status '.loop.mode == "interactive" and .loop.status == "RUN"'

# However a session is stopped, all that it started ends with it, also what ignores the first signal. Then the lock is free.
cat > "$T/session" <<'SH'
#!/bin/bash
trap '' HUP INT
bash -c 'trap "" TERM HUP INT; echo $$ > "$T/kid"; for i in $(seq 40); do sleep 1; done; true' &
bash -c 'bash -c "echo \$\$ > \"\$T/grandkid\"; sleep 40; true"; true' &
wait
SH
"$L" loop run >/dev/null
for how in limit TERM HUP INT; do
  rm -f "$T/kid" "$T/grandkid"; limit=600; [ "$how" != limit ] || limit=2
  set -m; LBO_TIMEOUT_S=$limit "$LOOP" claude 1 > "$T/out" 2>&1 & parent=$!; set +m
  for _ in $(seq 100); do [ ! -s "$T/kid" ] || [ ! -s "$T/grandkid" ] || break; sleep 0.1; done
  [ "$how" = limit ] || kill "-$how" "$parent"
  wait "$parent" 2>/dev/null || true; parent=
  for x in kid grandkid; do ! kill -0 "$(cat "$T/$x")" 2>/dev/null || fail "$how: the $x of the session is still alive"; done
  perl -MFcntl=:flock -e 'open my $f, ">>", $ARGV[0] or die $!; exit(flock($f, LOCK_EX | LOCK_NB) ? 0 : 1)' "$S/logs/loop-driver.lock" || fail "$how: the lock is still held"
done

# Ctrl-C and a closed terminal reach the whole process group: a session that would end first leaves nothing either.
printf '#!/bin/bash\nperl -MPOSIX -e "setsid(); exec @ARGV" sleep 40 & echo $! > "$T/kid"\nwait\n' > "$T/session"
for how in HUP INT TERM; do
  rm -f "$T/kid"; perl -e 'setpgrp(0, 0); $SIG{INT} = "DEFAULT"; exec @ARGV' bash "$LOOP" claude 1 > "$T/out" 2>&1 & parent=$!
  for _ in $(seq 100); do [ ! -s "$T/kid" ] || break; sleep 0.1; done
  kill "-$how" -- "-$parent"; wait "$parent" 2>/dev/null || true; parent=
  ! kill -0 "$(cat "$T/kid")" 2>/dev/null || fail "$how to the group: what the session started is still alive"
done

# The reader of its output leaves (`lbo-loop | head`): the run ends, and the board no longer says that nobody is there.
printf '#!/bin/sh\nsleep 1\n"$L" loop "done" x >/dev/null\n' > "$T/session"; "$L" loop run >/dev/null; mkfifo "$T/reader"
(exec 3< "$T/reader"; exec sleep 0.3) &
# A CI runner may start its jobs with SIGPIPE ignored, which bash cannot take back; a terminal does not.
rc=0; perl -e '$SIG{PIPE} = "DEFAULT"; exec @ARGV' bash "$LOOP" claude 1 > "$T/reader" 2>/dev/null || rc=$?
[ "$rc" = 141 ] && [ ! -e "$S/logs/loop-driver" ] && [ "$(jq -r .loop.mode "$S/board.json")" = interactive ] || fail "the reader left: exit $rc, mode $(jq -r .loop.mode "$S/board.json"), $(ls "$S/logs")"
"$L" loop run >/dev/null

# A process that a CLI leaves behind after a usage query does not hold the project.
cat > "$T/bin/codex" <<'SH'
#!/bin/bash
case "$1 ${2:-}" in
  "login status") echo 'Logged in using ChatGPT'; exit ;;
  "app-server ") ;;
  *) exit 2 ;;
esac
(exec sleep 30 < /dev/null > /dev/null 2>&1) & echo $! > "$T/daemon"
while read -r line; do case $line in *'"id":2'*) echo '{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":1}}}}' ;; esac; done
SH
printf '#!/bin/sh\nexit 0\n' > "$T/session"
PATH=$T/bin:$PATH run 1 codex claude 1
kill -0 "$(cat "$T/daemon")" || fail "the stand-in should still run"
run 1 claude 1
kill "$(cat "$T/daemon")"
echo "ok   project driver, progress and quota"
