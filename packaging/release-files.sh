#!/usr/bin/env bash
# The ready-made files of a release, after packaging/build-core.sh has written them to a folder.
#   packaging/release-files.sh test <folder>              run each program this machine can run against tests/core
#   packaging/release-files.sh upload <version> <folder>  add them to the GitHub release; a file already there is kept
#   packaging/release-files.sh check <version>            exactly 4 archives and 4 checksums, and every checksum matches
# An archive and its .sha256 are a pair: the checksum always describes the archive that is on the release, whoever
# uploaded it. Nothing on a release is ever replaced, because the Homebrew formula pins the checksums.
set -eu
export LC_ALL=C
cd "$(dirname "$0")/.."
repo=${GITHUB_REPOSITORY:-alponitnatsoc/lbo}
die() { echo "release-files: $*" >&2; exit 1; }
sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
assets() { gh release view "v$v" --repo "$repo" --json assets --jq '.assets[].name'; }
on_release() { local names; names=$(assets) || die "cannot read release v$v"; printf '%s\n' "$names" | grep -qxF "$1"; }
fetch() { gh release download "v$v" --repo "$repo" --pattern "$1" --dir "$2"; }
u="usage: release-files.sh test <folder> | upload <version> <folder> | check <version>"
cmd=${1:?$u}; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
case $cmd in
  test)
    dir=${2:?$u}; ran=0
    for a in "$dir"/lbo-core-*.tar.gz; do
      [ -f "$a" ] || die "no archives in $dir"
      case $(uname -sm)/$a in
        "Darwin arm64"/*-aarch64-apple-darwin.tar.gz|"Darwin x86_64"/*-x86_64-apple-darwin.tar.gz) ;;
        "Darwin arm64"/*-x86_64-apple-darwin.tar.gz) arch -x86_64 /usr/bin/true 2>/dev/null || { echo "NOT RUN (no Rosetta): $(basename "$a")"; continue; } ;;
        "Linux x86_64"/*-x86_64-unknown-linux-musl.tar.gz|"Linux aarch64"/*-aarch64-unknown-linux-musl.tar.gz) ;;
        *) echo "NOT RUN (another system): $(basename "$a")"; continue ;;
      esac
      [ "$(sum "$a")" = "$(cut -d' ' -f1 "$a.sha256")" ] || die "$a does not match its checksum"
      d=$T/$ran; mkdir "$d"; tar -xzf "$a" -C "$d"; echo "$(basename "$a"):"; LBO_CORE=$d/lbo-core tests/core.sh; ran=$((ran + 1))
    done
    [ "$ran" -gt 0 ] || die "none of the files can run here" ;;
  upload)
    v=${2:?$u}; dir=${3:?$u}
    for a in "$dir"/lbo-core-"$v"-*.tar.gz; do
      [ -f "$a" ] || die "no archives for $v in $dir"
      f=$(basename "$a"); d=$T/$f; mkdir "$d"; ours=0
      # Without --clobber GitHub refuses a name that is taken, also when two uploads run at the same time.
      if on_release "$f"; then :
      elif gh release upload "v$v" "$a" --repo "$repo"; then ours=1
      else on_release "$f" || die "could not upload $f"; fi
      fetch "$f" "$d"
      if [ "$ours" -eq 1 ]; then cmp "$a" "$d/$f" || die "$f arrived damaged"; echo "uploaded $f"; else echo "kept $f, already on the release"; fi
      if ! on_release "$f.sha256"; then
        echo "$(sum "$d/$f")  $f" > "$d/$f.sha256"
        gh release upload "v$v" "$d/$f.sha256" --repo "$repo" || on_release "$f.sha256" || die "could not upload $f.sha256"
      fi
      rm -f "$d/$f.sha256"; fetch "$f.sha256" "$d"
      [ "$(sum "$d/$f")" = "$(cut -d' ' -f1 "$d/$f.sha256")" ] || die "$f on the release does not match its checksum"
    done ;;
  check)
    v=${2:?$u}; want=""
    for t in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl; do
      want="$want$(printf 'lbo-core-%s-%s.tar.gz\nlbo-core-%s-%s.tar.gz.sha256' "$v" "$t" "$v" "$t")
"; done
    names=$(assets) || die "cannot read release v$v"
    diff <(printf '%s' "$want" | sort) <(printf '%s\n' "$names" | sort) || die "v$v does not hold exactly the 8 expected files (< missing, > unexpected)"
    fetch 'lbo-core-*' "$T"
    for a in "$T"/*.tar.gz; do
      [ "$(sum "$a") $(basename "$a")" = "$(awk '{ print $1, $2 }' "$a.sha256")" ] || die "$(basename "$a") does not match its checksum"
    done
    echo "v$v: 8 files, every checksum matches" ;;
  *) die "$u" ;;
esac
