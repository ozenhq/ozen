#!/bin/sh
# The test steps of .github/workflows/ci.yml. CI runs this with no argument: every test, then the sync tests
# with serde_json's preserve_order. `sync [nextest args]` runs the suites .githooks/pre-push runs, and the
# extra args (such as --release) go to both runs. .rein-gate (PR #238) will call this.
# A failing step prints its run code and step, and exits with cargo's own exit code.
set -eu
PRESERVE='(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)'
SYNC='test(/^(crdt|merge|sync)::/) | test(/^merging_two_macs/)'
fail() { code=$1; step=$2; what=$3; echo "test-gate[TG1]: step $step of 2 failed: $what. Run it alone to see the failing test." >&2; exit "$code"; }
if [ "${1:-}" = sync ]; then
  shift
  cargo nextest run "$@" -E "$SYNC" || fail $? 1 "cargo nextest run -E sync suites"
  CARGO_TARGET_DIR=target/preserve-order cargo nextest run "$@" --features serde_json/preserve_order -E "$PRESERVE" \
    || fail $? 2 "cargo nextest run --features serde_json/preserve_order (preserve_order suites)"
else
  cargo nextest run || fail $? 1 "cargo nextest run"
  cargo nextest run --features serde_json/preserve_order -E "$PRESERVE" \
    || fail $? 2 "cargo nextest run --features serde_json/preserve_order (preserve_order suites)"
fi
echo "test-gate: pass"
