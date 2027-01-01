#!/usr/bin/env bash
# Exercise an installed-version upgrade without visiting the user's own config or agents.
set -eu
export LC_ALL=C GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 LBO_NO_UPDATE_CHECK=1
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars) LBO_SKILL_DIR LBO_LOOP_SESSION
D=$(cd "$(dirname "$0")/.." && pwd -P)
export LBO_CORE=${LBO_CORE:-$D/core/target/release/lbo-core}
[ -x "$LBO_CORE" ] || { echo 'config-upgrade: build lbo-core first' >&2; exit 1; }
T=$(mktemp -d); export T
driver=
trap 'touch "$T/release"; if [ -n "$driver" ]; then kill -TERM "$driver" 2>/dev/null || true; wait "$driver" 2>/dev/null || true; fi; rm -rf "$T"' EXIT
export HOME=$T/user LBO_HOME=$T/state CLAUDE_CONFIG_DIR=$T/user/.claude CODEX_HOME=$T/user/.codex
export LBO_POLL_S=1 LBO_CMD=$T/session
mkdir -p "$HOME/.claude" "$HOME/.codex" "$T/install"
cp -R "$D/SKILL.md" "$D/scripts" "$D/templates" "$T/install/"
export L=$T/install/scripts/lbo.sh
loop=$T/install/scripts/loop.sh
defaults=$T/install/templates/config.json
cfg=$LBO_HOME/config.json
worker=$HOME/.claude/agents/lbo-worker.md
verifier=$HOME/.claude/agents/lbo-verifier.md
codex=$HOME/.codex/agents/lbo-worker.toml
fail() { echo "config-upgrade: $*" >&2; [ ! -f "$T/out" ] || cat "$T/out" >&2; exit 1; }
edit() { jq "$1" "$2" > "$T/edit"; mv "$T/edit" "$2"; }

git init -q "$T/project"
cd "$T/project"
"$L" setup > "$T/out"
[ "$(cat "$cfg")" = '{}' ] && [ ! -e "$cfg.lbo-bak" ] || fail 'setup should start with empty overrides'
"$L" check | grep -qx ok || fail 'fresh agents should match their defaults'

# Simulate a home previously populated by the old setup. An explicit legacy model pin
# equal to the previous default is indistinguishable from an unedited copied value.
rm "$LBO_HOME/.config-overrides"
printf '%s\n' '{"runtimes":{"claude":{"plan_scale":2}},"models":{"t2":{"claude":"sonnet"}},"custom":{"kept":true}}' > "$cfg"
cp "$cfg" "$T/legacy"
edit '.models.t2.claude = "upgraded-sonnet" | .models.t2.codex = "upgraded-codex" | .runtimes["release-runtime"] = .runtimes.claude' "$defaults"
printf '\nlocal change\n' >> "$verifier"
cp "$verifier" "$T/custom"
rm "$HOME/.codex/.lbo-generated/lbo-architect.toml"
printf '\nunknown change\n' >> "$HOME/.codex/agents/lbo-architect.toml"
cp "$HOME/.codex/agents/lbo-architect.toml" "$T/unknown"

if "$L" check > "$T/out"; then fail 'check should report stale and locally changed roles'; fi
grep -q 'kept existing:' "$T/out" || fail 'check should explain which files differ'
[ ! -e "$cfg.lbo-bak" ] || fail 'check should not migrate settings'
grep -q '^model = "gpt-6.2-sol"' "$codex" || fail 'check should not refresh files'
"$L" setup > "$T/out"
cmp -s "$cfg.lbo-bak" "$T/legacy" || fail 'the legacy backup should retain exact bytes'
jq -e --slurpfile original "$T/legacy" '. == ($original[0] | .runtimes.claude.max_parallel = null)' "$cfg" >/dev/null ||
  fail 'legacy migration should preserve pinned values and the uncapped runtime'
grep -qx 'model: sonnet' "$worker" || fail 'legacy model pin should survive the upgrade'
grep -qx 'model = "upgraded-codex"' "$codex" || fail 'untouched nested default should upgrade'
cmp -s "$verifier" "$T/custom" || fail 'changed generated role was overwritten'
cmp -s "$HOME/.codex/agents/lbo-architect.toml" "$T/unknown" || fail 'untracked existing role was overwritten'
"$L" loop runtime release-runtime > "$T/out" || fail 'core should see a new runtime from installed defaults'

# The loop startup refreshes old generated files before taking its reservation. A second
# upgrade cannot refresh roles until that reservation is released.
jq 'del(.models.t2.claude)' "$cfg" > "$T/edit"; mv "$T/edit" "$cfg"
cat > "$LBO_CMD" <<'SH'
#!/bin/sh
touch "$T/running"
while [ -d "$T" ] && [ ! -f "$T/release" ]; do sleep 0.1; done
exec "$L" loop done finished
SH
chmod +x "$LBO_CMD"
"$loop" claude 1 > "$T/driver" 2>&1 & driver=$!
for _ in $(seq 100); do [ ! -e "$T/running" ] || break; sleep 0.1; done
[ -e "$T/running" ] || { cat "$T/driver" >&2; fail 'driver never reached its session'; }
grep -qx 'model: upgraded-sonnet' "$worker" || { cat "$T/driver" >&2; fail 'driver startup did not refresh the released override'; }
edit '.models.t2.claude = "next-sonnet"' "$defaults"
"$L" setup > "$T/out"
grep -q 'role refresh deferred' "$T/out" || fail 'setup did not report the live driver'
grep -qx 'model: upgraded-sonnet' "$worker" || fail 'setup changed a role while a driver was running'
touch "$T/release"; wait "$driver" || { cat "$T/driver" >&2; fail 'driver failed'; }; driver=
"$L" setup > "$T/out"
grep -qx 'model: next-sonnet' "$worker" || fail 'safe refresh did not resume after driver exit'
cmp -s "$cfg.lbo-bak" "$T/legacy" || fail 'later refresh changed the migration backup'
# With a confirmed original template, discard only values that matched its defaults.
printf '%s\n' '{"runtimes":{"codex":{"max_parallel":2}},"models":{"t2":{"claude":"local-pin"}}}' > "$cfg"
cp "$cfg" "$T/before-compact"
printf '%s\n' '{"runtimes":{"codex":{"max_parallel":2}},"models":{"t2":{"claude":"sonnet"}}}' > "$T/baseline"
"$L" setup --config-baseline "$T/baseline" > "$T/out" || fail 'explicit baseline migration failed'
jq -e '. == {"models":{"t2":{"claude":"local-pin"}}}' "$cfg" >/dev/null || fail 'baseline comparison lost an override or kept an old default'
cmp -s "$cfg.lbo-bak" "$T/legacy" || fail 'explicit migration replaced the first backup'
found=0
for backup in "$cfg.lbo-bak."*; do
  if cmp -s "$backup" "$T/before-compact"; then found=1; fi
done
[ "$found" = 1 ] || fail 'explicit migration did not retain the previous settings'
# A migrated config keeps its inherited limit when compared with a baseline again.
printf '%s\n' '{"runtimes":{"claude":{"plan_scale":5}}}' > "$cfg"
"$L" setup --config-baseline "$defaults" > "$T/out" || fail 'repeated baseline migration failed'
jq -e '.runtimes.claude | has("max_parallel") | not' "$cfg" >/dev/null || fail 'a migrated config lost its parallel limit'
# Another LBO_HOME does not rewrite the shared role files by itself.
cp "$worker" "$T/shared"
mkdir -p "$T/other"; echo '{"models":{"t2":{"claude":"other-model"}}}' > "$T/other/config.json"
LBO_HOME=$T/other "$L" _refresh-agents > "$T/out" 2>&1 || fail 'refresh from a second home failed'
cmp -s "$worker" "$T/shared" || fail 'a second home rewrote the role files'
# A linked legacy config is left alone and keeps its old meaning; setup goes on.
rm "$LBO_HOME/.config-overrides" "$cfg"
echo '{"runtimes":{"claude":{"plan_scale":5}}}' > "$T/linked.json"; cp "$T/linked.json" "$T/linked.before"
ln -s "$T/linked.json" "$cfg"
"$L" setup > "$T/out" 2>&1 || fail 'setup failed on a linked config'
grep -q 'left the linked' "$T/out" || fail 'setup did not say that it left the link'
[ -L "$cfg" ] && cmp -s "$T/linked.json" "$T/linked.before" || fail 'the linked config changed'
[ ! -e "$LBO_HOME/.config-overrides" ] || fail 'an unmigrated config was marked as migrated'
echo 'config-upgrade: ok'
