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

checks() {   # the required macOS check; the build comes first, because the smoke test needs the program too
  cargo build --release --locked --manifest-path core/Cargo.toml &&
  tests/smoke.sh && tests/core.sh --shell &&
  cargo test --release --locked --manifest-path core/Cargo.toml &&
  cargo clippy --release --locked --manifest-path core/Cargo.toml -- -D warnings && tests/core.sh &&
  tests/writers.sh < /dev/null && tests/state.sh < /dev/null
}
wait_checks() {   # $1 repo, $2 commit, then the names of the checks that must be green there
  local r=$1 c=$2 i=0 all name state; shift 2
  while :; do
    all=$(gh api "repos/$r/commits/$c/check-runs?per_page=100" --jq '.check_runs[] | "\(.name)=\(.conclusion // "running")"') || all=""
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
for c in gh cargo brew jq; do command -v "$c" >/dev/null || die "$c is not installed"; done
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
  step "checks on GitHub (Linux)"
  wait_checks "$repo" "$head" "Smoke test" "ShellCheck" "Rust program" "Release consistency"
  step "checks on this Mac"
  checks > "$T/checks.log" 2>&1 || { tail -20 "$T/checks.log" >&2; die "a check failed; nothing was published"; }
  [ -z "$(git status --porcelain)" ] || die "the checks changed files in this checkout"
  step "tag v$v"
  git tag "v$v" "$head" 2>/dev/null || [ "$(git rev-parse "v$v^{commit}")" = "$head" ] || die "a local tag v$v is on another commit"
  git push -q origin "refs/tags/v$v"
fi
# ---- files of the release --------------------------------------------------------------------------
step "macOS files"
i=0; until gh release view "v$v" --repo "$repo" >/dev/null 2>&1; do   # the Release workflow creates it
  i=$((i + 1)); [ "$i" -lt "$tries" ] || die "GitHub has not created the release v$v; see its Release workflow"; sleep "$wait_s"; done
packaging/build-core.sh "$T/dist" > "$T/build.log" 2>&1 || { tail -20 "$T/build.log" >&2; die "the macOS build failed"; }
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
