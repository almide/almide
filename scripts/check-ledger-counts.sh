#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2
. scripts/lib/ledger-counts.sh

fail=0
err() { fail=1; echo "::error::$*"; }

if [ ! -f "$COUNTS_LEDGER" ]; then
  err "$COUNTS_LEDGER is missing — run: bash scripts/gen-ledger-counts.sh"
  exit 1
fi
date_rec="$(grep -E '^date[[:space:]]*=' "$COUNTS_LEDGER" | head -1 | sed -E 's/^[^=]*=[[:space:]]*"?//; s/"?[[:space:]]*$//')"
if ! printf '%s' "$date_rec" | grep -qE '^[0-9]{4}-[0-9]{2}-[0-9]{2}$'; then
  err "$COUNTS_LEDGER: date is '$date_rec', expected YYYY-MM-DD — run: bash scripts/gen-ledger-counts.sh"
fi

measured="$(counts_measure)"
n_keys=0; n_drift=0
while IFS= read -r line; do
  key="${line%%[[:space:]]*}"; key="${key%%=*}"
  new="${line#*= }"
  n_keys=$((n_keys + 1))
  old="$(grep -E "^$key[[:space:]]*=" "$COUNTS_LEDGER" | head -1 | sed -E 's/^[^=]*=[[:space:]]*//')"
  if [ -z "$old" ]; then
    err "$COUNTS_LEDGER has no row for '$key' (measured $new) — run: bash scripts/gen-ledger-counts.sh"
  elif [ "$old" != "$new" ]; then
    n_drift=$((n_drift + 1))
    echo "  $key: recorded $old, measured $new"
  fi
done <<< "$measured"
if [ "$n_drift" -ne 0 ]; then
  err "$n_drift of $n_keys stamped count(s) drifted from the tree (stamped $date_rec; see above) — refresh: bash scripts/gen-ledger-counts.sh"
fi

check_block() {
  local file="$1" nth="$2" render="$3" want got
  want="$($render)"
  got="$(counts_extract "$file" "$nth")"
  if [ -z "$got" ]; then
    err "$file: counts block #$nth is missing — regenerate it (bash scripts/gen-ledger-counts.sh)"
  elif [ "$want" != "$got" ]; then
    err "$file: counts block #$nth differs from $COUNTS_LEDGER (a hand edit, or a doc not regenerated after a restamp) — run: bash scripts/gen-ledger-counts.sh"
    diff <(printf '%s\n' "$got") <(printf '%s\n' "$want") | head -12 || true
  fi
}
check_block docs/benchmarks/README.md 1 counts_render_claims
check_block docs/benchmarks/README.md 2 counts_render_stats
check_block proofs/STAGE-STATUS.md 1 counts_render_stages
check_block docs/contracts/README.md 1 counts_render_index
check_block docs/contracts/conformance.md 1 counts_render_conformance

if [ "$fail" -ne 0 ]; then
  echo "::error::ledger-counts gate FAILED — the stamped totals need a refresh (bash scripts/gen-ledger-counts.sh), not a fixture PR."
  exit 1
fi
echo "ledger-counts: OK — $n_keys count(s) stamped $date_rec match a fresh measurement; every doc block is the record rendered."
