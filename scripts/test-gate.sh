#!/bin/sh
# The test steps of .github/workflows/ci.yml. CI runs this with no argument: every test, then the sync tests
# with serde_json's preserve_order. `sync [nextest args]` runs the suites .githooks/pre-push runs, and the
# extra args (such as --release) go to both runs. .rein-gate (PR #238) will call this.
# A failing step prints a run code, the cause from cargo's exit code, and the exact command, then exits
# with cargo's own exit code.
set -eu
RUN="${GITHUB_RUN_ID:-$(date -u +%Y%m%dT%H%M%SZ)-$$}"
PRESERVE='(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)'
SYNC='test(/^(crdt|merge|sync)::/) | test(/^merging_two_macs/)'
fail() {
  code=$1; step=$2; cmd=$3
  case $code in
    100) cause="tests failed" ;;
    101) cause="build failed" ;;
    *) cause="setup or tool missing; is cargo-nextest installed?" ;;
  esac
  echo "test-gate[$RUN]: step $step of 2 failed ($cause): $cmd. Run it alone to see the error." >&2
  exit "$code"
}
case "${1:-}" in
  '')
    cargo nextest run || fail $? 1 "cargo nextest run"
    cargo nextest run --features serde_json/preserve_order -E "$PRESERVE" \
      || fail $? 2 "cargo nextest run --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  sync)
    shift
    cargo nextest run "$@" -E "$SYNC" || fail $? 1 "cargo nextest run $* -E '$SYNC'"
    CARGO_TARGET_DIR=target/preserve-order cargo nextest run "$@" --features serde_json/preserve_order -E "$PRESERVE" \
      || fail $? 2 "CARGO_TARGET_DIR=target/preserve-order cargo nextest run $* --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  *)
    echo "test-gate[$RUN]: unknown argument '$1'. Usage: scripts/test-gate.sh [sync [nextest args]]" >&2
    exit 2
    ;;
esac
echo "test-gate: pass"
