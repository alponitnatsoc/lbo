#!/usr/bin/env bash
# Build the ready-made files of the Rust program that Homebrew and `lbo setup` download.
#   packaging/build-core.sh <out folder> [target ...]     default: every target this system can build
# Writes lbo-core-<version>-<target>.tar.gz (the program and the license notices) and a .sha256 beside each.
# .github/workflows/release.yml runs it for a tag; packaging/release-files.sh tests and uploads the files.
# When GitHub has no Mac, build the macOS files on one: README.md, "Releasing".
set -eu
export LC_ALL=C COPYFILE_DISABLE=1
out=${1:?usage: build-core.sh <out folder> [target ...]}; shift
mkdir -p "$out"; out=$(cd "$out" && pwd); cd "$(dirname "$0")/.."; top=$(pwd -P)
v=$(sed -n 's/^  version: "\(.*\)"/\1/p' SKILL.md)
if [ $# -eq 0 ]; then case $(uname -s) in
  Darwin) set -- aarch64-apple-darwin x86_64-apple-darwin ;;
  Linux) set -- "$(uname -m)-unknown-linux-musl" ;;   # musl: one static file for every distribution
  *) echo "build-core: no targets for $(uname -s)" >&2; exit 1 ;;
esac; fi
cargo_home=${CARGO_HOME:-$HOME/.cargo}; PATH=$cargo_home/bin:$PATH
lib=$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html
[ -f "$lib" ] || { echo "build-core: the Rust toolchain has no $lib (license notices of its standard library)" >&2; exit 1; }
# Without this the program would carry this machine's folder names, the user's name included.
export RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$top=/lbo -C strip=symbols"
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
for t in "$@"; do
  if command -v rustup >/dev/null; then rustup target add "$t" >/dev/null; fi
  cargo build --release --locked --manifest-path core/Cargo.toml --target "$t" --target-dir "$T/target"
  d=$T/$t; mkdir -p "$d/licenses"
  cp "$T/target/$t/release/lbo-core" "$d/"; cp LICENSE "$d/licenses/lbo.txt"; cp "$lib" "$d/licenses/rust-standard-library.html"
  if grep -qF "$HOME" "$d/lbo-core"; then echo "build-core: the program contains $HOME" >&2; exit 1; fi
  # The packages that end up in this target's program. A package without a license file stops the build.
  cargo tree --locked --manifest-path core/Cargo.toml --target "$t" -e normal,no-proc-macro --prefix none --format '{p}' |
    awk '$1 != "lbo-core" { print $1, substr($2, 2) }' | sort -u > "$T/packages"
  cargo metadata --locked --manifest-path core/Cargo.toml --format-version 1 > "$T/metadata"
  while read -r name ver; do
    src=$(dirname "$(jq -r --arg n "$name" --arg v "$ver" '.packages[] | select(.name == $n and .version == $v) | .manifest_path' "$T/metadata")")
    { echo "$name $ver"; echo; cat "$src"/LICENSE-MIT; } > "$d/licenses/$name.txt"
  done < "$T/packages"
  f=lbo-core-$v-$t.tar.gz
  if tar --version | grep -q GNU; then own=(--owner=0 --group=0 --numeric-owner); else own=(--uid 0 --gid 0 --uname "" --gname "" --no-xattrs); fi
  tar -C "$d" "${own[@]}" -czf "$out/$f" lbo-core licenses
  (cd "$out" && if command -v sha256sum >/dev/null; then sha256sum "$f"; else shasum -a 256 "$f"; fi > "$f.sha256")
  echo "built $out/$f"
done
