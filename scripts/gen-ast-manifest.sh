#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2

ORACLE="${ORACLE:?set ORACLE to the almide binary built from this tree (target/release/almide)}"
case "$ORACLE" in /*) ;; *) ORACLE="$PWD/$ORACLE" ;; esac
"$ORACLE" --version >/dev/null || exit 2
. scripts/lib/oracle-header.sh
refuse_stale_tree || exit $?

. scripts/lib/ci-slice.sh
if ci_slice_active && [ -z "${GEN_MANIFEST_OUT_DIR:-}" ]; then ci_slice_refuse_regen "$(basename "$0")"; fi
OUT_DIR="${GEN_MANIFEST_OUT_DIR:-crates/almide-syntax/tests/golden}"
mkdir -p "$OUT_DIR"
MANIFEST="$OUT_DIR/spec-ast-manifest.txt"
EXCLUDED="$OUT_DIR/spec-ast-exclusions.txt"
: > "$MANIFEST"; : > "$EXCLUDED"

ROOTS="."
[ -d als/spec ] && ROOTS=". als"
for r in $ROOTS; do
  [ -d "$r/spec" ] || { echo "::error::$r/spec missing"; exit 2; }
done
root_of() { if [ -e "$1" ]; then printf '.'; else printf 'als'; fi; }
emit_ast() { (cd "$1" && "$ORACLE" "$2" --emit-ast); }

n_ok=0; n_skip=0
for r in $ROOTS; do
  while IFS= read -r f; do
    if out="$(emit_ast "$r" "$f" 2>/tmp/ast-err.$$)"; then
      printf '%s\t%s\n' "$(printf '%s\n' "$out" | shasum -a 256 | cut -d' ' -f1)" "$f" >> "$MANIFEST"
      n_ok=$((n_ok + 1))
    else
      reason="$(head -1 /tmp/ast-err.$$ | tr '\t' ' ' | cut -c1-160)"
      printf '%s\t%s\n' "$f" "${reason:-nonzero exit}" >> "$EXCLUDED"
      n_skip=$((n_skip + 1))
    fi
  done <<< "$(cd "$r" && find spec -name '*.almd' | sort | ci_slice_filter gen-ast-manifest)"
done
rm -f /tmp/ast-err.$$
sort -t$'\t' -k2 -o "$MANIFEST" "$MANIFEST"
sort -o "$EXCLUDED" "$EXCLUDED"

ndet=0
while IFS=$'\t' read -r want f; do
  got="$(printf '%s\n' "$(emit_ast "$(root_of "$f")" "$f" 2>/dev/null)" | shasum -a 256 | cut -d' ' -f1)"
  [ "$got" = "$want" ] || { echo "::error::nondeterministic --emit-ast for $f"; ndet=$((ndet + 1)); }
done <<< "$(head -25 "$MANIFEST")"
[ "$ndet" -eq 0 ] || exit 1
stamp_oracle_header "$MANIFEST"

echo "manifest: $n_ok files, exclusions: $n_skip (see $EXCLUDED)"
