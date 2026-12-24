#!/bin/sh
# The test steps of .github/workflows/ci.yml. CI runs this with no argument: every test, then the sync tests
# with serde_json's preserve_order. `sync --release` runs the suites .githooks/pre-push runs; --release is the
# only argument sync mode accepts. `run <step> [--why-on <code> "<cause>"] <command...>` runs one command of a CI step.
# A failing step prints the run code, the step and the exit code. A plain command is printed once with a hint;
# a shell script (sh -c, bash -c) is not printed: the error output above names the failing command.
# The cause is printed only when the exit code is the one named by --why-on.
set -eu
RUN="${RUN:-$(sh "$(dirname "$0")/run-code.sh")}"
USAGE="Usage: scripts/test-gate.sh [sync [--release] | run <step> [--why-on <code> \"<cause>\"] <command...>]"
PRESERVE='(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)'
SYNC='test(/^(crdt|merge|sync)::/) | test(/^merging_two_macs/)'
# bad prints one argument error with the usage line, and exits 2. No shell error text reaches the person.
bad() {
  echo "test-gate[$RUN]: $1. $USAGE" >&2
  exit 2
}
# q prints each argument in single quotes, so the printed command can be pasted and run.
# The x sentinel keeps trailing newlines, which $(...) would drop.
q() { for a in "$@"; do e=$(printf '%sx' "$a" | sed "s/'/'\\\\''/g"); printf " '%s'" "${e%x}"; done; }
# report prints one failure line. shell is 1 for a sh/bash -c script, whose body is not printed.
report() {
  code=$1; step=$2; cmd=$3; want=$4; cause=$5; shell=$6
  if [ -n "$cause" ] && [ "$code" = "$want" ]; then
    echo "test-gate[$RUN]: step $step failed with exit code $code: $cause." >&2
  elif [ "$shell" = 1 ]; then
    echo "test-gate[$RUN]: step $step failed with exit code $code. See the error output above." >&2
  else
    echo "test-gate[$RUN]: step $step failed with exit code $code: $cmd. If no error shows above, the command failed with no output; run it alone as printed in this line." >&2
  fi
  exit "$code"
}
# step_run <step> [--why-on <code> "<cause>"] <command...>: runs the command, and on failure reports from the same argv.
step_run() {
  step=$1; shift
  want=""; cause=""
  if [ "${1:-}" = --why-on ]; then
    [ $# -ge 3 ] || bad "--why-on needs an exit code and a cause"
    want=$2; cause=$3; shift 3
  fi
  [ $# -ge 1 ] || bad "step '$step' needs a command"
  shell=0
  case "$1" in
    sh|bash|*/sh|*/bash)
      for x in "$@"; do [ "$x" = -c ] && shell=1; done ;;
  esac
  "$@" || {
    code=$?
    cmd=$(q "$@")
    report "$code" "$step" "${cmd# }" "$want" "$cause" "$shell"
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
