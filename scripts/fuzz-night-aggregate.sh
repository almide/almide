#!/usr/bin/env bash

set -uo pipefail
export LC_ALL=C

SHARDS="${1:?shards dir}"
OUT="${2:?output dir}"

mkdir -p "$OUT"
INSTANCES=0
while IFS= read -r d; do
  name=$(basename "$d")
  dest="$OUT/$name"
  if [ -e "$dest" ]; then
    k=2
    while [ -e "$dest/instances/$k" ]; do k=$((k + 1)); done
    mkdir -p "$dest/instances"
    dest="$dest/instances/$k"
  fi
  cp -R "$d" "$dest" 2>/dev/null && INSTANCES=$((INSTANCES + 1))
done < <(find "$SHARDS" -type d -path '*/tools/xtarget-fuzz/findings/*' -prune -print | sort)

count() { find "$OUT" -mindepth 1 -maxdepth 1 -type d "$@" | wc -l | tr -d ' '; }
COUNT=$(count)
SLOW=$(count -name 'Slow__*')
LEAK=$(count -name 'LeakAtExit__*')
echo "findings=$COUNT"
echo "slow=$SLOW"
echo "leak=$LEAK"
echo "correctness=$((COUNT - SLOW - LEAK))"
echo "instances=$INSTANCES"
