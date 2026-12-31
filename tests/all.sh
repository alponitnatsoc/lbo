#!/usr/bin/env bash
# Every check that a release needs on this machine. The pre-push hook and packaging/release.sh call it.
#   tests/all.sh            run them, unless they all passed here before on exactly this content
#   tests/all.sh --again    run them whatever passed before
#   tests/all.sh --passed [<commit>]    only say (exit 0 or 1) whether they passed on the content of that commit; default: HEAD
#   tests/all.sh --unchanged <commit>   only say whether this checkout has exactly the content of that commit
# A full pass is written down in the git folder of this clone, never in a commit. It counts only for the same git tree (every file
# with its content and mode), the same system and tools, in a checkout with nothing changed, for 7 days. In every other case the
# checks run. A run that fails, or is cut off, also takes back a pass on the same content, from before it or from meanwhile.
set -u
export LC_ALL=C
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) ONLY LBO_CORE SEEDS   # they would run less than everything, or test something else
cd "$(dirname "$0")/.." || exit 1
PATH=$PATH:$HOME/.cargo/bin
x=$(git --exec-path); PATH=${PATH#"$x:"}   # git puts its own folder first for a hook; the tools are the same ones there and in a terminal
m=core/Cargo.toml; again=0; ask=0; c=HEAD
case ${1:-} in '') ;; --again) again=1 ;; --passed) ask=1; c=${2:-HEAD} ;; --unchanged) ask=2; c=${2:-} ;; *) echo "usage: tests/all.sh [--again | --passed [<commit>] | --unchanged <commit>]" >&2; exit 2 ;; esac

record() { local d; d=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null) && [ -n "$d" ] && echo "$d/lbo-checks-passed"; }
tools() {   # the system and what the tests use from it, as one number; it changes with an update of any of them
  { uname -srm; for x in git jq cargo rustc bash; do command -v "$x"; "$x" --version 2>&1 | head -1; done
    for x in gstat shellcheck graphify; do { command -v "$x" && "$x" --version 2>&1; } || echo "no $x"; done; } | cksum | tr ' ' -
}
unchanged() {   # nothing differs from HEAD, git was not told to overlook a file, and where the tests look it ignores only what builds leave
  local out; out=$(git status --porcelain --untracked-files=all 2>/dev/null) && [ -z "$out" ] || return 1
  out=$(git ls-files -v) || return 1; ! grep -q '^[a-zS]' <<<"$out" || return 1
  out=$(git ls-files --others --ignored --exclude-standard --directory -- core docs packaging references scripts templates tests tools) || return 1
  ! grep -vE '^core/(target|download)/|(^|/)\.DS_Store$|^$' <<<"$out" > /dev/null
}
has_content() { local tree; tree=$(git rev-parse -q --verify "$1^{tree}") && [ -n "$tree" ] && unchanged && [ "$(git rev-parse 'HEAD^{tree}')" = "$tree" ]; }   # $1 = commit
passed() {   # $1 = commit
  local tree f at now; has_content "$1" && f=$(record) && [ -f "$f" ] || return 1; tree=$(git rev-parse "$1^{tree}")
  now=$(date +%s); at=$(awk -v t="$tree" -v s="$sys" '$1 == t && $2 == s { at = $3 } END { print at }' "$f")
  case $at in ''|*[!0-9]*) return 1 ;; esac
  [ "$at" -le "$now" ] && [ $((now - at)) -lt 604800 ]
}

if [ "$ask" = 2 ]; then has_content "$c"; exit; fi
sys=$(tools)
if [ "$ask" = 1 ]; then passed "$c"; exit; fi
if [ "$again" = 0 ] && passed HEAD; then echo "all: every check has passed here on exactly this content ($(git rev-parse --short 'HEAD^{tree}')); tests/all.sh --again repeats them"; exit 0; fi

at_end() { [ "$1" = 0 ] || [ -z "$before" ] || write_down; rm -rf "$T"; }
before=""; T=$(mktemp -d); trap 'at_end $?' EXIT; trap 'kill $(jobs -p) 2>/dev/null; exit 143' INT TERM HUP
! unchanged || before=$(git rev-parse 'HEAD^{tree}'); all=$(date +%s); pids=""
write_down() {   # the record without this content; with $1 = passed, and with a new line for it
  local f; f=$(record) || return 1
  { awk -v t="$before" -v s="$sys" '!($1 == t && $2 == s)' "$f" 2>/dev/null | tail -50; [ "${1:-}" != passed ] || echo "$before $sys $(date +%s)"; } > "$f.$$" && mv "$f.$$" "$f"
}
[ -z "$before" ] || write_down
one() {   # $1 = name, then a command: run it with its output in a file
  local n=$1 s; shift; s=$(date +%s)
  if "$@" > "$T/$n.log" 2>&1 < /dev/null; then echo "ok   $n ($(($(date +%s) - s))s)"
  else echo "FAIL $n: $*"; { grep '^FAIL\|^DIFFERENT\|^error' "$T/$n.log"; tail -25 "$T/$n.log"; } | head -60 | sed 's/^/  | /'; return 1; fi
}
at_once() { one "$@" & pids="$pids $!"; }

# One after another: cargo writes the program that the tests use.
one build cargo build --release --locked --manifest-path $m || exit 1
one clippy cargo clippy --release --locked --manifest-path $m -- -D warnings || exit 1
one cargo-test cargo test --release --locked --manifest-path $m || exit 1
one build-again cargo build --release --locked --manifest-path $m || exit 1
if command -v shellcheck > /dev/null; then at_once shellcheck shellcheck -S warning scripts/*.sh tools/*.sh tests/*.sh packaging/*.sh packaging/homebrew/bump.sh .githooks/pre-push; else echo "skip shellcheck: it is not installed"; fi
at_once core-shell tests/core.sh --shell; at_once core tests/core.sh; at_once writers tests/writers.sh; at_once smoke tests/smoke.sh
rc=0; for p in $pids; do wait "$p" || rc=1; done; [ "$rc" = 0 ] || exit 1
one state tests/state.sh || exit 1   # alone: it uses every processor itself
echo "all: every check passed in $(($(date +%s) - all))s"

if [ -n "$before" ] && unchanged && [ "$(git rev-parse 'HEAD^{tree}')" = "$before" ]; then write_down passed
else echo "all: not written down as passed, because this checkout has changes that are in no commit"; fi
