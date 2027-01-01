# What a person sees in a terminal: the same lines that agents and scripts get from a pipe, laid out to be read.
# jq -nRr --arg view <command> --arg id <first argument> --argjson w <columns, 0 = any> --slurpfile b <backlog.json> + the colours of lbo.sh
# A line that it does not know is shown as it is, so nothing that lbo says can get lost here.

def spaces($n): if $n > 0 then " " * $n else "" end;
def pad($n): . + spaces($n - length);
def left($n): spaces($n - length) + .;
def fit($in): if $w > 0 and length > $w - $in and $w - $in > 12 then .[:$w - $in - 1] + "…" else . end;
def wrap($in):   # the text in lines that fit, each after the first indented by $in
  if $w == 0 or $w - $in < 30 then . else
    reduce splits(" +") as $word ([""]; if .[-1] == "" then .[-1] = $word elif (.[-1] | length) + 1 + ($word | length) <= $w - $in then .[-1] += " " + $word else . + [$word] end)
    | join("\n" + spaces($in)) end;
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

[inputs] as $lines
| ($b[0].items // []) as $items
| (reduce $items[] as $i ({}; .[$i.id] = ($i.title // ""))) as $titles
| (reduce $items[] as $i ({}; .[$i.id] = $i.status)) as $states
| ([$items[].id | length] | max // 0) as $n

| def status:
    foreach ($lines[], null) as $l ({part: ""}; .out = null
      | if $l == null then (if .none_left then .out = "  nothing is waiting" else . end)
        elif $l | test("^loop: ") then ($l | capture("^loop: (?<s>\\S*) mode=(?<m>\\S*) runtime=(?<r>\\S*) *(?<note>.*)")) as $c
          | .out = "\("Loop" | title)      \($c.s | loop)  \("\($c.m), \($c.r)" | dim)" + (if $c.note == "" then "" else "\n          " + ($c.note | wrap(10)) end)
        elif $l | test("^feature: ") then ($l | capture("^feature: (?<id>.*) gate=(?<g>.*)$")) as $c | .part = "task"
          | .out = (if ($c.id | none) or ($c.g == "CLOSED" and $states[$c.id] != "ACTIVE") then "\("Now" | title)       no requirement is being built" + (if any($items[]; .status == "PENDING") then "\("; build the next one: /lbo next in the agent" | dim)" else "" end)
                    else "\("Now" | title)       \($c.id | title)  \($titles[$c.id] // "" | fit(12 + ($c.id | length)))\n          \("step \($c.g)" | dim)" end)
        elif $l | test("^NOT PASSED YET") then .part = "checks" | .out = "\n\("Left for later, not passed yet" | title)  \("details: lbo deferred" | dim)"
        elif $l | test("^backlog: ") then .part = "item" | .out = "\n\("Backlog" | title)   \($l[9:])"
        elif $l | test("^requests waiting for add") then ($l | sub("^[^:]*: *"; "")) as $ids | .part = ""
          | .out = "\n\("Requests" | title)  \($ids | wrap(10))\n          \("saved, not in the backlog yet; add one in the agent: /lbo add \($ids | split(" ")[0])" | dim)"
        elif .part == "task" and ($l | test("^  \\S+  \\S+")) then ($l | capture("^  (?<id>\\S+)  (?<s>\\S+)(?: (?<t>[0-9]+m))?  est (?<e>\\S*)  (?<title>.*)$") // null) as $c
          | .out = (if $c == null then $l else "  \($c.s | state)  \($c.id | pad($n))  \(if $c.t then "\($c.t)  " else "" end)\($c.title | if . == "(role step)" then "" else . end | fit(24 + $n))" end)
        elif .part == "item" and ($l | test("^  \\S+  [A-Z_]+  ")) then ($l | capture("^  (?<id>\\S+)  (?<s>\\S+)  (?<title>.*)$")) as $c
          | .out = "  \($c.s | state)  \($c.id | pad($n))  \($c.title | fit(16 + $n))"
        elif .part == "item" and ($l | test("^    missing ")) then .out = spaces(16 + $n) + ($l[4:] | typed | wrap(16 + $n) | $Y + . + $Z)
        elif $l | test("^(ORPHAN|UNFINISHED)") then .out = "  \($R)!\($Z) \($l | typed | wrap(4))"
        else .out = ($l | typed) end; .out | select(. != null));

  def report:
    ["tasks", "retries", "blocked", "fixes", "stops", "sessions", "quota"] as $heads
    | ($lines | map(select(test("^\\S+ +(manual|skill|[a-z]+)( +[-0-9.]+){7}$")) | [splits(" +")])) as $rows
    | (if $rows == [] then "no requirement is finished yet" else
        "\("Finished requirements" | title)",
        ("  \("" | pad($n))  \([$heads[] | left(length + 2)] | join(""))" | dim),
        ($rows[] | . as $c | "  \($c[0] | pad($n))  \([$c[3], $c[4], $c[5], $c[6], $c[7], $c[8], ($c[2] | if . == "-" then . else . + "%" end)] | to_entries | map(.key as $k | .value | left(($heads[$k] | length) + 2)) | join(""))   \($titles[$c[0]] // "" | fit($n + 63))"),
        ("  stops: times it waited for you;  quota: share of a 5-hour window;  -: not recorded" | dim) end),
      ($lines | map(select((test("^id +method ") or test("^\\S+ +(manual|skill|[a-z]+)( +[-0-9.]+){7}$")) | not)) as $rest | select($rest != []) | "",
        ($rest[] | typed | if test("^(partial|parked|rolled back|delegated) ") then (capture("^(?<k>partial|parked|rolled back|delegated) +(?<t>.*)$") | "\($Y)\(.k | pad(12))\($Z)\(.t | wrap(12))")
          elif test("^(checkpoints|decisions)") then sub("^(?<k>[a-z]+)"; "\($B)\(.k)\($Z)") elif test("^NOT PASSED YET") then $Y + . + $Z else . end));

  def roles:
    ($lines[0] | capture("^item: (?<id>.*)  size: (?<size>.*)  tags: (?<tags>.*)$")) as $c
    | "\(if $c.id == "none" then "Roles for a requirement of size \($c.size)" else "Roles for \($c.id)" end | title)\(if $c.id == "none" then "" else "  \($titles[$c.id] // "" | fit(12 + ($c.id | length)))\n\("size \($c.size), tags: \(if $c.tags == "" then "none" else $c.tags end)" | dim)" end)", "", (spaces(33) + ("when" | pad(25)) + ("Claude" | pad(9)) + ("Codex" | pad(16)) + "effort" | dim),
      ($lines[1:][] | capture("^(?<role>\\S+) +(?<on>yes|no|on failure|unattended) +(?<tier>[^/ ]+)/(?<effort>\\S+) +\\(rule: (?<rule>.*)\\)  claude=(?<claude>.*) codex=(?<codex>.*)$") as $r
        | "  \(if $r.on == "yes" then $G + "✓ runs      " elif $r.on == "no" then $D + "- skipped   " else $Y + "◐ if needed " end)\($Z)  \($r.role | pad(15))\(
            {always: "for every requirement", off: "switched off", medium: "for size M and L", large: "only for size L", tagged: "with the tag \($r.role)", on_fail: "when a check fails", unattended: "in unattended runs"}[$r.rule] // $r.rule | pad(25))\($r.claude | pad(9))\($r.codex | pad(16))\($r.effort | dim)"),
      "", ("the session that gives out the work uses the model you started it with; models and roles are set in ~/.agent-orchestrator/config.json," | dim),
      ("then: lbo setup. For one requirement: lbo backlog set <id> '{\"roles\": {\"docs\": true}}'" | dim);

  def impact:
    foreach $lines[] as $l ({part: ""}; .out = null
      | if $l == "requirements sharing files:" then .part = "req" | .out = ("Requirements that change the same files" | title)
        elif $l == "features on those files:" then .part = "feature" | .out = "\n\("Features in those files" | title)"
        elif $l | test("^rules in force") then .part = "rule" | .out = "\n\("Rules that every requirement must respect" | title)"
        elif .part == "req" then ($l | capture("^  (?<id>\\S+) \\((?<s>[^)]*)\\) (?<t>.*)$")) as $c | ($titles[$c.id] // "") as $t
          | (if $t != "" and ($c.t | startswith($t + ": ")) then [$t, $c.t[($t | length) + 2:]] else [$c.t, ""] end) as [$name, $files]
          | if $c.id == $id then . else .out = "  \($c.s | state)  \($c.id | pad($n))  \($name | fit(16 + $n))"
              + (if $files == "" then "" else ($files | split(", ")) as $f | "\n\(spaces(16 + $n))\("\($f | length) file\(if ($f | length) == 1 then "" else "s" end): \($f | map(split("/")[-1]) | unique | join(", "))" | fit(16 + $n) | dim)" end) end
        elif .part == "feature" then ($l | capture("^  (?<id>\\S+) (?<t>.*) \\((?<s>[^)]*)\\) reqs: (?<r>.*)$")) as $c | ([$c.r | split(",")[] | $states[.] // empty]) as $s
          | .out = "  \((if $s != [] and all($s[]; . == "DONE") then "DONE" else $c.s end) | state)  \($c.id | pad(20))  \($c.t | fit(36))"
        elif .part == "rule" then ($l | capture("^  (?<id>\\S+) (?<k>[^:]*): (?<t>.*?)(?: \\[(?<r>[^\\]]*)\\])?$")) as $c
          | .out = "  \($c.id | pad(5))\($c.k | $B + . + $Z)\n       \($c.t | wrap(7))"
        else .out = $l end; .out | select(. != null)),
    "", ("full paths: lbo impact \($id) | cat" | dim);

  def projects:
    if $lines == [] then "no project yet; in a repository: lbo init" else
      $lines[] | if startswith("  loop=") then (capture("^  loop=(?<s>\\S*) feature=(?<f>.*) gate=(?<g>\\S*) active-tasks=(?<n>[0-9]+)(?:  backlog: (?<b>.*))?$")) as $c
          | "  loop \($c.s | loop), \(if ($c.f | none) or ($c.g == "CLOSED" and $c.n == "0") then "no requirement is being built" else "building \($c.f) (step \($c.g), \($c.n) task\(if $c.n == "1" then "" else "s" end))" end)\n  \(if $c.b then "backlog: \($c.b)" else "no backlog yet" | dim end)\n"
        else "\(split("/")[-1] | title)  \(dim)" end end;

  def doctor:
    $lines[] | if test("^feature: ") then capture("^feature: (?<f>.*) loop=(?<s>\\S*) gate=(?<g>\\S*)$") | "loop: \(.s | loop)   \(if .f | none then "no requirement is being built" else "building \(.f), step \(.g)" end)"
      elif test("^ready: yes") then $G + "✓ " + . + $Z elif test("^ready: no") then $R + "! " + . + $Z
      elif test("^(cannot start yet|would close PARTIAL)") then $Y + (typed | wrap(2)) + $Z else typed end;

  def decisions:
    $lines[] | if test("^\\S.*  (DONE|ACTIVE|PENDING|PARTIAL|PARKED|ROLLED_BACK|REPLACED|REMOVED|NEEDS_UPDATE)\\b") or test("^WAITING FOR YOU") then typed | title
      elif test("^    why: ") then "    " + (.[4:] | typed | wrap(9) | dim) elif test("^    detail: ") then dim
      elif test("^    ") then "    " + (.[4:] | typed | wrap(7)) else typed end;

  if ($lines[0] // "" | startswith("not initialized")) then $lines[] | typed elif $view == "status" then status elif $view == "report" then report elif $view == "roles" then roles elif $view == "impact" then impact
  elif $view == "projects" then projects elif $view == "doctor" then doctor elif $view == "decisions" then decisions else $lines[] | typed end
