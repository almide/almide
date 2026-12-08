#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

ALMIDE="${ALMIDE_BIN:-almide}"
BASELINE_FILE="scripts/native-size-baseline.txt"
BUDGET_PCT="${NATIVE_SIZE_BUDGET_PCT:-10}"
PROGRAMS=(binarytrees jsonround strchurn wordfreq)

if [ "$(uname -s)-$(uname -m)" != "Linux-x86_64" ]; then
  echo "native-size: baseline is Linux x86_64 bytes; skipped on $(uname -s)-$(uname -m)"
  exit 0
fi
command -v readelf >/dev/null || { echo "::error::native-size: readelf not found"; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

declare -A size
fail=0
for p in "${PROGRAMS[@]}"; do
  src="research/benchmark/perf/$p/$p.almd"
  [ -f "$src" ] || { echo "::error::native-size: $src is missing"; exit 1; }
  if ! "$ALMIDE" build --release "$src" -o "$work/$p" >"$work/$p.log" 2>&1; then
    cat "$work/$p.log"
    echo "::error::native-size: almide build --release $src failed"
    exit 1
  fi
  size[$p]=$(stat -c %s "$work/$p")
  if readelf -S -W "$work/$p" | grep -q ' \.debug_'; then
    echo "::error::native-size: $p ships debug sections:"
    readelf -S -W "$work/$p" | grep ' \.debug_' | awk '{print "  " $2 "  0x" $6}'
    echo "A release binary carries no debug info (the cargo release profile strips it;"
    echo "the rlib fast path passes \`-C strip=debuginfo\` — FAST_PATH_RELEASE_ARGS)."
    fail=1
  fi
done

if [ "${NATIVE_SIZE_WRITE_BASELINE:-}" = "1" ]; then
  for p in "${PROGRAMS[@]}"; do printf '%s %s\n' "$p" "${size[$p]}"; done > "$BASELINE_FILE"
  echo "native-size: wrote $BASELINE_FILE"
  cat "$BASELINE_FILE"
  exit "$fail"
fi

for p in "${PROGRAMS[@]}"; do
  base=$(awk -v p="$p" '$1 == p { print $2 }' "$BASELINE_FILE")
  if [ -z "$base" ]; then
    echo "::error::native-size: $p has no row in $BASELINE_FILE"
    fail=1
    continue
  fi
  ceiling=$(( base + base * BUDGET_PCT / 100 ))
  floor=$(( base * 80 / 100 ))
  printf 'native-size: %-12s %9s bytes (baseline %s, ceiling %s)\n' "$p" "${size[$p]}" "$base" "$ceiling"
  if [ "${size[$p]}" -gt "$ceiling" ]; then
    echo "::error::native-size: $p release binary ${size[$p]} bytes exceeds the $ceiling ceiling (+$BUDGET_PCT% over $base)."
    echo "Find what grew (\`nm -S --size-sort -C\`, \`readelf -S -W\`). If the growth is on purpose,"
    echo "rewrite the baseline in the same change: NATIVE_SIZE_WRITE_BASELINE=1 $0"
    fail=1
  elif [ "${size[$p]}" -lt "$floor" ]; then
    echo "::error::native-size: $p release binary ${size[$p]} bytes is below $floor (80% of $base)."
    echo "A drop this size is a build that lost something until proven otherwise. If the"
    echo "shrink is real, rewrite the baseline in the same change: NATIVE_SIZE_WRITE_BASELINE=1 $0"
    fail=1
  fi
done
exit "$fail"
