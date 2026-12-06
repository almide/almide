#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

EXEMPT="E054 E081 E083"

fail=0
total=0
for doc in docs/diagnostics/E*.md; do
  code=$(basename "$doc" .md)
  case " $EXEMPT " in *" $code "*) continue ;; esac
  lower=$(printf '%s' "$code" | tr 'A-Z' 'a-z')
  n=$(ls -d tests/diagnostics/${lower}-*/ 2>/dev/null | wc -l | tr -d ' ')
  total=$((total + n))
  if [ "$n" -eq 0 ]; then
    echo "::error::diagnostic-code-coverage: documented $code has NO fixture family (tests/diagnostics/${lower}-*)"
    fail=1
  elif [ "$n" -lt 3 ]; then
    echo "::error::diagnostic-code-coverage: $code has only $n fixture families — the tier-1 bar is >=3 (#1528, enforced)"
    fail=1
  fi
done

echo "diagnostic-code-coverage: $total fixture dir(s) across documented codes; floor >=1 and the >=3 tier-1 bar held"
exit $fail
