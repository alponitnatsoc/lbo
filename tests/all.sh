#!/usr/bin/env bash
# Every check that a release needs on this machine. Run by contributors and packaging/release.sh.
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
tools() {   # system, tool versions and optional executables
  local x path
  { uname -srm; for x in git jq cargo rustc bash perl; do command -v "$x"; "$x" --version 2>&1 | head -1; done
    for x in gstat shellcheck graphify; do
      if path=$(command -v "$x"); then printf '%s\n' "$path"; cksum < "$path"; "$x" --version 2>&1 || true
      else echo "no $x"; fi
    done; } | cksum | tr ' ' -
}
unchanged() {   # nothing differs from HEAD, git was not told to overlook a file, and where the tests look it ignores only what builds leave
  local out; out=$(git status --porcelain --untracked-files=all 2>/dev/null) && [ -z "$out" ] || return 1
  out=$(git ls-files -v) || return 1; ! grep -q '^[a-zS]' <<<"$out" || return 1
  out=$(git ls-files --others --ignored --exclude-standard --directory) || return 1
  ! grep -vE '^core/(target|download)/|^dist/|(^|/)\.DS_Store$|^$' <<<"$out" > /dev/null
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

write_down() {   # replace only this tree and toolchain record, under a lock shared by worktrees
  local f; f=$(record) || return 1
  perl -MFcntl=:flock -e '
    my ($file, $tree, $tools, $result) = @ARGV;
    open my $lock, ">>", "$file.lock" or die "$file.lock: $!";
    flock $lock, LOCK_EX or die "$file.lock: $!";
    my @keep;
    if (-e $file) {
      open my $in, "<", $file or die "$file: $!";
      @keep = grep { !/^\Q$tree $tools \E/ } <$in>;
    }
    shift @keep while @keep > 50;
    push @keep, "$tree $tools " . time . "\n" if $result eq "passed";
    open my $out, ">", "$file.$$" or die "$file.$$: $!";
    print {$out} @keep or die "$file.$$: $!";
    close $out or die "$file.$$: $!";
    rename "$file.$$", $file or die "$file: $!";
  ' "$f" "$before" "$sys" "${1:-}"
}
at_end() {
  [ "$1" = 0 ] || [ -z "$before" ] || write_down
  rm -rf "$T"
}
command -v perl >/dev/null || { echo "all: Perl is needed for the test runner" >&2; exit 1; }
before=""; T=$(mktemp -d) || exit 1
trap 'at_end $?' EXIT
interrupt() {
  local running
  running=$(jobs -p)
  # shellcheck disable=SC2086
  [ -z "$running" ] || kill $running 2>/dev/null
  exit 143
}
trap interrupt INT TERM HUP
! unchanged || before=$(git rev-parse 'HEAD^{tree}'); all=$(date +%s); pids=""
[ -z "$before" ] || write_down || exit 1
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
if command -v shellcheck > /dev/null; then at_once shellcheck shellcheck -S warning scripts/*.sh tools/*.sh tests/*.sh packaging/*.sh packaging/homebrew/bump.sh .githooks/pre-push; else echo "skip shellcheck: it is not installed"; fi
at_once core tests/core.sh; at_once writers tests/writers.sh; at_once smoke tests/smoke.sh
at_once controller tests/controller.sh; at_once driver tests/driver.sh
at_once onboarding tests/onboarding.sh; at_once runtime tests/runtime.sh
at_once config-upgrade tests/config-upgrade.sh; at_once terminal tests/terminal.sh
rc=0; for p in $pids; do wait "$p" || rc=1; done
if [ -f tests/overnight.sh ]; then one overnight tests/overnight.sh || rc=1; else echo "skip overnight: this checkout does not have tests/overnight.sh"; fi
one state tests/state.sh || rc=1   # run alone to avoid contending with the other checks
[ "$rc" = 0 ] || exit 1

if [ -n "$before" ] && unchanged && [ "$(git rev-parse 'HEAD^{tree}')" = "$before" ] && [ "$(tools)" = "$sys" ]; then
  write_down passed || exit 1
else
  [ -z "$before" ] || write_down || exit 1
  echo "all: not written down as passed, because the checkout or tools changed"
fi
echo "all: every check passed in $(($(date +%s) - all))s"
