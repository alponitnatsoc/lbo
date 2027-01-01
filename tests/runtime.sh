#!/usr/bin/env bash
# Exercise the provider CLI contracts without reading real credentials or opening a session.
# Needs the Rust program: core/target/release/lbo-core, or $LBO_CORE.
set -eu
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars)
SKILL=$(cd "$(dirname "$0")/.." && pwd -P)
export LBO_CORE=${LBO_CORE:-$SKILL/core/target/release/lbo-core}
[ -x "$LBO_CORE" ] || { echo 'runtime: build lbo-core before running this suite' >&2; exit 1; }
T=$(cd "$(mktemp -d)" && pwd -P); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/bin" "$T/empty" "$T/user"
export PATH=$T/bin:$PATH HOME=$T/user LBO_HOME=$T/home LBO_NO_UPDATE_CHECK=1 GIT_CONFIG_GLOBAL=/dev/null
export CLAUDE_CONFIG_DIR=$T/claude CODEX_HOME=$T/codex
export RUNTIME_CALLS=$T/calls RUNTIME_SESSIONS=$T/sessions
cat > "$T/bin/claude" <<'SH'
#!/bin/sh
printf 'claude %s\n' "$*" >> "$RUNTIME_CALLS"
printf '%s\n' "$FAKE_CLAUDE_OUTPUT"
exit "$FAKE_CLAUDE_RC"
SH
cat > "$T/bin/codex" <<'SH'
#!/bin/sh
if [ "$1 $2" != 'login status' ]; then echo session >> "$RUNTIME_SESSIONS"; exit 1; fi
printf 'codex %s\n' "$*" >> "$RUNTIME_CALLS"
printf '%s\n' "$FAKE_CODEX_OUTPUT" >&2
exit "$FAKE_CODEX_RC"
SH
chmod +x "$T/bin/claude" "$T/bin/codex"
export FAKE_CLAUDE_RC=1 FAKE_CLAUDE_OUTPUT='{"loggedIn":false}' FAKE_CODEX_RC=1 FAKE_CODEX_OUTPUT='Not logged in'

fail() { printf 'runtime: %s\n' "$*" >&2; [ ! -s "$T/out" ] || sed 's/^/  | /' "$T/out" >&2; exit 1; }
providers() {   # the exit code of the report is in $rc, the report in $T/out
  rc=0; "$LBO_CORE" cli "$SKILL/scripts/lbo.sh" doctor --providers > "$T/out" 2>"$T/stderr" || rc=$?
}
described() {   # $1 = runtime, $2 = state: the words the report has for it
  case $2 in
    subscription) case $1 in codex) echo "is signed in with ChatGPT (workspace and plan unverified)" ;; *) echo "reports a personal Claude subscription" ;; esac ;;
    managed-subscription) echo "signed in with a Team or Enterprise subscription" ;;
    api-key) echo "is configured for API-key access" ;;
    gateway) echo "reports gateway, cloud-provider, or access-token authentication" ;;
    authenticated-unknown) echo "reports authentication without a recognized subscription or billing mode" ;;
    missing) echo "is not installed or is missing from PATH" ;;
    logged-out) echo "is not logged in" ;;
    probe-failed) echo "could not confirm authentication (status check failed)" ;;
  esac
}
expect() {   # $1 = runtime, $2 = state, $3 = the CLI's exit code, $4 = its output. The other CLI stays logged out.
  local rt=$1 state=$2 want
  case $rt in
    claude) FAKE_CLAUDE_RC=$3 FAKE_CLAUDE_OUTPUT=$4 providers ;;
    codex) FAKE_CODEX_RC=$3 FAKE_CODEX_OUTPUT=$4 providers ;;
  esac
  grep -qxF "  $rt $(described "$rt" "$state")" "$T/out" || fail "$rt should be $state"
  [ ! -s "$T/stderr" ] || fail "$rt exposed status output on stderr"
  ! grep -qE 'private|secrets' "$T/out" || fail "$rt showed what its CLI said"
  # May a session start without an explicit opt-in?
  case $state in subscription|managed-subscription|authenticated-unknown) want=0 ;; *) want=1 ;; esac
  [ "$rc" = "$want" ] || fail "doctor --providers with $rt $state ended with $rc, not $want"
}

PATH=$T/empty providers
for rt in claude codex; do grep -qxF "  $rt $(described "$rt" missing)" "$T/out" || fail "missing $rt should be detected"; done
[ "$rc" = 1 ] || fail 'missing providers should not be ready'
grep -qF 'https://code.claude.com/docs/en/setup' "$T/out" || fail 'missing Claude install guide'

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
grep -qF 'codex login' "$T/out" || fail 'missing Codex sign-in command'
expect codex probe-failed 1 'Error checking login status: private path'
grep -qF 'codex login status' "$T/out" || fail 'missing Codex diagnostic command'
expect codex probe-failed 78 'Not logged in'
if grep -Ev '^claude auth status$|^codex login status$' "$RUNTIME_CALLS"; then fail 'the probe invoked a different command'; fi
[ ! -e "$RUNTIME_SESSIONS" ] || fail 'the probe opened a session'

# lbo-loop refuses an API key or a gateway unless it is given the opt-in, and never starts a CLI that cannot work.
git init -q "$T/repo"; git -C "$T/repo" -c user.name=t -c user.email=t@t commit -qm init --allow-empty
loop() {   # the CLI's exit code, its output, then more arguments of lbo-loop
  local code=$1 said=$2; shift 2; rm -f "$RUNTIME_SESSIONS"; rc=0
  (cd "$T/repo" && FAKE_CODEX_RC=$code FAKE_CODEX_OUTPUT=$said LBO_CMD='' LBO_SLEEP_CMD=true LBO_POLL_S=1 \
    "$LBO_CORE" drive "$SKILL/scripts/loop.sh" codex 1 "$@") > "$T/out" 2>&1 || rc=$?
}
refused() { [ "$rc" = 2 ] && [ ! -e "$RUNTIME_SESSIONS" ] || fail "$1 (exit $rc)"; }
for said in 'Logged in using an API key' 'Logged in using access token'; do
  loop 0 "$said"; refused "lbo-loop accepted '$said' without explicit opt-in"
  loop 0 "$said" --allow-alternative-auth; [ -s "$RUNTIME_SESSIONS" ] || fail "lbo-loop refused '$said' despite opt-in (exit $rc)"
done
loop 1 'Not logged in' --allow-alternative-auth; refused 'a logged-out CLI should block a session'
loop 78 'broken' --allow-alternative-auth; refused 'a failed probe should block a session'
mv "$T/bin/codex" "$T/codex.fake"; PATH=$T/bin:/usr/bin:/bin:/usr/sbin:/sbin loop 0 '' --allow-alternative-auth
refused 'a missing CLI should block a session'; mv "$T/codex.fake" "$T/bin/codex"

# A CLI wrapper whose children hang does not hold the caller past the deadline of the probe.
printf '#!/bin/sh\nsleep 30 & wait\n' > "$T/bin/claude"; start=$(date +%s); providers
grep -qxF "  claude $(described claude probe-failed)" "$T/out" && [ $(($(date +%s) - start)) -lt 20 ] || fail 'a CLI wrapper with children exceeded the probe deadline'
# Stopping the caller stops the CLI too, not only the deadline.
printf '#!/bin/sh\necho $$ > "%s/cli"\nexec sleep 30\n' "$T" > "$T/bin/claude"
( set -m; "$LBO_CORE" cli "$SKILL/scripts/lbo.sh" doctor --providers >/dev/null 2>&1 & echo $! > "$T/probe" )
for _ in $(seq 50); do [ ! -s "$T/cli" ] || break; sleep 0.1; done
[ -s "$T/cli" ] || fail 'the probe never started the CLI'
kill -TERM -- "-$(cat "$T/probe")"   # the whole process group, as a terminal or a supervisor does
for _ in $(seq 50); do kill -0 "$(cat "$T/cli")" 2>/dev/null || break; sleep 0.1; done
! kill -0 "$(cat "$T/cli")" 2>/dev/null || fail 'a stopped probe left the CLI running'
help=$(cd "$T" && "$SKILL/scripts/loop.sh" --help)
[[ $help == *'lbo doctor --providers'* ]] || fail 'loop help should explain how to check providers'
echo 'provider authentication status passed'
