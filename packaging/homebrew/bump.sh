#!/usr/bin/env bash
# Write the Homebrew formula for a released version into a clone of the tap repository.
#   packaging/homebrew/bump.sh <version> <tap clone>     e.g. bump.sh 0.6.3 ~/repos/homebrew-tap
# The tag v<version> must already be pushed and its release must hold the four ready-made files. Then commit and
# push the tap: users get it with `brew upgrade lbo`.
set -eu
v=${1:?usage: bump.sh <version> <tap clone>}; tap=${2:?usage: bump.sh <version> <tap clone>}
here=$(cd "$(dirname "$0")" && pwd); repo=https://github.com/alponitnatsoc/lbo
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
sum() { shasum -a 256 "$1" | cut -d' ' -f1; }
curl -fsSL -o "$T/source" "$repo/archive/refs/tags/v$v.tar.gz" || { echo "bump: cannot download the source of v$v; is the tag pushed?" >&2; exit 1; }
edits=(-e "s/@VERSION@/$v/g" -e "s/@SHA256@/$(sum "$T/source")/")
for t in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl; do
  f=lbo-core-$v-$t.tar.gz
  curl -fsSL -o "$T/$f" "$repo/releases/download/v$v/$f" && curl -fsSL -o "$T/$f.sha256" "$repo/releases/download/v$v/$f.sha256" || {
    echo "bump: the release v$v has no $f. See the Release workflow; the macOS files can also be built on a Mac: packaging/build-core.sh" >&2; exit 1; }
  s=$(sum "$T/$f"); [ "$s" = "$(cut -d' ' -f1 "$T/$f.sha256")" ] || { echo "bump: $f does not match its checksum" >&2; exit 1; }
  edits+=(-e "s/@SHA256-$t@/$s/")
done
mkdir -p "$tap/Formula"
sed "${edits[@]}" "$here/lbo.rb.in" > "$tap/Formula/lbo.rb"
echo "wrote $tap/Formula/lbo.rb for v$v; commit and push the tap"
