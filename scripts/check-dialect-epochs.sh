#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LEDGER="${1:-$ROOT/proofs/dialect-epochs.toml}"
CONST_FILE="${2:-$ROOT/crates/almide-types/src/dialect.rs}"

fail=0
err() { echo "::error::$1"; fail=1; }

[ -f "$LEDGER" ] || { err "$LEDGER missing"; exit 1; }
[ -f "$CONST_FILE" ] || { err "$CONST_FILE missing"; exit 1; }

if ! parse_err=$(python3 -c 'import sys, tomllib; tomllib.load(open(sys.argv[1], "rb"))' "$LEDGER" 2>&1); then
  err "$LEDGER is not valid TOML: ${parse_err##*$'\n'}"
  exit 1
fi

max_epoch=$(awk '
  /^\[\[epoch\]\]/ { in_block = 1; n = ""; breaks_open = 0; breaks_items = 0; count++ ; next }
  /^\[\[/ { in_block = 0; next }
  in_block && /^n *=/ {
    n = $3
    if (n !~ /^[0-9]+$/ || n + 0 < 1) { printf "::error::epoch %d: `n` must be a positive integer\n", count > "/dev/stderr"; bad = 1 }
    if (n + 0 != last + 1) { printf "::error::epoch %s: not gapless/ascending (previous was %d)\n", n, last > "/dev/stderr"; bad = 1 }
    last = n + 0
    next
  }
  in_block && /^breaks *= *\[/ { breaks_open = 1; if ($0 ~ /\]/) { breaks_open = 0 } ; next }
  breaks_open && /^ *"/ { breaks_items++; next }
  breaks_open && /^\]/ {
    breaks_open = 0
    if (last > 1 && breaks_items == 0) { printf "::error::epoch %d: lists no `breaks` — an epoch with no break is a release, not an epoch\n", last > "/dev/stderr"; bad = 1 }
    breaks_items = 0
    next
  }
  END {
    if (count == 0) { print "::error::no [[epoch]] entries — a vacuous ledger cannot pass" > "/dev/stderr"; exit 1 }
    if (bad) exit 1
    print last
  }
' "$LEDGER") || fail=1

[ "$fail" -eq 0 ] || exit 1

const_epoch=$(grep -oE 'CURRENT_DIALECT: u32 = [0-9]+' "$CONST_FILE" | grep -oE '[0-9]+$')
if [ -z "$const_epoch" ]; then
  err "could not read CURRENT_DIALECT from $CONST_FILE — the extraction broke, not the ledger"
  exit 1
fi

if [ "$max_epoch" != "$const_epoch" ]; then
  err "dialect drift: ledger's highest epoch is $max_epoch but CURRENT_DIALECT is $const_epoch — bump both in the same change"
  exit 1
fi

deprecations=$(awk '
  /^\[\[/ { if (in_dep) print id, since, removal; in_dep = ($0 ~ /^\[\[deprecation\]\]/); id = "-"; since = "-"; removal = "-"; next }
  in_dep && /^id *=/ { id = $3; gsub(/"/, "", id); next }
  in_dep && /^since_epoch *=/ { since = $3; next }
  in_dep && /^removal_epoch *=/ { removal = $3; next }
  END { if (in_dep) print id, since, removal }
' "$LEDGER")
while read -r id since removal; do
  [ -n "$id" ] || continue
  if ! [[ "$since" =~ ^[0-9]+$ && "$removal" =~ ^[0-9]+$ ]]; then
    err "deprecation $id: since_epoch and removal_epoch must be integers (got '$since', '$removal')"
  elif [ "$removal" -le "$since" ]; then
    err "deprecation $id: removal_epoch $removal is not above since_epoch $since"
  elif [ "$since" -gt "$max_epoch" ]; then
    err "deprecation $id: since_epoch $since names an epoch that does not exist yet (current $max_epoch)"
  fi
  if [[ "$removal" =~ ^[0-9]+$ ]] && [ "$removal" -le "$max_epoch" ]; then
    err "deprecation $id: removal_epoch $removal has arrived (current $max_epoch) — remove the spelling, add its removal text to epoch $removal's breaks, and drop the row"
  fi
done <<<"$deprecations"
[ "$fail" -eq 0 ] || exit 1

echo "dialect-epochs: OK — $max_epoch epoch(s), CURRENT_DIALECT agrees"
