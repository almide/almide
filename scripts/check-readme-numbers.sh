#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/.." || exit 2

# shellcheck source=lib/readme-freshness.sh
. "$here/lib/readme-freshness.sh"

fail=0
NOUNS='(contracts?|functions?|modules?|tests?|test files?|fixtures?|theorems?|lemmas?|tasks?|trials?|exercises?|goldens?|mutants?)'
EXEMPT='audited theorems'

. scripts/lib/readme-targets.sh
for readme in "${README_NUMBER_PAGES[@]}"; do
if [ ! -f "$readme" ]; then
  echo "::error::$readme is listed in README_NUMBER_PAGES (scripts/lib/readme-targets.sh) but does not exist"
  fail=1
  continue
fi
while IFS= read -r hit; do
  echo "::error::$readme:$hit"
  fail=1
done < <(awk -v nouns="$NOUNS" -v exempt="$EXEMPT" '
  /<!-- [a-z-]+:generated:start/ { depth++ }
  /<!-- [a-z-]+:generated:end -->/ { depth--; next }
  depth > 0 { next }
  {
    line = tolower($0)
    if (match(line, "[0-9][0-9,]*[[:space:]]*-?[[:space:]]*" nouns "([^a-z]|$)")) {
      if (line ~ /20[0-9][0-9]-[0-9][0-9](-[0-9][0-9])?/) next
      if (line ~ exempt) next
      print NR ": undated hand-written count (add the measurement date, or derive it in a generated block) — " substr($0, 1, 110)
    }
  }' "$readme")
done

FOSSILS=(
  'the sole wasm path'
  'exactly one wasm path'
  '164-contract'
)
for f in "${README_NUMBER_PAGES[@]}" docs/wasm/README.md docs/project/BENCHMARKS.md; do
  [ -f "$f" ] || continue
  for p in "${FOSSILS[@]}"; do
    if grep -nF -- "$p" "$f" >/dev/null; then
      echo "::error::$f quotes '$p' — false since commissioning (#1599): two verified wasm legs behind one router"
      fail=1
    fi
  done
done

readme_msr_report || fail=1
readme_freshness_report || fail=1

if [ "$fail" -ne 0 ]; then exit 1; fi
echo "readme-numbers: every count in ${README_NUMBER_PAGES[*]} is derived or dated; the MSR scorecard is within $README_FRESHNESS_MAX_DAYS days and cites its run; no fossil phrase."
