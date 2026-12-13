#!/usr/bin/env bash
# The gates that need no build, over this branch's commits: what a PR round in CI
# would say in an hour. Each is the script CI runs; this only runs them together.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

PROTECTED="${PREFLIGHT_PROTECTED:-origin/develop}"
BASE="$(git merge-base "$PROTECTED" HEAD)" || { echo "preflight: no merge base with $PROTECTED (git fetch origin develop)" >&2; exit 2; }
if [ "$BASE" = "$(git rev-parse HEAD)" ]; then
  echo "preflight: no commit beyond $PROTECTED, nothing to judge"
  exit 0
fi

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
names=() pids=()
gate() {
  local name="$1"; shift
  "$@" >"$logs/$name" 2>&1 &
  names+=("$name"); pids+=($!)
}

gate ratchet-separation env RATCHET_PROTECTED="$PROTECTED" bash scripts/check-ratchet-separation.sh "$BASE" HEAD
gate contracts bash scripts/check-contracts.sh
gate contract-citations bash scripts/check-contract-citations.sh
gate als-pin bash scripts/check-als-pin.sh
gate gate-verification bash scripts/check-gate-verification.sh
gate workflows bash scripts/check-workflows.sh
gate action-pins bash scripts/check-action-pins.sh
gate red-routes python3 scripts/check-red-routes.py
gate forbidden-impurities bash scripts/check-forbidden-impurities.sh

rc=0
for i in "${!names[@]}"; do
  if wait "${pids[$i]}"; then
    echo "  ok    ${names[$i]}"
  else
    rc=1
    echo "  FAIL  ${names[$i]}"
    hew "$logs/${names[$i]}" --tail 25 | sed 's/^/        /'
  fi
done
[ "$rc" -eq 0 ] && echo "preflight OK: ${#names[@]} gates over $(git rev-list --count "$BASE..HEAD") commit(s)"
exit "$rc"
