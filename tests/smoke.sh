#!/usr/bin/env bash
# Smoke test: runs the helper scripts against a throwaway home directory and repo.
# Needs Git and jq. The full smoke test needs the Rust program built; --docs-only reads only files.
#   tests/smoke.sh [--docs-only]
set -eu
export LC_ALL=C
# In a git hook, git may name the real repository in GIT_DIR and similar variables; the throwaway repos must not use it.
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars)
SKILL=$(cd "$(dirname "$0")/.." && pwd); L=$SKILL/scripts/lbo.sh
commands() {   # every command of lbo: the names in the arms of `pub fn run`, `"name" =>` or `"one" | "two" =>`. add, audit, resume, plan and run only say where to type them
  sed -n '/^pub fn run(/,/_ => {/p' "$SKILL/core/src/cmd/mod.rs" | sed -n 's/^        \("[^=]*\)=>.*/\1/p' | grep -v '^"add"' | grep -o '"[a-z][a-z-]*"' | tr -d '"' | sort -u
}
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export HOME=$T/home GIT_CONFIG_GLOBAL=/dev/null
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
unset LBO_HOME CLAUDE_CONFIG_DIR CODEX_HOME
export LBO_NO_CORE=1   # setup must not build or download the Rust program into the folder under test
mkdir -p "$HOME/.claude" "$HOME/.codex"
pass() { echo "ok   $1"; }
fail() { echo "FAIL $1" >&2; exit 1; }

for f in "$SKILL"/scripts/*.sh; do bash -n "$f" || fail "syntax $f"; done
jq -e . "$SKILL"/templates/*.json >/dev/null || fail "template json"
head -1 "$SKILL/SKILL.md" | grep -q '^---$' && grep -q '^name: lbo$' "$SKILL/SKILL.md" || fail "SKILL.md frontmatter"
[ "$(wc -l < "$SKILL/SKILL.md")" -le 300 ] || fail "SKILL.md is over its line budget"
[ "$(wc -w < "$SKILL/SKILL.md")" -le 2600 ] || fail "SKILL.md is over its word budget (move detail to references/)"
for ref in $(grep -o 'references/[a-z-]*\.md' "$SKILL/SKILL.md" | sort -u); do [ -f "$SKILL/$ref" ] || fail "missing $ref"; done
pass "syntax, templates, frontmatter"

# Documentation must match the program. Fix the docs (or the program) rather than relaxing a check.
D=$SKILL; agent=$(cat "$D/SKILL.md" "$D"/references/*.md); guide=$(cat "$D/docs/commands.md")
people=$(cat "$D"/README.md "$D"/CONTRIBUTING.md "$D"/AGENTS.md "$D"/docs/*.md)
cmds=$(commands)
[ -n "$cmds" ] || fail "no command found in core/src/cmd/mod.rs"
for c in $(printf '%s\n%s\n' "$agent" "$people" | grep -o 'lbo\.sh [a-z][a-z-]*' | awk '{print $2}' | sort -u); do
  printf '%s\n' "$cmds" | grep -qx "$c" || fail "docs: 'lbo.sh $c' is mentioned but is not a command"
done
for c in $(grep -ohE '`lbo [a-z][a-z-]*' "$D"/README.md "$D"/docs/*.md | awk '{print $2}' | grep -vxE 'is|needs' | sort -u); do   # those two are messages
  printf '%s\n' "$cmds" | grep -qx "$c" || fail "docs: 'lbo $c' is mentioned but is not a command"
done
# People type lbo and lbo-loop. The scripts are named only by their path, and once where docs/setup.md explains the messages of agents.
out=$(grep -nE '(^|[^/a-z])(lbo|loop)\.sh' "$D"/README.md "$D"/docs/*.md | grep -v 'where one says `lbo.sh status`' || true)
[ -z "$out" ] || fail "docs: write lbo or lbo-loop, not the name of the script: $out"
for c in $cmds; do
  grep -Eq "^#   lbo\.sh $c( |\$)" "$D/core/text/commands.txt" || fail "docs: lbo.sh $c is missing from core/text/commands.txt"
  grep -Eq "(lbo\.sh |\`)$c([\` )]|\$)" <<<"$agent" || fail "docs: no agent-facing file (SKILL.md, references/) mentions lbo.sh $c"
  grep -qxF "### \`$c\`" <<<"$guide" || fail "docs: docs/commands.md has no section for $c"
done
for f in "$D"/references/*.md; do
  n=references/$(basename "$f")
  grep -q "$n" "$D/SKILL.md" || fail "docs: $n is not in the reading table of SKILL.md"
  grep -q "$n" "$D/CONTRIBUTING.md" || fail "docs: $n is not in the repository layout of CONTRIBUTING.md"
done
for k in $(jq -r 'keys[]' "$D/templates/config.json"); do grep -q "\`$k\`" "$D/docs/setup.md" || fail "docs: config key $k is not explained in docs/setup.md"; done
roles=$(sed -n '/^pub const ROLES/,/];/p' "$D/core/src/roles.rs" | grep -o '"[a-z]*"' | tr -d '"')
[ -n "$roles" ] || fail "no role found in core/src/roles.rs"
for r in $roles; do
  grep -qi "^| .*$r" "$D/docs/how-it-works.md" && grep -qi "^| .*$r" "$D/references/roles.md" || fail "docs: role $r is missing from a roles table (docs/how-it-works.md, references/roles.md)"
done
v=$(grep -m1 'version:' "$D/SKILL.md" | tr -dc '0-9.')
grep -q "^## \[$v\]" "$D/CHANGELOG.md" || fail "docs: CHANGELOG.md has no entry for version $v"
grep -q -- "--branch v$v" "$D/README.md" || fail "docs: the version pin example in README.md is not v$v"
diagrams=$(awk '/^```mermaid/{m=1; next} /^```/{m=0} m' "$D/docs/how-it-works.md")
for w in TESTS VERIFY REVIEW DOCS LAND CLOSED Analyst Architect Worker Validator Verifier Diagnostician Backlog request; do
  printf '%s\n' "$diagrams" | grep -qi "$w" || fail "docs: the diagrams in docs/how-it-works.md do not show $w"
done
anchors() {   # the link targets GitHub makes from a file's headings
  awk '/^```/{c=!c; next} !c && /^#+ /' "$1" | sed -E 's/^#+ //' | tr '[:upper:]' '[:lower:]' | sed 's/[^a-z0-9 _-]//g; s/ /-/g'
}
for f in "$D"/*.md "$D"/docs/*.md; do
  for link in $(grep -oE '\]\([^) ]+\)' "$f" | sed 's/^](//; s/)$//' | grep -v '^[a-z]*:' | sort -u); do
    to=${link%%#*}; at=""; case $link in *'#'*) at=${link#*#} ;; esac
    if [ -n "$to" ]; then to=$(dirname "$f")/$to; else to=$f; fi
    [ -e "$to" ] || fail "docs: ${f#"$D"/} links to $link, which does not exist"
    [ -z "$at" ] || anchors "$to" | grep -qx -- "$at" || fail "docs: ${f#"$D"/} links to $link, but that heading does not exist"
  done
done
pass "documentation matches the program"
case ${1:-} in --docs-only) exit 0 ;; "") ;; *) fail "usage: tests/smoke.sh [--docs-only]" ;; esac

mkdir -p "$T/bin"; ln -s "$L" "$T/bin/lbo"
"$T/bin/lbo" help | grep -q 'loop-budgeted orchestration v' || fail "lbo started through a link should find the skill"
helped=$("$L" help)
for c in $cmds; do
  printf '%s\n' "$helped" | grep -Eq "^  $c +" || fail "lbo help does not list $c (add it to GROUPS in core/src/cmd/help.rs)"
done
"$L" help exec | grep -q '^lbo exec \[-n N\]' || fail "lbo help <command>"
for c in $("$L" help | sed -n 's/^  \([a-z][a-z-]*\)  .*/\1/p' | grep -v '^lbo-loop$'); do [ "$("$L" help "$c" | sed -n '/^$/,$p' | grep -c .)" -gt 0 ] || fail "lbo help $c should explain it"; done
"$L" help rollback > "$T/help"; grep -q '^    lbo rollback R19 --reset' "$T/help" && ! grep -q '\*\*\|```\|](' "$T/help" || fail "lbo help <command> should show the examples as plain text"
for c in add resume plan run; do "$L" $c x > "$T/help" 2>&1 && fail "$c is no command of the terminal"; grep -q "type /lbo $c in Claude Code" "$T/help" || fail "lbo $c should say where to type it"; done
set +e; "$L" nope >/dev/null 2>&1; rc=$?; set -e; [ "$rc" = 2 ] || fail "an unknown command should exit 2"
"$L" help | grep -q $'\033' && fail "help should not print colour codes when not on a terminal"
"$L" check >/dev/null 2>&1 && fail "check should fail before setup"
"$L" setup >/dev/null
"$L" check | grep -qx ok || fail "check after setup"
"$L" setup --bin >/dev/null && [ "$(readlink "$HOME/.local/bin/lbo")" = "$L" ] && [ -L "$HOME/.local/bin/lbo-loop" ] || fail "setup --bin should link the lbo and lbo-loop commands"
"$L" setup --nope >/dev/null 2>&1 && fail "setup should refuse an unknown option"
for r in architect worker verifier merger analyst validator diagnostician security performance docs decider; do
  [ -f "$HOME/.claude/agents/lbo-$r.md" ] && [ -f "$HOME/.codex/agents/lbo-$r.toml" ] || fail "agent files for $r"
done
grep -q '^model: opus$' "$HOME/.claude/agents/lbo-architect.md" || fail "architect tier"
grep -q '^maxTurns: 60$' "$HOME/.claude/agents/lbo-worker.md" || fail "worker turn cap from config"
grep -q '^model_reasoning_effort = "low"$' "$HOME/.codex/agents/lbo-verifier.toml" || fail "verifier effort"
mkdir -p "$T/badcc"; echo '{"permissions": ' > "$T/badcc/settings.json"; cp "$T/badcc/settings.json" "$T/badcc.was"
for _ in 1 2; do out=$(CLAUDE_CONFIG_DIR="$T/badcc" "$L" setup --settings 2>&1) || fail "setup --settings with an unreadable settings file"; done
cmp -s "$T/badcc.was" "$T/badcc/settings.json" && grep -q 'as it is' <<<"$out" || fail "setup --settings should leave an unreadable settings file as it is"
pass "setup and check"

# A clone gets its Rust program from setup: built when cargo works, else the release's file if its checksum matches.
mkdir -p "$T/clone/core/src" "$T/cargo" "$T/none"; cp -R "$SKILL/SKILL.md" "$SKILL/scripts" "$SKILL/templates" "$SKILL/references" "$T/clone/"; cp "$SKILL/core/Cargo.lock" "$T/clone/core/"
CL=$T/clone/scripts/lbo.sh; rel=$T/rel/v$v; mkdir -p "$rel" "$T/pack/licenses"; printf '#!/bin/sh\necho ready-made\n' > "$T/pack/lbo-core"; chmod +x "$T/pack/lbo-core"
printf '#!/bin/sh\nexit 1\n' > "$T/cargo/cargo"; chmod +x "$T/cargo/cargo"
for t in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl; do
  tar -C "$T/pack" -czf "$rel/lbo-core-$v-$t.tar.gz" lbo-core licenses; echo "0000  x" > "$rel/lbo-core-$v-$t.tar.gz.sha256"
done
csetup() { (unset LBO_NO_CORE LBO_CORE; PATH="$T/cargo:$PATH" LBO_RELEASES="file://$1" "$CL" setup); }
csetup "$T/none" 2>/dev/null | grep -q 'could not download' || fail "setup should go on when there is no ready-made file"
csetup "$T/rel" | grep -q 'does not match its checksum' && [ ! -e "$T/clone/core/download" ] || fail "setup should refuse a file with a wrong checksum"
for f in "$rel"/*.tar.gz; do { sha256sum "$f" 2>/dev/null || shasum -a 256 "$f"; } > "$f.sha256"; done
csetup "$T/rel" | grep -q 'download is incompatible' && [ ! -e "$T/clone/core/download" ] || fail "setup should refuse an incompatible core"
iface=$("${LBO_CORE:-$SKILL/core/target/release/lbo-core}" interface) || fail "build the Rust program first"
printf '#!/bin/sh\ncase "$1" in interface) echo %s ;; *) echo ready-made ;; esac\n' "$iface" > "$T/pack/lbo-core"
for f in "$rel"/*.tar.gz; do
  tar -C "$T/pack" -czf "$f" lbo-core licenses
  { sha256sum "$f" 2>/dev/null || shasum -a 256 "$f"; } > "$f.sha256"
done
csetup "$T/rel" | grep -q "downloaded the Rust program for v$v" && [ "$("$T/clone/core/download/$v/lbo-core")" = ready-made ] || fail "setup should install the ready-made file"
csetup "$T/none" | grep -q 'could not download' && fail "setup should keep an installed program"
printf '#!/bin/sh\nd=$(dirname "$6")/target/release; mkdir -p "$d"; cp "%s" "$d/lbo-core"\n' "$T/pack/lbo-core" > "$T/cargo/cargo"   # the built one answers `interface` too
rm -r "$T/clone/core/download"; csetup "$T/none" | grep -q "building the Rust program" && [ -x "$T/clone/core/target/release/lbo-core" ] || fail "setup should build with cargo when it is there"
sleep 1; touch "$T/clone/core/Cargo.lock"; csetup "$T/none" | grep -q "building the Rust program" || fail "setup should build again when the source is newer"
csetup "$T/none" | grep -q "building the Rust program" && fail "setup should not build again without a change"
"$L" setup >/dev/null   # the links and agents of the folder under test
nocore() { LBO_CORE="" "$L" "$@"; }
out=$(nocore help) || fail "help should work without the program"
grep -q "lbo.sh setup" <<<"$out" && grep -q '^  lbo status ' <<<"$out" || fail "help without the program should say what setup needs and list the commands"
out=$(nocore help land) && grep -q '^  lbo land ' <<<"$out" && ! grep -q '^  lbo status ' <<<"$out" || fail "help <command> without the program"
nocore help nosuch >/dev/null 2>&1 && fail "help of an unknown command without the program should fail"
nocore status >/dev/null 2>&1 && fail "status should still need the program"
pass "the Rust program in a clone"

# A release's files are never replaced, archive and checksum stay a pair, and `check` wants all eight. gh is a stub:
# the release is the folder $GHR. LATE=<file> puts that file there just before our upload, as another job would.
RF=$SKILL/packaging/release-files.sh; mkdir -p "$T/ghbin" "$T/mine" "$T/theirs"; export GHR=$T/ghrel
cat > "$T/ghbin/gh" <<'STUB'
#!/usr/bin/env bash
case $2 in
  view) ls "$GHR" ;;
  upload) n=$(basename "$4"); [ "$n" != "$(basename "${LATE:-none}")" ] || cp "$LATE" "$GHR/$n"
          case " $* " in *" --clobber "*) ;; *) [ ! -e "$GHR/$n" ] || { echo "already_exists" >&2; exit 1; } ;; esac; cp "$4" "$GHR/$n" ;;
  download) for f in "$GHR"/$7; do cp "$f" "$9/"; done ;;
esac
STUB
chmod +x "$T/ghbin/gh"; rf() { PATH="$T/ghbin:$PATH" GITHUB_REPOSITORY=o/r "$RF" "$@"; }
MA=lbo-core-9.9.9-aarch64-apple-darwin.tar.gz MI=lbo-core-9.9.9-x86_64-apple-darwin.tar.gz
for t in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl; do for w in mine theirs; do
  f=lbo-core-9.9.9-$t.tar.gz; echo "$w $t" > "$T/$w/$f"; (cd "$T/$w"; { sha256sum "$f" 2>/dev/null || shasum -a 256 "$f"; } > "$f.sha256")
done; done
newrel() { rm -rf "$GHR"; mkdir "$GHR"; }
pair() { cmp -s "$T/$1/$2" "$GHR/$2" && cmp -s "$T/$1/$2.sha256" "$GHR/$2.sha256"; }
newrel; cp "$T/mine/$MA"* "$GHR/"; rf upload 9.9.9 "$T/theirs" > "$T/rfout" || fail "release upload"
grep -q "^kept $MA" "$T/rfout" && pair mine "$MA" && pair theirs "$MI" || fail "an uploaded pair should be kept and the missing ones added"
rf check 9.9.9 | grep -q '8 files, every checksum matches' || fail "check of a complete release"
newrel; cp "$T/mine/$MA" "$GHR/"; rf upload 9.9.9 "$T/theirs" >/dev/null && pair mine "$MA" || fail "a missing checksum should be made from the archive on the release"
newrel; LATE=$T/mine/$MA rf upload 9.9.9 "$T/theirs" >/dev/null 2>&1 && pair mine "$MA" || fail "an archive that appears during the upload should win, with its own checksum"
newrel; LATE=$T/theirs/$MA.sha256 rf upload 9.9.9 "$T/mine" >/dev/null 2>&1 && fail "a checksum that does not match should be reported"
newrel; rf upload 9.9.9 "$T/mine" >/dev/null; rm "$GHR/$MI"; rf check 9.9.9 >/dev/null 2>&1 && fail "check should refuse a release with a file missing"
cp "$T/theirs/$MI" "$GHR/"; rf check 9.9.9 >/dev/null 2>&1 && fail "check should refuse a wrong checksum"
cp "$T/mine/$MI" "$GHR/"; echo x > "$GHR/extra"; rf check 9.9.9 >/dev/null 2>&1 && fail "check should refuse an unexpected file"
pass "release files are never replaced"

mkdir -p "$T/my repo/src/a" && cd "$T/my repo" && git init -q -b main
echo x > src/a/f.txt; echo y > shared.txt; git add . && GIT_COMMITTER_DATE=2020-01-01T00:00:00 git commit -qm init
for c in status report doctor; do
  "$L" "$c" | grep -q 'not initialized' || fail "$c of a new repository"
done
[ -z "$(ls "$HOME/.agent-orchestrator/projects")" ] || fail "inspection must not initialize projects"
P=$("$L" path); [ -f "$P/board.json" ] || fail "state dir"
jq '.feature.id = "f1" | .tasks = [{"id":"T1","title":"t","role":"worker","status":"READY","deps":[],
    "writes":["src/a/**"],"test":"true","done_when":"","est_pct":4}]' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
W=$("$L" wt T1); "$L" wt _int >/dev/null
[ "$(cd "$W" && "$L" path)" = "$P" ] || fail "path from inside a worktree"
grep -q 'Allowed Write Paths: src/a/\*\*' "$("$L" brief T1)" || fail "brief"
"$L" dash --once | grep -q '^now       f1' || fail "dash --once should show the active requirement"
mkdir -p graphify-out && echo '{}' > graphify-out/graph.json
jq -n --argjson m "$(( $(date +%s) + 60 ))" '{"src/a/f.txt": {mtime: $m}, "shared.txt": {mtime: $m}}' > graphify-out/manifest.json
"$L" doctor 2>/dev/null | grep -q '^graph: fresh' || fail "a graph whose manifest covers every file should be fresh"
echo y2 > shared.txt; touch -t 203001010000 shared.txt
"$L" doctor 2>/dev/null | grep -q '^graph: stale' || fail "a file changed since its extraction should make the graph stale"
git checkout -q shared.txt; rm -rf graphify-out
grep -q "Exec command .*$HOME/.local/bin/../../skill/scripts/lbo.sh\|Exec command .*$SKILL/scripts/lbo.sh" "$("$HOME/.local/bin/lbo" brief T1)" || fail "a brief made through the lbo link should name the real script"
grep -q 'Exec command .*/opt/lbo/scripts/lbo.sh' "$(LBO_SKILL_DIR=/opt/lbo "$L" brief T1)" || fail "LBO_SKILL_DIR should set the paths briefs give (Homebrew's stable path)"
pass "state dir, worktrees, brief"

A=$HOME/.agent-orchestrator/accounts/claude-0.json
tasks() { jq "$1" "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"; }
tasks '.tasks += [{"id":"T2","title":"u","role":"worker","status":"READY","deps":["T1"],"writes":["lib/**"],"test":"true","done_when":"","est_pct":2},
  {"id":"T3","title":"v","role":"worker","status":"READY","deps":[],"writes":["src/a/**"],"test":"true","done_when":"","est_pct":2}]'
"$L" finish T1 DONE >/dev/null 2>&1 && fail "finish should refuse a task that was never started"
"$L" start T2 >/dev/null 2>&1 && fail "start should refuse a task with unfinished deps"
"$L" start T1 | grep -qx 'T1 IN_PROGRESS' || fail "start"
"$L" status | grep -q 'T1  IN_PROGRESS 0m' || fail "status should show the running task"
[ "$(jq .ledger_pct "$A")" = 4 ] || fail "start should add the estimate to the ledger"
"$L" start T1 >/dev/null 2>&1 && fail "start should refuse a task that is already running"
"$L" start T3 >/dev/null 2>&1 && fail "start should refuse a task that shares a write path with a running one"
"$L" finish T1 READY >/dev/null; [ "$(jq '.tasks[0].attempts' "$P/board.json")" = 1 ] || fail "finish READY should count an attempt"
"$L" start T1 >/dev/null; "$L" finish T1 DONE 6 | grep -qx 'T1 DONE' || fail "finish"
[ "$(jq -c '.tasks[0] | [.status, .attempts, has("started_at")]' "$P/board.json")" = '["DONE",1,false]' ] || fail "finish state"
[ "$(jq .ledger_pct "$A")" = 10 ] || fail "finish should replace the estimate with the actual"
"$L" start T2 >/dev/null || fail "start after deps are done"
"$L" finish T2 PAUSED >/dev/null; [ "$(jq '.tasks[1].attempts // 0' "$P/board.json")" = 0 ] || fail "PAUSED is not an attempt"
"$L" start T2 >/dev/null; "$L" stale | grep -q '^ok' || fail "a task that just started is not stale"
tasks '.tasks[1].started_at -= 3600'
"$L" stale | grep -q '^STALE T2' || fail "stale should report a long-running task with no worktree"
tasks '.tasks[0].status = "IN_PROGRESS" | .tasks[0].started_at = (now - 3600 | floor) | .tasks[1].status = "READY"'
"$L" stale | grep -q '^ok' || fail "a long-running task with recent worktree activity is not stale"
find "$W" -type f -exec touch -t 202001010000 {} +
"$L" stale | grep -q '^STALE T1' || fail "stale should report a long-running task with no worktree activity"
tasks '.tasks[0].status = "READY"'; before=$(jq .ledger_pct "$A")
"$L" finish gate verifier DONE >/dev/null 2>&1 && fail "finish should refuse a role step that was never started"
"$L" start gate verifier | grep -qx 'gate/verifier IN_PROGRESS' || fail "start of a role step"
"$L" status | grep -q 'gate/verifier  IN_PROGRESS 0m' || fail "status should show the running role step"
[ "$(jq --argjson b "$before" '.ledger_pct - $b' "$A")" = 1 ] || fail "a role step should add its tier estimate to the ledger"
"$L" start gate verifier >/dev/null 2>&1 && fail "start should refuse a role step that is already running"
tasks '.steps[0].started_at -= 3600'; touch "$P/logs/x.log"
"$L" stale | grep -q '^ok' || fail "a role step that is writing logs is not stale"
find "$P/logs" "$P/findings" "$P/drafts" "$P/reqs" "$P/wt" -type f -exec touch -t 202001010000 {} +
"$L" stale | grep -q '^STALE gate/verifier' || fail "stale should report a role step with no activity"
"$L" finish gate verifier DONE 2 | grep -qx 'gate/verifier DONE' || fail "finish of a role step"
[ "$(jq '.steps | length' "$P/board.json")" = 0 ] || fail "a finished role step should leave the board"
"$L" start plan architect >/dev/null && "$L" finish plan architect DONE >/dev/null && "$L" start c1 architect >/dev/null || fail "architect steps"
"$L" start c2 architect >/dev/null 2>&1 && fail "start should refuse a top-tier call past the window limit"
[ "$(jq .t3_calls "$A")" = 2 ] || fail "top-tier calls should be counted"
"$L" finish c1 architect DONE >/dev/null
jq '.window_start -= 20000 | .ledger_pct = 80' "$A" > "$T/a" && mv "$T/a" "$A"
tasks '.tasks[0].status = "READY"'; "$L" start T1 >/dev/null
[ "$(jq .ledger_pct "$A")" = 4 ] || fail "the ledger should start again after the 5-hour window"
tasks '.tasks |= .[:1] | .tasks[0].status = "READY"'; rm -f "$A"
pass "start, finish, stale"

(cd "$W" && echo z >> src/a/f.txt && git commit -qam inside)
"$L" diffcheck T1 >/dev/null || fail "diffcheck should pass"
(cd "$W" && echo z >> shared.txt && git commit -qam outside)
"$L" diffcheck T1 >/dev/null 2>&1 && fail "diffcheck should reject a file outside the write paths"
(cd "$W" && git reset -q --hard HEAD~1); n0=$(git -C "$W" rev-list --count HEAD)
tasks '.tasks[0].status = "READY"'; echo c >> "$W/src/a/f.txt"
"$L" commit T1 msg >/dev/null 2>&1 && fail "commit should refuse a task that is not running"
tasks '.tasks[0].status = "IN_PROGRESS"'; echo o >> "$W/shared.txt"; git -C "$W" add shared.txt; echo n > "$W/src/a/new file.txt"; echo b > "$W/build.out"
out=$("$L" commit T1 "it's done"); echo "$out" | grep -q '^committed 2 files' && echo "$out" | grep -qx 'NOT COMMITTED, outside Allowed Write Paths: shared.txt' || fail "commit: $out"
[ "$(git -C "$W" rev-list --count HEAD)" = $((n0 + 1)) ] && [ "$(git -C "$W" show --name-only --format=%s HEAD | sort | tr '\n' '|')" = "|it's done|src/a/f.txt|src/a/new file.txt|" ] || fail "commit should hold only the allowed files"
"$L" commit T1 again >/dev/null 2>&1 && fail "commit should fail with nothing to commit"
git -C "$W" rm -q --cached src/a/f.txt; rm "$W/src/a/f.txt"; "$L" commit T1 deleted | grep -q '^committed 1 files' || fail "commit should record a deletion"
git -C "$W" checkout -q --detach; echo d > "$W/src/a/f.txt"
"$L" commit T1 detached >/dev/null 2>&1 && fail "commit should refuse a worktree that is not on the task's branch"
rm -f "$W/src/a/f.txt" "$W/build.out"; git -C "$W" checkout -q "lbo/$(jq -r .feature.id "$P/board.json")/T1"; git -C "$W" reset -q --hard
pass "file-lock check"

echo '{"rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1}},"context_window":{"used_percentage":8}}' \
  | "$L" statusline | grep -q '5h 23.5%' || fail "statusline"
[ "$(jq .used_pct "$HOME/.agent-orchestrator/accounts/claude-0.reading.json")" = 23.5 ] || fail "quota reading"
echo '{"context_window":{"used_percentage":9}}' | "$L" statusline >/dev/null
[ "$(jq -c '[.used_pct, .ctx_pct]' "$HOME/.agent-orchestrator/accounts/claude-0.reading.json")" = '[23.5,9]' ] || fail "an empty reading replaced a real one"
"$L" usage codex >/dev/null 2>&1 && fail "usage codex should fail with no session log"
mkdir -p "$HOME/.codex/sessions/2026/01/01"
{ jq -nc --arg c "$(git rev-parse --show-toplevel)" '{type: "session_meta", payload: {cwd: $c}}'
  echo '{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":12.0,"window_minutes":300,"resets_at":5}},"info":{"model_context_window":1000,"last_token_usage":{"input_tokens":250}}}}'
} > "$HOME/.codex/sessions/2026/01/01/rollout-a.jsonl"
"$L" usage codex | grep -q '5h 12.*ctx 25%' || fail "usage codex"
[ "$(jq -c '[.used_pct == 12, .resets_at, .ctx_pct]' "$HOME/.agent-orchestrator/accounts/codex-0.reading.json")" = '[true,5,25]' ] || fail "codex reading"
"$L" usage 41 >/dev/null; [ "$(jq -c '[.used_pct, .source]' "$HOME/.agent-orchestrator/accounts/claude-0.reading.json")" = '[41,"user"]' ] || fail "usage"
pass "status line and usage"

printf '#!/usr/bin/env bash\nexit 0\n' > "$T/noop"; chmod +x "$T/noop"
cp "$P/board.json" "$T/board.keep"; [ -f "$P/backlog.json" ] && cp "$P/backlog.json" "$T/backlog.keep"
echo '{"land":"manual","items":[]}' > "$P/backlog.json"
LBO_CMD=$T/noop LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 1 --unattended 2>&1 | grep -q 'needs ff or squash' || fail "--unattended should refuse manual landing"
echo '{"land":"squash","items":[]}' > "$P/backlog.json"; [ -f "$P/map.json" ] && cp "$P/map.json" "$T/map.keep"; echo '{"objectives":[]}' > "$P/map.json"
LBO_CMD=$T/noop LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 1 --unattended 2>&1 | grep -q 'needs a project map with objectives' || fail "--unattended should need objectives"
echo '{"objectives":[{"id":"O1","text":"o"}]}' > "$P/map.json"
printf '#!/usr/bin/env bash\njq -r .loop.autonomy "%s" > "%s"\n' "$P/board.json" "$T/autonomy" > "$T/look"; chmod +x "$T/look"   # as the session finds it
LBO_CMD=$T/look LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 1 --unattended >/dev/null 2>&1 || true
[ "$(cat "$T/autonomy")" = decide ] || fail "--unattended should set loop.autonomy to decide"
[ "$(jq -r .loop.autonomy "$P/board.json")" = halt ] || fail "after the run a person is there again"
cp "$T/board.keep" "$P/board.json"; rm -f "$P/backlog.json" "$P/map.json"
[ -f "$T/backlog.keep" ] && cp "$T/backlog.keep" "$P/backlog.json"; [ -f "$T/map.keep" ] && cp "$T/map.keep" "$P/map.json"
jq '.loop.status = "HALT" | .loop.note = "wrapper halt: 0 failed runs, 3 runs with no board change"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
LBO_CMD=$T/noop LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 1 2>/dev/null | grep -q "clearing the previous run's wrapper halt" || fail "a new run should clear the wrapper's own halt"
cp "$T/board.keep" "$P/board.json"
cat > "$T/notes" <<STUB
#!/usr/bin/env bash
echo note >> "$T/notes.log"
"$L" loop note "changed note \$\$"
STUB
chmod +x "$T/notes"
LBO_CMD=$T/notes LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 10 >/dev/null 2>&1 && fail "loop should halt on no progress"
[ "$(grep -c note "$T/notes.log")" = 2 ] || fail "two sessions changing only notes should stop"
[ "$(jq -r .loop.status "$P/board.json")" = HALT ] || fail "loop HALT status"
cat > "$T/done" <<STUB
#!/usr/bin/env bash
jq '.loop.status = "DONE"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
STUB
chmod +x "$T/done"; jq '.loop.status = "RUN"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
LBO_CMD=$T/done LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 1 >/dev/null || fail "loop should finish on DONE on its last turn"
printf '#!/usr/bin/env bash\nexec sleep 30\n' > "$T/hang"; chmod +x "$T/hang"
jq '.loop.status = "RUN"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
# WAIT: sleep until the recorded reset, and go on once it has passed. The stub sleep plays the time passing.
A=$HOME/.agent-orchestrator/accounts/claude-0.json; cp "$A" "$T/a.keep" 2>/dev/null || true
printf '#!/usr/bin/env bash\necho "$1" >> "%s"\njq ".resume_at = 1" "%s" > "%s" && mv "%s" "%s"\n' "$T/slept" "$A" "$T/a" "$T/a" "$A" > "$T/nap"; chmod +x "$T/nap"
for at in $(( $(date +%s) + 600 )) null; do
  rm -f "$T/slept"; jq -n --argjson t "$at" '{window_start: 1, ledger_pct: 90, t3_calls: 2, resume_at: $t}' > "$A"
  jq '.loop.status = "WAIT"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
  out=$(LBO_CMD=$T/done LBO_SLEEP_CMD=$T/nap "$SKILL/scripts/loop.sh" claude 3) || fail "loop should go on after the reset: $out"
  echo "$out" | grep -q 'the claude usage window has reset' && [ "$(jq -c '[.ledger_pct, .resume_at]' "$A")" = '[4,null]' ] || fail "a passed reset should start a new window, with only the 4% of T1, which still runs: $out"
  s=$(cat "$T/slept"); if [ "$at" = null ]; then [ "$s" = 960 ]; else [ "$s" -ge 655 ] && [ "$s" -le 660 ]; fi || fail "loop slept ${s}s for a reset at $at"
done
rm -f "$A"; [ ! -f "$T/a.keep" ] || mv "$T/a.keep" "$A"
jq '.loop.status = "RUN"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
C=$HOME/.agent-orchestrator/config.json; cp "$C" "$T/c.keep"; jq '.runtimes.claude.accounts = [{"name":"a"}]' "$T/c.keep" > "$C"
LBO_CMD=$T/done LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 1 2>&1 | grep -q "no longer used" || fail "loop should say that accounts are no longer used"
cp "$T/c.keep" "$C"; jq '.loop.status = "RUN"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
t0=$(date +%s)
LBO_CMD=$T/hang LBO_SLEEP_CMD=true LBO_TIMEOUT_S=1 LBO_POLL_S=1 "$SKILL/scripts/loop.sh" claude 1 2>&1 | grep -q 'stopping the session' || fail "loop should stop a hung session"
[ $(( $(date +%s) - t0 )) -lt 15 ] || fail "loop did not stop the hung session in time"
jq '.loop.status = "DONE"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
"$L" ref closing | cmp -s - "$SKILL/references/closing.md" && "$L" ref draft | jq -e . >/dev/null || fail "ref should print a reference file and the draft format"
"$L" ref ../SKILL >/dev/null 2>&1 && fail "ref should only print reference files"
# Permission rules match the path as typed: the skill link and the script's own path both need one
mkdir -p "$T/cc/skills" "$T/fake"; ln -sfn "$SKILL" "$T/cc/skills/lbo"
cat > "$T/fake/claude" <<'SH'
#!/bin/sh
case "$*" in
  "auth status") echo '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"pro"}' ;;
  *) echo session-ran "$@" ;;
esac
SH
chmod +x "$T/fake/claude"
perm() { jq -n '{permissions: {allow: $ARGS.positional}}' --args "$@" > "$T/cc/settings.json"
  jq '.loop.status = "RUN"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
  PATH="$T/fake:$PATH" CLAUDE_CONFIG_DIR="$T/cc" LBO_SLEEP_CMD=true "$SKILL/scripts/loop.sh" claude 1 2>&1 || true; }
out=$(perm "Bash($SKILL/scripts/lbo.sh:*)")
echo "$out" | grep -qF "\"Bash($T/cc/skills/lbo/scripts/lbo.sh:*)\"" || fail "loop should ask for a rule for the skill link's path"
echo "$out" | grep -q session-ran && fail "loop should not start a session without both rules"
perm "Bash($SKILL/scripts/lbo.sh:*)" "Bash($T/cc/skills/lbo/scripts/lbo.sh:*)" "Bash(git add:*)" | grep -q session-ran || fail "loop should start with both rules"
perm "Bash(*/lbo.sh *)" | grep -q session-ran || fail "loop should accept a wildcard rule"
perm "Bash" | grep -qF "Edit(/$(cd "$SKILL" && pwd -P)/**)" || fail "loop sessions should not be able to edit the skill"
jq '.loop.status = "DONE"' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
pass "loop driver"

echo '{"items":[{"id":"R04","title":"a","status":"DONE","method":"manual","result":{"quota_pct":23,"human_stops":3}},
  {"id":"R05","title":"b","status":"PENDING","deps":[],"result":null}]}' > "$P/backlog.json"
"$L" status | grep -q 'backlog: 1 pending, 1 done' || fail "backlog in status"
"$L" report | grep -q '^R04 *manual *23' || fail "report"
pass "backlog and report"

echo '{"roles":{"docs":"always"},"items":[
  {"id":"R01","title":"Import","status":"DONE","deps":[],"writes":["src/a/f.txt"],"result":null},
  {"id":"R02","title":"Offline","status":"DONE","deps":["R01"],"writes":["shared.txt"],"result":null},
  {"id":"R03","title":"Export","status":"PENDING","deps":["R02"],"writes":["src/a/f.txt","shared.txt"],"size":"S","result":null}]}' > "$P/backlog.json"
"$L" map-seed | grep -q '3 features, 2 links' || fail "map-seed"
"$L" roles R03 | grep -q '^validator  *no ' || fail "roles: validator should be off for an S item"
"$L" roles R03 | grep -q '^docs  *yes ' || fail "roles: project override"
cat > "$P/drafts/R04.json" <<DRAFT
{"item":{"id":"R04","title":"Sync","size":"L","tags":["security"],"feature":"F-R04","deps":["R03"],"writes":["shared.txt"],"checks":["true"]},
 "map":{"features":[{"id":"F-R04","name":"Sync","status":"planned","modules":["shared.txt"]}],"links":[{"from":"R04","to":"R02","type":"conflicts"}]},
 "effects":[{"id":"R01","action":"reverify","why":"a"},{"id":"R03","action":"update","why":"b"},{"id":"R02","action":"replace","why":"c"}]}
DRAFT
"$L" impact R04 | grep -q 'R02 (DONE) Offline: shared.txt' || fail "impact"
"$L" accept R04 >/dev/null 2>&1 && fail "accept should need the requirement text"
echo text > "$P/reqs/R04.md"
"$L" accept R04 >/dev/null 2>&1 && fail "accept should refuse a replace without the confirmation flag"
"$L" accept R04 --confirmed-replace >/dev/null || fail "accept"
[ "$(jq -r '[.items[] | "\(.id)=\(.status)"] | join(" ")' "$P/backlog.json")" = "R01=DONE R02=REPLACED R03=NEEDS_UPDATE R04=PENDING" ] || fail "accept effects"
[ "$(jq -c '.items[] | select(.id == "R04") | .reverify' "$P/backlog.json")" = '["R01"]' ] || fail "reverify list"
[ "$(jq -r '.features[] | select(.id == "F-R02") | .status' "$P/map.json")" = replaced ] || fail "map feature status"
"$L" roles R04 | grep -q '^security  *yes ' || fail "roles: tagged reviewer"
[ "$("$L" request "undo the last import")" = R05 ] || fail "request should take the next free id"
[ "$(echo "from stdin" | "$L" request)" = R06 ] || fail "request should skip ids that already have a draft"
"$L" status | grep -q 'requests waiting for add (not in the backlog yet): R05 R06' || fail "status should list waiting requests"
jq -n '{item: {id: "R05", title: "Undo", before: "R04", deps: [], writes: []}}' > "$P/drafts/R05.json"; echo text > "$P/reqs/R05.md"
"$L" accept R05 | grep -q 'placed before R04' || fail "accept with before"
[ "$(jq -r '[.items[].id] | join(" ")' "$P/backlog.json")" = "R01 R02 R03 R05 R04" ] || fail "accept should insert before the named item"
[ "$(jq -c '.items[] | select(.id == "R04") | .deps' "$P/backlog.json")" = '["R03","R05"]' ] || fail "the item placed after should depend on the new one"
jq -n '{item: {id: "R06", title: "x", before: "R01"}}' > "$P/drafts/R06.json"; echo text > "$P/reqs/R06.md"
"$L" accept R06 >/dev/null 2>&1 && fail "accept should refuse to place an item before a finished one"
rm "$P/drafts/R06.json" "$P/reqs/R06.md" "$P/drafts/R06.request.md"
"$L" roles R04 | grep -q '^architect  *yes ' || fail "roles: architect for an L item"
grep -q 'Impact command' "$("$L" brief R05 analyst)" || fail "analyst brief"
jq '.objectives = [{"id":"O1","name":"Safe"},{"id":"O2","name":"Fast"}] | .features |= map(if .id == "F-R01" then .objectives = ["O1"] else . end)' "$P/map.json" > "$P/drafts/map.json"
"$L" map-set | grep -q '2 objectives' || fail "map-set"
"$L" coverage > "$T/cov"; grep -A1 '^O1  Safe' "$T/cov" | grep -q '██████████  1 of 1 done' || fail "coverage: $(cat "$T/cov")"
grep -q '^    ✓ done      R01 ' "$T/cov" || fail "coverage should name what serves an objective"
grep -A1 '^O2  Fast' "$T/cov" | grep -q 'no feature serves this objective yet' || fail "coverage gap"
grep -q '^Objectives  1 of 2 done, 0 with work left, 1 with no feature' "$T/cov" || fail "coverage summary"
# In a terminal the same lines are laid out for a person (LBO_VIEW=1 does that here); in a pipe agents get them as they were.
view() { LBO_VIEW=1 "$L" "$@" > "$T/view" 2>&1 || fail "$1 for a person (exit $?): $(cat "$T/view")"; }
seen() { grep -qE -- "$1" "$T/view" || fail "the view should have '$1': $(cat "$T/view")"; }
view status; seen '^Backlog   [0-9]+ pending'; seen '^  ○ waiting   R04 +Sync'; ! grep -q 'lbo\.sh\|null' "$T/view" || fail "status for a person"
"$L" status | grep -q '^  R04  PENDING  Sync' || fail "status in a pipe should stay as it is"
view report; seen '^Finished requirements'; seen '^  R01 .*[^ ]$'; view roles R04; seen '✓ runs +security +with the tag security'
view impact --files shared.txt; seen '^Requirements that change the same files'; seen '^Features in those files'
[ ! -e "$P/drafts/map.json" ] || fail "an installed map draft should not wait any longer"
[ "$("$L" map | sed -n 1p)" = "Map    2 objectives, 4 features, 0 rules" ] || fail "map: $("$L" map)"
"$L" map > "$T/view"; seen 'R05 has no feature: Undo'; "$L" map refresh > "$T/view" || fail "map refresh"; "$L" map > "$T/view"; seen '^It agrees with the backlog'
"$L" map refresh > "$T/view"; seen 'nothing to change'; "$L" map-set > "$T/view" 2>&1 && fail "map-set without a draft"; seen 'there is no new map to install'
view roles; seen 'Claude +Codex'; seen 'worker +for every requirement +sonnet +gpt'
view projects; seen '^  loop '; view doctor; seen 'ready: '; view decisions open; seen '^no decisions'
LBO_VIEW=1 "$L" impact NOPE > "$T/view" 2>&1 && fail "the view should keep the exit code of the command"; seen 'no draft'
cp "$P/board.json" "$T/board.keep"; "$L" loop note $'first\na new line' >/dev/null; view status
seen '^a new line$'   # a line that the view does not know is shown as it is
cp "$T/board.keep" "$P/board.json"
for c in wt brief commit try rollback park exec diffcheck impact; do "$L" $c > "$T/view" 2>&1 && fail "$c without arguments"; seen '^lbo: usage: '; done
LBO_VIEW='' "$L" help | sed -n 's/^  \([a-z][a-z-]*\)  */&/p' | grep -v '^  lbo-loop' | awk 'length($0) > 104 { print; bad = 1 } END { exit bad }' > "$T/view" || fail "help lines should be short: $(cat "$T/view")"
(cd / && "$L" path >/dev/null 2>&1) && fail "path should fail outside a git repo"
(cd "$T" && "$L" path 2>&1 | grep -q 'there is one in ./my repo') || fail "path should name the repo below a parent folder"
LBO_HOME="$PWD/.state" "$L" path >/dev/null 2>&1 && fail "path should refuse a state home inside the repo"
[ ! -e .state ] || fail "a state home was created inside the repo"
rmdir "$P/findings" && "$L" path >/dev/null && [ -d "$P/findings" ] || fail "missing state folders should be recreated"
[ "$(ls "$HOME/.agent-orchestrator/projects" | wc -l | tr -d ' ')" = 1 ] || fail "a stray project folder was created"
pass "roles, map, impact, accept"

jq --arg b "$(git rev-parse HEAD)" '.feature.base = $b | .feature.writes = ["src/a/**"] | .tasks = [{"id":"S1","title":"s",
    "role":"worker","status":"READY","deps":[],"wt":"_int","writes":["src/a/**"],"test":"true","done_when":"","est_pct":4}]' \
  "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
I=$("$L" wt _int)
grep -q 'Commit to branch: lbo/f1/integration' "$("$L" brief S1)" || fail "serial brief"
(cd "$I" && mkdir -p src/a/tests && printf 'assert a\nassert b\n' > src/a/tests/t.txt && git add . && git commit -qm addtest)
"$L" testdiff | grep -q '^none' || fail "testdiff should ignore an added test"
(cd "$I" && printf 'assert a\n' > src/a/tests/t.txt && git commit -qam weaken)
"$L" testdiff >/dev/null && fail "testdiff should flag a removed assertion"
"$L" testdiff | grep -q 't.txt: assert b' || fail "testdiff should list the removed line"
"$L" testdiff all | grep -q '^none' || fail "testdiff all should not list a test the requirement itself added"
(cd "$I" && printf 'assert a\nassert c\nassert d\n' > src/a/tests/t.txt && git commit -qam more)
(cd "$I" && printf 'assert c\nassert d\nassert a\n' > src/a/tests/t.txt && git commit -qam moved)
"$L" testdiff | grep -q '^none' || fail "testdiff should not list a line that only moved"
cp "$P/board.json" "$T/board.keep"
jq --arg b "$(git -C "$I" rev-parse HEAD)" '.feature.base = $b' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
(cd "$I" && printf 'assert d\nassert a\n' > src/a/tests/t.txt && git commit -qam drop-c)
"$L" decide f1-testdiff "ok?" "b. PARK" "why" >/dev/null; "$L" testdiff all >/dev/null && fail "a PARK must not approve test lines"
"$L" decide --by person f1-testdiff "ok?" "a. APPROVE the lines" "why" >/dev/null
"$L" testdiff all | grep -q '^none new' || fail "testdiff all should not ask again about approved lines"
"$L" testdiff | grep -q '^none new' || fail "testdiff should not ask again about an approved commit"
(cd "$I" && printf 'assert a\n' > src/a/tests/t.txt && git commit -qam drop-d)
"$L" testdiff >/dev/null && fail "testdiff should list a line changed after the approval"
o=$("$L" testdiff all) && fail "testdiff all should list a line changed after the approval"
case $o in *"assert c"*) fail "testdiff all listed an approved line" ;; *"assert d"*) ;; *) fail "testdiff all missed a new line" ;; esac
(cd "$I" && printf 'assert c\nassert d\nassert a\n' > src/a/tests/t.txt && git commit -qam restore)
mv "$T/board.keep" "$P/board.json"; rm -f "$P/decisions.jsonl"
jq '.nfr = [{"id":"N1","kind":"security","rule":"keep the guard"}]' "$P/map.json" > "$T/m" && mv "$T/m" "$P/map.json"
tasks '.tasks += [{"id":"F4","title":"fix","role":"worker","status":"READY","deps":[],"wt":"_int","writes":["src/a/**"],"test":"true","done_when":"","est_pct":2,"fix":4}]'
grep -q 'Rule N1 (security): keep the guard' "$("$L" brief F4)" || fail "a worker brief should carry the project rules"
grep -q 'Dispatch at high effort' "$("$L" brief F4)" || fail "a late fix round should ask for high effort"
"$L" start F4 >/dev/null 2>&1 && fail "fix round 4 should need an Architect review first"
grep -q 'fixreview-f1-F4.md' "$("$L" brief F4 architect)" || fail "architect fix-review brief"
"$L" start F4 architect >/dev/null && "$L" finish F4 architect DONE >/dev/null && "$L" start F4 >/dev/null || fail "fix round 4 after the review"
"$L" finish F4 DONE >/dev/null; tasks '.tasks |= map(select(.id != "F4"))'
(cd "$I" && "$L" exec masked 'false | cat' >/dev/null) && fail "exec should return the real exit code of a piped command"
[ -f "$P/logs/f1-masked.log" ] || fail "exec should save the log under the requirement's name"
(cd "$I" && "$L" exec -n 2 twice true | grep -qx PASS) || fail "exec -n"
(cd "$I" && "$L" exec f1-named true | grep -q 'logs/f1-named.log') || fail "exec should not repeat the requirement id in a log name"
(cd "$I" && "$L" exec mk 'd=$(mktemp -d); rmdir "$d"' | grep -q '^note: ') || fail "exec should warn about a new temporary folder per run"
set +e; out=$(cd "$I" && LBO_MIN_S=1 "$L" exec --quiet 2 hung 'echo go; sleep 47.'"$$"); rc=$?; set -e
[ "$rc" = 124 ] && printf '%s\n' "$out" | grep -q 'TIMEOUT (exit 124): no output for 2m' || fail "exec should stop a check that goes quiet"
sleep 1; pgrep -f "sleep 47\.$$\$" >/dev/null && fail "exec should stop the whole process group of a hung check"
set +e; (cd "$I" && LBO_MIN_S=1 "$L" exec --max 3 long 'while :; do echo x; sleep 0.3; done' >/dev/null); rc=$?; set -e
[ "$rc" = 124 ] && grep -q 'TIMEOUT.*past the 3m limit' "$P/logs/f1-long.log" || fail "exec should stop a check past its time limit"
ls "$P"/logs/*.run >/dev/null 2>&1 && fail "exec should remove its running record when the check ends"
"$L" watch | grep -qx 'no check running' || fail "watch with nothing running"
"$L" start S1 >/dev/null
(cd "$I" && "$L" exec -n 2 again true >/dev/null 2>&1) && fail "exec should refuse repeated runs in a task that is not a fix task"
grep -q 'BACKGROUND: none' "$("$L" brief S1)" && grep -q 'If S1 is not listed as IN_PROGRESS, stop at once' "$("$L" brief S1)" || fail "a brief should say how to end and what to do when resumed"
(cd "$I" && "$L" exec ui 'for i in 1 2 3 4; do echo "Test Case '"'"'-[A b]'"'"' passed (0.1 seconds)."; sleep 1; done' >/dev/null) & sleep 2
w=$("$L" watch); printf '%s\n' "$w" | grep -q '^RUNNING f1-ui .*tests [1-4] passed 0 failed' || { echo "$w"; fail "watch should show a running check and its test count"; }
"$L" stale 0 | grep -q '^CHECKING S1: f1-ui' || fail "stale should count a running check as activity"
"$L" finish S1 DONE >/dev/null 2>&1 && fail "finish should refuse DONE while the task's check is still running"
wait
jq '.check_runs_max = 2' "$HOME/.agent-orchestrator/config.json" > "$T/c" && cp "$T/c" "$HOME/.agent-orchestrator/config.json"
(cd "$I" && "$L" exec one true >/dev/null) || fail "a task's second check run"
(cd "$I" && "$L" exec two true >/dev/null 2>&1) && fail "exec should refuse a check run past check_runs_max"
jq 'del(.check_runs_max)' "$T/c" > "$HOME/.agent-orchestrator/config.json"; "$L" finish S1 PAUSED >/dev/null
# File times must read right with GNU stat too (Linux, CI), whose `stat -f` prints file system details instead of
# failing. On macOS with coreutils installed, run the timing checks once with GNU stat first on the PATH.
if command -v gstat >/dev/null && ! stat -c %Y . >/dev/null 2>&1; then
  mkdir -p "$T/gnu"; ln -s "$(command -v gstat)" "$T/gnu/stat"
  set +e; out=$(cd "$I" && PATH=$T/gnu:$PATH LBO_MIN_S=1 "$L" exec --quiet 2 gnu 'echo go; sleep 46' 2>&1); rc=$?; set -e
  [ "$rc" = 124 ] && printf '%s\n' "$out" | grep -q 'no output for 2m' || fail "exec with GNU stat: $out"
  (cd "$I" && PATH=$T/gnu:$PATH "$L" exec gnu-ui 'echo one; sleep 3' >/dev/null) & sleep 1
  PATH=$T/gnu:$PATH "$L" watch | grep -q '^RUNNING f1-gnu-ui .*last output [0-9]s ago' || fail "watch with GNU stat"
  wait; echo "ok   file times with GNU stat"
else
  echo "skip file times with GNU stat (macOS without coreutils' gstat; Linux and CI use GNU stat natively)"
fi
"$L" backlog project '{"roles":{"validator":"always","docs":"always"}}' >/dev/null
"$L" gate | grep -q 'next: TESTS' || fail "gate should start at TESTS when the validator is on"
"$L" gate | grep -q 'when OPEN is done: lbo.sh gate next' || fail "gate should say how to go on"
"$L" gate next >/dev/null 2>&1 && fail "gate should not advance with unfinished tasks"
"$L" start S1 >/dev/null; "$L" finish S1 DONE >/dev/null
"$L" gate skip VERIFY >/dev/null 2>&1 && fail "gate should refuse to skip VERIFY"
"$L" gate skip TESTS >/dev/null; "$L" gate | grep -q 'next: VERIFY .*skipped by the person: TESTS' || fail "gate skip"
"$L" gate next | grep -qx 'gate: VERIFY' || fail "gate next"
"$L" gate | grep -q 'do: lbo.sh verify' || fail "gate should print the commands for the step"
"$L" gate | grep -q 'next: DOCS' || fail "gate should go to DOCS when the project switched it on"
(cd "$I" && echo s >> src/a/f.txt && git commit -qam serial)
"$L" diffcheck _int >/dev/null || fail "diffcheck _int should pass"
(cd "$I" && echo s >> shared.txt && git commit -qam stray)
"$L" diffcheck _int >/dev/null 2>&1 && fail "diffcheck _int should reject a file outside the requirement"
(cd "$I" && git reset -q --hard HEAD~1)
echo dirty >> shared.txt
"$L" land ff >/dev/null 2>&1 && fail "land should refuse a dirty checkout"
git checkout -q shared.txt
jq '.items = ((.items // []) | map(select(.id != "f1"))) + [{"id":"f1","title":"f","kind":"refactor","status":"ACTIVE","deps":[]}]' "$P/backlog.json" > "$T/bl" && mv "$T/bl" "$P/backlog.json"
"$L" land ff | grep -q '^landed f1' || fail "land"
[ "$(git log -1 --format=%s)" = serial ] || fail "land did not fast-forward"
[ "$(git for-each-ref --format='%(refname:short)' refs/heads/lbo)" = lbo/f1/T1 ] || fail "land should keep only the task branch that was never merged"
"$L" projects | grep -q 'loop=' || fail "projects"
pass "serial path, land, projects"

git rev-parse -q --verify refs/tags/lbo/f1 >/dev/null || fail "land should tag a checkpoint"
[ "$(jq -r '.items[] | select(.id == "f1") | .checkpoint.after' "$P/backlog.json")" = "$(git rev-parse HEAD)" ] || fail "land should record the checkpoint"
jq '(.items[] | select(.id == "f1")).status = "DONE"' "$P/backlog.json" > "$T/bl" && mv "$T/bl" "$P/backlog.json"
landed=$(git rev-parse HEAD); echo dirty >> shared.txt
"$L" try f1 | head -1 | grep -qx "$P/try" && [ "$(git -C "$P/try" rev-parse HEAD)" = "$landed" ] || fail "try should open the landed version, even with a dirty checkout"
touch "$P/try/build.out"; "$L" try f1 --before >/dev/null
[ "$(git -C "$P/try" rev-parse HEAD)" = "$(jq -r '.items[] | select(.id == "f1") | .checkpoint.before' "$P/backlog.json")" ] && [ -f "$P/try/build.out" ] || fail "try --before should switch versions and keep build output"
"$L" try HEAD >/dev/null && "$L" try nosuch >/dev/null 2>&1 && fail "try should refuse an unknown version"
[ "$(git rev-parse HEAD)" = "$landed" ] || fail "try should not move the checkout"
"$L" try --done >/dev/null && [ ! -d "$P/try" ] || fail "try --done"
git update-ref refs/remotes/origin/x "$landed"; git checkout -q shared.txt
"$L" rollback f1 --reset 2>&1 | grep -q 'already pushed' || fail "rollback --reset should refuse a pushed requirement"
git update-ref -d refs/remotes/origin/x; echo dirty >> shared.txt
"$L" rollback f1 >/dev/null 2>&1 && fail "rollback should refuse a dirty checkout"
git checkout -q shared.txt
"$L" rollback f1 | grep -q '^rolled back f1' || fail "rollback"
git log -1 --format=%s | grep -q '^Revert' || fail "rollback should revert the requirement's commits"
[ "$(jq -r '.items[] | select(.id == "f1") | .status' "$P/backlog.json")" = ROLLED_BACK ] || fail "rollback should mark the item"
"$L" rollback f1 --reset >/dev/null 2>&1 && fail "rollback --reset should refuse when commits came after"
"$L" report | grep -q 'rolled back  f1' || fail "report should list a rolled-back item"
git reset -q --hard "$landed"; git tag -d lbo/f1 >/dev/null
jq '.feature.id = "f2" | .feature.base = "'"$landed"'" | .tasks = []' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
jq '.items += [{"id":"f2","title":"g","status":"ACTIVE","deps":[]}]' "$P/backlog.json" > "$T/bl" && mv "$T/bl" "$P/backlog.json"
I2=$("$L" wt _int); echo wip >> "$I2/shared.txt"; mkdir -p "$I2/.build"; echo o > "$I2/.build/out"
out=$("$L" park "needs the person: test reason"); printf '%s\n' "$out" | grep -q '^parked f2' || fail "park"
printf '%s\n' "$out" | grep -q '^not kept (untracked, e.g. build output): .build/out' || fail "park should not commit untracked build output"
[ "$(jq -r '.items[] | select(.id == "f2") | .status' "$P/backlog.json")" = PARKED ] && [ -f "$P/parked/f2.board.json" ] || fail "park should mark the item and keep the board"
[ "$(git log -1 --format=%s lbo/f2/integration)" = "WIP f2 (parked): needs the person: test reason" ] || fail "park should keep unfinished work on the branch"
[ -z "$(jq -r .feature.id "$P/board.json")" ] && [ ! -d "$P/wt/_int" ] || fail "park should free the board and the worktree"
"$L" report | grep -q 'parked   f2: needs the person' || fail "report should list a parked item"
git branch -q -D lbo/f2/integration
"$L" start D1 decider >/dev/null; grep -q 'findings/ask-D1.md' "$("$L" brief D1 decider)" || fail "decider brief"
echo "no header" > "$P/findings/decision-D1.md"
"$L" finish D1 decider DONE >/dev/null 2>&1 && fail "finish should need a Decision: line from the Decider"
printf 'Decision: accept\nLimit: none\nreasons\n' > "$P/findings/decision-D1.md"
"$L" finish D1 decider DONE | grep -q '^decision D1: accept' || fail "finish should log the decision"
"$L" report | grep -q '^decisions: 1 taken for you, 0 stopped at a hard limit, 0 waiting for you' || fail "report should count decisions"
"$L" decide f1-scope "Free or paid exports?" "ASK: Should exporting be free or paid?" "a business choice" >/dev/null
"$L" decisions open | grep -q 'Should exporting be free or paid' || fail "decisions should list a question waiting for the person"
"$L" decide --by person f1-scope "Free or paid exports?" "free" "simpler" >/dev/null
"$L" decisions open | grep -q 'Should exporting be free or paid' && fail "an answered question should no longer wait"
"$L" decisions | grep -q 'person  f1-scope' || fail "decisions should show who decided"
jq '.feature.id = "f3" | .feature.base = "'"$landed"'" | .tasks = [{"id":"R1","title":"r","role":"worker","status":"READY","deps":[],"wt":"_int","writes":["src/a/**"],"test":"true","done_when":"","est_pct":1}]' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
I3=$("$L" wt _int)
LBO_OWNER_PID=$$ "$L" start R1 >/dev/null; "$L" recover --check | grep -qx 'ok: no orphaned work' || fail "work whose session is alive is not orphaned"
"$L" finish R1 READY >/dev/null
sleep 1   # recover counts commits from the second the task started; the commits above must be older
sleep 30 & dp=$!; LBO_OWNER_PID=$dp "$L" start R1 >/dev/null; kill "$dp"; wait "$dp" 2>/dev/null || true
"$L" status | grep -q '^ORPHAN R1: its session ended' || fail "status should show orphaned work"
"$L" recover | grep -q '^recovered R1 (its session ended): READY' || fail "recover should return orphaned work with no commits to READY"
sleep 30 & dp=$!; LBO_OWNER_PID=$dp "$L" start R1 >/dev/null; kill "$dp"; wait "$dp" 2>/dev/null || true
sleep 1; (cd "$I3" && echo r >> src/a/f.txt && git commit -qam "R1 work")
"$L" recover | grep -q '^recovered R1 (its session ended): PAUSED' || fail "recover should pause orphaned work that left commits"
jq -e '.tasks[0].handoff.done[0] | test("R1 work")' "$P/board.json" >/dev/null || fail "recover should hand off the commits to verify"
"$L" clean >/dev/null; git branch -q -D lbo/f3/integration; jq '.feature.id = "" | .tasks = []' "$P/board.json" > "$T/b" && mv "$T/b" "$P/board.json"
pass "checkpoints, rollback, park, decisions, recover"

# Commands at the same time: every one is recorded, and a lock left by a dead command does not stop the next.
cp "$P/board.json" "$T/board.keep"
cp "$C" "$T/c.keep"; jq '.runtimes.claude.max_parallel = 8' "$T/c.keep" > "$C"; "$L" usage 1 >/dev/null   # this is about the lock, not the limits
for i in 1 2 3 4 5 6 7 8; do "$L" start "C$i" analyst >/dev/null 2>"$T/c$i" & done; wait
[ "$(jq '.steps | length' "$P/board.json")" = 8 ] || fail "eight starts at once should all be on the board: $(cat "$T"/c?)"
sleep 0 & dp=$!; wait "$dp"; ln -s "$dp" "$HOME/.agent-orchestrator/.lock"
for i in 1 2 3 4 5 6 7 8; do "$L" finish "C$i" analyst DONE >/dev/null 2>"$T/c$i" & done; wait
[ "$(jq '.steps | length' "$P/board.json")" = 0 ] || fail "eight finishes at once, after a dead command's lock: $(cat "$T"/c?)"
[ ! -L "$HOME/.agent-orchestrator/.lock" ] && [ -z "$(find "$HOME/.agent-orchestrator" -name '*.tmp*')" ] || fail "the lock or a temp file was left behind"
mv "$T/board.keep" "$P/board.json"; mv "$T/c.keep" "$C"
pass "commands at the same time"

"$L" clean >/dev/null
[ -z "$(git status --porcelain)" ] || fail "target repo is not clean: $(git status --porcelain)"
pass "target repo left clean"

"$L" init >/dev/null 2>&1 || fail "init"
"$L" doctor | grep -q '^ready: yes' || fail "doctor"
[ ! -e .git/hooks/post-commit ] && [ ! -d graphify-out ] || fail "init should leave the graph and hooks opt-in"
[ -z "$(git status --porcelain)" ] || fail "init polluted the repo: $(git status --porcelain)"
pass "onboarding without graph hooks"

# The index for people and agents who change lbo: its parts cover the whole file, and one command can be printed alone.
for f in scripts/lbo.sh tests/smoke.sh SKILL.md core/src/model.rs core/src/cmd/worktrees.rs; do
  [ "$("$SKILL/tools/code.sh" list "$SKILL/$f" | awk 'NR > 1 { sub("b", "", $2); t += $2 } END { print t }')" -eq "$(wc -c < "$SKILL/$f")" ] \
    || fail "tools/code.sh list does not cover all of $f"
done
out=$("$SKILL/tools/code.sh" show "$SKILL/core/src/cmd/worktrees.rs" clean)
case $out in *'remove_dir_all(repo.state.join("graph-int"))'*) ;; *) fail "tools/code.sh show should print the clean command" ;; esac
case $out in *"fn try_version"*) fail "tools/code.sh show printed more than the clean command" ;; esac
pass "code index"
# tests/state.sh runs its tests in processes of their own: one that fails, ends early or is killed must fail the whole run and be named.
mkdir -p "$T/self/tests"; cp -R "$SKILL/scripts" "$SKILL/templates" "$T/self/"
{ sed -n '1,/^# ---- at the same time/p' "$SKILL/tests/state.sh"
  # shellcheck disable=SC2016
  printf '%s\n' 't_good() { fresh; ok loop note x; }' 't_wrong() { fresh; same 1 2 "one"; }' 't_early() { fresh; exit 0; }' 't_dies() { fresh; false; }' 't_killed() { kill -9 $$; }' \
    't_subshell() { (fail "failed in a subshell"); }' \
    't_hung() { [ -n "${SELF_HANG:-}" ] || return 0; sleep 60 & echo "$!" > "$SELF_HANG"; wait; }'
  sed -n '/^# ---- run them/,$p' "$SKILL/tests/state.sh"; } > "$T/self/tests/state.sh"; chmod +x "$T/self/tests/state.sh"
self() { LBO_CORE=${LBO_CORE:-$SKILL/core/target/release/lbo-core} "$T/self/tests/state.sh" > "$T/self/out" 2>&1; }
for n in 1 4; do
  JOBS=$n self && fail "tests/state.sh with JOBS=$n should fail when a test does"
  [ "$(sed -n 's/^7 tests with .*, 5 failed: \([a-z ]*\)  (.*/\1/p' "$T/self/out" | tr ' ' '\n' | sort | xargs)" = "dies early killed subshell wrong" ] && grep -q '^ok   good' "$T/self/out" || { cat "$T/self/out"; fail "tests/state.sh with JOBS=$n should name the five tests that failed"; }
done
JOBS=4 LBO_CASE_TIMEOUT=3 SELF_HANG="$T/self/hung" self && fail "a case that times out must fail the suite"
grep -q '^state: hung timed out after 3s' "$T/self/out" && grep -q '^FAIL hung:' "$T/self/out" || fail "the timed-out case should be named"
pid=$(cat "$T/self/hung")
child_running() {
  kill -0 "$pid" 2>/dev/null || return 1
  # A Linux runner may still show a zombie while its init process reaps it.
  [ ! -r "/proc/$pid/stat" ] || ! awk '$3 == "Z" { found = 1 } END { exit !found }' "/proc/$pid/stat" 2>/dev/null
}
for _ in $(seq 10); do
  child_running || break
  sleep 0.1
done
child_running && fail "the timed-out case left a child running"
ONLY=early self && fail "a test that ends early should fail alone too"; ONLY=good self || fail "a good test should pass alone"; ONLY=nope self && fail "an unknown test should fail"
pass "tests/state.sh notices every failure"
"$SKILL/tests/release.sh" || fail "tests/release.sh"
echo "all smoke tests passed"
