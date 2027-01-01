#!/usr/bin/env bash
# Sourced by lbo.sh. The repository survey uses paths and Git metadata only.
# shellcheck disable=SC2154

agent_path() {   # sets candidate without spawning a process for each project file
  case $1 in
    AGENTS.md|*/AGENTS.md|AGENTS.override.md|*/AGENTS.override.md|CLAUDE.md|*/CLAUDE.md|CLAUDE.local.md|*/CLAUDE.local.md|GEMINI.md|*/GEMINI.md|.mcp.json|*/.mcp.json|.cursorrules|*/.cursorrules|.github/copilot-instructions.md|.github/instructions/*) candidate=$1 ;;
    .claude/*|.codex/*|.agents/*|.cursor/*) candidate=${1%%/*}/ ;;
    */.claude/*) candidate=${1%%/.claude/*}/.claude/ ;;
    */.codex/*) candidate=${1%%/.codex/*}/.codex/ ;;
    */.agents/*) candidate=${1%%/.agents/*}/.agents/ ;;
    */.cursor/*) candidate=${1%%/.cursor/*}/.cursor/ ;;
    *) return 1 ;;
  esac
}

inventory_paths() {
  local path candidate code=0
  while IFS= read -r -d '' path; do
    if agent_path "$path"; then
      printf '%s\0' "$candidate"
      continue
    fi
    case $path in
      .gitignore|.gitattributes|.gitkeep|.DS_Store|README|README.*|LICENSE|LICENSE.*|COPYING|CONTRIBUTING*|CHANGELOG*|docs/*|graphify-out/*) ;;
      *) code=1 ;;
    esac
  done < "$1"
  [ "$code" = 0 ] || printf '\001source\0'
  # Per-machine settings are often ignored by Git. Check known paths directly.
  for path in AGENTS.md AGENTS.override.md CLAUDE.md CLAUDE.local.md GEMINI.md .mcp.json .cursorrules \
    .claude/ .codex/ .agents/ .cursor/ .github/copilot-instructions.md .github/instructions/; do
    [ ! -e "$2/$path" ] && [ ! -L "$2/$path" ] || printf '%s\0' "$path"
  done
}

project_inventory() {
  local dir=$1 files result
  files=$(mktemp)
  if ! git -C "$dir" ls-files --cached --others --exclude-standard -z > "$files"; then
    rm -f "$files"
    return 1
  fi
  result=$(inventory_paths "$files" "$dir" | jq -cRs 'split("\u0000") | map(select(length > 0)) | {code: any(.[]; . == "\u0001source"), instruction_paths: (map(select(. != "\u0001source")) | unique)}') || { rm -f "$files"; return 1; }
  rm -f "$files"
  printf '%s\n' "$result"
}

show_project_setup() {
  local info=$1 recorded=$s/onboarding.json survey="pending" instructions="pending" paths
  paths=$(jq -c .instruction_paths <<<"$info")
  # Up to 0.10.1 a submodule or separate Git directory was keyed by the folder above its metadata. Several
  # checkouts can share that folder, so its state is pointed out and never taken over.
  local earlier
  earlier=$(git -C "$r" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) && earlier=$(project_path "$(dirname "$earlier")")
  if [ -n "$earlier" ] && [ "$earlier" != "$s" ] && [ ! -f "$s/backlog.json" ] && [ ! -f "$s/map.json" ] &&
    { [ -f "$earlier/backlog.json" ] || [ -f "$earlier/map.json" ]; }; then
    echo "Earlier state: $earlier"
    echo "  An earlier version kept state there. If it belongs to this checkout, move its files to $s"
  fi
  if [ -f "$recorded" ]; then
    survey=$(jq -r .survey "$recorded")
    instructions=$(jq -r --argjson paths "$paths" 'if .instruction_paths == $paths then .instructions else "pending" end' "$recorded")
  fi
  if [ -f "$s/map.json" ]; then
    echo "Project context: map available. See lbo map. Use lbo map refresh to reconcile it with the backlog."
  elif [ "$survey" = audit ]; then
    echo 'Project context: audit selected. In Claude use /lbo audit, or in Codex use $lbo audit.'
  elif [ "$survey" = incremental ]; then
    echo 'Project context: incremental discovery. The first /lbo add or $lbo add reads the affected code and asks about material gaps before drafting.'
  elif jq -e .code <<<"$info" >/dev/null; then
    echo 'Project context: code exists and a map is pending. Choose lbo init --audit or lbo init --incremental.'
  else
    echo 'Project context: new project. Start with /lbo add in Claude or $lbo add in Codex.'
  fi
  if [ "$paths" != '[]' ]; then
    echo "Project agent instructions"
    jq -r '.[] | "  " + @json' <<<"$paths"
    case $instructions in
      keep) echo '  Keep the listed files. LBO stores its own setup outside the repository.' ;;
      review) echo '  Review selected. Ask in the agent for a proposed diff before replacing any file.' ;;
      *) echo '  Choose lbo init --keep-agent-files or lbo init --review-agent-files.' ;;
    esac
  fi
}

init_project() {
  local info survey="" instructions="" previous_survey previous_instructions answer choice pathcount
  for choice in "$@"; do
    case $choice in
      --audit|--incremental)
        [ -z "$survey" ] || die "choose either --audit or --incremental"
        survey=${choice#--} ;;
      --keep-agent-files|--review-agent-files)
        [ -z "$instructions" ] || die "choose either --keep-agent-files or --review-agent-files"
        instructions=${choice#--}; instructions=${instructions%%-*} ;;
      *) die "usage: lbo init [--audit | --incremental] [--keep-agent-files | --review-agent-files]" ;;
    esac
  done
  need_core
  r=$(root); s=$(project_path "$r")
  ! is_unattended || [ -z "$survey$instructions" ] || die "choose project onboarding and instruction policy in a person's terminal"
  info=$(project_inventory "$r") || die "cannot inspect project paths at $r"
  previous_survey=pending; previous_instructions=pending
  if [ -f "$s/onboarding.json" ]; then
    previous_survey=$(jq -er .survey "$s/onboarding.json")
    previous_instructions=$(jq -er --argjson info "$info" 'if .instruction_paths == $info.instruction_paths then .instructions else "pending" end' "$s/onboarding.json")
  fi
  if [ -z "$survey" ]; then
    if [ -f "$s/map.json" ]; then
      survey=existing-state
    elif [ "$previous_survey" = audit ] || [ "$previous_survey" = incremental ]; then
      survey=$previous_survey
    elif ! jq -e .code <<<"$info" >/dev/null; then
      survey=new
    else
      survey=pending
      if [ "$survey" = pending ] && [ -t 0 ] && [ -t 1 ] && ! is_unattended; then
        printf 'Existing code found. Map it in an agent session [a], discover as you add work [i], or decide later [Enter]? '
        read -r answer || answer=""
        case $answer in a|A) survey=audit ;; i|I) survey=incremental ;; esac
      fi
    fi
  fi
  pathcount=$(jq -r '.instruction_paths | length' <<<"$info")
  if [ -z "$instructions" ]; then
    instructions=$previous_instructions
    if [ "$pathcount" = 0 ]; then instructions=keep
    elif [ "$instructions" = pending ] && [ -t 0 ] && [ -t 1 ] && ! is_unattended; then
      jq -r '.instruction_paths[] | "  " + @json' <<<"$info"
      printf 'Keep these project instructions [Enter], or review possible replacements with the agent [r]? '
      read -r answer || answer=""
      case $answer in r|R) instructions=review ;; *) instructions=keep ;; esac
    fi
  fi
  s=$(state)
  choice=$(jq -c --arg survey "$survey" --arg instructions "$instructions" '{survey: $survey, instructions: $instructions, instruction_paths}' <<<"$info")
  if [ ! -f "$s/onboarding.json" ] || ! jq -e --argjson choice "$choice" '. == $choice' "$s/onboarding.json" >/dev/null; then
    core onboard -- "$choice"
  fi
}

provider_report() {
  local runtime auth ready=1 guidance probes
  probes=$(mktemp -d)
  runtime_status claude > "$probes/claude" &
  runtime_status codex > "$probes/codex" &
  wait
  for runtime in claude codex; do
    auth=$(cat "$probes/$runtime")
    printf '  %s %s\n' "$runtime" "$(runtime_description "$auth" "$runtime")"
    guidance=$(runtime_guidance "$runtime" "$auth")
    [ -z "$guidance" ] || printf '    %s\n' "$guidance"
    if runtime_ready "$auth"; then ready=0; fi
  done
  rm -rf "$probes"
  return "$ready"
}
