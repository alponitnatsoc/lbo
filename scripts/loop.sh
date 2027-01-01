#!/usr/bin/env bash
# Headless loop driver for lbo (loop-budgeted orchestration): the launcher. `loop.sh --help` says how to use it.
# shellcheck disable=SC2317 # lbo.sh returns when sourced, which shellcheck does not see
set -eu

# Started through a link (a `lbo-loop` command on the PATH), find the real script; Homebrew sets LBO_SKILL_DIR
# to its stable opt path, so links and permission rules survive upgrades.
self=$0; while [ -L "$self" ]; do l=$(readlink "$self"); case $l in /*) self=$l ;; *) self=$(dirname "$self")/$l ;; esac; done
HERE=${LBO_SKILL_DIR:+$LBO_SKILL_DIR/scripts}; HERE=${HERE:-$(cd "$(dirname "$self")" && pwd)}
case ${1:-} in --version|-v) exec "$HERE/lbo.sh" --version ;; esac
# shellcheck source=scripts/lbo.sh
. "$HERE/lbo.sh"   # finds the program: CORE, or NO_CORE says what to do
[ -n "$CORE" ] || { echo "loop: $NO_CORE" >&2; exit 2; }
# The process table shows this as "lbo-core drive ...": how a command knows that it runs in a loop session (core/src/owner.rs).
exec "$CORE" drive "$HERE/loop.sh" "$@"
