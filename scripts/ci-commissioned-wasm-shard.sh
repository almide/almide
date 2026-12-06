#!/usr/bin/env bash
set -euo pipefail

shard_tests() {
  case "$1" in
    ratchet) echo "corpus_sizes_hold_the_baseline stdlib_results_are_owned_by_their_binder" ;;
    ledgers) echo "corpus_allocation_watermarks_hold structural_witnesses_balance_and_hold_the_floor" ;;
    parity) echo "wasm_cross_fixtures_run_identically_on_the_interpreter exercised_surface_matches_golden" ;;
    wasi) echo "corpus_reproduces_on_stock_wasmtime corpus_burn_up" ;;
    *) return 1 ;;
  esac
}
NAMED="ratchet ledgers parity wasi"

case "${1:-}" in
  shards)
    echo "$NAMED rest"
    ;;
  args)
    shard="${2:?shard}"
    if [ "$shard" = rest ]; then
      printf -- '--exact'
      for s in $NAMED; do
        for t in $(shard_tests "$s"); do printf -- ' --skip %s' "$t"; done
      done
      echo
    else
      tests="$(shard_tests "$shard")" || { echo "unknown shard: $shard" >&2; exit 2; }
      echo "--exact $tests"
    fi
    ;;
  verify)
    shard="${2:?shard}"; log="${3:?log}"
    if [ "$shard" = rest ]; then
      want="[$(echo $NAMED rest | sed 's/ /, /g')]"
      got="$(grep -E '^ +shard: \[' "$(dirname "$0")/../.github/workflows/ci.yml" | grep -E 'ratchet|rest' | sed -E 's/^ +shard: //')"
      [ "$got" = "$want" ] || { echo "::error::the commissioned-wasm-gates matrix is \`$got\`, this table's shards are \`$want\`"; exit 1; }
      echo "rest: the matrix runs every shard ($want)"
      exit 0
    fi
    tests="$(shard_tests "$shard")" || { echo "unknown shard: $shard" >&2; exit 2; }
    missing=0
    for t in $tests; do
      if ! grep -Eq "^test $t \.\.\. ok\$" "$log"; then
        echo "::error::shard $shard: \`$t\` did not run and pass — renamed or removed? Update the table in scripts/ci-commissioned-wasm-shard.sh"
        missing=$((missing + 1))
      fi
    done
    [ "$missing" -eq 0 ] || exit 1
    echo "shard $shard: every named gate ran and passed ($tests)"
    ;;
  *)
    echo "usage: $0 args|verify|shards …" >&2
    exit 2
    ;;
esac
