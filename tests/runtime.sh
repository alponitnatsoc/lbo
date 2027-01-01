#!/usr/bin/env bash
# Exercise the provider CLI contracts without reading real credentials or opening a session.
set -eu
SKILL=$(cd "$(dirname "$0")/.." && pwd -P)
# shellcheck source=scripts/runtime.sh
. "$SKILL/scripts/runtime.sh"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/bin" "$T/empty"
export PATH=$T/bin:$PATH
export RUNTIME_CALLS=$T/calls
cat > "$T/bin/claude" <<'SH'
#!/bin/sh
printf 'claude %s\n' "$*" >> "$RUNTIME_CALLS"
printf '%s\n' "$FAKE_AUTH_OUTPUT"
exit "$FAKE_AUTH_RC"
SH
cat > "$T/bin/codex" <<'SH'
#!/bin/sh
printf 'codex %s\n' "$*" >> "$RUNTIME_CALLS"
printf '%s\n' "$FAKE_AUTH_OUTPUT" >&2
exit "$FAKE_AUTH_RC"
SH
chmod +x "$T/bin/claude" "$T/bin/codex"

fail() { printf 'runtime: %s\n' "$*" >&2; exit 1; }
expect() {
  local rt=$1 expected=$2 actual
  actual=$(FAKE_AUTH_RC=$3 FAKE_AUTH_OUTPUT=$4 runtime_status "$rt" 2>"$T/stderr")
  [ "$actual" = "$expected" ] || fail "$rt returned '$actual', expected '$expected'"
  [ ! -s "$T/stderr" ] || fail "$rt exposed status output on stderr"
}

[ "$(PATH=$T/empty runtime_status claude)" = missing ] || fail 'missing Claude should be detected'
[ "$(PATH=$T/empty runtime_status codex)" = missing ] || fail 'missing Codex should be detected'
expect claude subscription 0 '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"pro","email":"private@example.test"}'
expect claude managed-subscription 0 '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"enterprise"}'
expect claude api-key 0 '{"loggedIn":true,"authMethod":"claude.ai","apiKeySource":"/login managed key"}'
expect claude api-key 0 '{"loggedIn":true,"authMethod":"api_key_helper","apiKey":"private"}'
expect claude gateway 0 '{"loggedIn":true,"authMethod":"third_party"}'
expect claude authenticated-unknown 0 '{"loggedIn":true,"authMethod":"oauth_token"}'
expect claude authenticated-unknown 0 '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":null}'
expect claude logged-out 1 '{"loggedIn":false,"authMethod":"none"}'
expect claude probe-failed 1 'unreadable credential store: private path'
expect claude probe-failed 0 'invalid JSON despite exit 0'
expect codex subscription 0 'Logged in using ChatGPT'
expect codex api-key 0 'Logged in using an API key - secrets*here'
expect codex api-key 0 'API key configured - secrets*here'
expect codex gateway 0 $'Logged in using workload identity\nAccount email: private@example.test'
expect codex gateway 0 'Logged in using Amazon Bedrock API key'
expect codex authenticated-unknown 0 'Authenticated using a future method'
expect codex logged-out 1 'Not logged in'
expect codex probe-failed 1 'Error checking login status: private path'
expect codex probe-failed 78 'Not logged in'

for state in subscription managed-subscription authenticated-unknown; do
  runtime_ready "$state" || fail "$state should be startable"
done
for state in api-key gateway; do
  ! runtime_ready "$state" || fail "$state was accepted without explicit opt-in"
  runtime_ready "$state" allow-alternative || fail "$state was refused despite opt-in"
done
for state in missing logged-out probe-failed; do
  ! runtime_ready "$state" || fail "$state should block a provider session"
done

[[ $(runtime_guidance claude missing) == *https://code.claude.com/docs/en/setup* ]] || fail 'missing Claude install guide'
[[ $(runtime_guidance codex logged-out) == *'codex login'* ]] || fail 'missing Codex sign-in command'
[[ $(runtime_guidance codex probe-failed) == *'codex login status'* ]] || fail 'missing Codex diagnostic command'
if grep -Ev '^claude auth status$|^codex login status$' "$RUNTIME_CALLS"; then fail 'the probe invoked a different command'; fi

rc=0
runtime_probe 1 stdout /bin/sh -c 'sleep 20 & wait' || rc=$?
[ "$rc" = 124 ] || fail 'a CLI wrapper with children exceeded the probe deadline'
# Stopping the caller stops the CLI too, not only the deadline.
( set -m; runtime_probe 20 stdout /bin/sh -c 'echo $$ > "$1"; exec sleep 20' sh "$T/cli" >/dev/null & echo $! > "$T/probe" )
for _ in $(seq 50); do [ ! -s "$T/cli" ] || break; sleep 0.1; done
kill -TERM -- "-$(cat "$T/probe")"   # the whole process group, as a terminal or a supervisor does
for _ in $(seq 50); do kill -0 "$(cat "$T/cli")" 2>/dev/null || break; sleep 0.1; done
! kill -0 "$(cat "$T/cli")" 2>/dev/null || fail 'a stopped probe left the CLI running'
help=$(cd "$T" && "$SKILL/scripts/loop.sh" --help)
[[ $help == *'lbo doctor --providers'* ]] || fail 'loop help should explain how to check providers'
echo 'provider authentication status passed'
