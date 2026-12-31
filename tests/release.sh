#!/usr/bin/env bash
# Test of packaging/release.sh with local stand-ins for GitHub, cargo and Homebrew: nothing real is published.
# Each failure must stop the release before the next thing is published, and a new run must finish it.
set -euo pipefail
cd "$(dirname "$0")/.."; top=$PWD
unset "${!GIT_@}"
T=$(mktemp -d); T=$(cd "$T" && pwd -P); trap 'rm -rf "$T"' EXIT
fail() { echo "FAIL release: $1" >&2; cat "$T/out" >&2; exit 1; }
export GIT_CONFIG_GLOBAL=$T/gitconfig GIT_CONFIG_NOSYSTEM=1 LOG=$T/log FAKE=$T RELEASE_WAIT_S=0 RELEASE_TRIES=3
git config --global user.name t; git config --global user.email t@example.com; git config --global init.defaultBranch main
mkdir -p "$T/bin" "$T/r/packaging/homebrew" "$T/r/tests"; : > "$LOG"; : > "$T/out"

cat > "$T/bin/gh" <<'GH'
#!/usr/bin/env bash
echo "gh $1 $2" >> "$LOG"
case "$1 $2" in
  "api "*) for n in "Smoke test" ShellCheck "Rust program" "Release consistency" "Style, audit, install, test"; do echo "$n=${CHECKS:-success}"; done ;;
  "repo clone") git clone -q "$FAKE/tap.git" "$4" ;;
  "pr merge") git -C "$FAKE/tap.git" update-ref refs/heads/main "refs/heads/$3" ;;
esac
GH
cat > "$T/bin/brew" <<'BREW'
#!/usr/bin/env bash
echo "brew $1" >> "$LOG"
case $1 in --repository) echo "$FAKE/brewtap" ;; test) [ -z "${BREW_FAIL:-}" ] ;; esac
BREW
printf '#!/bin/sh\necho Darwin\n' > "$T/bin/uname"
printf '#!/bin/sh\necho "check cargo $1" >> "$LOG"; [ "${CARGO_FAIL:-}" != "$1" ]\n' > "$T/bin/cargo"
printf '#!/bin/sh\nn=$(basename "$0" .sh); echo "check $n${1:+ $1}" >> "$LOG"; [ "${TEST_FAIL:-}" != "$n" ]\n' |
  tee "$T/r/tests/smoke.sh" "$T/r/tests/core.sh" "$T/r/tests/writers.sh" > "$T/r/tests/state.sh"
printf '#!/bin/sh\n' > "$T/r/packaging/build-core.sh"
printf '#!/bin/sh\necho "files $1" >> "$LOG"\n' > "$T/r/packaging/release-files.sh"
printf '#!/bin/sh\necho "version $1" > "$2/Formula/lbo.rb"\n' > "$T/r/packaging/homebrew/bump.sh"
cp "$top/packaging/release.sh" "$T/r/packaging/"
chmod +x "$T"/bin/* "$T"/r/tests/* "$T"/r/packaging/*.sh "$T"/r/packaging/homebrew/*
printf 'metadata:\n  version: "1.2.3"\n' > "$T/r/SKILL.md"; printf '## [1.2.3] - today\n' > "$T/r/CHANGELOG.md"
publish() { git init -q --bare "$T/$2.git"; (cd "$T/$1" && git init -q && git add . && git commit -qm init && git remote add origin "$T/$2.git" && git push -q origin main); }
publish r lbo; mkdir -p "$T/t/Formula"; echo "version 1.2.2" > "$T/t/Formula/lbo.rb"; publish t tap; git clone -q "$T/tap.git" "$T/brewtap"
cd "$T/r"
run() { : > "$LOG"; PATH="$T/bin:$PATH" packaging/release.sh "$@" > "$T/out" 2>&1; }
tag() { git -C "$T/lbo.git" tag -l; }
served() { git -C "$T/tap.git" show main:Formula/lbo.rb; }

run 9.9.9 && fail "a version SKILL.md does not name should be refused"
echo x > new; run 1.2.3 && fail "uncommitted changes should be refused"; rm new
run 1.2.3 --check || fail "--check should pass"
CHECKS=failure run 1.2.3 && fail "a red check on GitHub should stop it"
CHECKS=running run 1.2.3 && fail "checks that never finish should stop it"
CARGO_FAIL=build run 1.2.3 && fail "a build that fails on the Mac should stop it"
grep -q '^check smoke' "$LOG" && fail "the smoke test ran before the program was built"
for n in smoke core writers state; do TEST_FAIL=$n run 1.2.3 && fail "a failing tests/$n.sh on the Mac should stop it"; done
for n in "cargo build" smoke "core --shell" "cargo test" "cargo clippy" core writers state; do   # the last run got to the last check
  grep -qx "check $n" "$LOG" || fail "the release does not run: $n"
done
[ -z "$(tag)" ] || fail "a tag was pushed before every check passed"
git commit -q --allow-empty -m ahead; run 1.2.3 --check && fail "a commit that is not on main should be refused"; git reset -q --hard origin/main

BREW_FAIL=1 run 1.2.3 && fail "a formula that fails should stop it"
grep -q '^brew test' "$LOG" || fail "it should have got as far as testing the formula"
[ "$(tag)" = v1.2.3 ] || fail "the tag should be there by now"
[ "$(served)" = "version 1.2.2" ] && ! grep -q 'gh pr' "$LOG" || fail "a failing formula reached the tap"
[ -z "$(git -C "$T/brewtap" status --porcelain)" ] || fail "Homebrew's copy of the tap was left changed"
CARGO_FAIL=build run 1.2.3 || fail "a second run should skip the checks and finish"
[ "$(served)" = "version 1.2.3" ] || fail "the tap should serve the new version"
run 1.2.3 || fail "a finished release should be fine to run again"
grep -q 'gh pr' "$LOG" && fail "a finished release opened another pull request"
git commit -q --allow-empty -m later; run 1.2.3 && fail "a tag on another commit should be refused"
echo "ok   release script"
