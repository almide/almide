#!/usr/bin/env bash
# RE-INJECTION PATCHES APPLY (#4973).
#
# The nightly drills of .github/workflows/wasm-checked-alloc-nightly.yml
# (scripts/witness-reinject.sh, scripts/wasm-checked-alloc-reinject.sh) each
# re-inject one bug with a patch under proofs/fixtures/<property>/reinject/
# and require the checker to refuse what the patched tree emits. A patch that
# no longer applies makes its drill fail before it builds anything, and
# nothing on a PR ran those drills: from 2026-11-09 to 2026-11-30 seventeen
# patches did not apply, so the drills behind five jobs judged nothing for
# three weeks (v0.70.0 and v0.70.1 shipped inside that window).
#
# This gate is the cheap half of every drill, run on every PR: each patch
# must still apply to the tree (`git apply --check`), so a change that moves
# the code a drill patches re-derives that patch in the same change. Whether
# the re-derived patch still re-injects its bug (base accepted, patched
# refused) is the nightly's question; this gate does not answer it.
#
#   scripts/check-reinject-patches-apply.sh [root]
set -euo pipefail

ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
shopt -s nullglob
patches=("$ROOT"/proofs/fixtures/*/reinject/*.patch)
[ "${#patches[@]}" -gt 0 ] || { echo "reinject-patches: no patches under proofs/fixtures/*/reinject/" >&2; exit 1; }

stale=()
for p in "${patches[@]}"; do
  if ! git -C "$ROOT" apply --check "$p" 2>/dev/null; then
    stale+=("${p#"$ROOT"/}")
  fi
done

if [ "${#stale[@]}" -gt 0 ]; then
  echo "reinject-patches: ${#stale[@]} of ${#patches[@]} re-injection patch(es) no longer apply — re-derive each against the current code, keeping its bug and its site:" >&2
  printf '  %s\n' "${stale[@]}" >&2
  exit 1
fi
echo "reinject-patches: OK — ${#patches[@]} re-injection patch(es) apply"
