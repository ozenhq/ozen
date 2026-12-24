#!/bin/sh
# The test steps of .github/workflows/ci.yml. CI runs this with no argument: every test, then the sync tests
# with serde_json's preserve_order. `sync --release` runs the suites .githooks/pre-push runs; --release is the
# only argument sync mode accepts. `run <step> [--why "<cause>"] <command...>` runs one command of a CI step.
# A failing step prints a run code, the step, the exact command, the exit code and a hint, then exits with that code.
set -eu
RUN="${GITHUB_RUN_ID:-$(date -u +%Y%m%dT%H%M%SZ)-$$}-${GITHUB_RUN_ATTEMPT:-1}"
USAGE="Usage: scripts/test-gate.sh [sync [--release] | run <step> [--why \"<cause>\"] <command...>]"
PRESERVE='(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)'
SYNC='test(/^(crdt|merge|sync)::/) | test(/^merging_two_macs/)'
# bad prints one argument error with the usage line, and exits 2. No shell error text reaches the person.
bad() {
  echo "test-gate[$RUN]: $1. $USAGE" >&2
  exit 2
}
# q prints each argument in single quotes, so the printed command can be pasted and run.
q() { for a in "$@"; do printf " '%s'" "$(printf '%s' "$a" | sed "s/'/'\\\\''/g")"; done; }
# report prints the failure from the command's own argv (cmd), with the cause when one was given.
report() {
  code=$1; step=$2; cmd=$3; why=$4
  if [ -n "$why" ]; then
    echo "test-gate[$RUN]: step $step failed with exit code $code: $cmd. $why." >&2
  else
    echo "test-gate[$RUN]: step $step failed with exit code $code: $cmd. If no error shows above, the command failed with no output; run it alone: $cmd" >&2
  fi
  exit "$code"
}
# step_run <step> [--why "<cause>"] <command...>: runs the command, and on failure reports from the same argv.
step_run() {
  step=$1; shift
  why=""
  if [ "${1:-}" = --why ]; then
    [ $# -ge 2 ] || bad "--why needs a cause"
    why=$2; shift 2
  fi
  [ $# -ge 1 ] || bad "step '$step' needs a command"
  "$@" || {
    code=$?
    cmd=$(q "$@")
    report "$code" "$step" "${cmd# }" "$why"
  }
}
need_tool() {
  command -v cargo >/dev/null 2>&1 || {
    echo "test-gate[$RUN]: cargo is not installed. Install Rust with rustup, then run this again." >&2
    exit 127
  }
  out=$(cargo nextest --version 2>&1) || {
    echo "test-gate[$RUN]: \`cargo nextest --version\` failed: $out. Is cargo-nextest installed and working? Install it with: cargo install cargo-nextest --locked, then run this again." >&2
    exit 127
  }
}
case "${1:-}" in
  run)
    shift
    [ $# -ge 1 ] || bad "run needs a step name and a command"
    step_run "$@"
    ;;
  '')
    need_tool
    step_run "1 of 2" cargo nextest run
    step_run "2 of 2" cargo nextest run --features serde_json/preserve_order -E "$PRESERVE"
    ;;
  sync)
    need_tool
    shift
    for a in "$@"; do
      case $a in
        --release) ;;
        *) bad "argument '$a' is not allowed in sync mode. Allowed: --release" ;;
      esac
    done
    step_run "1 of 2" cargo nextest run "$@" -E "$SYNC"
    step_run "2 of 2" env CARGO_TARGET_DIR=target/preserve-order cargo nextest run "$@" --features serde_json/preserve_order -E "$PRESERVE"
    ;;
  *)
    bad "unknown argument '${1:-}'"
    ;;
esac
echo "test-gate: pass"
