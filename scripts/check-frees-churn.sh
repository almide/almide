#!/usr/bin/env bash
set -euo pipefail
BIN="${ALMIDE_BIN:-target/release/almide}"

if ! command -v wasmtime >/dev/null; then
  if [ "${CI:-}" = "true" ]; then
    echo "::error::frees-churn: wasmtime not found — in CI a missing tool is a failure (#980)"
    exit 1
  fi
  echo "frees-churn: wasmtime not found — SKIP"
  exit 0
fi
count=$(ls spec/churn/*.almd 2>/dev/null | wc -l | tr -d ' ')
[ "$count" -ge 5 ] || { echo "::error::frees-churn: only $count fixtures in spec/churn — the corpus moved (#980)"; exit 1; }

fail=0
for f in spec/churn/*.almd; do
  name=$(basename "$f" .almd)
  native=$("$BIN" run "$f" 2>/dev/null)
  ALMIDE_WASM_FREES=1 ALMIDE_NO_VERIFIED_OK=1 "$BIN" build "$f" --target wasm --no-verified -o /tmp/churn_gate.wasm >/dev/null
  wasm=$(perl -e 'alarm 600; exec @ARGV' wasmtime /tmp/churn_gate.wasm 2>&1) || { echo "FAIL $name (exit $?)"; fail=1; continue; }
  if [ "$native" != "$wasm" ]; then echo "FAIL $name (output diverges)"; fail=1; else echo "ok $name"; fi
done
exit $fail
