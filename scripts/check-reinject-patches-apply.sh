#!/usr/bin/env bash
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
