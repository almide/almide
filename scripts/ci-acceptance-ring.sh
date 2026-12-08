#!/usr/bin/env bash
set -euo pipefail

dir=${1:?usage: ci-acceptance-ring.sh <project-dir> <min-test-files> [max-native-fallback]}
min=${2:?usage: ci-acceptance-ring.sh <project-dir> <min-test-files> [max-native-fallback]}
max_fallback=${3:-0}

cd "$dir"
name=$(basename "$PWD")

almide build

wasm_out=$(mktemp -t ring-XXXXXX.wasm)
trap 'rm -f "$wasm_out"' EXIT
almide build --target wasm -o "$wasm_out"
echo "$name: wasm artifact $(wc -c < "$wasm_out" | tr -d ' ') bytes"

test_log=$(mktemp -t ring-test-XXXXXX.log)
trap 'rm -f "$wasm_out" "$test_log"' EXIT
almide test 2>&1 | tee "$test_log"

summary=$(grep -E 'via WASM.*via native fallback.*failed' "$test_log" | tail -1)
if [ -z "$summary" ]; then
  echo "$name: RING FAIL — no test summary line in the output above" >&2
  exit 1
fi
total=$(sed -E 's/.*\(of ([0-9]+) files?\).*/\1/' <<<"$summary")
fallback=$(sed -E 's/.*, ([0-9]+) via native fallback.*/\1/' <<<"$summary")
failed=$(sed -E 's/.*, ([0-9]+) failed.*/\1/' <<<"$summary")
if [ "$failed" -gt 0 ]; then
  echo "$name: RING FAIL — the summary reports $failed failed file(s)" >&2
  exit 1
fi
if [ "$total" -lt "$min" ]; then
  echo "$name: RING FAIL — ran $total test file(s), floor is $min (a shrunken run is not a green run)" >&2
  exit 1
fi
if [ "$fallback" -gt "$max_fallback" ]; then
  echo "$name: RING FAIL — $fallback file(s) fell back to native (allowance $max_fallback); the wasm leg retreated" >&2
  exit 1
fi
echo "$name: ring leg OK — $total file(s), fallback $fallback/$max_fallback"
