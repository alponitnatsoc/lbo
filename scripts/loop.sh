#!/usr/bin/env bash
# Headless loop driver for lbo (loop-budgeted orchestration).
# Run from inside the target repo. Each iteration is a new process that reads
# the board in ~/.agent-orchestrator, does one iteration, and exits. This
# script waits for usage windows to reset.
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

RUNTIME=${1:-$("$HERE/lbo.sh" loop runtime)} || exit 2
MAX=${2:-40}
case $RUNTIME in   # how each runtime is started is known here and in run_once, nowhere else
  claude) PROMPT=${LBO_PROMPT:-"/lbo resume mode=auto"} ;;
  codex)  PROMPT=${LBO_PROMPT:-"\$lbo resume mode=auto"} ;;
  *) echo "loop: no way to start sessions of runtime '$RUNTIME'" >&2; exit 2 ;;
esac
CLAUDE_FLAGS=${LBO_CLAUDE_FLAGS:---model sonnet --effort medium --permission-mode acceptEdits}
CODEX_FLAGS=${LBO_CODEX_FLAGS:---sandbox workspace-write}
# Nobody watches a loop session, so nothing from outside may reach it: no web search or fetch, and no MCP
# connectors (mail, chat, docs), where text written by others could steer an agent. Code work needs none of them.
CLAUDE_CLOSED=(--strict-mcp-config --disallowedTools WebSearch WebFetch)
CODEX_CLOSED=(--web-search disabled)
# Codex's sandbox keeps .git read-only, so a session could make no worktree and no commit. --add-dir adds to the
# writable folders of the person's own config; setting writable_roots would replace them.
GIT_DIR_SHARED=$(git rev-parse --path-format=absolute --git-common-dir) || exit 2
# Nor may a loop session change the skill it runs on: its folder can sit inside a directory the settings allow.
# (Claude Code applies an Edit rule to its file tools and to the shell commands it recognises, links included.)
SKILL_REAL=$(cd "$HERE/.." && pwd -P)
[ "$SKILL_REAL" = "$(git rev-parse --show-toplevel 2>/dev/null)" ] || CLAUDE_CLOSED+=("Edit(/$SKILL_REAL/**)")
SLEEP=${LBO_SLEEP_CMD:-sleep}
TIMEOUT=${LBO_TIMEOUT_S:-$(( $(jq -r '.iteration_timeout_min // 90' "$CFG") * 60 ))}
POLL=${LBO_POLL_S:-60}

getb()  { jq -r "$1" "$BOARD"; }
setl()  { "$HERE/lbo.sh" loop "$@"; }   # every change to the board or the ledger goes through lbo.sh, under its lock
sum()   { cksum < "$BOARD"; }

on_wait() {  # sleep until the usage window resets, then go on; another loop on this account may have woken first
  local answer rc=0
  answer=$(setl wake) || rc=$?
  case $rc in
    0) ;;
    75) echo "loop: another lbo command is still writing the state; trying again"; return ;;
    *) exit 1 ;;
  esac
  case $answer in
    "wait "*) echo "loop: usage window used up, waiting ${answer#wait }s"; $SLEEP "${answer#wait }" ;;
    *) echo "loop: ${answer#run }" ;;
  esac
}

run_once() (   # subshell, so exec replaces it and not the loop
  [ -n "${LBO_CMD:-}" ] && exec $LBO_CMD "$PROMPT"
  case $RUNTIME in
    claude)
      # `claude -p` stops what still runs in the background 10 minutes after its last turn, so a longer check never
      # finished. A session that hangs is stopped by `watch` below, at the same limit or when `stale` reports it.
      export CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS="${CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS:-$((TIMEOUT * 1000))}"
      exec claude -p "$PROMPT" --add-dir "$LBO_HOME" $CLAUDE_FLAGS "${CLAUDE_CLOSED[@]}" ;;
    codex) exec codex exec --add-dir "$LBO_HOME" --add-dir "$GIT_DIR_SHARED" $CODEX_FLAGS "${CODEX_CLOSED[@]}" "$PROMPT" ;;
  esac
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

if [ "$(jq ".runtimes.$RUNTIME.accounts // [] | length" "$CFG" 2>/dev/null)" -gt 0 ] 2>/dev/null; then   # removed in 0.8.1
  echo "loop: 'accounts' in $CFG is no longer used; this run uses the login and environment it was started with" >&2
fi
if [ "$AUTONOMY" = decide ]; then   # nothing may need the person: landing leaves a checkpoint, and the goals are written down
  case $(jq -r '.land // "manual"' "$S/backlog.json" 2>/dev/null) in ff|squash) ;; *)
    echo "loop: --unattended needs ff or squash landing, so each requirement leaves a checkpoint. Set it: lbo backlog project '{\"land\": \"squash\"}'" >&2; exit 2 ;; esac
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
setl begin "$RUNTIME" "$AUTONOMY" || exit 2   # also clears a halt this wrapper set in an earlier run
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
    setl halt "wrapper halt: $fails failed runs, $stale runs with no board change" >/dev/null
    echo "loop: halted ($fails failed, $stale unchanged)" >&2; exit 1
  fi
  [ "$rc" -ne 0 ] && $SLEEP 60
done
echo "loop: reached $MAX iterations" >&2; exit 1
