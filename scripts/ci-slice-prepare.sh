#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib/ci-slice.sh
if ! ci_slice_active; then
  echo "CI slice: full run (ALMIDE_CI_SLICE=${ALMIDE_CI_SLICE:-unset}) — every gate judges every fixture"
  exit 0
fi
out="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/almide-ci-touched.txt"
[ -n "${ALMIDE_CI_BASE:-}" ] || { echo "::error::ALMIDE_CI_SLICE=$ALMIDE_CI_SLICE without ALMIDE_CI_BASE"; exit 1; }
unset ALMIDE_CI_TOUCHED
ci_slice_touched "$out"
echo "CI slice 1/$(ci_slice_k) (offset $(ci_slice_offset), seed ${ALMIDE_CI_SEED:-none}); the change touches $(grep -c . "$out" || true) file(s):"
n=$(grep -c . "$out" || true)
head -n 200 "$out" | sed 's/^/  /'
[ "$n" -le 200 ] || echo "  … and $((n - 200)) more"
[ -z "${GITHUB_ENV:-}" ] || echo "ALMIDE_CI_TOUCHED=$out" >> "$GITHUB_ENV"
