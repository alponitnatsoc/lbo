#!/usr/bin/env bash
# Write the Homebrew formula for a released version into a clone of the tap repository.
#   packaging/homebrew/bump.sh <version> <tap clone>     e.g. bump.sh 0.6.3 ~/repos/homebrew-tap
# The tag v<version> must already be pushed. Then commit and push the tap: users get it with `brew upgrade lbo`.
set -eu
v=${1:?usage: bump.sh <version> <tap clone>}; tap=${2:?usage: bump.sh <version> <tap clone>}
here=$(cd "$(dirname "$0")" && pwd)
url="https://github.com/alponitnatsoc/lbo/archive/refs/tags/v$v.tar.gz"
sum=$(curl -fsSL "$url" | shasum -a 256 | cut -d' ' -f1) || { echo "bump: cannot download $url; is v$v pushed?" >&2; exit 1; }
mkdir -p "$tap/Formula"
sed -e "s/@VERSION@/$v/" -e "s/@SHA256@/$sum/" "$here/lbo.rb.in" > "$tap/Formula/lbo.rb"
echo "wrote $tap/Formula/lbo.rb for v$v ($sum); commit and push the tap"
