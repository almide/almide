#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
fail=0
while read -r n f; do
  if [ "$n" -gt 800 ] && [ "$f" != "total" ]; then
    echo "::error::$f has $n lines (max 800) — split before pushing"
    fail=1
  fi
done < <(wc -l crates/almide-wasm/src/*.rs crates/almide-wasm/tests/*.rs \
               crates/almide-verify/src/*.rs crates/almide-verify/tests/*.rs | awk '{print $1, $2}')
[ "$fail" = 0 ] && echo "file-discipline OK (all under 800)"
exit $fail
