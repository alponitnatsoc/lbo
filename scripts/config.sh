#!/usr/bin/env bash
# Shared by lbo and lbo-loop. config.json contains only the user's overrides.

# Before overlays, an existing runtime object with no max_parallel had no cap.
# A new overlay inherits defaults unless it explicitly sets max_parallel to null.
legacy_parallel='def legacy_parallel:
  if (.runtimes | type) == "object" then
    .runtimes |= with_entries(if (.value | type) == "object" and (.value | has("max_parallel") | not)
                             then .value.max_parallel = null else . end)
  else . end;'

config_json() {
  local overrides=$CFG_PATH exists=true legacy=false
  [ -f "$LBO_HOME/.config-overrides" ] || legacy=true
  if [ ! -e "$overrides" ] && [ ! -L "$overrides" ]; then overrides=/dev/null; exists=false; fi
  jq -cen --rawfile defaults "$LBO_CONFIG_DEFAULTS" --rawfile overrides "$overrides" --argjson exists "$exists" --argjson legacy "$legacy" "$legacy_parallel"'
    ($defaults | fromjson) as $d | (if $exists then $overrides | fromjson else {} end) as $o
    | if ($d | type) != "object" then error("invalid installed defaults")
      elif ($o | type) != "object" then error("config.json must contain one JSON object")
      else $d * (if $legacy then $o | legacy_parallel else $o end) end'
}

# Generated role files belong to the user's home, even when project state has a custom LBO_HOME.
agent_lock_path() { printf '%s\n' "$HOME/.lbo-agents.lock"; }

# The descriptor belongs to the caller, including while a driver waits or a turn is finishing.
agent_lock() {
  perl -MFcntl=:flock -e '
    open my $lock, "<&=8" or die $!;
    exit(flock($lock, ($ARGV[0] eq "shared" ? LOCK_SH : LOCK_EX | LOCK_NB)) ? 0 : 1);
  ' "$1"
}
