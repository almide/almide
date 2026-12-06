#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

CORPUS=proofs/kernel-conformance

run_check() {
  (cd crates/almide-edit-belt && lake exe conformancegen --check "$1" >/dev/null 2>&1)
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fresh_copy() {
  rm -f "$tmp"/*
  cp "$CORPUS"/gen_* "$tmp/"
}

fresh_copy
if ! run_check "$tmp"; then
  echo "FAIL: pristine corpus copy did not pass --check — harness broken, negative results below would be meaningless" >&2
  exit 1
fi

fresh_copy
printf 'X' | dd of="$tmp/gen_00.expected" bs=1 seek=0 conv=notrunc status=none
if run_check "$tmp"; then
  echo "FAIL: --check passed a corrupted .expected — the drift gate is blind to trace edits" >&2
  exit 1
fi

fresh_copy
printf 'X' >>"$tmp/gen_00.almd"
if run_check "$tmp"; then
  echo "FAIL: --check passed a corrupted .almd — the drift gate is blind to program edits" >&2
  exit 1
fi

fresh_copy
rm "$tmp/gen_47.almd" "$tmp/gen_47.expected"
if run_check "$tmp"; then
  echo "FAIL: --check passed a corpus with a deleted program — the gate tolerates silent shrink" >&2
  exit 1
fi

echo "conformance negative controls: 1 positive + 3 negatives all behaved"
