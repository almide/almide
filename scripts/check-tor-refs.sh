#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FILES="$ROOT/proofs/TOR.md $ROOT/proofs/DO330-GAP.md"

fail=0
count=0
for f in $FILES; do
  while IFS= read -r ref; do
    count=$((count + 1))
    if [ ! -e "$ROOT/$ref" ]; then
      echo "  $(basename "$f") names: $ref — which does not exist" >&2
      fail=1
    fi
  done < <(sed -n 's/^enforced-by: *//p; s/^source: *//p' "$f")
done

if [ "$count" -eq 0 ]; then
  echo "TOR REFS FAIL — no enforced-by rows found (the parse anchor moved?)" >&2
  exit 1
fi
if [ $fail -ne 0 ]; then
  echo "TOR REFS FAIL — an operational requirement lost its enforcing instrument." >&2
  exit 1
fi
echo "tor-refs OK: $count enforced-by instrument(s) all resolve"
