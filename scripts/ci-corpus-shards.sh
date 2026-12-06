#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.." || exit 2

CROSS_GATES="wasm_runtime_cross_target wasm_runtime_interp_oracle wasm_runtime_opt_parity interp_ledger"
MANIFEST_GATE="run_parity"
MANIFEST="crates/almide-spine/tests/golden/spec-run-manifest.txt"

. scripts/lib/ci-slice.sh
expected_cross() {
  ls spec/wasm_cross/*.almd | LC_ALL=C sort | ci_slice_filter shard-coverage-cross \
    | xargs -n1 basename | sed 's/\.almd$//' | LC_ALL=C sort
}
expected_manifest() {
  grep -v '^[[:space:]]*#' "$MANIFEST" | grep -v '^[[:space:]]*$' | cut -f3 | LC_ALL=C sort \
    | ci_slice_filter shard-coverage-manifest | LC_ALL=C sort
}

cover() {
  local gate="$1" dir="$2" n="$3" want="$4" k f
  local union; union="$(mktemp)"
  for k in $(seq 1 "$n"); do
    f="$dir/$gate.fixtures.$k-of-$n.txt"
    if [ ! -f "$f" ]; then
      echo "CORPUS SHARD FAIL: $gate shard $k/$n left no fixture list ($f) — the job did not run its gate, or ALMIDE_CORPUS_SHARD_DIR was unset" >&2
      return 1
    fi
    printf '  %-32s shard %s/%s: %s fixture(s)\n' "$gate" "$k" "$n" "$(wc -l < "$f" | tr -d ' ')"
    cat "$f" >> "$union"
  done
  local dupes; dupes="$(LC_ALL=C sort "$union" | uniq -d)"
  if [ -n "$dupes" ]; then
    echo "CORPUS SHARD FAIL: $gate — fixture(s) walked by more than one shard:" >&2
    echo "$dupes" | sed 's/^/    /' >&2
    return 1
  fi
  if ! diff -u "$want" <(LC_ALL=C sort "$union") >&2; then
    echo "CORPUS SHARD FAIL: $gate — the $n shards' union is not the corpus. A line" >&2
    echo "with '-' is a fixture NO shard walked (a green run that tests less);" >&2
    echo "'+' is a name outside the corpus." >&2
    return 1
  fi
  rm -f "$union"
}

case "${1:-}" in
  --gates)
    echo "$CROSS_GATES $MANIFEST_GATE"
    ;;
  --coverage)
    dir="$2"; n="$3"
    [ "$n" -ge 2 ] || { echo "N must be >= 2 (N=1 is the unsharded gate)" >&2; exit 2; }
    want_cross="$(mktemp)"; expected_cross > "$want_cross"
    want_manifest="$(mktemp)"; expected_manifest > "$want_manifest"
    [ -s "$want_cross" ] && [ -s "$want_manifest" ] || { echo "empty corpus or manifest — the glob moved?" >&2; exit 2; }
    fail=0
    for g in $CROSS_GATES; do cover "$g" "$dir" "$n" "$want_cross" || fail=1; done
    cover "$MANIFEST_GATE" "$dir" "$n" "$want_manifest" || fail=1
    [ "$fail" = 0 ] || exit 1
    echo "corpus shard coverage OK$(ci_slice_active && echo " (CI slice 1/$(ci_slice_k))"): $(wc -l < "$want_cross" | tr -d ' ') fixtures × $(echo $CROSS_GATES | wc -w | tr -d ' ') gates and $(wc -l < "$want_manifest" | tr -d ' ') manifest rows, each walked by exactly one of $n shards"
    ;;
  --merge-binaries)
    echo 'binary_id(=almide::wasm_runtime_interp_ledger) | binary_id(=almide-spine::run_parity)'
    ;;
  --merge)
    dir="$2"; n="$3"; archive="$4"
    expr='(binary_id(=almide::wasm_runtime_interp_ledger) & test(=interp_abstain_ledger_and_interp_bridge_fallback_ledger)) | binary_id(=almide-spine::run_parity)'
    echo "== merge/$n over $dir: $expr =="
    ALMIDE_CORPUS_SHARD="merge/$n" ALMIDE_CORPUS_SHARD_DIR="$dir" \
      exec cargo nextest run --archive-file "$archive" --extract-to . --extract-overwrite --workspace-remap . --no-fail-fast --no-capture -E "$expr"
    ;;
  *)
    echo "usage: $0 --coverage <dir> <N> | --merge <dir> <N> <archive> | --merge-binaries | --gates" >&2
    exit 2
    ;;
esac
