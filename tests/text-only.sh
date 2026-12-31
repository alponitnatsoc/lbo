#!/usr/bin/env bash
# Do two commits differ only in texts that the runtime checks never read?
#   tests/text-only.sh <base> <commit>    exit 0: yes, those tests can be left out; exit 1: no, or not certain
# CI and packaging/release.sh ask this. The documentation smoke check always runs.
# Add a path here only after verifying that the runtime checks pass without it.
set -u
texts='^(README|CHANGELOG|CONTRIBUTING|COMMERCIAL|AGENTS|CLAUDE|SKILL)\.md$|^LICENSE$|^(docs|references|assets)/[^"]*\.(md|svg|png)$'
cd "$(dirname "$0")/.." || exit 1
say() { echo "text-only: $1"; exit "$2"; }
for c in "${1:-}" "${2:-}"; do
  case $c in ''|-*|0000000000*) say "no commit to compare with: run everything" 1 ;; esac
  git rev-parse -q --verify "$c^{commit}" > /dev/null || say "commit $c is not known here: run everything" 1
done
files=$(git -c core.quotePath=true diff --name-only --no-renames --no-ext-diff "$1" "$2" --) || say "git cannot compare: run everything" 1
[ -n "$files" ] || say "nothing differs, which is no reason to leave tests out: run everything" 1
other=$(printf '%s\n' "$files" | LC_ALL=C grep -vE "$texts" | head -5)
[ -z "$other" ] || say "not only texts: run everything ($(printf '%s' "$other" | tr '\n' ' '))" 1
say "only texts changed: $(printf '%s' "$files" | tr '\n' ' ')" 0
