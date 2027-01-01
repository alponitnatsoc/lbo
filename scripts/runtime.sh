#!/usr/bin/env bash
# Provider diagnostics use only the CLI's authentication status, never a model or credential files.

# The provider (and any daemon it starts) must not retain the loop or refresh lock.
runtime_within() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@" 8>&- 9>&-; }

runtime_probe() {  # deadline, stdout or both, then the status command
  # Only Perl holds the output pipe to the caller, so a hung CLI wrapper's children
  # cannot keep the caller waiting after the deadline.
  perl -MPOSIX=setpgid -e '
    my ($seconds, $streams) = splice @ARGV, 0, 2;
    my $pid = open(my $output, "-|");
    exit 127 unless defined $pid;
    if ($pid == 0) {
      setpgid(0, 0);
      open STDERR, $streams eq "both" ? ">&STDOUT" : ">/dev/null" or exit 127;
      exec @ARGV or exit 127;
    }
    $SIG{ALRM} = sub { kill "KILL", -$pid, $pid; exit 124; };
    $SIG{$_} = sub { kill "KILL", -$pid, $pid; exit 130; } for qw(INT TERM HUP);
    alarm $seconds;
    while (<$output>) { print; }
    close $output;
    exit (($? & 127) ? 125 : $? >> 8);
  ' "$@" </dev/null 2>/dev/null 8>&- 9>&-;
}

runtime_status() (
  # CLI output can contain account identifiers and partial keys.
  set +x
  local rt=$1 output status rc=0
  case $rt in claude|codex) ;; *) echo probe-failed; return ;; esac
  if ! command -v "$rt" >/dev/null; then echo missing; return; fi
  if [ "$rt" = claude ]; then
    output=$(LC_ALL=C runtime_probe 8 stdout claude auth status) || rc=$?
    status=$(jq -ers --arg rc "$rc" '
      select(length == 1 and (.[0] | type == "object")) | .[0]
      | if $rc == "1" and (.loggedIn == false or .authMethod == "none") and .loggedIn != true then "logged-out"
        elif $rc != "0" or .loggedIn == false or .authMethod == "none" then empty
        elif .authMethod == "third_party" then "gateway"
        elif .authMethod == "api_key" or .authMethod == "api_key_helper" or .apiKeySource == "/login managed key" then "api-key"
        elif .authMethod == "claude.ai" or .authMethod == "oauth_token" then
          if .subscriptionType == "team" or .subscriptionType == "enterprise" then "managed-subscription"
          elif .subscriptionType == "pro" or .subscriptionType == "max" or .subscriptionType == "ultra" then "subscription"
          else "authenticated-unknown" end
        elif .loggedIn == true then "authenticated-unknown"
        else empty end' <<<"$output" 2>/dev/null) || status=probe-failed
    echo "$status"
    return
  fi

  # `codex login status` prints to stderr in current releases. An error and a signed-out
  # result can have the same exit code, so recognize the signed-out line explicitly.
  output=$(LC_ALL=C runtime_probe 8 both codex login status) || rc=$?
  output=$'\n'"$output"$'\n'
  case $rc in
    0)
      case $output in
        *$'\nLogged in using ChatGPT\n'*) echo subscription ;;
        *$'\nAPI key configured'*|*$'\nLogged in using an API key'*|*$'\nLogged in using API key'*) echo api-key ;;
        *$'\nLogged in using workload identity\n'*|*$'\nLogged in using Amazon Bedrock '*|*$'\nLogged in using access token\n'*|*$'\nLogged in using personal access token\n'*) echo gateway ;;
        *) echo authenticated-unknown ;;
      esac ;;
    1) case $output in *$'\nNot logged in\n'*) echo logged-out ;; *) echo probe-failed ;; esac ;;
    *) echo probe-failed ;;
  esac
)

runtime_ready() {
  case $1 in
    subscription|managed-subscription|authenticated-unknown) return 0 ;;
    api-key|gateway) [ "${2:-}" = allow-alternative ] ;;
    *) return 1 ;;
  esac
}

runtime_description() {
  case $1 in
    subscription)
      case ${2:-} in
        codex) echo "is signed in with ChatGPT (workspace and plan unverified)" ;;
        claude) echo "reports a personal Claude subscription" ;;
        *) echo "reports a subscription sign-in" ;;
      esac ;;
    managed-subscription) echo "signed in with a Team or Enterprise subscription" ;;
    api-key) echo "is configured for API-key access" ;;
    gateway) echo "reports gateway, cloud-provider, or access-token authentication" ;;
    authenticated-unknown) echo "reports authentication without a recognized subscription or billing mode" ;;
    missing) echo "is not installed or is missing from PATH" ;;
    logged-out) echo "is not logged in" ;;
    *) echo "could not confirm authentication (status check failed)" ;;
  esac
}

runtime_guidance() {
  local rt=$1 status=$2 login check url account
  case $rt in
    claude) login="claude auth login"; check="claude auth status"; url=https://code.claude.com/docs/en/setup; account="your personal Claude subscription account" ;;
    codex) login="codex login"; check="codex login status"; url=https://developers.openai.com/codex/cli/; account="your personal ChatGPT workspace" ;;
    *) return 0 ;;
  esac
  case $status in
    missing) printf 'Install %s and put it on PATH, then run `%s`. %s\n' "$rt" "$login" "$url" ;;
    logged-out) printf 'Run `%s` and choose %s for subscription access.\n' "$login" "$account" ;;
    probe-failed) printf 'Run `%s` in this terminal to diagnose the CLI, then retry.\n' "$check" ;;
    managed-subscription|api-key|gateway|authenticated-unknown)
      printf 'For personal subscription access, run `%s` and choose %s.\n' "$login" "$account" ;;
  esac
}
