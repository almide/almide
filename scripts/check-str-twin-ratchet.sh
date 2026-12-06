#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASELINE_FILE="$ROOT/scripts/str-twin-baseline.txt"

count=$(grep -hoE '^fn [a-z0-9_]+_str\(' "$ROOT"/stdlib/*.almd | wc -l | tr -d ' ')
baseline=$(grep -E '^[0-9]+$' "$BASELINE_FILE")

if [ "$count" -gt "$baseline" ]; then
  echo "::error::str-twin-ratchet: $count _str twins in stdlib, baseline $baseline — the suffix bill grew. A new twin needs #1460's direction decided (or a justified baseline bump in this PR)."
  exit 1
fi
if [ "$count" -lt "$baseline" ]; then
  echo "::error::str-twin-ratchet: $count _str twins, baseline $baseline — STALE baseline; lower it to $count in this PR (shrink-only, the good direction)."
  exit 1
fi
echo "str-twin-ratchet: $count _str twin(s), baseline held"
