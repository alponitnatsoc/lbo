#!/usr/bin/env bash
# Test of packaging/release.sh with local stand-ins for GitHub, cargo and Homebrew: nothing real is published.
# Each failure must stop the release before the next thing is published, and a new run must finish it.
# Also of what decides which checks may be left out: tests/all.sh, tests/text-only.sh and .githooks/pre-push.
set -euo pipefail
cd "$(dirname "$0")/.."; top=$PWD
unset "${!GIT_@}"
if [ "$(command -v git)" = /usr/bin/git ] && real_git=$(xcrun -f git 2>/dev/null) && [ -x "$real_git" ]; then
  PATH=${real_git%/git}:$PATH
fi
T=$(mktemp -d); T=$(cd "$T" && pwd -P); trap 'rm -rf "$T"' EXIT
fail() { echo "FAIL release: $1" >&2; cat "$T/out" >&2; exit 1; }
export GIT_CONFIG_GLOBAL=$T/gitconfig GIT_CONFIG_NOSYSTEM=1 LOG=$T/log FAKE=$T RELEASE_WAIT_S=0 RELEASE_TRIES=3
git config --global user.name t; git config --global user.email t@example.com; git config --global init.defaultBranch main
mkdir -p "$T/bin" "$T/r/packaging/homebrew" "$T/r/tests" "$T/r/scripts" "$T/r/docs" "$T/r/tools" "$T/r/.githooks"; : > "$LOG"; : > "$T/out"

cat > "$T/bin/gh" <<'GH'
#!/usr/bin/env bash
echo "gh $1 $2" >> "$LOG"
case "$1 $2" in
  "api "*) c=${2#*commits/}; c=${c%%/*}; [ ! -e "$FAKE/on-$c" ] || CHECKS=$(cat "$FAKE/on-$c")   # what is known of one commit
    for n in "Smoke test" ShellCheck "Rust program" "Release consistency" "Style, audit, install, test"; do [ "$n" = "${MISSING:-}" ] || echo "$n=${CHECKS:-success}"; done ;;
  "repo clone") git clone -q "$FAKE/tap.git" "$4" ;;
  "pr merge") git -C "$FAKE/tap.git" update-ref refs/heads/main "refs/heads/$3" ;;
esac
GH
cat > "$T/bin/brew" <<'BREW'
#!/usr/bin/env bash
echo "brew $1" >> "$LOG"
case $1 in --repository) echo "$FAKE/brewtap" ;; test) [ -z "${BREW_FAIL:-}" ] ;; esac
BREW
printf '#!/bin/sh\necho Darwin; [ "$1" = -s ] || echo "${SYSTEM:-1}"\n' > "$T/bin/uname"; printf '#!/bin/sh\n' > "$T/bin/shellcheck"
printf '#!/bin/sh\n[ "$1" != --version ] || exit 0; echo "check cargo $1" >> "$LOG"; [ "${CARGO_FAIL:-}" != "$1" ]\n' > "$T/bin/cargo"
printf '#!/bin/sh\nn=$(basename "$0" .sh); echo "check $n${1:+ $1}" >> "$LOG"; [ "${TEST_FAIL:-}" != "$n" ]\n' |
  tee "$T/r/tests/smoke.sh" "$T/r/tests/core.sh" "$T/r/tests/controller.sh" "$T/r/tests/driver.sh" \
      "$T/r/tests/overnight.sh" "$T/r/tests/onboarding.sh" "$T/r/tests/runtime.sh" "$T/r/tests/config-upgrade.sh" "$T/r/tests/terminal.sh" > "$T/r/tests/writers.sh"
# HOLD: it waits, and then fails. SWITCH: meanwhile somebody checks out another commit
{ echo '#!/bin/sh'; echo '[ -z "${HOLD:-}" ] || { touch "$FAKE/waits"; while [ -d "$FAKE" ] && [ ! -e "$FAKE/go" ]; do sleep 0.1; done; exit 1; }'
  echo '[ -z "${SWITCH:-}" ] || git switch -q --detach HEAD~1'; tail -1 "$T/r/tests/smoke.sh"; } > "$T/r/tests/state.sh"
printf '#!/bin/sh\n' > "$T/r/packaging/build-core.sh"
printf '#!/bin/sh\necho "files $1" >> "$LOG"\n' > "$T/r/packaging/release-files.sh"
printf '#!/bin/sh\necho "version $1" > "$2/Formula/lbo.rb"\n' > "$T/r/packaging/homebrew/bump.sh"
cp "$top/packaging/release.sh" "$T/r/packaging/"; cp "$top/tests/all.sh" "$top/tests/text-only.sh" "$T/r/tests/"; cp "$top/.githooks/pre-push" "$T/r/.githooks/"
echo ':' | tee "$T/r/scripts/a.sh" > "$T/r/tools/a.sh"; echo text > "$T/r/docs/a.md"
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
export PATH=$T/bin:$PATH
CARGO_FAIL=build run 1.2.3 && fail "a build that fails on the Mac should stop it"
grep -q '^check smoke' "$LOG" && fail "the smoke test ran before the program was built"
for n in smoke core writers controller driver onboarding runtime config-upgrade terminal overnight state; do TEST_FAIL=$n run 1.2.3 && fail "a failing tests/$n.sh on the Mac should stop it"; done
for n in "cargo build" smoke "cargo test" "cargo clippy" core writers controller driver onboarding runtime config-upgrade terminal overnight state; do   # the last run got to the last check
  grep -qx "check $n" "$LOG" || fail "the release does not run: $n"
done

# ---- a pass on this Mac counts only for the same content, system and tools, in a checkout with no changes --------------------------
ran() { grep -q "^check state" "$LOG"; }
passed() { tests/all.sh --passed "$@" > "$T/out" 2>&1; }
passed && fail "checks that failed count as passed"
CHECKS=failure run 1.2.3 && fail "a red check on GitHub should stop it"
ran || fail "the checks should have run on this Mac"; passed || fail "the pass should be written down"
CHECKS=running run 1.2.3 && fail "checks that never finish should stop it"
ran && fail "the same content was checked twice"
SYSTEM=2 passed && fail "a pass on another version of the system counts"
cp "$T/bin/shellcheck" "$T/shellcheck"
echo '#' >> "$T/bin/shellcheck"; passed && fail "a pass counts with a replaced ShellCheck binary"
cat "$T/shellcheck" > "$T/bin/shellcheck"; passed || fail "a byte-identical ShellCheck changed the tool fingerprint"
echo x > new; passed && fail "a pass counts in a checkout with a new file"; rm new
echo x >> scripts/a.sh; passed && fail "a pass counts in a checkout with a change"
git update-index --assume-unchanged scripts/a.sh; passed && fail "a pass counts with a change that git overlooks"; git update-index --no-assume-unchanged scripts/a.sh; git checkout -q scripts/a.sh
echo hidden.sh > .git/info/exclude; echo x > scripts/hidden.sh; passed && fail "a pass counts with an ignored file among the scripts"; rm scripts/hidden.sh; passed || fail "nothing is different any more"
book=.git/lbo-checks-passed; cp "$book" "$T/book"
awk '{ $3 -= 604801; print }' "$T/book" > "$book"; passed && fail "a pass of more than 7 days ago counts"
awk '{ $3 += 9999; print }' "$T/book" > "$book"; passed && fail "a pass from the future counts"
awk '{ $3 = "x"; print }' "$T/book" > "$book"; passed && fail "a damaged line counts"; cp "$T/book" "$book"
: > "$LOG"; tests/all.sh > "$T/out" 2>&1 && ! ran || fail "all.sh repeats a pass"
ONLY=x tests/all.sh --again > "$T/out" 2>&1 && ran || fail "--again should run them"
TEST_FAIL=state tests/all.sh --again > "$T/out" 2>&1 && fail "a failure should be one"; passed && fail "a failure should take back the pass before it"
echo x > new; tests/all.sh > "$T/out" 2>&1 || fail "all.sh in a changed checkout"; rm new; passed && fail "a run in a changed checkout is no proof"
tests/all.sh > "$T/out" 2>&1 && passed || fail "all.sh should pass"
git commit -q --allow-empty -m "same content"; passed || fail "another commit with the same content should count"; first=$(git rev-parse HEAD)
echo x >> scripts/a.sh; git commit -qam other; passed && fail "a pass on other content counts"; passed "$first" && fail "a pass counts although the checkout has other content"

# Two runs at once: the one that fails also takes back what the other wrote down meanwhile
hold() { rm -f "$T/waits" "$T/go"; HOLD=1 tests/all.sh --again > "$T/held" 2>&1 & held=$!; for _ in $(seq 100); do [ ! -e "$T/waits" ] || return 0; sleep 0.1; done; fail "the held run did not get to its last test"; }
for how in fails stopped; do
  hold; tests/all.sh --again > "$T/out" 2>&1 && passed || fail "the second run should pass"
  if [ $how = fails ]; then touch "$T/go"; else kill -TERM $held; touch "$T/go"; fi
  wait $held && fail "the held run should end with a failure"; passed && fail "a run that $how should take back a pass from meanwhile"
done

# ---- the hook checks what is sent regardless of local full passes --------------------------------------
zero=0000000000000000000000000000000000000000; base=$(git rev-parse HEAD~1)
hook() { : > "$LOG"; echo "refs/heads/x $1 refs/heads/x $2" | .githooks/pre-push > "$T/out" 2>&1; }
docs_only() { [ "$(cat "$LOG")" = 'check smoke --docs-only' ]; }
hook HEAD "$base" && docs_only || fail "a script change should get just the documentation smoke check"
echo more >> docs/a.md; git commit -qam text
hook HEAD HEAD~1 && docs_only || fail "a text change should get the documentation smoke check"
passed && fail "the hook alone is no full pass"
TEST_FAIL=smoke hook HEAD HEAD~1 && fail "a failing docs check should stop the push"
echo 'bad  ' >> scripts/a.sh; git commit -qam whitespace
hook HEAD HEAD~1 && fail "whitespace in submitted content should stop the push"
grep -q "trailing whitespace" "$T/out" && [ ! -s "$LOG" ] || fail "the hook should report whitespace before running the docs check"
git reset -q --hard HEAD~1
echo y >> scripts/a.sh; git commit -qam code
hook HEAD "$zero" && docs_only || fail "a new branch should get the same lightweight checks"
git branch -q other HEAD~1
hook other "$base" && fail "a branch that is not checked out should not be pushed"
grep -q "is not what is checked out" "$T/out" && [ ! -s "$LOG" ] || fail "the hook should say why"; git branch -qD other
echo 'uncommitted  ' >> scripts/a.sh
hook HEAD HEAD~1 && [ ! -s "$LOG" ] && grep -q "checked submitted content for whitespace" "$T/out" || fail "a dirty checkout should only be checked for submitted whitespace"
git checkout -q -- scripts/a.sh
hook "$zero" "$base" && [ ! -s "$LOG" ] || fail "a deletion needs no check"
# A real push must preserve the same checks, including when a full pass is recorded in the terminal.
push() { : > "$LOG"; git -c core.hooksPath=.githooks push -q origin "HEAD:refs/heads/$1" > "$T/out" 2>&1 || fail "the push of $1"; }
push one; docs_only || fail "a real push should run only the docs check"
tests/all.sh > "$T/out" 2>&1 && passed || fail "all.sh should pass"
push two; docs_only && passed || fail "the lightweight hook should preserve the terminal pass"
git push -q --no-verify origin :one :two

# ---- texts only? In doubt: no ------------------------------------------------------------------------------------------------------------
texts() { tests/text-only.sh "$@" > "$T/out" 2>&1; }
at() { git rev-parse HEAD; }; a=$(at)
echo z >> README.md; mkdir references; echo z > references/b.md; git add .; git commit -qm texts; texts "$a" HEAD || fail "the README and a reference are texts"
for b in "" "$zero" nope 1234567890123456789012345678901234567890 HEAD; do texts "$b" HEAD && fail "texts only, compared with '$b'"; done; texts "$a" && fail "texts only, without a second commit"
b=$(at); git mv scripts/a.sh docs/b.md; git commit -qm moved; texts "$b" HEAD && fail "a script that became a text is a change of a script"
b=$(at); echo ':' > docs/run.sh; git add .; git commit -qm "a script in docs"; texts "$b" HEAD && fail "a script under docs is no text"
b=$(at); echo ':' > "docs/ñ.md"; git add .; git commit -qm "a name git quotes"; texts "$b" HEAD && fail "a name that git quotes is not certain"
git reset -q --hard origin/main

# The step of ci.yml that asks this, as it stands there
awk '/^        id: scope/ { on = 1 } on && /^      - / { exit } on && run { print substr($0, 11) } /run: \|/ { run = on }' "$top/.github/workflows/ci.yml" > "$T/scope"
b=$(at); echo z >> docs/a.md; git commit -qam texts; scope() { GITHUB_EVENT_NAME=$1 GITHUB_BASE_REF=$2 GITHUB_SHA=$(at) GITHUB_OUTPUT=/dev/null BASE=$b bash -e "$T/scope" | tail -1; }
[ "$(scope pull_request main)" = full=false ] || fail "texts only, into main: the slow tests can be left out"
[ "$(scope pull_request feature)" = full=true ] && [ "$(scope push "")" = full=true ] || fail "into another branch, and on main, everything runs"
git reset -q --hard origin/main

# ---- the checks of the merged pull request count for main when they looked at exactly its content ------------------------------------------
merge_pr() { git switch -q main; git merge -q --no-ff -m "pull request" pr; git push -q -f origin main; pr=$(git rev-parse pr); echo success > "$T/on-$pr"; }
start_pr() { rm -f "$T"/on-*; git switch -q main; git reset -q --hard "$a"; git switch -q -C pr; }
not_taken() { CHECKS=${2:-running} run 1.2.3 && fail "$1"; grep -q "${3:-did not finish}" "$T/out" || fail "$1 (it stopped for another reason)"; [ -z "$(tag)" ] || fail "$1: a tag was pushed"; }
a=$(at); start_pr; echo b >> scripts/a.sh; git commit -qam code; git switch -q main; echo m > other; git add .; git commit -qm "main went on"; merge_pr; not_taken "the pull request has other content than main"
start_pr; echo b >> scripts/a.sh; git commit -qam code; merge_pr; echo more >> scripts/a.sh; git commit -qa --amend --no-edit; git push -q -f origin main; not_taken "the merge itself changed something"
start_pr; echo same > c; git add .; git commit -qm c; echo d > d; git add .; git commit -qm d; git switch -q main; echo same > c; git add .; git commit -qm "c on main too"; merge_pr
[ "$(git rev-parse 'pr^{tree}')" = "$(git rev-parse 'main^{tree}')" ] || fail "this case needs the same content"; not_taken "the pull request was tested before main had this content"
start_pr; echo t >> docs/a.md; git commit -qam text; merge_pr; not_taken "the slow tests were left out for a change of texts"
start_pr; echo b >> scripts/a.sh; git commit -qam code; merge_pr
for x in running failure; do echo $x > "$T/on-$pr"; not_taken "the pull request is not green ($x)"; done; echo success > "$T/on-$pr"
MISSING=ShellCheck not_taken "a check is missing on the pull request"
not_taken "a check failed on main" failure "is not green"

git fetch -q
git commit -q --allow-empty -m ahead; run 1.2.3 --check && fail "a commit that is not on main should be refused"; git reset -q --hard origin/main

# What is tagged and built is what the checks looked at
echo x >> scripts/a.sh; git update-index --assume-unchanged scripts/a.sh; run 1.2.3 && fail "a change that git overlooks should stop it"; grep -q "exactly this content" "$T/out" && [ -z "$(tag)" ] || fail "a change that git overlooks: a tag was pushed"
git update-index --no-assume-unchanged scripts/a.sh; git checkout -q scripts/a.sh
rm .git/lbo-checks-passed; SWITCH=1 run 1.2.3 && fail "a checkout that moved to another commit while the checks ran should stop it"; [ -z "$(tag)" ] || fail "the checkout moved: a tag was pushed"; git switch -q main
CHECKS=running BREW_FAIL=1 run 1.2.3 && fail "a formula that fails should stop it"
grep -q "green on $pr" "$T/out" || fail "the checks of the merged pull request should count"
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
