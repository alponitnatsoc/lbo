#!/usr/bin/env bash
# Small end-to-end examples. Real git, no agent sessions and no user state.
set -euo pipefail
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) LBO_LOCK
L=$(cd "$(dirname "$0")/../scripts" && pwd -P)/lbo.sh
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export HOME=$T/home LBO_HOME=$T/state GIT_CONFIG_GLOBAL=/dev/null LBO_NO_UPDATE_CHECK=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=t@t
mkdir -p "$HOME"
git init -q -b main "$T/project"; cd "$T/project"
git commit -qm base --allow-empty
"$L" path >/dev/null
S=$("$L" path)
"$L" backlog import '{"land":"ff","has_users":false,"items":[
 {"id":"A","title":"write one file","size":"S","writes":["src"],"checks":["test -s src"],"accept":[{"text":"has content","proof":"test -s src","control":"none"}]},
 {"id":"B","title":"check two","size":"S","data_risk":"none","writes":["src"],"checks":["test -s src","grep -q two src && test ! -e batch-fault"],"accept":[{"text":"owner checked the result","proof":"person","control":"none"}]},
 {"id":"C","title":"requires B","deps":["B"],"writes":["src"],"checks":["test -s src"]}]}'
implement() {
  "$L" next "$1"
  if [ "$1" = B ]; then "$L" feature defer 2 "focused proof covers the change"; fi
  "$L" tasks '[{"id":"T","title":"edit","role":"worker","wt":"_int","writes":["src"],"test":"test -s src"}]'
  "$L" flow
  jq -e '.tasks[0].status=="IN_PROGRESS"' "$S/board.json" >/dev/null
  echo "$2" > "$S/wt/_int/src"
  "$L" commit T "$1"
  "$L" finish T DONE
  "$L" flow
}
implement A one
jq -e '.items[0].status=="DONE"' "$S/backlog.json" >/dev/null
"$L" backlog project '{"land":"squash"}'
implement B two
jq -e '.items[1].status=="PARTIAL"' "$S/backlog.json" >/dev/null
if "$L" next C; then echo "FAIL: dependent work started before its checks"; exit 1; fi
cp "$S/logs/runs.jsonl" "$T/saved"
jq -c 'select(.deferred == true) | .check = "touch forged" | .cmd = .check' "$T/saved" >> "$S/logs/runs.jsonl"
if "$L" batch || [ -n "$(find "$T" -name forged)" ]; then echo "FAIL: unlisted batch command"; exit 1; fi
cp "$T/saved" "$S/logs/runs.jsonl"
: > batch-fault
git add batch-fault; git commit -qm 'fault after landing'
if "$L" batch; then echo "FAIL: failing batch reported success"; exit 1; fi
jq -e '.items[1] | .status=="PARTIAL" and (.missing|length)==2' "$S/backlog.json" >/dev/null
git rm -q batch-fault; git commit -qm 'remove fault'
"$L" batch
jq -e '.items[1] | .status=="PARTIAL" and [.missing[].id]==["B-line-1"]' "$S/backlog.json" >/dev/null
if LBO_LOOP_SESSION=1 "$L" decide --by person B-line-1 ok APPROVE seen; then
  echo "FAIL: unattended acceptance"; exit 1
fi
"$L" decide --by person B-line-1 ok APPROVE seen
jq -e '.items[1].status=="DONE"' "$S/backlog.json" >/dev/null
"$L" next C
if "$L" backlog import '[{"id":"D","title":"d","deps":["E"]},{"id":"E","title":"e","deps":["D"]}]'; then
  echo "FAIL: backlog dependency cycle"; exit 1
fi
if "$L" tasks '[{"id":"P","title":"edit P","wt":"P","writes":["a"],"deps":["Q"]},{"id":"Q","title":"edit Q","wt":"Q","writes":["b"],"deps":["P"]}]' > "$T/cycle" 2>&1; then
  echo "FAIL: task dependency cycle"; exit 1
fi
grep -q "dependency cycle" "$T/cycle"
"$L" tasks '[{"id":"P","title":"edit P","wt":"shared","writes":["a"]},{"id":"Q","title":"edit Q","wt":"shared","writes":["b"]}]'
"$L" flow P
if "$L" start Q; then echo "FAIL: two writers owned one worktree"; exit 1; fi
"$L" finish P DONE
"$L" start Q
"$L" finish Q DONE
"$L" park "test separate conflict"
"$L" backlog import '[{"id":"D","title":"parallel","writes":["src"],"checks":["test -s src"]}]'
"$L" next D
"$L" tasks '[{"id":"P","title":"edit P","wt":"P","writes":["src"]},{"id":"Q","title":"edit Q","wt":"Q","writes":["src"],"deps":["P"]}]'
"$L" flow P; echo p > "$S/wt/P/src"; "$L" commit P p; "$L" finish P DONE
"$L" flow Q; echo q > "$S/wt/Q/src"; "$L" commit Q q; "$L" finish Q DONE
if "$L" flow > "$T/conflict" 2>&1; then echo "FAIL: conflicting work landed"; exit 1; fi
grep -q 'merge lbo/D/Q into integration manually' "$T/conflict"
test "$(git -C "$S/wt/_int" show HEAD:src)" = p
test "$(git show HEAD:src)" = two
"$L" park "conflict retained"
"$L" backlog project '{"land":"manual"}'
"$L" backlog import '[{"id":"E","title":"manual landing","writes":["src","sub/**"],"checks":["grep -q good src"]}]'
"$L" next E
"$L" tasks '[{"id":"T","title":"manual checks","wt":"_int","writes":["src","sub/**"]}]'
"$L" flow
mkdir -p "$S/wt/_int/sub"
printf 'good\n' > "$S/wt/_int/src"; cp "$S/wt/_int/src" "$S/wt/_int/sub/src"
"$L" commit T "good change"; "$L" finish T DONE; "$L" flow
git merge -q --no-ff --no-commit lbo/E/integration
printf 'bad\n' > src
git add src; git commit -qm 'manual resolution'
git worktree add -q --detach "$S/build-verify.fixture" HEAD
(cd "$S/build-verify.fixture/sub" && "$L" exec misleading 'grep -q good src')
git worktree remove "$S/build-verify.fixture"
if "$L" gate next > "$T/stale-proof" 2>&1; then
  echo "FAIL: stale or subdirectory proof cleared a manual landing"; exit 1
fi
grep -q 'checks that have not passed' "$T/stale-proof"
if "$L" verify; then echo "FAIL: verified old integration instead of manual merge"; exit 1; fi
printf 'good\n' > src; git add src; git commit -qm 'fix manual resolution'
"$L" flow
jq -e '.items[] | select(.id=="E") | .status=="DONE"' "$S/backlog.json" >/dev/null
echo "ok   controller, deferred acceptance, dependency safety, conflict recovery and manual proof"
