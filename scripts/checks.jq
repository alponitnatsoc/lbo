# Read the arguments of "lbo.sh exec ..." without running a shell. A single-
# quoted command may contain arbitrary syntax. In double quotes support HOME
# and literal characters. Other expansions cannot be verified after the fact.
def quoted:
  .[1:-1] | gsub("(?<s>\\\\.|\\$\\{HOME\\}|\\$HOME(?![A-Za-z0-9_])|[$\u0060])";
    if .s == "$HOME" or .s == "$" + "{HOME}" then $home
    elif .s == "$" or .s == "\u0060" then error("dynamic command")
    elif .s[1:] | IN("\\", "\"", "$", "\u0060") then .s[1:] else .s end);

# Adjacent fragments make one word, including @sh's '\'' for an apostrophe.
# exec joins its arguments with one space. Preserve whitespace inside quotes.
def arguments:
  reduce scan("'[^']*'|\"(?:[^\"\\\\]|\\\\.)*\"|\\\\.|[a-zA-Z0-9._/+=:@%,-]+|[ \\t]+|.") as $part
    ([null]; if $part | test("^[ \\t]") then . + [null]
         else .[-1] = ((.[-1] // "") + ($part |
           if IN("'", "\"", "\\") then error("unfinished quote or escape")
           elif startswith("'") then .[1:-1]
           elif startswith("\"") then quoted
           elif startswith("\\") then .[1:]
           elif test("^[a-zA-Z0-9._/+=:@%,-]+$") then .
           else error("dynamic command") end)) end)
  | map(select(. != null)) | join(" ");

def wrapper:
  capture("^[ \\t]*(?:[a-zA-Z0-9._/+-]*/)?lbo(?:\\.sh)?[ \\t]+exec[ \\t]+(?<opts>(?:(?:-n|--max|--quiet)[ \\t]+[1-9][0-9]{0,8}[ \\t]+)*)(?<name>[a-zA-Z0-9._][a-zA-Z0-9._-]*)[ \\t]+(?<args>.+)$")
  | . as $row
  | reduce ($row.opts | scan("(-n|--max|--quiet)[ \\t]+([0-9]+)")) as $o
      ({name: $row.name, cmd: ($row.args | arguments)};
       .[{"-n":"repeat","--max":"max","--quiet":"quiet"}[$o[0]]] = ($o[1] | tonumber))
  | select(.cmd | test("[^[:space:]]"));

(.feature.deferred // []) as $later | (.feature.data // []) as $data
| (.feature.checks // []) | to_entries[] | .value as $check
| {check: $check, deferred: any($later[]; . == $check), data: any($data[]; . == $check),
   repeat: 1, name: "check-\(.key + 1)", max: null, quiet: null}
| if $check | test("\\A([^ \\t\\n]*lbo\\.sh[ \\t]+)?diffcheck([ \\t]|\\z)") and (test("[;&|<>`\\n]|\\$\\(") | not) then   # with `&& make test` behind it, it is a command to run
    select(.data) + {cmd: null, wrapped: false, deferred: false, run: "Use a data check that tests behavior. diffcheck only checks file paths."}
  elif $check | test("^[ \\t]*(?:[^[:space:]]*/)?lbo(?:\\.sh)?[ \\t]+exec([ \\t]|$)") then
    . + {wrapped: true, run: $check} + ((try ($check | select(test("[\\r\\n]") | not) | wrapper)) //
      {cmd: null, deferred: false, run: "Unsupported exec wrapper. List the command directly or single-quote it after the log name."})
  else . + {wrapped: false, run: "\($x) \(.name) \($check | @sh)", cmd: $check} end
