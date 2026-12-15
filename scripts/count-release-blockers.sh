#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

REPO="${ALMIDE_REPO:-almide/almide}"
BLOCKING_LABELS=(I-unsound I-miscompile I-divergence regression)

gate=0
from_stdin=0
for arg in "$@"; do
  case "$arg" in
    --gate) gate=1 ;;
    --from-stdin) from_stdin=1 ;;
    *)
      echo "count-release-blockers: unknown argument '$arg' (--gate, --from-stdin)" >&2
      exit 2
      ;;
  esac
done

fetch_listing() {
  local label out rc
  for label in "${BLOCKING_LABELS[@]}"; do
    out=$(gh issue list --repo "$REPO" --state open --label "$label" \
      --json number,title \
      --jq ".[] | [\"$label\", (.number|tostring), .title] | @tsv") && rc=0 || rc=$?
    if [ "$rc" -ne 0 ]; then
      echo "::error::count-release-blockers: gh listing failed (exit $rc) — no verdict" >&2
      return 2
    fi
    printf '%s\n' "$out"
  done
}

if [ "$from_stdin" -eq 1 ]; then
  listing=$(cat)
else
  if ! command -v gh >/dev/null; then
    echo "::error::count-release-blockers: gh not found — cannot measure; refusing to answer 0" >&2
    exit 2
  fi
  listing=$(fetch_listing) || exit 2
fi

for label in "${BLOCKING_LABELS[@]}"; do
  rows=$(printf '%s\n' "$listing" \
    | awk -F'\t' -v l="$label" '$1 == l { printf "  #%s  %s\n", $2, $3 }')
  if [ -n "$rows" ]; then
    count=$(printf '%s\n' "$rows" | wc -l | tr -d ' ')
    echo "$label ($count):"
    printf '%s\n' "$rows"
  fi
done

numbers=$(printf '%s\n' "$listing" | awk -F'\t' 'NF >= 2 { print $2 }')
memberships=$(printf '%s\n' "$numbers" | grep -c . || true)
distinct=$(printf '%s\n' "$numbers" | sort -u | grep -c . || true)
multi=$(printf '%s\n' "$numbers" | sort | uniq -c | awk '$1 > 1' | grep -c . || true)

echo "label-memberships: $memberships across $distinct issues ($multi carry more than one blocker label)"
if [ "$from_stdin" -eq 0 ]; then
  red=$(gh issue list --repo "$REPO" --state open --label gate-red --limit 200 --json number --jq length) || red="unknown (listing failed)"
  echo "gate-red: $red open (red runs on develop, #3033; printed, not blocking)"
fi
echo "release-blockers: $distinct"
if [ "$gate" -eq 1 ] && [ "$distinct" -gt 0 ]; then
  echo "release-blockers: a FINAL tag must not ship over an open blocker —" >&2
  echo "fix it, or demote its label through the taxonomy's amendment path." >&2
  exit 1
fi
