#!/bin/sh
# The test steps of .github/workflows/ci.yml. CI runs this with no argument: every test, then the sync tests
# with serde_json's preserve_order. `sync [nextest args]` runs the suites .githooks/pre-push runs, and the
# extra args (such as --release) go to both runs.
# A failing step prints a run code, the step, the exact command and the exit code, then exits with that code.
set -eu
RUN="${GITHUB_RUN_ID:-$(date -u +%Y%m%dT%H%M%SZ)-$$}-${GITHUB_RUN_ATTEMPT:-1}"
PRESERVE='(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)'
SYNC='test(/^(crdt|merge|sync)::/) | test(/^merging_two_macs/)'
fail() {
  code=$1; step=$2; cmd=$3
  echo "test-gate[$RUN]: step $step of 2 failed with exit code $code: $cmd. Run that command to see the error." >&2
  exit "$code"
}
need_tool() {
  out=$(cargo nextest --version 2>&1) || {
    echo "test-gate[$RUN]: \`cargo nextest --version\` failed: $out. Install cargo and cargo-nextest (cargo install cargo-nextest --locked), then run this again." >&2
    exit 127
  }
}
case "${1:-}" in
  '')
    need_tool
    cargo nextest run || fail $? 1 "cargo nextest run"
    cargo nextest run --features serde_json/preserve_order -E "$PRESERVE" \
      || fail $? 2 "cargo nextest run --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  sync)
    need_tool
    shift
    args=$(for a in "$@"; do printf ' "%s"' "$a"; done)
    cargo nextest run "$@" -E "$SYNC" || fail $? 1 "cargo nextest run$args -E '$SYNC'"
    CARGO_TARGET_DIR=target/preserve-order cargo nextest run "$@" --features serde_json/preserve_order -E "$PRESERVE" \
      || fail $? 2 "CARGO_TARGET_DIR=target/preserve-order cargo nextest run$args --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  *)
    echo "test-gate[$RUN]: unknown argument '$1'. Usage: scripts/test-gate.sh [sync [nextest args]]" >&2
    exit 2
    ;;
esac
echo "test-gate: pass"
