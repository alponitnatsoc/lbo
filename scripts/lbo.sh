#!/usr/bin/env bash
# lbo.sh: the launcher of lbo (loop-budgeted orchestration). lbo itself is the Rust program in core/: this finds it,
# builds or downloads it for `setup`, and starts it. `lbo.sh help` lists the commands. scripts/loop.sh sources this file.
set -eu

# Started through a link (an `lbo` command on the PATH), find the real script. Homebrew sets LBO_SKILL_DIR to its
# stable opt path, so skill links, agent files and permission rules keep working after `brew upgrade`.
self=${BASH_SOURCE[0]}; while [ -L "$self" ]; do l=$(readlink "$self"); case $l in /*) self=$l ;; *) self=$(dirname "$self")/$l ;; esac; done
SOURCE_DIR=$(cd "$(dirname "$self")" && pwd)
SKILL_DIR=${LBO_SKILL_DIR:-${SOURCE_DIR%/*}}
version() { sed -n 's/^  version: "\(.*\)"/\1/p' "$SKILL_DIR/SKILL.md"; }

# Homebrew puts the program in bin/; in a clone `lbo setup` builds it in core/target or, without Rust, downloads it to
# core/download/<version>. LBO_CORE names another build, or is empty for none.
core_matches() { [ -x "$1" ] && [ "$("$1" interface 2>/dev/null)" = lbo-cli-v1 ]; }   # an older build answers otherwise
not_newer() {   # is no file under $1, all of which may be compiled in, newer than the build $2?
  local f
  for f in "$1"/*; do
    if [ -d "$f" ]; then not_newer "$f" "$2" || return 1; elif [ "$f" -nt "$2" ]; then return 1; fi
  done
}
find_core() {   # the program of the skill folder $1; sets CORE, empty when there is none to use
  CORE=${LBO_CORE-$1/bin/lbo-core}
  if [ -z "${LBO_CORE+set}" ] && [ ! -x "$CORE" ]; then
    CORE=$1/core/target/release/lbo-core
    if [ -x "$CORE" ]; then   # a build older than a clone's source is not used
      if ! not_newer "$1/core/src" "$CORE" || ! not_newer "$1/core/text" "$CORE" ||
        [ "$1/core/Cargo.toml" -nt "$CORE" ] || [ "$1/core/Cargo.lock" -nt "$CORE" ]; then CORE=""; fi
    else
      CORE=$1/core/download/$(version 2>/dev/null || true)/lbo-core
    fi
  fi
  core_matches "$CORE" || CORE=""
}
find_core "$SKILL_DIR"
# LBO_SKILL_DIR names the folder that paths are written with; without a program there, the one beside this script runs.
[ -n "$CORE" ] || [ "$SKILL_DIR" = "${SOURCE_DIR%/*}" ] || find_core "${SOURCE_DIR%/*}"
NO_CORE="this needs lbo's Rust program, which is missing or older than its source; nothing was changed. Install it: $SKILL_DIR/scripts/lbo.sh setup   (Homebrew: brew reinstall lbo)"
[ "${BASH_SOURCE[0]}" = "$0" ] || return 0   # sourced by loop.sh

core_install() {   # a clone's Rust program: built from its source when Rust is here, otherwise the release's ready-made file
  local built=$SKILL_DIR/core/target/release/lbo-core releases cargo v t d f sum
  [ -z "${LBO_CORE+set}" ] && [ -z "${LBO_NO_CORE:-}" ] && [ -z "$CORE" ] || return 0
  releases=${LBO_RELEASES:-https://github.com/alponitnatsoc/lbo/releases/download}
  cargo=$(command -v cargo || true); [ -n "$cargo" ] || cargo=$HOME/.cargo/bin/cargo
  if [ -x "$cargo" ]; then
    echo "  building the Rust program from this clone's source"
    if "$cargo" build -q --release --locked --manifest-path "$SKILL_DIR/core/Cargo.toml"; then
      touch "$built"; CORE=$built; return   # cargo leaves an unchanged program's date alone, and it would count as old
    fi
    echo "  the build failed; trying the ready-made file"
  fi
  case $(uname -s)-$(uname -m) in
    Darwin-arm64) t=aarch64-apple-darwin ;; Darwin-x86_64) t=x86_64-apple-darwin ;;
    Linux-aarch64|Linux-arm64) t=aarch64-unknown-linux-musl ;; Linux-x86_64) t=x86_64-unknown-linux-musl ;;
    *) echo "  no ready-made Rust program for $(uname -sm)"; return 0 ;;
  esac
  v=$(version); f=lbo-core-$v-$t.tar.gz; d=$(mktemp -d)
  if ! curl -fsSL -o "$d/$f" "$releases/v$v/$f" || ! curl -fsSL -o "$d/sum" "$releases/v$v/$f.sha256"; then
    echo "  could not download $f"
  else
    if command -v sha256sum >/dev/null; then sum=$(sha256sum "$d/$f"); else sum=$(shasum -a 256 "$d/$f"); fi
    if [ "${sum%% *}" != "$(cut -d' ' -f1 "$d/sum")" ]; then echo "  $f does not match its checksum and was not installed"
    else
      mkdir "$d/new"
      if tar -xzf "$d/$f" -C "$d/new" && core_matches "$d/new/lbo-core"; then
        mkdir -p "$SKILL_DIR/core/download"
        rm -rf "$SKILL_DIR/core/download/$v"
        mv "$d/new" "$SKILL_DIR/core/download/$v"
        rm -f "$built"; CORE=$SKILL_DIR/core/download/$v/lbo-core   # an older build would be used first
        echo "  downloaded the Rust program for v$v"
      else
        echo "  the v$v download is incompatible with this checkout; build it with Cargo or install a published version"
      fi
    fi
  fi
  rm -rf "$d"
}

[ "${1:-}" != setup ] || core_install
[ -z "$CORE" ] || exec "$CORE" cli "$SOURCE_DIR/${self##*/}" "$@"

# Without the program, only what tells the person where they are.
needs_setup() {
  echo "lbo's Rust program is missing or older than its source, so only help, version, check and setup work."
  echo "For every other command, run: $SKILL_DIR/scripts/lbo.sh setup"
  echo "  setup builds the program with Rust 1.101 or newer (https://rustup.rs). Without Rust it downloads the ready-made"
  echo "  file of this version, which needs curl and tar and a published release."
  echo "  Installed with Homebrew: brew reinstall lbo (ready-made, no Rust needed)."
  echo "lbo also needs git, and Claude Code or Codex for agent work."
}
commands() {   # $1 = one command, or nothing for all: their lines in the text that the program embeds
  local line on=""
  while IFS= read -r line; do
    case $line in
      "#   lbo.sh "*) line=${line#"#   lbo.sh "}; [ -z "$1" ] || { on=""; [ "${line%% *}" != "$1" ] || on=1; }
        [ -n "$1" ] && [ -z "$on" ] || echo "  lbo $line" ;;
      "#    "*) [ -n "$1" ] && [ -z "$on" ] || echo "${line#\#}" ;;
      *) on="" ;;
    esac
  done < "$SOURCE_DIR/../core/text/commands.txt"
}
case ${1:-} in
  ""|help|-h|--help)
    needs_setup
    text=$(commands "${2:-}")
    [ -n "$text" ] || { echo "lbo: no command '${2:-}'; run: lbo help" >&2; exit 1; }
    printf '\nCommands:\n%s\n' "$text"
    exit 0 ;;
  --version|-v) echo "lbo $(version)"; exit 0 ;;
  version)
    echo "lbo $(version)"
    at=$(cd "$SKILL_DIR" && pwd -P)
    case $at in */Cellar/*) how="Homebrew" ;; *) how=$(git -C "$at" describe --tags --always --dirty 2>/dev/null) && how="a clone at $how" || how="a copy" ;; esac
    echo "  runs from: $at  ($how)"
    echo "  Rust program: missing or older than its source; run: lbo setup"
    exit 0 ;;
  check)
    echo "missing, or older than its source: the Rust program"
    echo "run: lbo.sh setup"
    exit 1 ;;
  setup) echo "lbo: lbo's Rust program could not be built or downloaded, so nothing was set up. Install Rust (https://rustup.rs) and run setup again, or: brew reinstall lbo" >&2 ;;
  *) echo "lbo: $NO_CORE" >&2 ;;
esac
exit 1
