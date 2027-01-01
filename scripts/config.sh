#!/usr/bin/env bash
# Shared by lbo and lbo-loop. config.json contains only the user's overrides.

config_json() {
  local overrides=$CFG_PATH exists=true
  if [ ! -e "$overrides" ] && [ ! -L "$overrides" ]; then overrides=/dev/null; exists=false; fi
  jq -cen --rawfile defaults "$LBO_CONFIG_DEFAULTS" --rawfile overrides "$overrides" --argjson exists "$exists" '
    ($defaults | fromjson) as $d | (if $exists then $overrides | fromjson else {} end) as $o
    | if ($d | type) != "object" then error("invalid installed defaults")
      elif ($o | type) != "object" then error("config.json must contain one JSON object")
      else $d * $o end'
}

# The descriptor belongs to the caller, including while a driver waits or a turn is finishing.
agent_lock() {
  perl -MFcntl=:flock -e '
    open my $lock, "<&=8" or die $!;
    exit(flock($lock, ($ARGV[0] eq "shared" ? LOCK_SH : LOCK_EX | LOCK_NB)) ? 0 : 1);
  ' "$1"
}
