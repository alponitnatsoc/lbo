# Lay out command output for a terminal. The roles view gets extra rows and model names.
# jq -nRr --arg view <command> --arg id <first argument> --argjson w <columns, 0 = any> --slurpfile b <backlog.json> + the colours of lbo.sh

def spaces($n): if $n > 0 then " " * $n else "" end;
def pad($n): . + spaces($n - length);
def left($n): spaces($n - length) + .;
def visible: gsub("\u001b\\[[0-9;]*m"; "") | length;
def reflow:
  . as $line | if $w == 0 or visible < $w then . else
    ($line | capture("^(?<indent> *)").indent | length) as $indent
    | ([$indent + 2, ($w / 4 | floor)] | min | spaces(.)) as $continuation
    | reduce ($line | scan(" +|[^ ]+")) as $token
        ({rows: [], line: "", gap: "", has_word: false};
          if $token | startswith(" ") then .gap = $token
          elif .has_word and ((.line + .gap + $token) | visible) >= $w then
            .rows += [.line] | .line = $continuation + $token | .gap = ""
          else .line += .gap + $token | .gap = "" | .has_word = true end)
    | .rows[], .line end;
def dim: $D + . + $Z;
def title: $B + . + $Z;
def typed: gsub("(?<![/\\w.-])lbo\\.sh(?=[ )`]|$)"; "lbo");   # people type lbo; agents call the script by its path

def word: {DONE: "done", implemented: "done", ACTIVE: "working", IN_PROGRESS: "working", PENDING: "waiting", planned: "waiting", READY: "ready", PARTIAL: "partial",
  PAUSED: "paused", PARKED: "parked", NEEDS_UPDATE: "update", ROLLED_BACK: "undone"}[.] // ascii_downcase;
def mark: if . == "done" then $G + "✓" elif . == "waiting" or . == "ready" then "○" elif . == "working" or . == "partial" or . == "paused" then $Y + "◐"
  elif . == "replaced" or . == "removed" then $D + "-" else $R + "!" end;
def state: word | "\(mark) \(pad(8))\($Z)";
def loop: (if . == "HALT" then $R elif . == "WAIT" then $Y else $G end) + . + $Z;
def none: . == null or . == "" or . == "null" or . == "none";
def compact($min): $w > 0 and $w < $min;

[inputs] as $lines
| ($b[0].items // []) as $items
| (reduce $items[] as $i ({}; .[$i.id] = ($i.title // ""))) as $titles
| (reduce $items[] as $i ({}; .[$i.id] = $i.status)) as $states
| ([$items[].id | length] | max // 0) as $n

| def status:
    foreach $lines[] as $l ({part: ""};
      if $l | test("^loop: \\S* mode=\\S* runtime=") then ($l | capture("^loop: (?<s>\\S*) mode=(?<m>\\S*) runtime=(?<r>\\S*) *(?<note>.*)")) as $c
          | .out = "\("Loop" | title)      \($c.s | loop)  \("\($c.m), \($c.r)" | dim)" + (if $c.note == "" then "" else "\n          " + $c.note end)
        elif $l | test("^feature: .* gate=") then ($l | capture("^feature: (?<id>.*) gate=(?<g>.*)$")) as $c | .part = "task"
          | .out = (if ($c.id | none) or ($c.g == "CLOSED" and $states[$c.id] != "ACTIVE") then "\("Now" | title)       no requirement is being built" + (if any($items[]; .status == "PENDING") then "\n          \("Build the next item with /lbo next in Claude Code or $lbo next in Codex." | dim)" else "" end)
                    else "\("Now" | title)       \($c.id | title)  \($titles[$c.id] // "")\n          \("step \($c.g)" | dim)" end)
        elif $l | test("^NOT PASSED YET") then .part = "checks" | .out = "\n\("Left for later, not passed yet" | title)  \("details: lbo deferred" | dim)"
        elif $l | test("^backlog: ") then .part = "item" | .out = "\n\("Backlog" | title)   \($l[9:])"
        elif $l | test("^requests waiting for add") then ($l | sub("^[^:]*: *"; "")) as $ids | .part = ""
          | .out = "\n\("Saved requests" | title)  \($ids)\n  \("Add to the backlog with /lbo add \($ids | split(" ")[0]) in Claude Code or $lbo add \($ids | split(" ")[0]) in Codex." | dim)"
        elif .part == "task" and ($l | test("^  \\S+  \\S+")) then ($l | capture("^  (?<id>\\S+)  (?<s>\\S+)(?: (?<t>[0-9]+m))?  est (?<e>\\S*)  (?<title>.*)$") // null) as $c
          | .out = (if $c == null then $l else "  \($c.s | state)  \($c.id | pad($n))  \(if $c.t then "\($c.t)  " else "" end)\($c.title | if . == "(role step)" then "" else . end)" end)
        elif .part == "item" and ($l | test("^  \\S+  [A-Z_]+  ")) then ($l | capture("^  (?<id>\\S+)  (?<s>\\S+)  (?<title>.*)$")) as $c
          | .out = "  \($c.s | state)  \($c.id | pad($n))  \($c.title)"
        elif .part == "item" and ($l | test("^    missing ")) then .out = (if compact(65) then "    " else spaces(16 + $n) end) + ($l[4:] | typed | $Y + . + $Z)
        elif $l | test("^(ORPHAN|UNFINISHED)") then .out = "  \($R)!\($Z) \($l | typed)"
        else .out = ($l | typed) end; .out);

  def report:
    ["tasks", "retries", "blocked", "fixes", "stops", "sessions", "quota"] as $heads
    | ($lines | map(select(test("^\\S+ +(manual|skill|[a-z]+)( +[-0-9.]+){7}$")) | [splits(" +")])) as $rows
    | (if $rows == [] then "no requirement is finished yet" else
        "\("Finished requirements" | title)",
        (if compact($n + 72) then
          $rows[] | . as $c | "  \($c[0] | title)  \($titles[$c[0]] // "")",
            "    \($c[3]) tasks · \($c[4]) retries · \($c[5]) blocked · \($c[6]) fixes",
            "    \($c[7]) stops · \($c[8]) sessions · quota \($c[2] | if . == "-" then . else . + "%" end)"
         else
          ("  \("" | pad($n))  \([$heads[] | left(length + 2)] | join(""))" | dim),
          ($rows[] | . as $c | "  \($c[0] | pad($n))  \([$c[3], $c[4], $c[5], $c[6], $c[7], $c[8], ($c[2] | if . == "-" then . else . + "%" end)] | to_entries | map(.key as $k | .value | left(($heads[$k] | length) + 2)) | join(""))   \($titles[$c[0]] // "")") end),
        ("  stops: times it waited for you;  quota: share of a 5-hour window;  -: not recorded" | dim) end),
      ($lines | map(select((test("^id +method ") or test("^\\S+ +(manual|skill|[a-z]+)( +[-0-9.]+){7}$")) | not)) as $rest | select($rest != []) | "",
        ($rest[] | typed | if test("^(partial|parked|rolled back|delegated) ") then (capture("^(?<k>partial|parked|rolled back|delegated) +(?<t>.*)$") | "\($Y)\(.k | pad(12))\($Z)\(.t)")
          elif test("^(checkpoints|decisions)") then sub("^(?<k>[a-z]+)"; "\($B)\(.k)\($Z)") elif test("^NOT PASSED YET") then $Y + . + $Z else . end));

  def roles:
    ($lines[0] | capture("^item: (?<id>.*)  size: (?<size>.*)  tags: (?<tags>.*)$") // null) as $c
    | if $c == null then $lines[] else
      def role_columns: capture("^(?<role>\\S+) +(?<on>yes|no|on failure|unattended) +(?<tier>[^/ ]+)/(?<effort>\\S+) +\\(rule: (?<rule>.*)\\)  claude=(?<claude>.*) codex=(?<codex>.*)$");
      ([9, ($lines[1:][] | role_columns | .claude | length + 2)] | max) as $claude
      | ([16, ($lines[1:][] | role_columns | .codex | length + 2)] | max) as $codex
      | compact(66 + $claude + $codex) as $stacked
      | "\(if $c.id == "none" then "Roles for a requirement of size \($c.size)" else "Roles for \($c.id)" end | title)\(if $c.id == "none" then "" else "  \($titles[$c.id] // "")\n\("size \($c.size), tags: \(if $c.tags == "" then "none" else $c.tags end)" | dim)" end)", "",
        (if $stacked then empty else spaces(33) + ("when" | pad(25)) + ("Claude" | pad($claude)) + ("Codex" | pad($codex)) + "effort" | dim end),
        ($lines[1:][] | . as $line | (role_columns // null) as $r
          | if $r == null then $line else
            ({always: "for every requirement", off: "switched off", medium: "for size M and L", large: "only for size L", tagged: "with the tag \($r.role)", on_fail: "when a check fails", unattended: "in unattended runs"}[$r.rule] // $r.rule) as $when
            | (if $r.on == "yes" then $G + "✓ runs" elif $r.on == "no" then $D + "- skipped" else $Y + "◐ if needed" end) as $on
            | if $stacked then "  \($r.role | title)  \($on)\($Z)  \($when)", "    Claude \($r.claude) · Codex \($r.codex) · \($r.effort) effort"
              else "  \($on + spaces(12 - ($on | visible)))\($Z)  \($r.role | pad(15))  \($when | pad(25))\($r.claude | pad($claude))\($r.codex | pad($codex))\($r.effort | dim)" end end),
        "", ("Set models and role defaults in config.json, then run lbo setup. See lbo help roles for per-project and per-requirement settings." | dim)
      end;

  def impact:
    foreach $lines[] as $l ({part: ""}; .out = null
      | if $l == "requirements sharing files:" then .part = "req" | .out = ("Requirements that change the same files" | title)
        elif $l == "features on those files:" then .part = "feature" | .out = "\n\("Features in those files" | title)"
        elif $l | test("^rules in force") then .part = "rule" | .out = "\n\("Rules that every requirement must respect" | title)"
        elif .part == "req" and ($l | test("^  \\S+ \\([^)]*\\) ")) then ($l | capture("^  (?<id>\\S+) \\((?<s>[^)]*)\\) (?<t>.*)$")) as $c | ($titles[$c.id] // "") as $t
          | (if $t != "" and ($c.t | startswith($t + ": ")) then [$t, $c.t[($t | length) + 2:]] else [$c.t, ""] end) as [$name, $files]
          | if $c.id == $id then . else .out = "  \($c.s | state)  \($c.id | pad($n))  \($name)"
              + (if $files == "" then "" else ($files | split(", ")) as $f | "\n\(if compact(65) then "    " else spaces(16 + $n) end)\("\($f | length) file\(if ($f | length) == 1 then "" else "s" end): \($f | map(split("/")[-1]) | unique | join(", "))" | dim)" end) end
        elif .part == "feature" and ($l | test("^  \\S+ .* \\([^)]*\\) reqs: ")) then ($l | capture("^  (?<id>\\S+) (?<t>.*) \\((?<s>[^)]*)\\) reqs: (?<r>.*)$")) as $c | ([$c.r | split(",")[] | $states[.] // empty]) as $s
          | .out = "  \((if $s != [] and all($s[]; . == "DONE") then "DONE" else $c.s end) | state)  \($c.id | pad(if compact(65) then 0 else 20 end))  \($c.t)"
        elif .part == "rule" and ($l | test("^  \\S+ [^:]*: ")) then ($l | capture("^  (?<id>\\S+) (?<k>[^:]*): (?<t>.*?)(?: \\[(?<r>[^\\]]*)\\])?$")) as $c
          | .out = "  \($c.id | pad(5))\($c.k | $B + . + $Z)\n       \($c.t)"
        else .out = $l end; .out | select(. != null)),
    "", ("For full paths, pipe lbo impact to cat." | dim);

  def projects:
    if $lines == [] then "no project yet; in a repository: lbo init" else
      $lines[] | if startswith("  loop=") then (capture("^  loop=(?<s>\\S*) feature=(?<f>.*) gate=(?<g>\\S*) active-tasks=(?<n>[0-9]+)(?:  backlog: (?<b>.*))?$")) as $c
          | "  loop \($c.s | loop), \(if ($c.f | none) or ($c.g == "CLOSED" and $c.n == "0") then "no requirement is being built" else "building \($c.f) (step \($c.g), \($c.n) task\(if $c.n == "1" then "" else "s" end))" end)\n  \(if $c.b then "backlog: \($c.b)" else "no backlog yet" | dim end)\n"
        else "\(split("/")[-1] | title)  \(dim)" end end;

  def doctor:
    $lines[] | if test("^feature: .* loop=\\S* gate=\\S*$") then capture("^feature: (?<f>.*) loop=(?<s>\\S*) gate=(?<g>\\S*)$") | "loop: \(.s | loop)   \(if .f | none then "no requirement is being built" else "building \(.f), step \(.g)" end)"
      elif test("^ready: yes") then $G + "✓ " + . + $Z elif test("^ready: no") then $R + "! " + . + $Z
      elif test("^(cannot start yet|would close PARTIAL)") then $Y + typed + $Z else typed end;

  def decisions:
    $lines[] | if test("^\\S.*  (DONE|ACTIVE|PENDING|PARTIAL|PARKED|ROLLED_BACK|REPLACED|REMOVED|NEEDS_UPDATE)\\b") or test("^WAITING FOR YOU") then typed | title
      elif test("^    (why|detail): ") then typed | dim else typed end;

  (if ($lines[0] // "" | startswith("not initialized")) then $lines[] | typed elif $view == "status" then status elif $view == "report" then report elif $view == "roles" then roles elif $view == "impact" then impact
  elif $view == "projects" then projects elif $view == "doctor" then doctor elif $view == "decisions" then decisions else $lines[] end)
  | if $w > 0 then split("\n")[] | reflow else . end
