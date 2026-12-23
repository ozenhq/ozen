#!/bin/sh
# The test steps of .github/workflows/ci.yml. CI runs this with no argument: every test, then the sync tests
# with serde_json's preserve_order. `sync [nextest args]` runs the suites .githooks/pre-push runs, and the
# extra args (such as --release) go to both runs.
# A failing step prints a run code, the step, the cause and the exact command, then exits with the code.
# `selftest` checks that the causes are right, with a fake cargo in a temp folder.
set -eu
RUN="${GITHUB_RUN_ID:-$(date -u +%Y%m%dT%H%M%SZ)-$$}"
PRESERVE='(test(/^(crdt|merge|sync)::/) - test(/golden/)) | test(/^merging_two_macs/)'
SYNC='test(/^(crdt|merge|sync)::/) | test(/^merging_two_macs/)'
cause() {
  case $1 in
    100) echo "tests failed" ;;
    101) echo "build failed" ;;
    4) echo "no tests matched the filter" ;;
    94) echo "the filter expression is not valid" ;;
    104) echo "nextest could not list the tests" ;;
    *)
      if [ "$1" -gt 128 ]; then echo "stopped by signal $(($1 - 128))"
      else echo "nextest exited with code $1"; fi ;;
  esac
}
fail() {
  code=$1; step=$2; cmd=$3
  echo "test-gate[$RUN]: step $step of 2 failed ($(cause "$code")): $cmd. Run it alone to see the error." >&2
  exit "$code"
}
need_nextest() {
  cargo nextest --version >/dev/null 2>&1 || {
    echo "test-gate[$RUN]: cargo-nextest is not installed. Install it: cargo install cargo-nextest --locked" >&2
    exit 127
  }
}
selftest() {
  dir=$(mktemp -d)
  printf '%s\n' '#!/bin/sh' 'if [ "$1" = nextest ] && [ "$2" = --version ]; then exit 0; fi' 'exit "$FAKE_CODE"' > "$dir/cargo"
  chmod +x "$dir/cargo"
  for pair in "4:no tests matched" "101:build failed" "130:stopped by signal 2"; do
    code=${pair%%:*}; want=${pair#*:}
    rc=0; msg=$(FAKE_CODE=$code PATH="$dir:$PATH" sh "$0" 2>&1 >/dev/null) || rc=$?
    if [ "$rc" != "$code" ] || ! printf '%s' "$msg" | grep -q "$want"; then
      echo "test-gate: selftest FAILED for exit $code: rc=$rc msg=$msg" >&2
      rm -rf "$dir"; exit 1
    fi
  done
  rm -rf "$dir"
  echo "test-gate: selftest pass"
}
case "${1:-}" in
  selftest) selftest; exit 0 ;;
  '')
    need_nextest
    cargo nextest run || fail $? 1 "cargo nextest run"
    cargo nextest run --features serde_json/preserve_order -E "$PRESERVE" \
      || fail $? 2 "cargo nextest run --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  sync)
    need_nextest
    shift
    cargo nextest run "$@" -E "$SYNC" || fail $? 1 "cargo nextest run $* -E '$SYNC'"
    CARGO_TARGET_DIR=target/preserve-order cargo nextest run "$@" --features serde_json/preserve_order -E "$PRESERVE" \
      || fail $? 2 "CARGO_TARGET_DIR=target/preserve-order cargo nextest run $* --features serde_json/preserve_order -E '$PRESERVE'"
    ;;
  *)
    echo "test-gate[$RUN]: unknown argument '$1'. Usage: scripts/test-gate.sh [sync [nextest args]] | selftest" >&2
    exit 2
    ;;
esac
echo "test-gate: pass"
