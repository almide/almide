# shellcheck shell=bash

INCOMPLETE_LEDGER="${INCOMPLETE_LEDGER:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)/proofs/incomplete-verification.toml}"

incomplete_flag() {
  local route="$1" path="${2#./}"
  if grep -qxF "entry = \"$route $path\"" "$INCOMPLETE_LEDGER" 2>/dev/null; then
    printf '%s' "--allow-incomplete-verification"
  fi
}
