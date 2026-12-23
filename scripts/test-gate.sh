#!/bin/sh
# The test steps of .github/workflows/ci.yml: every test that runs here, then the sync tests again with
# serde_json's preserve_order. .rein-gate runs this script too. Exits 1 and names the failing step.
set -eu
cargo nextest run || { echo "test-gate: failed at step 1 of 2: cargo nextest run" >&2; exit 1; }
cargo nextest run --features serde_json/preserve_order \
  -E '(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)' \
  || { echo "test-gate: failed at step 2 of 2: preserve_order run" >&2; exit 1; }
echo "test-gate: pass"
