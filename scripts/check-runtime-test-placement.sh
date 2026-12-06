#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

hits="$(grep -rnE '^[[:space:]]*(#\[cfg\(test\)\]|#\[test\]|mod tests[[:space:]]*\{)' runtime/rs || true)"
n="$(printf '%s' "$hits" | grep -c . || true)"

if [ "$n" != "0" ]; then
  echo "$hits"
  echo
  echo "ERROR: $n Rust unit test marker(s) under runtime/rs — they never run (#2507)."
  echo
  echo "runtime/rs is not a workspace member (it cannot compile as a crate), and"
  echo "the compiler strips #[cfg(test)] out of every emitted crate. Put the test"
  echo "in spec/stdlib/ — or spec/wasm_cross/ for a cross-target promise — where"
  echo "it runs on every leg. See runtime/rs/README.md."
  exit 1
fi

echo "OK: 0 Rust unit test markers under runtime/rs — spec/ is its oracle (#2507)"
