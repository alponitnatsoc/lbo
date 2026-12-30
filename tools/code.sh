#!/usr/bin/env bash
# Look up one part of a file instead of reading the whole file. For work on lbo itself; it reads the files as they
# are now, uncommitted changes included, and changes nothing. The code graph cannot see the commands of lbo.sh,
# because they are branches of a `case` and not functions.
#   tools/code.sh list FILE...          the parts of each file: lines, size in bytes, name
#   tools/code.sh show FILE NAME|LINE   print one part, by its name or by a line number inside it
# Parts are commands and functions (shell), items and methods (Rust), headings (Markdown), and the comment
# blocks that start a section in tests/*.sh. `show` stops after 200 lines (LINES_MAX) and says where to go on.
set -euo pipefail

die() { echo "code.sh: $*" >&2; exit 1; }

parts() {   # $1 file -> "first line <tab> last line <tab> bytes <tab> name", one per part, covering the whole file
  local kind
  case $1 in *.rs) kind="rs" ;; *.md) kind="md" ;; */tests/*.sh|tests/*.sh) kind="test" ;; *) kind="sh" ;; esac
  LC_ALL=C awk -v kind="$kind" '
    function part(name, at) { if (n && first[n] == at) { title[n] = name; return } n++; first[n] = at; title[n] = name }
    BEGIN { part("(top)", 1) }
    { size[NR] = length($0) + 1
      note = (kind == "rs") ? ($0 ~ /^ *(\/\/|#\[)/) : ($0 ~ /^#/)
      if (!note) { start = lead ? lead : NR; lead = 0 } else if (!lead) lead = NR }
    kind == "md" { if ($0 ~ /^ *```/) fence = !fence
      if (!fence && $0 ~ /^#+ /) { t = $0; sub(/^#+ /, "", t); part(t, NR) }
      next }
    kind == "rs" { if (!note && $0 ~ /^(    )?(pub(\([a-z]+\))? )?(const |async |unsafe )*(fn|struct|enum|trait|impl|mod|type|static) *[<A-Za-z_]/) {
        t = $0; sub(/^ */, "", t); sub(/^pub(\([a-z]+\))? /, "", t); sub(/ *[{;].*$/, "", t)
        if (t !~ /^impl/) { sub(/^(const |async |unsafe )*(fn|struct|enum|trait|mod|type|static) */, "", t); sub(/[^A-Za-z0-9_].*$/, "", t) }
        part(t, start) }
      next }
    kind == "test" && note && lead == NR && $0 ~ /^# / { part(substr($0, 3, 90), NR); next }
    !note && $0 ~ /^[A-Za-z_][A-Za-z0-9_]*\(\)/ { t = $0; sub(/\(.*/, "", t); part(t, start); next }
    kind == "sh" && $0 ~ /^  [a-z][a-z|-]*\)/ { t = $0; sub(/^ */, "", t); sub(/\).*/, "", t); part(t, NR) }
    END { for (i = 1; i <= n; i++) { last = (i < n) ? first[i + 1] - 1 : NR; b = 0
            for (l = first[i]; l <= last; l++) b += size[l]
            printf "%d\t%d\t%d\t%s\n", first[i], last, b, title[i] } }' "$1"
}

cmd=${1:-}; [ $# -gt 0 ] && shift
case $cmd in
  list)
    [ $# -gt 0 ] || die "usage: tools/code.sh list FILE..."
    for f in "$@"; do
      [ -f "$f" ] || die "no file $f"
      echo "$f ($(wc -l < "$f" | tr -d ' ') lines, $(wc -c < "$f" | tr -d ' ') bytes)"
      parts "$f" | awk -F '\t' '{ printf "  %s-%s  %sb  %s\n", $1, $2, $3, $4 }'
    done ;;
  show)
    [ $# -eq 2 ] || die "usage: tools/code.sh show FILE NAME|LINE"
    [ -f "$1" ] || die "no file $1"
    found=$(parts "$1" | WANT=$2 awk -F '\t' 'BEGIN { w = ENVIRON["WANT"]; num = (w ~ /^[0-9]+$/) }
      num { if (w + 0 >= $1 && w + 0 <= $2) print; next }
      $4 == w || index("|" $4 "|", "|" w "|") { print }')
    # No part has exactly this name: take the ones that contain it
    [ -n "$found" ] || found=$(parts "$1" | WANT=$2 awk -F '\t' 'index(tolower($4), tolower(ENVIRON["WANT"]))')
    [ -n "$found" ] || die "no part '$2' in $1; see: tools/code.sh list $1"
    if [ "$(wc -l <<<"$found")" -gt 5 ]; then
      echo "'$2' matches several parts; show one by its line number:"; awk -F '\t' '{ printf "  %s-%s  %s\n", $1, $2, $4 }' <<<"$found"; exit 1
    fi
    max=${LINES_MAX:-200}
    while IFS=$'\t' read -r a b _ name; do
      echo "== $1:$a-$b  $name"
      end=$b; [ $((b - a + 1)) -le "$max" ] || end=$((a + max - 1))
      sed -n "${a},${end}p" "$1"
      [ "$end" -eq "$b" ] || echo "== stopped after $max lines; the rest is lines $((end + 1))-$b"
    done <<<"$found" ;;
  *) sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'; [ -z "$cmd" ] || exit 1 ;;
esac
