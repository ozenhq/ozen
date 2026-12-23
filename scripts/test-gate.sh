#!/bin/sh
# The test steps of .github/workflows/ci.yml. CI runs this with no argument: every test, then the sync tests
# with serde_json's preserve_order. `sync [nextest args]` runs the suites .githooks/pre-push runs, and the
# extra args (such as --release) go to both runs. `run <step> <command...>` runs one command of a CI step.
# A failing step prints a run code, the step, the exact command and the exit code, then exits with that code.
set -eu
RUN="${GITHUB_RUN_ID:-$(date -u +%Y%m%dT%H%M%SZ)-$$}-${GITHUB_RUN_ATTEMPT:-1}"
USAGE="Usage: scripts/test-gate.sh [sync [nextest args] | run <step> <command...>]"
PRESERVE='(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)'
SYNC='test(/^(crdt|merge|sync)::/) | test(/^merging_two_macs/)'
# bad prints one argument error with the usage line, and exits 2. No shell error text reaches the person.
bad() {
  echo "test-gate[$RUN]: $1. $USAGE" >&2
  exit 2
}
# q prints each argument in single quotes, so the printed command can be pasted and run.
q() { for a in "$@"; do printf " '%s'" "$(printf '%s' "$a" | sed "s/'/'\\\\''/g")"; done; }
report() {
  code=$1; step=$2; cmd=${3# }
  echo "test-gate[$RUN]: step $step failed with exit code $code: $cmd. See the error above, or run: $cmd" >&2
  exit "$code"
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
    [ $# -ge 3 ] || bad "run needs a step name and a command"
    step=$2; shift 2
    "$@" || report $? "$step" "$(q "$@")"
    ;;
  '')
    need_tool
    cargo nextest run || report $? "1 of 2" "cargo nextest run"
    cargo nextest run --features serde_json/preserve_order -E "$PRESERVE" \
      || report $? "2 of 2" "cargo nextest run --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  sync)
    need_tool
    shift
    for a in "$@"; do
      case $a in
        -E*|-F*|--filter-expr*|--filterset*|--features*|--all-features|--no-default-features)
          bad "'$a' is not allowed in sync mode: the script sets the filter and the feature. Pass only other nextest options, such as --release" ;;
        -*) ;;
        *)
          bad "'$a' is a positional test filter, not allowed in sync mode: the script sets the filter. Pass only nextest options, such as --release" ;;
      esac
    done
    args=$(q "$@")
    cargo nextest run "$@" -E "$SYNC" || report $? "1 of 2" "cargo nextest run$args -E '$SYNC'"
    CARGO_TARGET_DIR=target/preserve-order cargo nextest run "$@" --features serde_json/preserve_order -E "$PRESERVE" \
      || report $? "2 of 2" "CARGO_TARGET_DIR=target/preserve-order cargo nextest run$args --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  *)
    bad "unknown argument '${1:-}'"
    ;;
esac
echo "test-gate: pass"
