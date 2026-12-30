#!/usr/bin/env bash
# Headless loop driver for lbo (loop-budgeted orchestration).
# Run from inside the target repo. Each iteration is a new process that reads
# the board in ~/.agent-orchestrator, does one iteration, and exits. This
# script waits for usage windows to reset and rotates across account profiles.
#
#   loop.sh [claude|codex] [max_iterations] [--unattended]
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
AUTONOMY=halt; ARGS=()
for a in "$@"; do if [ "$a" = --unattended ]; then AUTONOMY=decide; else ARGS+=("$a"); fi; done
set -- ${ARGS[@]+"${ARGS[@]}"}
export LBO_HOME=${LBO_HOME:-$HOME/.agent-orchestrator}
S=$("$HERE/lbo.sh" path) || exit 2
BOARD=$S/board.json
CFG=$LBO_HOME/config.json

RUNTIME=${1:-$(jq -r '.loop.runtime // "claude"' "$BOARD")}
MAX=${2:-40}
case $RUNTIME in
  claude) PROMPT=${LBO_PROMPT:-"/lbo resume mode=auto"} ;;
  codex)  PROMPT=${LBO_PROMPT:-"\$lbo resume mode=auto"} ;;
  *) echo "unknown runtime: $RUNTIME" >&2; exit 2 ;;
esac
CLAUDE_FLAGS=${LBO_CLAUDE_FLAGS:---model sonnet --effort medium --permission-mode acceptEdits}
CODEX_FLAGS=${LBO_CODEX_FLAGS:---sandbox workspace-write}
# Nobody watches a loop session, so nothing from outside may reach it: no web search or fetch, and no MCP
# connectors (mail, chat, docs), where text written by others could steer an agent. Code work needs none of them.
CLAUDE_CLOSED=(--strict-mcp-config --disallowedTools WebSearch WebFetch)
CODEX_CLOSED=(--web-search disabled)
# Nor may a loop session change the skill it runs on: its folder can sit inside a directory the settings allow.
# (Claude Code applies an Edit rule to its file tools and to the shell commands it recognises, links included.)
SKILL_REAL=$(cd "$HERE/.." && pwd -P)
[ "$SKILL_REAL" = "$(git rev-parse --show-toplevel 2>/dev/null)" ] || CLAUDE_CLOSED+=("Edit(/$SKILL_REAL/**)")
SLEEP=${LBO_SLEEP_CMD:-sleep}
TIMEOUT=${LBO_TIMEOUT_S:-$(( $(jq -r '.iteration_timeout_min // 90' "$CFG") * 60 ))}
POLL=${LBO_POLL_S:-60}
FRESH='{"window_start":null,"ledger_pct":0,"t3_calls":0,"resume_at":null}'

getb()  { jq -r "$1" "$BOARD"; }
setb()  { jq "$@" "$BOARD" > "$BOARD.tmp.$$" && mv "$BOARD.tmp.$$" "$BOARD"; }
sum()   { cksum < "$BOARD"; }
afile() { echo "$LBO_HOME/accounts/$RUNTIME-$1.json"; }
resume_of() { local v; v=$(jq -r '(.resume_at // 0) | floor' "$(afile "$1")" 2>/dev/null); echo "${v:-0}"; }

on_wait() {  # move to an account with an open window, or sleep until the earliest reset
  local now n cur i r best=0 f wait
  now=$(date +%s)
  n=$(jq "[.runtimes.$RUNTIME.accounts[]?] | length" "$CFG"); [ "$n" -lt 1 ] && n=1
  cur=$(getb '.loop.account // 0')
  if [ "$(resume_of "$cur")" -eq 0 ]; then   # the agent recorded no reset time: retry in 15 minutes
    f=$(afile "$cur"); [ -f "$f" ] || echo "$FRESH" > "$f"
    jq --argjson t $((now + 900)) '.resume_at = $t' "$f" > "$f.tmp.$$" && mv "$f.tmp.$$" "$f"
  fi
  for ((i = 0; i < n; i++)); do
    r=$(resume_of "$i")
    if [ "$r" -le "$now" ]; then
      [ "$r" -gt 0 ] && echo "$FRESH" > "$(afile "$i")"   # its window has reset
      setb --argjson i "$i" '.loop.account = $i | .loop.status = "RUN"'
      echo "loop: using $RUNTIME account $i"; return
    fi
    if [ "$best" -eq 0 ] || [ "$r" -lt "$best" ]; then best=$r; fi
  done
  wait=$((best - now + 60)); [ "$wait" -gt 18300 ] && wait=18300
  echo "loop: all accounts exhausted, waiting ${wait}s"; $SLEEP "$wait"
}

run_once() (   # subshell, so account environment does not leak between iterations
  a=$(jq -c ".runtimes.$RUNTIME.accounts[$(getb '.loop.account // 0')] // {}" "$CFG")
  dir=$(jq -r '.dir // empty' <<<"$a"); envf=$(jq -r '.env_file // empty' <<<"$a")
  budget=$(jq -r '.max_budget_usd // empty' <<<"$a")
  # shellcheck source=/dev/null  # an account's env file, named in config.json
  [ -n "$envf" ] && { set -a; . "$envf"; set +a; }
  if [ "$RUNTIME" = claude ]; then
    [ -n "$dir" ] && export CLAUDE_CONFIG_DIR="$dir"
    [ -n "${LBO_CMD:-}" ] && exec $LBO_CMD "$PROMPT"
    exec claude -p "$PROMPT" --add-dir "$LBO_HOME" $CLAUDE_FLAGS "${CLAUDE_CLOSED[@]}" ${budget:+--max-budget-usd "$budget"}
  else
    [ -n "$dir" ] && export CODEX_HOME="$dir"
    [ -n "${LBO_CMD:-}" ] && exec $LBO_CMD "$PROMPT"
    exec codex exec --add-dir "$LBO_HOME" $CODEX_FLAGS "${CODEX_CLOSED[@]}" "$PROMPT"
  fi
)

watch() {  # $1 = session pid: stop it past the time limit, or when its task shows no activity
  local t=0 why sp=
  trap 'kill "$sp" 2>/dev/null; exit 0' TERM
  while kill -0 "$1" 2>/dev/null; do
    sleep "$POLL" & sp=$!; wait "$sp"; t=$((t + POLL))
    if [ "$t" -ge "$TIMEOUT" ]; then why="time limit of ${TIMEOUT}s reached"
    else why=$("$HERE/lbo.sh" stale 2>/dev/null | grep '^STALE' | head -1); fi
    [ -n "$why" ] || continue
    kill -0 "$1" 2>/dev/null || return 0
    echo "loop: stopping the session ($why)" >&2; pkill -TERM -P "$1" 2>/dev/null; kill -TERM "$1" 2>/dev/null; return 0
  done
}

if [ "$AUTONOMY" = decide ]; then   # nothing may need the person: landing leaves a checkpoint, and the goals are written down
  case $(jq -r '.land // "manual"' "$S/backlog.json" 2>/dev/null) in ff|squash) ;; *)
    echo "loop: --unattended needs ff or squash landing, so each requirement leaves a checkpoint. Set \"land\" at the top of $S/backlog.json" >&2; exit 2 ;; esac
  [ "$(jq '(.objectives // []) | length' "$S/map.json" 2>/dev/null || echo 0)" -gt 0 ] || {
    echo "loop: --unattended needs a project map with objectives, which the Decider decides against (lbo.sh map-seed, then add them)" >&2; exit 2; }
  echo "loop: unattended; decisions go to the Decider and are logged in $S/decisions.jsonl; review with lbo.sh report"
fi
if [ "$RUNTIME" = claude ] && [ -z "${LBO_CMD:-}" ]; then
  # A headless session cannot approve a command, and rules match the path as typed. The orchestrator calls lbo.sh
  # through the skill link, agents through the path their briefs name: without a rule for both, each session stops
  # at its first call. Stop here instead of spending sessions on that.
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
  missing=()
  for p in "$HERE/lbo.sh" "$C/skills/lbo/scripts/lbo.sh"; do
    [ -e "$p" ] && ! allowed "$p" && missing+=("$p")
  done
  if [ "${#missing[@]}" -gt 0 ]; then
    echo "loop: headless sessions cannot approve commands, and permission rules must allow both paths of the lbo script." >&2
    echo "  Add these to permissions.allow in $C/settings.json (or the repo's .claude/settings.local.json), then run again:" >&2
    printf '    "Bash(%s:*)"\n' "${missing[@]}" >&2
    echo "  Every check runs through lbo.sh exec and every commit through lbo.sh commit, so neither needs a rule of its own." >&2
    exit 2
  fi
fi
setb --arg r "$RUNTIME" --arg a "$AUTONOMY" '.loop.runtime = $r | .loop.mode = "auto" | .loop.autonomy = $a'
# A halt this wrapper set (failed or unchanged runs) belongs to that run; starting the wrapper again clears it.
if [ "$(getb '.loop.status')" = HALT ] && getb '.loop.note' | grep -q '^wrapper halt'; then
  echo "loop: clearing the previous run's $(getb '.loop.note')"; setb '.loop.status = "RUN" | .loop.note = ""'
fi
fails=0 stale=0 i=0
while [ "$i" -lt "$MAX" ]; do
  case $(getb '.loop.status') in
    DONE|HALT) echo "loop: $(getb '.loop.status') $(getb '.loop.note')"; exit 0 ;;
    WAIT) on_wait; continue ;;
  esac
  i=$((i + 1)); before=$(sum)
  run_once & pid=$!
  watch "$pid" & wd=$!
  wait "$pid"; rc=$?
  kill "$wd" 2>/dev/null; wait "$wd" 2>/dev/null
  if [ "$rc" -ne 0 ]; then fails=$((fails + 1)); else fails=0; fi
  if [ "$before" = "$(sum)" ]; then stale=$((stale + 1)); else stale=0; fi
  if [ "$fails" -ge 3 ] || [ "$stale" -ge 3 ]; then
    setb --arg n "wrapper halt: $fails failed runs, $stale runs with no board change" \
      '.loop.status = "HALT" | .loop.note = $n'
    echo "loop: halted ($fails failed, $stale unchanged)" >&2; exit 1
  fi
  [ "$rc" -ne 0 ] && $SLEEP 60
done
echo "loop: reached $MAX iterations" >&2; exit 1
