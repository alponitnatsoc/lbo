#!/usr/bin/env bash
# Headless loop driver for lbo (loop-budgeted orchestration).
# Run from inside the target repo. Each session is a new process that reads
# the board in ~/.agent-orchestrator, works through a requirement or to a real boundary, and exits. This
# script waits for usage windows to reset.
#
#   loop.sh [claude|codex] [max_iterations] [--unattended]
#   loop.sh <claude|codex> <codex|claude> [max_iterations] [--unattended]
#
# With two runtimes, the first one works until its 5-hour window or its week is used up, or its CLI does not work; then
# the other goes on from the board, and so on. When both are used up, it waits for the first reset. Never both at once.
#
# --unattended: the Decider answers what would be asked of the person, within hard limits; a requirement
# that hits a limit is parked and the run moves to the next one, until the backlog is done. Needs ff or
# squash landing (a checkpoint per requirement) and a project map with objectives.
#
# A session is stopped when it runs past config `iteration_timeout_min` (default 90)
# or when `lbo.sh stale` reports a hung task; the next iteration recovers the task.
#
# Headless runs cannot answer permission prompts. For Claude Code, allow lbo.sh in the settings first (every
# check runs through `lbo.sh exec`, every commit through `lbo.sh commit`); the script checks for the rules and
# says what to add.
set -u

# Started through a link (a `lbo-loop` command on the PATH), find the real script; Homebrew sets LBO_SKILL_DIR
# to its stable opt path, so links and permission rules survive upgrades.
self=$0; while [ -L "$self" ]; do l=$(readlink "$self"); case $l in /*) self=$l ;; *) self=$(dirname "$self")/$l ;; esac; done
HERE=${LBO_SKILL_DIR:+$LBO_SKILL_DIR/scripts}; HERE=${HERE:-$(cd "$(dirname "$self")" && pwd)}
case ${1:-} in
  --version|-v) exec "$HERE/lbo.sh" --version ;;
  --help|-h|help)
    cat <<'EOF'
Usage
  lbo-loop [claude|codex] [max_iterations] [--unattended]
  lbo-loop <preferred-runtime> <fallback-runtime> [max_iterations] [--unattended]

Run from an initialized Git repository. With no runtime argument, use the
project's selected runtime. The default limit is 40 iterations.

  lbo-loop codex 5               Run up to five sessions with Codex
  lbo-loop claude codex 10       Prefer Claude Code and switch when needed
  lbo-loop codex --unattended   Allow the Decider to resolve eligible questions

Install and sign in to each provider you want to use. Known API-key and gateway
access require --allow-alternative-auth. Run lbo doctor --providers
for provider status and sign-in guidance. Claude Code headless sessions also
need permission to run the LBO script. Unattended mode needs fast-forward or
squash landing and a project map with objectives.
EOF
    exit 0 ;;
esac
# shellcheck source=scripts/runtime.sh
. "$HERE/runtime.sh"
AUTONOMY=halt; AUTH_POLICY=subscription; ARGS=()
for a in "$@"; do
  case $a in --unattended) AUTONOMY=decide ;; --allow-alternative-auth) AUTH_POLICY=allow-alternative ;; *) ARGS+=("$a") ;; esac
done
set -- ${ARGS[@]+"${ARGS[@]}"}
export LBO_HOME=${LBO_HOME:-$HOME/.agent-orchestrator}
S=$("$HERE/lbo.sh" path) || exit 2
BOARD=$S/board.json
CFG_PATH=$LBO_HOME/config.json
LBO_CONFIG_DEFAULTS=$HERE/../templates/config.json
# shellcheck source=scripts/config.sh
. "$HERE/config.sh"
command -v perl >/dev/null || { echo "loop: Perl is required for unattended runs" >&2; exit 2; }
"$HERE/lbo.sh" _refresh-agents || exit 2
exec 8>>"$LBO_HOME/.agents.lock" || exit 2
agent_lock shared || exit 2
CFG=$(config_json) || exit 2

RUNTIME=${1:-$("$HERE/lbo.sh" loop runtime)} || exit 2
ORDER=("$RUNTIME"); case ${2:-} in ''|*[0-9]*) ;; *) ORDER+=("$2"); shift ;; esac   # more than one: a relay, the preferred one first
MAX=${2:-40}
case $MAX in ''|*[!0-9]*) echo "loop: max_iterations must be a positive integer" >&2; exit 2 ;; esac
[ "$MAX" -gt 0 ] 2>/dev/null || { echo "loop: max_iterations must be a positive integer" >&2; exit 2; }
is_relay() { [ "${#ORDER[@]}" -gt 1 ]; }
prompt_for() {   # the selected runtime determines how to invoke the skill
  case $1 in
    claude) PROMPT=${LBO_PROMPT:-"/lbo resume mode=auto"} ;;
    codex)  PROMPT=${LBO_PROMPT:-"\$lbo resume mode=auto"} ;;
    *) echo "loop: no way to start sessions of runtime '$1'" >&2; exit 2 ;;
  esac
}
if is_relay; then
  prompt_for "${ORDER[1]}"
  [ "${ORDER[1]}" != "$RUNTIME" ] || { echo "loop: name two different runtimes, the preferred one first" >&2; exit 2; }
fi
prompt_for "$RUNTIME"
CLAUDE_FLAGS=${LBO_CLAUDE_FLAGS:---model sonnet --effort medium --permission-mode acceptEdits}
CODEX_FLAGS=${LBO_CODEX_FLAGS:---sandbox workspace-write}
# Nobody watches a loop session, so nothing from outside may reach it: no web search or fetch, and no MCP
# connectors (mail, chat, docs), where text written by others could steer an agent. Code work needs none of them.
CLAUDE_CLOSED=(--strict-mcp-config --disallowedTools WebSearch WebFetch)
CODEX_CLOSED=(--web-search disabled -c 'mcp_servers={}' -c 'features.apps=false')
# Codex's sandbox keeps .git read-only, so a session could make no worktree and no commit. --add-dir adds to the
# writable folders of the person's own config; setting writable_roots would replace them.
GIT_DIR_SHARED=$(git rev-parse --path-format=absolute --git-common-dir) || exit 2
# Nor may a loop session change the skill it runs on: its folder can sit inside a directory the settings allow.
# (Claude Code applies an Edit rule to its file tools and to the shell commands it recognises, links included.)
SKILL_REAL=$(cd "$HERE/.." && pwd -P)
[ "$SKILL_REAL" = "$(git rev-parse --show-toplevel 2>/dev/null)" ] || CLAUDE_CLOSED+=("Edit(/$SKILL_REAL/**)")
SLEEP=${LBO_SLEEP_CMD:-sleep}
TIMEOUT=${LBO_TIMEOUT_S:-$(( $(jq -r '.iteration_timeout_min // 90' <<<"$CFG") * 60 ))}
POLL=${LBO_POLL_S:-60}

getb()  { jq -r "$1" "$BOARD"; }
now()   { ${LBO_CLOCK_CMD:-date +%s}; }
clock() { [ -z "${LBO_CLOCK_CMD:-}" ] || { LBO_NOW=$(now); export LBO_NOW; }; }   # the tests' own clock, for lbo.sh too
setl()  { clock; "$HERE/lbo.sh" loop "$@"; }   # every change to the board or the ledger goes through lbo.sh, under its lock
# Compare durable work. A restarted reservation, another quota reading or an edited note does not make progress.
progress() (
  set -o pipefail
  {
    jq -c '[.feature.id, .feature.gate, ([.tasks[]? | [.id, (.status == "DONE"), (.arch_review == true)]] | sort)]' "$BOARD" || return
    if [ -f "$S/backlog.json" ]; then
      jq -c '[.items[]? | [.id, .status, .checkpoint.after, ([.missing[]?.id] | sort)]] | sort' "$S/backlog.json" || return
    fi
    git rev-parse --verify -q HEAD || true  # a new repository can still have an unborn branch
    git for-each-ref --format='%(objectname) %(refname)' refs/heads/lbo/
  } | cksum
)

wait_for() {  # $1 = seconds, by the clock: `sleep` stands still while the Mac sleeps, and would end that much too late
  if [ -n "${LBO_SLEEP_CMD:-}" ] && [ -z "${LBO_CLOCK_CMD:-}" ]; then $SLEEP "$1" || exit 1; return; fi
  local end left; end=$(($(now) + $1))
  while left=$((end - $(now))); [ "$left" -gt 0 ]; do
    [ "$(getb '.loop.status')" = WAIT ] || return 0
    $SLEEP $((left < 60 ? left : 60)) || exit 1
  done
}

on_wait() {  # sleep until the usage window resets, then go on; another loop on this account may have woken first
  local answer rc=0
  answer=$(setl wake) || rc=$?
  case $rc in
    0) ;;
    75) echo "loop: another lbo command is still writing the state; trying again"; return ;;
    *) exit 1 ;;
  esac
  case $answer in
    "wait "*) echo "loop: usage window used up, waiting ${answer#wait }s"; wait_for "${answer#wait }" ;;
    "stop "*) echo "loop: ${answer#stop }"; exit 0 ;;
    *) echo "loop: ${answer#run }" ;;
  esac
}

# ---- relay: two runtimes, one at a time ----------------------------------------------------------
# The figures come from the CLIs themselves, without a model call. Each function prints "<5-hour %> <its reset> <week %>
# <its reset>", resets in seconds since 1970, `-` for what is not known; nothing when the usage cannot be read.
claude_usage() {   # `/usage` is a local command
  local text zone five freset week wreset
  text=$(runtime_within 60 claude -p "/usage" --output-format json < /dev/null 2>/dev/null | jq -r '.result // empty' 2>/dev/null)
  IFS=$'\t' read -r zone five freset week wreset < <(jq -nr --arg t "$text" '
    def row($name): [$t | capture($name + ": (?<n>[0-9]+)% used(?<rest>[^\n]*)")][0];
    def reset: [(.rest // "") | capture("resets (?<at>[^(\n]+) \\((?<zone>[^)\n]+)\\)")][0];
    row("Current session") as $s | row("Current week \\(all models\\)") as $w | select($s != null or $w != null)
    | ($s // {} | reset) as $sr | ($w // {} | reset) as $wr   # with no window open the session line may be missing: that is 0
    | [$sr.zone // $wr.zone // "-", $s.n // "0", $sr.at // "-", $w.n // "-", $wr.at // "-"] | @tsv')
  [ -n "${five:-}" ] || return 0
  echo "$five $(moment "$zone" "$freset") $week $(moment "$zone" "$wreset")"
}
moment() {   # $1 = time zone, $2 = "Dec 31 at 9pm" or "11:20am": that moment, or `-` when none is within 8 days
  # shellcheck disable=SC2016
  local ask='($now | localtime | mktime) as $here | ($here - $now) as $offset
    | [$t | capture("^((?<mon>[A-Z][a-z][a-z])[a-z]* (?<day>[0-9]+)(,| at)? )?(?<h>[0-9]+)(:(?<m>[0-9]+))?(?<half>[ap])m")][0] as $d
    | (((($d.h | tonumber) % 12) + (if $d.half == "p" then 12 else 0 end)) * 3600 + (($d.m // "0") | tonumber) * 60) as $time
    | (if $d.mon == null then ($here - $here % 86400) | [., . + 86400]
       else (["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"] | index($d.mon)) as $mon
         | ($here | gmtime[0]) | [. - 1, ., . + 1] | map([., $mon, ($d.day | tonumber), 0, 0, 0, 0, 0] | mktime) end)
    | [.[] | . + $time - $offset | select(. - $now | fabs < 691200)][-1] // "-"' at
  if [ "$1" = - ]; then at=$(jq -nr --arg t "$2" --argjson now "$(now)" "$ask" 2>/dev/null)
  else at=$(TZ=$1 jq -nr --arg t "$2" --argjson now "$(now)" "$ask" 2>/dev/null); fi
  echo "${at:--}"
}
codex_usage() {   # keep stdin open for the response, within a single deadline for startup and the provider
  perl -MIPC::Open2 -MJSON::PP -e '
    my $pid = open2(my $out, my $in, "codex", "app-server");
    $SIG{ALRM} = sub { kill "KILL", $pid; waitpid($pid, 0); exit 1 };
    alarm($ENV{LBO_USAGE_WAIT_S} || 8);
    print $in qq({"id":1,"method":"initialize","params":{"clientInfo":{"name":"lbo-loop","version":"1"}}}\n{"method":"initialized"}\n{"id":2,"method":"account/rateLimits/read"}\n);
    while (<$out>) {
      my $msg = eval { decode_json($_) };
      next unless ref($msg) eq "HASH" && ($msg->{id} // "") eq "2";
      print; last;
    }
    alarm(1); # give the server time to exit after EOF without delaying the next session
    close $in; close $out; waitpid($pid, 0);
  ' 2>/dev/null 8>&- 9>&- |
    # Some plans have only one of the two limits, so its length says which it is.
    jq -r 'select(.id == 2) | .result.rateLimits | select(. != null)
      | [(.primary // {} | .windowDurationMins //= 300), (.secondary // {} | .windowDurationMins //= 10080)] | map(select(.usedPercent != null))
      | ([.[] | select(.windowDurationMins <= 360)][0]) as $five | ([.[] | select(.windowDurationMins > 360)][0]) as $week | select($five != null or $week != null)
      | [$five.usedPercent // "-", $five.resetsAt // "-", $week.usedPercent // "-", $week.resetsAt // "-"] | join(" ")' 2>/dev/null
}
# What this run knows of a runtime, by kind: `week` and `failed` are "<until> <why>", `unusable` is why it cannot be started.
keep()  { printf -v "KNOWN_$1_$2" '%s' "$3"; }   # $1 = kind, $2 = runtime, $3 = the text, empty for nothing
known() { local name=KNOWN_$1_$2; printf '%s' "${!name:-}"; }
note()  { [ "$(known said "$1")" = "$2" ] || { keep said "$1" "$2"; [ -z "$2" ] || echo "loop: $1 $2"; }; }   # says it once, until it changes
report_runtime_auth() {
  [ "$2" = subscription ] && return 0
  printf 'loop: %s %s\n' "$1" "$(runtime_description "$2" "$1")" >&2
  runtime_guidance "$1" "$2" >&2
}
look() {  # $1 = runtime: saves its figures; sets WORD for `loop relay`: its name, and what stops it besides the 5-hour window
  local rt=$1 at five="" freset week wreset kind until auth rules why=""; at=$(now); WORD=$rt
  auth=$(runtime_status "$rt")
  if [ "$auth" != "$(known auth "$rt")" ]; then
    report_runtime_auth "$rt" "$auth"
    keep auth "$rt" "$auth"
  fi
  if ! runtime_ready "$auth" "$AUTH_POLICY"; then
    why=$(runtime_description "$auth" "$rt")
  elif [ "$rt" = claude ] && [ -z "${LBO_CMD:-}" ] && ! rules=$(claude_permissions 2>&1); then
    why="needs permission rules for headless work"
    [ "$why" = "$(known unusable "$rt")" ] || printf '%s\n' "$rules" >&2
  else
    case $auth in subscription|managed-subscription) read -r five freset week wreset < <("${rt}_usage") ;; esac
  fi
  keep unusable "$rt" "$why"
  if [ -n "$why" ]; then WORD="$rt@:$why"; return; fi
  if [ -n "${five:-}" ]; then
    note "$rt" ""
    if [ "$five" != - ]; then
      if [ "$freset" = - ]; then freset=""; fi
      clock; "$HERE/lbo.sh" usage "$five" ${freset:+"$freset"} "$rt" > /dev/null 2>&1   # a figure whose reset has passed is refused: the ledger knows better
    fi
    keep week "$rt" ""
    # The CLIs round, so 99% can be all of it. Without a reset time, look again in 15 minutes.
    if [ "$week" != - ] && jq -e --arg rt "$rt" --argjson used "$week" '$used >= 99 - (.runtimes[$rt].keep_pct // 0)' <<<"$CFG" > /dev/null; then
      if [ "$wreset" = - ]; then wreset=$((at + 900)); fi
      keep week "$rt" "$wreset $week% of its week is used"
    fi
  else note "$rt" "does not say its usage; lbo's own estimates count"
  fi
  for kind in week failed; do   # what an earlier look or session showed counts until its time has passed
    read -r until why <<< "$(known "$kind" "$rt")"
    [ -n "$until" ] || continue
    if [ "$until" -gt "$at" ]; then WORD="$rt@$until:$why"; else keep "$kind" "$rt" ""; fi
  done
}
recovered() {  # what an ended session left running goes back on the board: counted where it ran, and for the next one to go on from
  [ "$(getb '[(.tasks[]? | select(.status == "IN_PROGRESS")), .steps[]?] | length')" != 0 ] || return 0
  clock; "$HERE/lbo.sh" recover | sed -n 's/^recovered/loop: recovered/p'
}
relay_turn() {  # chooses who works next; fails when it waited instead
  local rt answer until why words=() rc=0
  recovered
  for rt in "${ORDER[@]}"; do look "$rt"; words+=("$WORD"); done
  answer=$(setl relay "${words[@]}") || rc=$?
  case $rc in
    0) ;;
    75) echo "loop: another lbo command is still writing the state; trying again"; return 1 ;;
    *) exit 1 ;;
  esac
  case $answer in
    "stop "*) echo "loop: ${answer#stop }"; exit 0 ;;
    "run "*)
      read -r _ rt why <<< "$answer"
      if [ "$rt" != "$WORKS" ]; then fails=0 stale=0; echo "loop: $rt works now${why:+ ($why)}"
      elif [ -n "$why" ]; then echo "loop: $rt goes on, $why"; fi
      WORKS=$rt RUNTIME=$rt; prompt_for "$rt" ;;
    "wait "*)
      read -r _ rt until why <<< "$answer"
      echo "loop: waiting until $(jq -nr --argjson t "$until" '$t | localtime | strftime("%a %H:%M")') ($why)"
      wait_for "$rt"; return 1 ;;
    *)
      setl halt "wrapper halt: no runtime can work: ${answer#none }" > /dev/null
      echo "loop: halted, no runtime can work: ${answer#none }" >&2; exit 1 ;;
  esac
}
hand_over() {  # after 3 failed sessions the other one takes over; fails when that is no help either
  local rt other=""
  is_relay || return 1
  for rt in "${ORDER[@]}"; do [ "$rt" = "$RUNTIME" ] || other=$rt; done
  [ -z "$(known unusable "$other")$(known failed "$other")" ] || return 1
  keep failed "$RUNTIME" "$(($(now) + 900)) its last 3 sessions failed"; fails=0 stale=0
}

# ---- what the person should see, whether they are there or not -----------------------------------
SHOWN=$S/logs/questions-shown   # how many lines of the decision log have been looked at
ask() {  # prints questions that a session has asked since the last look; `watch` calls it while the session goes on
  local log=$S/decisions.jsonl was
  [ -s "$log" ] || return 0
  was=$(cat "$SHOWN" 2>/dev/null) || was=0
  jq -nr --argjson was "${was:-0}" --arg l "$HERE/lbo.sh" '[inputs] | . as $all | .[$was:] | group_by(.id)[] | last | select(.decision | test("^(ASK|PARK)"))
    | "loop: A QUESTION FOR YOU, \(.id): \(.question)\n  -> \(.decision)\n  why: \(.why)\n  The run goes on with other work. Your answer, now or later, from another terminal in this repository; a yes begins with APPROVE:\n  \($l) decide --by person \(.id) \"<question>\" \"<answer>\" \"<why>\""' "$log" 2>/dev/null
  jq -n '[inputs] | length' "$log" > "$SHOWN" 2>/dev/null
}
left_behind() {  # however the run ends, unless it is killed: the board no longer says that nobody is there. Then checks that it deferred and that have not passed, and questions still open
  local out
  [ "$(cat "$DRIVER" 2>/dev/null)" = "$identity" ] || return 0
  [ "$began" = 0 ] || setl mode interactive >/dev/null
  rm -f "$DRIVER"
  [ "$began" = 1 ] || return 0
  out=$("$HERE/lbo.sh" deferred 2>/dev/null); case $out in ''|"nothing is deferred"*) ;; *) echo "loop: $out" ;; esac
  out=$("$HERE/lbo.sh" decisions open 2>/dev/null); case $out in ''|"no decisions"*) ;; *) echo "loop: $out" ;; esac
}

run_once() {   # always with `&`: that process becomes the session. With ( ) there would be one more, and a signal would reach only the outer one
  LBO_OWNER_PID=$(exec sh -c 'echo "$PPID"'); LBO_OWNER_NS=$(readlink /proc/self/ns/pid 2>/dev/null); export LBO_OWNER_PID LBO_OWNER_NS LBO_LOOP_SESSION=1; clock   # a sandbox may not let the session's commands find it
  # In a process group of its own: Ctrl-C and a terminal that closes reach only the driver, which then stops the session with all it
  # started. Otherwise the session could end first, and nobody would know what it left. Signals are as in a new terminal again.
  local own=(perl -e 'setpgrp(0, 0); $SIG{$_} = "DEFAULT" for qw(INT QUIT HUP TERM PIPE); exec { $ARGV[0] } @ARGV or exit 127')
  # shellcheck disable=SC2086  # the command and its arguments
  [ -n "${LBO_CMD:-}" ] && exec "${own[@]}" $LBO_CMD "$PROMPT"
  case $RUNTIME in
    claude)
      # `claude -p` stops what still runs in the background 10 minutes after its last turn, so a longer check never
      # finished. A session that hangs is stopped by `watch` below, at the same limit or when `stale` reports it.
      export CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS="${CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS:-$((TIMEOUT * 1000))}"
      exec "${own[@]}" claude -p "$PROMPT" --add-dir "$LBO_HOME" $CLAUDE_FLAGS "${CLAUDE_CLOSED[@]}" ;;
    codex) exec "${own[@]}" codex exec --add-dir "$LBO_HOME" --add-dir "$GIT_DIR_SHARED" $CODEX_FLAGS "${CODEX_CLOSED[@]}" "$PROMPT" ;;
  esac
}

descendants() {  # $@ = processes: they and everything they started, one per line
  ps -A -o pid= -o ppid= 2>/dev/null | awk -v roots="$*" '{ kids[$2] = kids[$2] " " $1 }
    END { n = split(roots, all, " "); for (i = 1; i <= n; i++) if (!seen[all[i]]++) { print all[i]; m = split(kids[all[i]], k, " "); for (j = 1; j <= m; j++) all[++n] = k[j] } }'
}
alive() { local p; for p in "$@"; do ! kill -0 "$p" 2>/dev/null || echo "$p"; done; }
stop_session() {  # with all it started: a tool's shell and its `lbo flow` would go on, and land work after the driver has gone
  local all left i
  [ -n "$1" ] && kill -0 "$1" 2>/dev/null || return 0
  all=$(descendants "$1"); left=${all:-$1}
  # shellcheck disable=SC2086  # lists of process numbers
  kill -TERM $left 2>/dev/null
  for i in 1 2 3 4 5 6; do   # their parents may be gone by now, so go by the list; look again for what they started meanwhile
    # shellcheck disable=SC2086
    left=$(alive $left); [ -n "$left" ] || return 0
    sleep 0.5
    # shellcheck disable=SC2086
    left=$(descendants $left)
  done
  # shellcheck disable=SC2086
  kill -KILL $left 2>/dev/null
}

watch() {  # $1 = session pid: stop it past the time limit, or when its task shows no activity
  local t=0 why sp=
  trap 'kill "$sp" 2>/dev/null; exit 0' TERM
  while kill -0 "$1" 2>/dev/null; do
    sleep "$POLL" & sp=$!; wait "$sp"; t=$((t + POLL)); ask
    if [ "$t" -ge "$TIMEOUT" ]; then why="time limit of ${TIMEOUT}s reached"
    else why=$("$HERE/lbo.sh" stale 2>/dev/null | grep '^STALE' | head -1); fi
    [ -n "$why" ] || continue
    kill -0 "$1" 2>/dev/null || return 0
    trap '' TERM HUP   # the session ends first, and run_turn then waits here until all it started has ended too
    echo "loop: stopping the session ($why)" >&2; stop_session "$1"; return 0
  done
}

run_turn() {  # always with `&`, like run_once; keeps the project lock while this session runs, even if the driver is killed
  local pid="" wd=""
  trap '' INT PIPE   # bash 5 would end this one before it has stopped the session; what `watch` prints may have no reader
  trap 'kill "$wd" 2>/dev/null; wait "$wd" 2>/dev/null' EXIT
  # One signal is enough: a second one, from the group and from the driver, would run this inside itself.
  trap 'trap "" TERM HUP; stop_session "$pid"; wait "$pid" 2>/dev/null; exit 143' TERM HUP
  run_once 8>&- 9>&- & pid=$!  # the CLI and any daemons it starts must not retain the driver locks
  watch "$pid" & wd=$!
  local rc=0; wait "$pid" || rc=$?
  exit "$rc"   # said, not left to the end of the function: bash 3.2 runs the EXIT trap only then
}

if [ "$(jq ".runtimes.$RUNTIME.accounts // [] | length" <<<"$CFG" 2>/dev/null)" -gt 0 ] 2>/dev/null; then   # removed in 0.8.1
  echo "loop: 'accounts' in $CFG_PATH is no longer used; this run uses the login and environment it was started with" >&2
fi
if [ "$AUTONOMY" = decide ]; then   # nothing may need the person: landing leaves a checkpoint, and the goals are written down
  case $(jq -r '.land // "manual"' "$S/backlog.json" 2>/dev/null) in ff|squash) ;; *)
    echo "loop: --unattended needs ff or squash landing, so each requirement leaves a checkpoint. Set it: lbo backlog project '{\"land\": \"squash\"}'" >&2; exit 2 ;; esac
  [ "$(jq '(.objectives // []) | length' "$S/map.json" 2>/dev/null || echo 0)" -gt 0 ] || {
    echo "loop: --unattended needs a project map with objectives, which the Decider decides against (lbo.sh map-seed, then add them)" >&2; exit 2; }
  echo "loop: unattended; decisions go to the Decider and are logged in $S/decisions.jsonl; review with lbo.sh report"
fi
claude_permissions() {
  # A headless session cannot approve a command, and rules match the path as typed. The orchestrator calls lbo.sh
  # through the skill link, agents through the path their briefs name: without a rule for both, each session stops
  # at its first call. Stop here instead of spending sessions on that.
  local R C p missing=()
  R=$(git rev-parse --show-toplevel 2>/dev/null || pwd); C=${CLAUDE_CONFIG_DIR:-$HOME/.claude}
  allowed() {  # $1 = script path: is there a Bash rule that matches it?
    local f p
    for f in "$C/settings.json" "$R/.claude/settings.json" "$R/.claude/settings.local.json"; do
      [ -f "$f" ] || continue
      while IFS= read -r p; do
        # shellcheck disable=SC2254  # a rule may hold wildcards
        case $1 in $p) return 0 ;; esac
      done < <(jq -r '(.permissions.allow // [])[] | if . == "Bash" then "*" else (capture("^Bash\\((?<p>.*)\\)$").p | sub("(:| )\\*$"; "")) end' "$f" 2>/dev/null)
    done
    return 1
  }
  for p in "$HERE/lbo.sh" "$C/skills/lbo/scripts/lbo.sh"; do
    [ -e "$p" ] && ! allowed "$p" && missing+=("$p")
  done
  if [ "${#missing[@]}" -gt 0 ]; then
    echo "loop: headless sessions cannot approve commands, and permission rules must allow both paths of the lbo script." >&2
    echo "  Add these to permissions.allow in $C/settings.json (or the repo's .claude/settings.local.json), then run again:" >&2
    printf '    "Bash(%s:*)"\n' "${missing[@]}" >&2
    echo "  Every check runs through lbo.sh exec and every commit through lbo.sh commit, so neither needs a rule of its own." >&2
    return 1
  fi
}
if ! is_relay && [ -z "${LBO_CMD:-}" ]; then
  auth=$(runtime_status "$RUNTIME")
  report_runtime_auth "$RUNTIME" "$auth"
  runtime_ready "$auth" "$AUTH_POLICY" || exit 2
  [ "$RUNTIME" != claude ] || claude_permissions || exit 2
fi
WORKS=""   # in a relay, the runtime that was named last in the log
# The lock file stays in place. The kernel releases the lock when the driver and its active turn both end.
# Acquiring it in a short-lived Perl process locks the descriptor shared with this shell.
exec 9>>"$S/logs/loop-driver.lock" || exit 2
if ! perl -MFcntl=:flock -e 'open my $lock, "<&=9" or die $!; exit(flock($lock, LOCK_EX | LOCK_NB) ? 0 : 1)'; then
  echo "loop: another lbo-loop already works on this project" >&2; exit 2
fi
DRIVER=$S/logs/loop-driver
started() { LC_ALL=C ps -o lstart= -p "$1" 2>/dev/null | xargs; }
previous=$(cat "$DRIVER" 2>/dev/null)
if [[ $previous =~ ^[1-9][0-9]*\| ]] && [ -n "${previous#*|}" ] && [ "$(started "${previous%%|*}")" = "${previous#*|}" ]; then
  echo "loop: another lbo-loop already works on this project (process ${previous%%|*})" >&2; exit 2
fi
identity="$$|$(started "$$")"
turn='' began=0
trap 'trap "" PIPE; if [ -n "$turn" ]; then kill -TERM "$turn" 2>/dev/null; wait "$turn" 2>/dev/null; fi; left_behind' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP   # the terminal was closed
# The reader of the output has gone (`lbo-loop | head`). Without this, bash runs the EXIT trap in the middle of that write, and can hang there.
# bash 3.2 also keeps the text it could not write, and gives it to the next $(...): the `echo` empties that into /dev/null.
trap 'exec >/dev/null; echo; exit 141' PIPE
recovered
if is_relay; then
  if [ "$(getb '[(.tasks[]? | select(.status == "IN_PROGRESS")), .steps[]?] | length')" != 0 ]; then
    echo "loop: another session still works on this project (lbo.sh status). End it first; if it is gone: lbo.sh finish <id> READY" >&2; exit 2
  fi
fi
echo "$identity" > "$DRIVER" || exit 2   # lbo.sh asks whether this process still runs
setl begin "$RUNTIME" "$AUTONOMY" || exit 2   # also clears a halt this wrapper set in an earlier run
began=1
"$HERE/lbo.sh" decisions open 2>/dev/null | grep -v '^no decisions' | sed '1s/^/loop: /'; jq -n '[inputs] | length' "$S/decisions.jsonl" > "$SHOWN" 2>/dev/null
fails=0 stale=0 i=0
while [ "$i" -lt "$MAX" ]; do
  is_relay || recovered
  case $(getb '.loop.status') in
    DONE|HALT) echo "loop: $(getb '.loop.status') $(getb '.loop.note')"; exit 0 ;;
    WAIT) is_relay || { on_wait; continue; } ;;
  esac
  if is_relay; then relay_turn || continue; fi
  i=$((i + 1)); before=$(progress) || exit 1
  run_turn & turn=$!
  wait "$turn"; rc=$?; turn=
  ask
  case $(getb '.loop.status') in
    DONE|HALT) echo "loop: $(getb '.loop.status') $(getb '.loop.note')"; exit 0 ;;
    WAIT) fails=0 stale=0; continue ;;
  esac
  if [ "$rc" -ne 0 ]; then fails=$((fails + 1)); else fails=0; keep failed claude ""; keep failed codex ""; fi
  after=$(progress) || exit 1
  if [ "$before" = "$after" ]; then stale=$((stale + 1)); else stale=0; fi
  if [ "$fails" -ge 3 ] && hand_over; then continue; fi
  if [ "$fails" -ge 3 ] || { [ "$fails" = 0 ] && [ "$stale" -ge 2 ]; }; then
    setl halt "wrapper halt: $fails failed runs, $stale runs with no progress" >/dev/null
    echo "loop: halted ($fails failed, $stale unchanged)" >&2; exit 1
  fi
  [ "$rc" -ne 0 ] && [ "$i" -lt "$MAX" ] && $SLEEP 60
done
echo "loop: reached $MAX iterations" >&2; exit 1
