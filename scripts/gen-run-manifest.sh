#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
export PATH="/opt/homebrew/bin:$PATH"
cd "$(dirname "$0")/.." || exit 2

ORACLE="${ORACLE:?set ORACLE to the almide binary built from this tree (target/release/almide)}"
case "$ORACLE" in /*) ;; *) ORACLE="$PWD/$ORACLE" ;; esac
"$ORACLE" --version >/dev/null || exit 2
. scripts/lib/oracle-header.sh
refuse_stale_tree || exit $?
. scripts/lib/ci-slice.sh
if ci_slice_active && [ -z "${GEN_MANIFEST_OUT_DIR:-}" ]; then ci_slice_refuse_regen "$(basename "$0")"; fi
OUT_DIR="${GEN_MANIFEST_OUT_DIR:-$PWD/crates/almide-spine/tests/golden}"
mkdir -p "$OUT_DIR"
MANIFEST="$OUT_DIR/spec-run-manifest.txt"
EXCLUDED="$OUT_DIR/spec-run-exclusions.txt"
: > "$MANIFEST"; : > "$EXCLUDED"
if [ -d als/spec/wasm_cross ]; then cd als || exit 2
else [ -d spec/wasm_cross ] || { echo "::error::spec/wasm_cross missing"; exit 2; }
fi

run_one() {
  f="$1"
  out="$("$ORACLE" run "$f" --target wasm 2>/tmp/run-err.$$.$RANDOM)"; rc=$?
  if [ "$rc" -ge 2 ]; then
    printf '%s\tEXCLUDED\toracle exit %s\n' "$f" "$rc"
  else
    if [ -n "$out" ]; then h="$(printf '%s\n' "$out" | shasum -a 256 | cut -d' ' -f1)"
    else h="$(printf '' | shasum -a 256 | cut -d' ' -f1)"; fi
    printf '%s\t%s\t%s\n' "$h" "$rc" "$f"
  fi
}
export -f run_one; export ORACLE

find spec/wasm_cross spec/wasm_fail -name '*.almd' | sort | ci_slice_filter gen-run-manifest \
  | xargs -P 8 -I{} bash -c 'run_one "$@"' _ {} > /tmp/run-manifest-raw.$$

grep -v $'\tEXCLUDED\t' /tmp/run-manifest-raw.$$ | sort -t$'\t' -k3 > "$MANIFEST"
{ grep $'\tEXCLUDED\t' /tmp/run-manifest-raw.$$ | cut -f1,3 || true; } | sort > "$EXCLUDED"
rm -f /tmp/run-manifest-raw.$$ /tmp/run-err.$$.* 2>/dev/null
stamp_oracle_header "$MANIFEST"

echo "manifest: $(wc -l < "$MANIFEST" | tr -d ' ') files, exclusions: $(wc -l < "$EXCLUDED" | tr -d ' ')"
