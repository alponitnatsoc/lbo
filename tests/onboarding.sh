#!/usr/bin/env bash
set -euo pipefail
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) LBO_LOCK LBO_LOOP_SESSION
L=$(cd "$(dirname "$0")/../scripts" && pwd -P)/lbo.sh
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export HOME=$T/user LBO_HOME=$T/state GIT_CONFIG_GLOBAL=/dev/null LBO_NO_UPDATE_CHECK=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=t@t
mkdir -p "$HOME" "$T/bin"
printf '#!/bin/sh\nprintf "{\\"loggedIn\\": false}\\n"\nexit 1\n' > "$T/bin/claude"
printf '#!/bin/sh\necho "Not logged in"\nexit 1\n' > "$T/bin/codex"
chmod +x "$T/bin/"*
export PATH=$T/bin:$PATH

output() { grep -qF -- "$1" "$T/out" || { cat "$T/out"; echo "FAIL expected $1"; exit 1; }; }
refused() { if "$@" > "$T/out" 2>&1; then echo "FAIL expected refusal: $*"; exit 1; fi; }
new_repo() { git init -qb main "$T/$1"; cd "$T/$1"; }
state_path() { "$L" path; }

cd "$T"
refused "$L" doctor --providers
output 'claude auth login'; output 'codex login'
test ! -e "$LBO_HOME"
refused "$L" init; output 'git init'
new_repo empty
refused "$L" doctor; output 'not initialized'; test ! -e "$LBO_HOME"
"$L" init > "$T/out"; output 'Project context: new project'; output 'no-commit-yet'
S=$(state_path); jq -e '.survey == "new"' "$S/onboarding.json" >/dev/null
test ! -f .git/hooks/post-commit

new_repo existing
echo code > small.sh; git add small.sh; git commit -qm work
mkdir .claude; printf 'original instruction\n' > .claude/settings.local.json
printf 'original rule\n' > AGENTS.md
printf '.claude/\n' >> .git/info/exclude
before=$(git status --porcelain)
"$L" init > "$T/out"
output 'Choose lbo init --audit or lbo init --incremental'
output 'Choose lbo init --keep-agent-files or lbo init --review-agent-files'
output '".claude/"'; output '"AGENTS.md"'
! grep -q 'original instruction\|original rule' "$T/out"
"$L" init --audit --keep-agent-files > "$T/out"; output '/lbo audit'
S=$(state_path); jq -e '.survey == "audit" and .instructions == "keep"' "$S/onboarding.json" >/dev/null
"$L" backlog import '[{"id":"R1","title":"first change","checks":["true"]}]' >/dev/null
refused "$L" next; output 'chose a baseline audit'
S=$(state_path); mkdir -p "$S/drafts" "$S/requirements"; echo text > "$S/requirements/R2.md"
echo '{"item":{"id":"R2","title":"second change"}}' > "$S/drafts/R2.json"
refused "$L" accept R2; output 'chose a baseline audit'; test ! -e "$S/map.json"
refused env LBO_LOOP_SESSION=1 "$L" map-seed; output 'chose a baseline audit'
refused "$L" doctor; output 'baseline-audit-pending'
refused env LBO_LOOP_SESSION=1 "$L" init --incremental; output "person's terminal"
"$L" init --incremental --review-agent-files > "$T/out"; output 'incremental discovery'; output 'Review selected'
jq -e '.survey == "incremental" and .instructions == "review"' "$S/onboarding.json" >/dev/null
test "$before" = "$(git status --porcelain)"
test "$(cat .claude/settings.local.json)" = 'original instruction'
test "$(cat AGENTS.md)" = 'original rule'
"$L" next R1 >/dev/null
: > CLAUDE.md
"$L" doctor > "$T/out"
output 'Choose lbo init --keep-agent-files or lbo init --review-agent-files'

git init -qb main --separate-git-dir="$T/git-metadata" "$T/separate"
cd "$T/separate"
echo code > app.sh; git add app.sh; git commit -qm work
"$L" init --incremental > "$T/out"
output "repo: $(pwd -P)"
S=$(state_path)
git worktree add -qb variant "$T/linked" >/dev/null
cd "$T/linked"
test "$S" = "$(state_path)"

git clone -q --bare "$T/existing" "$T/bare/repo.git"
git -C "$T/bare/repo.git" worktree add -q "$T/bare/one" main
cd "$T/bare/one"
refused "$L" init; output 'bare repository with worktrees has no main checkout'
git clone -q --bare "$T/existing" "$T/pointer/.bare"; echo 'gitdir: ./.bare' > "$T/pointer/.git"
git -C "$T/pointer" worktree add -q "$T/pointer/one" main
cd "$T/pointer/one"
case $("$L" path) in */projects/pointer-*) ;; *) echo "FAIL expected the state of the folder that holds .bare"; exit 1 ;; esac

mkdir "$T/meta"
git init -qb main --separate-git-dir="$T/meta/old" "$T/moved"
cd "$T/moved"
echo code > app.sh; git add app.sh; git commit -qm work
old=$LBO_HOME/projects/meta-$(printf %s "$(cd "$T/meta" && pwd -P)" | cksum | cut -d' ' -f1)
mkdir -p "$old"; echo '{"items":[]}' > "$old/backlog.json"
"$L" init --incremental > "$T/out"; output "Earlier state: $old"

new_repo legacy
echo code > small.sh; git add small.sh; git commit -qm work
"$L" backlog import '[{"id":"R1","title":"Known code","status":"DONE"}]' >/dev/null
S=$(state_path)
printf '%s\n' '{"goal":"my goal","objectives":[{"id":"O","name":"Objective"}],"features":[{"id":"F","name":"Existing","status":"implemented","reqs":["missing"],"objectives":["O"]}],"owner_extension":17}' > "$T/map"
"$L" map-set "$T/map" >/dev/null
before=$(cksum "$S/board.json" "$S/backlog.json" "$S/map.json")
"$L" init > "$T/out"; output 'map available'
test "$before" = "$(cksum "$S/board.json" "$S/backlog.json" "$S/map.json")"
jq -e '.survey == "existing-state"' "$S/onboarding.json" >/dev/null
"$L" coverage > "$T/out"; output '0 of 1 done'; output 'missing:'
"$L" map refresh > "$T/out"; output 'settled: R1'; output 'review: F names missing'
jq -e '.goal == "my goal" and .owner_extension == 17 and .features[1].status == "implemented"' "$S/map.json" >/dev/null
"$L" map refresh > "$T/out"; output 'nothing to change'
git switch --detach -q
"$L" doctor > "$T/out"; output 'detached-HEAD'
echo '{broken' > "$S/map.json"
refused "$L" doctor; output 'invalid project state'
echo "ok   project onboarding, provider status and map refresh"
