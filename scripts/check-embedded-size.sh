#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

BASELINE_FILE="scripts/embedded-size-baseline.txt"
BUDGET_PCT="${EMBEDDED_SIZE_BUDGET_PCT:-10}"
SOURCE_FLOOR=250

sources() {
  {
    { grep -rho --exclude-dir=generated 'SRC_[A-Z0-9_]*' crates/almide-types/src/
      grep -ho 'SRC_[A-Z0-9_]*' crates/almide-types/src/generated/modules.rs; } \
      | sed 's/^SRC_//' | tr 'A-Z' 'a-z' | sed 's|^|stdlib/|; s|$|.almd|'
    grep -rho 'include_str!("[^"]*stdlib/[^"]*\.almd")' crates/ \
      | sed 's|.*stdlib/|stdlib/|; s|")$||'
  } | sort -u
}

total=0
count=0
while read -r f; do
  if [ ! -f "$f" ]; then
    echo "::error::embedded-size: $f is named by an embed site but does not exist —"
    echo "a SRC_ const or include_str! references a deleted stdlib source. Fix the"
    echo "reference (or restore the file); the gate does not skip what it cannot see."
    exit 1
  fi
  n=$(awk '{ if ($0 ~ /^[[:space:]]*\/\// && $0 !~ /^[[:space:]]*\/\/\//) print ""; else print }' "$f" | wc -c | tr -d ' ')
  total=$((total + n))
  count=$((count + 1))
done < <(sources)

if [ "$count" -lt "$SOURCE_FLOOR" ]; then
  echo "::error::embedded-size: only $count embedded sources discovered (floor $SOURCE_FLOOR)"
  echo "— the scan went blind (#976): the embed sites moved and the discovery pattern"
  echo "in sources() no longer matches them. Point it at the current registry; do not"
  echo "lower the floor to make this pass."
  exit 1
fi

if [ ! -f "$BASELINE_FILE" ]; then
  echo "embedded-size: no baseline; writing $BASELINE_FILE ($total bytes over $count sources)"
  printf '%s\n' "$total" > "$BASELINE_FILE"
  exit 0
fi

baseline=$(tr -dc '0-9' < "$BASELINE_FILE")
ceiling=$(( baseline + baseline * BUDGET_PCT / 100 ))
floor=$(( baseline * 80 / 100 ))

printf 'embedded-size: %s bytes over %s stdlib sources (baseline %s, ceiling %s, +%s%%)\n' \
  "$total" "$count" "$baseline" "$ceiling" "$BUDGET_PCT"

if [ "$total" -lt "$floor" ]; then
  echo "::error::embedded stdlib payload $total bytes is below $floor (80% of baseline $baseline)."
  echo "A drop this size is a broken scan until proven otherwise. If the stdlib really"
  echo "shrank on purpose, lower $BASELINE_FILE to $total in the SAME change."
  exit 1
fi

if [ "$total" -gt "$ceiling" ]; then
  echo "  largest embedded sources:"
  while read -r f; do
    [ -f "$f" ] || continue
    printf '%8s  %s\n' "$(wc -c < "$f" | tr -d ' ')" "$f"
  done < <(sources) | sort -rn | head -5
  echo "::error::embedded stdlib payload $total bytes exceeds the $ceiling ceiling."
  echo "Every embedded byte ships to every embedder of the compiler (the playground"
  echo "downloads it on first visit). Growing it is fine — do it on purpose:"
  echo "  1. confirm the new sources belong in the BUNDLED set (a module only the"
  echo "     CLI needs does not have to be embedded), then"
  echo "  2. raise $BASELINE_FILE to $total in the SAME change."
  exit 1
fi
