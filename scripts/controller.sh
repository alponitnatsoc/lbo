#!/usr/bin/env bash
# Sourced by lbo.sh. Check commands are passed as data.
# shellcheck disable=SC2154

run_check() {
  local row=$1 dir=$2 label=$3 command repeat max quiet name
  local options=()
  command=$(jq -r '.cmd // empty' <<<"$row")
  [ -n "$command" ] || die "unsupported exec wrapper; rewrite it as a plain check: $(jq -r .check <<<"$row")"
  IFS=$'\x1f' read -r repeat max quiet name < <(jq -r '[.repeat // 1, .max // "", .quiet // "", .name // ""] | map(tostring) | join("\u001f")' <<<"$row")
  [ -z "$max" ] || options+=(--max "$max")
  [ -z "$quiet" ] || options+=(--quiet "$quiet")
  if ! jq -e '.wrapped' <<<"$row" >/dev/null; then name=$label; fi
  (cd "$dir" && "$L" exec -n "$repeat" ${options[@]+"${options[@]}"} "${name:-$label}" "$command")
}

check_checkout() {   # a new file that a listed check left behind is no change, as for `land` and `gate next`
  local dir=$1 tip=$2 branch=$3
  unset made   # by_check remembers the files of earlier runs, and a check may just have run
  [ "$(git -C "$dir" rev-parse HEAD)" = "$tip" ] && [ "$(branch_in "$dir")" = "$branch" ] &&
    same_content "$(content "$dir")" "$tip" "$(tree_of "$tip")" ||
    die "check content changed or is uncommitted in $dir; inspect it before retrying"
}

leftovers() {   # $1 = batch or verify: the disposable checkout that a failed run kept. With commits that no branch has, it moves to kept/
  local d
  for d in "$s/build-$1".*; do
    [ -d "$d" ] || continue
    if [ ! -e "$d/.git" ]; then rmdir "$d" 2>/dev/null || true
    elif [ -n "$(git -C "$r" for-each-ref --count=1 --contains "$(git -C "$d" rev-parse HEAD)" refs/heads refs/tags 2>/dev/null)" ]; then
      git -C "$r" worktree remove --force "$d" && echo "removed the old checkout $d"
    else set_aside "$d"; fi || echo "cannot remove the old checkout $d" >&2
  done
}

verify_plan() {
  local dir tip tree row plan extra="" index=0 branch="lbo/$fid/integration"
  [ -n "$fid" ] || die "no active requirement"
  jq -e 'all(.tasks[]; .status == "DONE") and ((.steps // []) | length == 0)' "$b" >/dev/null ||
    die "finish running tasks and steps before verification"
  dir=$s/wt/_int
  if [ "$(branch_in "$dir")" != "$branch" ]; then dir=$("$L" wt _int); fi
  tip=$(git -C "$dir" rev-parse HEAD)
  if jq -e '.feature.gate == "LAND"' "$b" >/dev/null; then
    tip=$(landing_tip)
    if [ "$(tree_of "$tip")" != "$(tree_of "$branch")" ]; then
      leftovers verify
      extra=$(mktemp -d "$s/build-verify.XXXXXX")
      git -C "$r" -c core.hooksPath=/dev/null worktree add -q --detach "$extra" "$tip"
      dir=$extra; branch=""
      echo "Verifying manual landing $tip in $dir"
    else
      tip=$(git -C "$dir" rev-parse HEAD)
    fi
  fi
  tree=$(tree_of "$tip")
  plan=$(needed_checks)
  check_checkout "$dir" "$tip" "$branch"
  while IFS= read -r row; do
    [ -n "$row" ] || continue
    index=$((index + 1))
    if passed "$row" "$tree"; then echo "check $index: recorded pass"; continue; fi
    if waits "$row"; then echo "check $index: deferred to batch"; continue; fi
    if baseline_approved "$row" "$tip"; then echo "check $index: recorded baseline exception"; continue; fi
    run_check "$row" "$dir" "check-$index" || return $?
    check_checkout "$dir" "$tip" "$branch"
    passed "$row" "$tree" || die "check $index has no matching evidence for integration: $why"
  done <<<"$plan"
  [ -z "$extra" ] || git -C "$r" worktree remove --force "$extra"
  echo "Verification complete for $fid at $tip"
}

# Only the deferral journal can authorize a command. Every eligible landing
# must be in HEAD, including the actual squash commit if LBO made one.
batch_plan() {
  local head=$1 mode=${2:-run} file=$s/logs/runs.jsonl row req at check tree witnesses unlisted=0
  [ -s "$file" ] || return 0
  witnesses=$(jq -cnR '[inputs | fromjson? | select(has("deferred"))]
    | group_by([.req, .commit, .check]) | map(last | select(.deferred == true))' "$file")
  while IFS= read -r row; do
    [ -n "$row" ] || continue
    req=$(jq -r .req <<<"$row")
    at=$(jq -r .commit <<<"$row")
    check=$(jq -r .check <<<"$row")
    if ! holds "$at" "$head" && [ "$(tree_of "$at" || true)" != "$(tree_of "$head")" ]; then continue; fi
    jq -e --arg id "$req" 'any(.items[]; .id == $id and (.status == "DONE" or .status == "PARTIAL"))' "$s/backlog.json" >/dev/null || continue
    if [ "$mode" = reconcile ]; then
      jq -e --arg id "$req" --arg check "$check" --arg at "$at" '
        any(.items[]; .id == $id and .status == "PARTIAL" and any(.missing[]?; .deferred == {check: $check, landing: $at}))' "$s/backlog.json" >/dev/null || continue
    fi
    tree=$(tree_of "$at") || continue
    jq -e --arg tree "$tree" '.tree == $tree' <<<"$row" >/dev/null ||
      die "batch refused: invalid landing tree for $req and $check"
    jq -e --arg id "$req" --arg check "$check" '
      ([.items[] | select(.id == $id)][0]) as $item |
      any(.items[]; (.id == $id or (.id as $other | ($item.reverify // []) | index($other))) and ((.checks // []) | index($check)))' "$s/backlog.json" >/dev/null || {
      # Never run it, but let the other checks go on. Nobody waits for one that has passed since.
      jq -e --arg id "$req" --arg check "$check" --arg at "$at" --argjson wanted "${wanted:-[]}" '($wanted | index($check)) != null or
        any(.items[]; .id == $id and .status == "PARTIAL" and any(.missing[]?; .deferred == {check: $check, landing: $at}))' "$s/backlog.json" >/dev/null || continue
      echo "not run: $req has a deferral for a check that it does not list any more: $check. List it again, or: lbo.sh deferred drop <n> \"<why>\"" >&2
      unlisted=1; continue; }
    printf '%s\n' "$row"
  done < <(jq -c '.[]' <<<"$witnesses")
  [ "$mode" = reconcile ] || [ "$unlisted" = 0 ] || return 3
}

batch_reconcile() {   # caller holds the state lock; use only completed runs on this exact tree
  local head tree plan row check covered
  head=$(git -C "$r" rev-parse HEAD)
  tree=$(tree_of "$head")
  plan=$(batch_plan "$head" reconcile) || return $?
  [ -n "$plan" ] || return 0
  while IFS= read -r check; do
    row=$(jq -c '{feature: {checks: [.]}}' <<<"$check" | check_lines)
    [ -n "$row" ] && passed "$row" "$tree" "$head" tree || continue
    covered=$(batch_covered "$row" "$plan")
    core backlog -- record-batch "$covered"
  done < <(jq -s 'map(.check) | unique[]' <<<"$plan")
}

batch_covered() {
  jq -cs --argjson c "$1" 'map(select(.check == $c.check and (.cmd == $c.cmd or (.cmd == null and $c.wrapped and .repeat == null)))) | group_by(.req)
    | map({key: .[0].req, value: map({landing: .commit, check})}) | from_entries' <<<"$2"
}

batch_ready() {
  jq -e 'all(.items[]; .status != "ACTIVE")' "$s/backlog.json" >/dev/null ||
    die "close active work before batch verification"
  jq -e 'all((.steps // [])[]; .id != "full")' "$b" >/dev/null ||
    die "a full verifier is already running"
  [ "$(git -C "$r" rev-parse HEAD)" = "$1" ] || die "HEAD changed during batch; retry on the current branch"
}

verify_batch() {
  local head tree dir="" plan check row index=0 covered rc=0 wanted unlisted=0
  [ -f "$s/backlog.json" ] || die "no backlog"
  head=$(git -C "$r" rev-parse HEAD)
  batch_ready "$head"
  leftovers batch
  tree=$(tree_of "$head")
  wanted=$(waiting_checks | jq -cs 'map(.check)')
  plan=$(batch_plan "$head") || rc=$?
  case $rc in 0) ;; 3) unlisted=1 ;; *) return "$rc" ;; esac
  # Reconcile new PARTIAL state even if a previous pass left the ledger
  # satisfied but the controller was interrupted before recording acceptance.
  plan=$(jq -c --argjson wanted "$wanted" --slurpfile backlog "$s/backlog.json" '
    . as $row | select(($wanted | index($row.check)) or
      any($backlog[0].items[]; .id == $row.req and .status == "PARTIAL" and
        any(.missing[]?; .deferred == {check: $row.check, landing: $row.commit})))' <<<"$plan")
  [ -n "$plan" ] || { [ "$unlisted" = 0 ] || return 1; echo "No pending batch checks on this branch"; return; }
  while IFS= read -r check; do
    index=$((index + 1))
    row=$(jq -c '{feature: {checks: [.]}}' <<<"$check" | check_lines)
    [ -n "$row" ] || die "batch refused: invalid listed check $check"
    jq -se --argjson c "$row" 'all(.[] | select(.check == $c.check);
      .cmd == $c.cmd or (.cmd == null and $c.wrapped and .repeat == null))' <<<"$plan" >/dev/null ||
      die "batch refused: recorded command differs from $check"
    covered=$(batch_covered "$row" "$plan")
    batch_ready "$head"
    if ! passed "$row" "$tree" "$head"; then
      if [ -z "$dir" ]; then
        dir=$(mktemp -d "$s/build-batch.XXXXXX")
        git -C "$r" -c core.hooksPath=/dev/null worktree add -q --detach "$dir" "$head"
        echo "Batch $head in $dir"
      fi
      git -C "$dir" clean -fdq   # what the check before this one made
      check_checkout "$dir" "$head" ""
      if run_check "$row" "$dir" "batch-$index"; then :; else
        rc=$?
        echo "Batch stopped. Retained checkout: $dir" >&2
        return "$rc"
      fi
      git -C "$dir" clean -fdq
      check_checkout "$dir" "$head" ""
    fi
    (
      lock
      batch_ready "$head"
      passed "$row" "$tree" "$head" || die "the batch has no matching evidence: $why"
      core backlog -- record-batch "$covered"
    )
  done < <(jq -s 'map(.check) | unique[]' <<<"$plan")
  [ -z "$dir" ] || git -C "$r" worktree remove --force "$dir"
  [ "$unlisted" = 0 ] || { echo "Batch at $head: every listed check passed; the others are named above" >&2; return 1; }
  echo "Batch verification complete at $head"
}

settled() {   # $1 = a worktree: nothing in it still has to be committed. Build output outside the allowed paths does not count
  local f
  f=$(git -C "$1" status --porcelain --untracked-files=no) && [ -z "$f" ] || return 1
  while IFS= read -r f; do [ -z "$f" ] || by_check "$f" || return 1; done <<<"$(loose "$1")"
}
outside() {   # is there finished work, such as a fix task's, that the integration branch does not have?
  local wt branch int=lbo/$fid/integration
  git -C "$r" rev-parse -q --verify "refs/heads/$int^{commit}" >/dev/null || return 1
  while IFS= read -r wt; do
    branch=$(branch_of "$wt")
    [ -n "$wt" ] && git -C "$r" rev-parse -q --verify "refs/heads/$branch^{commit}" >/dev/null || continue
    brought_in "$branch" "$int" || brought_in "$branch" HEAD || return 0
  done <<<"$(jq -r '[.tasks[] | .wt // .id | select(. != "_int")] | unique[]' "$b")"
  return 1
}

# Merge only clean task branches into a clean, isolated integration checkout.
# Keep completed merges on retry. A conflict requires a real resolution.
integrate_clean() {
  local w wt tip branch
  unset made
  w=$("$L" wt _int)
  [ "$w" = "$s/wt/_int" ] && [ "$(branch_in "$w")" = "$(branch_of _int)" ] && settled "$w" || die "inspect integration before merging"
  while IFS= read -r wt; do
    [ -n "$wt" ] || continue
    branch=$(branch_of "$wt")
    [ "$(branch_in "$s/wt/$wt")" = "$branch" ] && settled "$s/wt/$wt" ||
      die "$wt needs a clean worktree on $branch"
    tip=$(git -C "$r" rev-parse --verify "refs/heads/$branch^{commit}")
    if git -C "$w" merge-base --is-ancestor "$tip" HEAD; then continue; fi
    "$L" diffcheck "$wt"
    [ "$(git -C "$s/wt/$wt" rev-parse HEAD)" = "$tip" ] || die "$branch moved during the merge check"
    git -C "$w" merge-tree --write-tree HEAD "$tip" >/dev/null ||
      die "merge $branch into integration manually and resume flow (conflict or unsupported Git)"
    git -C "$w" merge --no-edit "$tip"
  done <<<"$(jq -r '[.tasks[] | .wt // .id | select(. != "_int")] | unique[]' "$b")"
}

controller() {
  local L action=$1 gate task wt note mode
  shift
  L=$(cd "$(dirname "$self")" && pwd -P)/lbo.sh
  mkdir -p "$s/controller"
  need_core
  LBO_HOME=$s/controller "$CORE" lock "$$" || exit $?
  trap '[ "$(readlink "$s/controller/.lock" 2>/dev/null)" != "$$" ] || rm -f "$s/controller/.lock"' EXIT
  fid=$(jq -r '.feature.id // empty' "$b")
  case $action in
    verify) [ "$#" -eq 0 ] || die "usage: lbo verify"; verify_plan; return ;;
    batch) [ "$#" -eq 0 ] || die "usage: lbo batch"; verify_batch; return ;;
  esac
  [ "$#" -le 1 ] || die "usage: lbo flow [task]"
  "$L" recover
  mode=$(jq -r '.loop.status' "$b")
  case $mode in WAIT|HALT) echo "loop: $mode"; return ;; esac
  if [ -z "$fid" ] || jq -e '.feature.gate=="CLOSED" and (.tasks|length)==0' "$b" >/dev/null; then
    if jq -e --arg id "$fid" 'any(.items[]?; .id==$id and .status=="ACTIVE")' "$(backlog_file "$s")" >/dev/null; then
      "$L" close
    else
      "$L" next
    fi
    return
  fi
  if jq -e '(.steps // [] | length)>0 or any(.tasks[]; .status=="IN_PROGRESS")' "$b" >/dev/null; then
    "$L" status; return
  fi
  if jq -e 'any(.tasks[]; .status!="DONE")' "$b" >/dev/null; then
    task=$(jq -r --arg id "${1:-}" '[.tasks[] | select(.status=="DONE") | .id] as $done |
      [.tasks[] | select((.status=="READY" or .status=="PAUSED") and ($id=="" or .id==$id)
       and (((.deps // []) - $done)|length==0))][0].id // empty' "$b")
    [ -n "$task" ] || die "no runnable task: inspect dependencies or blocked work with lbo status"
    wt=$(wt_of "$task")
    "$L" wt "$wt" >/dev/null
    note=$("$L" brief "$task")
    "$L" start "$task"
    echo "Dispatch $task using $note"
    return
  fi
  if jq -e '(.tasks|length)==0' "$b" >/dev/null; then echo "Plan $fid with lbo.sh tasks"; return; fi
  while :; do
    # A check can take long. Somebody may have halted the loop meanwhile, or the session that asked for this has ended.
    if [ "$(jq -r '.loop.status' "$b")" = HALT ]; then echo "loop: HALT $(jq -r '.loop.note // ""' "$b")"; return; fi
    ! session_over || die "the session that started this has ended; nothing more is done for it"
    gate=$(jq -r '.feature.gate // "WORK"' "$b")
    case $gate in
      WORK|OPEN)
        if jq -e 'any(.tasks[]; (.wt // .id) != "_int")' "$b" >/dev/null; then
          integrate_clean
        fi ;;
      VERIFY) ! outside || integrate_clean; verify_plan ;;
      LAND)
        if outside; then integrate_clean; verify_plan; continue; fi   # new content; and look again whether to go on
        mode=$(jq -r '.feature.land // "manual"' "$b")
        case $mode in
          ff) "$L" land ff ;;
          squash) "$L" land squash "$fid: $(jq -r '.feature.goal // "completed work"' "$b")" ;;
          *)
            if [ "$(landing_tip)" != "$(git -C "$r" rev-parse HEAD)" ]; then "$L" gate; return; fi
            if [ "$(tree_of "lbo/$fid/integration" || true)" != "$(tree_of HEAD)" ]; then verify_plan; fi ;;

        esac ;;
      CLOSED) "$L" close; return ;;
      *) "$L" gate; return ;;
    esac
    "$L" gate next
  done
}
