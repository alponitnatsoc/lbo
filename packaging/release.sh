#!/usr/bin/env bash
# Publish a version that is merged to main, from the checks on this Mac to Homebrew. One command, one approval.
#   packaging/release.sh <version> [--check]     --check: only say whether it could start; changes nothing
# It stops at the first failure. Run it again to go on: steps that are done are skipped, and nothing published is replaced.
# Run it on a Mac, in a clean checkout of main (or of the tag, to finish a release after main has moved on).
set -euo pipefail
export LC_ALL=C HOMEBREW_NO_AUTO_UPDATE=1
cd "$(dirname "$0")/.."
repo=alponitnatsoc/lbo; tap=alponitnatsoc/homebrew-tap; tapname=alponitnatsoc/tap
u="usage: packaging/release.sh <version> [--check]"
v=${1:?$u}; v=${v#v}; only_check=${2:-}; case $only_check in ''|--check) ;; *) echo "$u" >&2; exit 1 ;; esac
wait_s=${RELEASE_WAIT_S:-20}; tries=${RELEASE_TRIES:-90}     # 30 minutes for each wait on GitHub
step() { echo "== $*"; }
die() { echo "release: $*" >&2; exit 1; }

same_content() {   # the head of the pull request that $1 merged, when its checks looked at exactly the content of $1; else nothing
  local first second more
  read -r _ first second more <<<"$(git rev-list --parents -n 1 "$1")"
  [ -n "$second" ] && [ -z "$more" ] && [ "$(git rev-parse "$1^{tree}")" = "$(git rev-parse "$second^{tree}")" ] || return 0
  # GitHub tests a pull request merged with main. When all of main was in it already, that is its own content.
  git merge-base --is-ancestor "$first" "$second" 2>/dev/null || return 0
  # In a pull request that changes only texts, ci.yml leaves the slow tests out. Then the run on main counts, which has them all.
  if tests/text-only.sh "$first" "$second" >/dev/null 2>&1; then return 0; fi
  echo "$second"
}
runs_on() { gh api "repos/$1/commits/$2/check-runs?per_page=100" --jq '.check_runs[] | "\(.name)=\(.conclusion // "running")"'; }
all_green() {   # $1 repo, $2 pull request head, $3 its merge, then names: has each passed on $2, and has none failed on $3?
  local on there name x; on=$(runs_on "$1" "$2") && there=$(runs_on "$1" "$3") || return 1; shift 3
  for name in "$@"; do
    grep -qxF "$name=success" <<<"$on" || return 1
    while IFS= read -r x; do case $x in "$name=success") ;; "$name="*) return 1 ;; esac; done <<<"$on"
    while IFS= read -r x; do case $x in "$name=success"|"$name=running") ;; "$name="*) return 1 ;; esac; done <<<"$there"   # the wait says which
  done
}
wait_checks() {   # $1 repo, $2 commit, then the names of the checks that must be green there
  local r=$1 c=$2 i=0 all name state; shift 2
  while :; do
    all=$(runs_on "$r" "$c") || all=""
    state="ok"
    for name in "$@"; do
      if grep -qxF "$name=success" <<<"$all"; then continue; fi
      if [ -n "$(grep -F "$name=" <<<"$all" | grep -vxF "$name=running")" ]; then die "check '$name' is not green on $r $c"; fi
      state="wait"
    done
    [ "$state" = wait ] || return 0
    i=$((i + 1)); [ "$i" -lt "$tries" ] || die "the checks of $r $c did not finish; run this again later"
    sleep "$wait_s"
  done
}

# ---- can it start? ---------------------------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || die "run it on a Mac: the macOS files are built and tested here"
for c in gh cargo brew jq perl; do command -v "$c" >/dev/null || die "$c is not installed"; done
[ "$(sed -n 's/^  version: "\(.*\)"/\1/p' SKILL.md)" = "$v" ] || die "SKILL.md does not say version $v"
grep -q "^## \[$v\]" CHANGELOG.md || die "CHANGELOG.md has no entry for $v"
[ -z "$(git status --porcelain)" ] || die "this checkout has uncommitted changes"
git fetch -q origin main || die "cannot reach GitHub"
head=$(git rev-parse HEAD)
tagged=$(git ls-remote origin "refs/tags/v$v" "refs/tags/v$v^{}" | tail -1 | cut -f1)
if [ -n "$tagged" ]; then
  [ "$tagged" = "$head" ] || die "v$v is already tagged on another commit; to finish it: git fetch --tags && git switch --detach v$v"
else
  [ "$head" = "$(git rev-parse origin/main)" ] || die "this is not the newest main; merge first, then: git switch --detach origin/main"
fi
step "v$v can be released from $head$([ -z "$tagged" ] || echo ' (already tagged)')"
[ -z "$only_check" ] || exit 0

T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
# ---- checks and tag --------------------------------------------------------------------------------
if [ -z "$tagged" ]; then
  step "checks on this Mac"   # first, because GitHub works on its own meanwhile
  tests/all.sh > "$T/checks.log" 2>&1 || { tail -60 "$T/checks.log" >&2; die "a check failed; nothing was published"; }
  tail -1 "$T/checks.log"
  tests/all.sh --passed "$head" || die "the checks did not run on exactly this content: this checkout changed meanwhile, or has a change that git was told to overlook; nothing was published"
  step "checks on GitHub (Linux)"
  linux=("Smoke test" "ShellCheck" "Rust program" "Release consistency"); pr=$(same_content "$head")
  if [ -n "$pr" ] && all_green "$repo" "$pr" "$head" "${linux[@]}"; then echo "green on $pr, the merged pull request, which has exactly the same content"
  else wait_checks "$repo" "$head" "${linux[@]}"; fi
  tests/all.sh --unchanged "$head" || die "this checkout no longer has exactly the checked content; nothing was published"
  step "tag v$v"
  git tag "v$v" "$head" 2>/dev/null || [ "$(git rev-parse "v$v^{commit}")" = "$head" ] || die "a local tag v$v is on another commit"
  git push -q origin "refs/tags/v$v"
fi
# ---- files of the release --------------------------------------------------------------------------
step "macOS files"
i=0; until gh release view "v$v" --repo "$repo" >/dev/null 2>&1; do   # the Release workflow creates it
  i=$((i + 1)); [ "$i" -lt "$tries" ] || die "GitHub has not created the release v$v; see its Release workflow"; sleep "$wait_s"; done
as_tagged() { tests/all.sh --unchanged "$head" || die "this checkout does not have exactly the content of v$v, and the macOS files must be built from that. Check it out, with no changes, and run this again"; }
as_tagged; packaging/build-core.sh "$T/dist" > "$T/build.log" 2>&1 || { tail -20 "$T/build.log" >&2; die "the macOS build failed"; }; as_tagged
packaging/release-files.sh test "$T/dist"
packaging/release-files.sh upload "$v" "$T/dist"
step "all 8 files"
i=0; until packaging/release-files.sh check "$v" 2> "$T/check.log"; do   # the Linux files can still be on their way
  if grep -q 'does not match' "$T/check.log"; then die "$(cat "$T/check.log")"; fi
  i=$((i + 1)); [ "$i" -lt "$tries" ] || die "$(cat "$T/check.log")"; sleep "$wait_s"; done
# ---- Homebrew --------------------------------------------------------------------------------------
step "Homebrew formula"
gh repo clone "$tap" "$T/tap" -- -q
b=lbo-$v; bump=$PWD/packaging/homebrew/bump.sh
"$bump" "$v" "$T/tap" > /dev/null
if [ -z "$(git -C "$T/tap" status --porcelain)" ]; then step "Homebrew already has $v. Done"; exit 0; fi
git -C "$T/tap" checkout -q -- .
if git -C "$T/tap" rev-parse -q --verify "origin/$b" >/dev/null; then git -C "$T/tap" switch -q "$b"; else git -C "$T/tap" switch -q -c "$b"; fi
"$bump" "$v" "$T/tap" > /dev/null
git -C "$T/tap" add Formula/lbo.rb
git -C "$T/tap" diff --cached --quiet || git -C "$T/tap" commit -q -m "lbo $v"

step "install and test the formula on this Mac"
here=$(brew --repository "$tapname"); [ -d "$here" ] || { brew tap "$tapname"; here=$(brew --repository "$tapname"); }
[ -z "$(git -C "$here" status --porcelain)" ] || die "Homebrew's copy of the tap has changes: $here"
trap 'git -C "$here" checkout -q -- Formula/lbo.rb; rm -rf "$T"' EXIT    # whatever happens, leave that copy as it was
cp "$T/tap/Formula/lbo.rb" "$here/Formula/lbo.rb"
{ brew style "$tapname/lbo" && if brew list --versions lbo >/dev/null; then brew reinstall "$tapname/lbo"; else brew install "$tapname/lbo"; fi &&
  brew test "$tapname/lbo"; } > "$T/brew.log" 2>&1 || { tail -20 "$T/brew.log" >&2; die "the formula failed on this Mac; brew still serves the previous version"; }

step "pull request in the tap"
git -C "$T/tap" push -q -u origin "$b"
c=$(git -C "$T/tap" rev-parse HEAD)
[ -n "$(gh pr list --repo "$tap" --head "$b" --state open --json number --jq '.[].number')" ] ||
  gh pr create --repo "$tap" --base main --head "$b" --title "lbo $v" --body "Formula for lbo $v, installed and tested on a Mac by packaging/release.sh."
wait_checks "$tap" "$c" "Style, audit, install, test"
gh pr merge "$b" --repo "$tap" --merge --match-head-commit "$c"
step "lbo $v is released; users get it with: brew upgrade lbo"
