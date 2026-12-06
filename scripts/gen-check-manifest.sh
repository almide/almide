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
OUT_DIR="${GEN_MANIFEST_OUT_DIR:-crates/almide-spine/tests/golden}"
mkdir -p "$OUT_DIR"
MANIFEST="$OUT_DIR/spec-check-manifest.txt"
EXCLUDED="$OUT_DIR/spec-check-exclusions.txt"
: > "$MANIFEST"; : > "$EXCLUDED"

ROOTS="."
[ -d als/spec ] && ROOTS=". als"
for r in $ROOTS; do
  [ -d "$r/spec" ] || { echo "::error::$r/spec missing"; exit 2; }
done
root_of() { if [ -e "$1" ]; then printf '.'; else printf 'als'; fi; }
check_json() { (cd "$1" && "$ORACLE" --raw-json check "$2" --json); }

hash_out() {
  if [ -n "$1" ]; then printf '%s\n' "$1" | shasum -a 256 | cut -d' ' -f1
  else printf '' | shasum -a 256 | cut -d' ' -f1; fi
}

n_ok=0; n_skip=0
for r in $ROOTS; do
  while IFS= read -r f; do
    out="$(check_json "$r" "$f" 2>/tmp/chk-err.$$)"; rc=$?
    if [ "$rc" -ne 0 ] && [ -z "$out" ]; then
      reason="$(head -1 /tmp/chk-err.$$ | tr '\t' ' ' | cut -c1-160)"
      printf '%s\t%s\n' "$f" "${reason:-exit $rc, empty stdout}" >> "$EXCLUDED"
      n_skip=$((n_skip + 1))
    else
      printf '%s\t%s\t%s\n' "$(hash_out "$out")" "$rc" "$f" >> "$MANIFEST"
      n_ok=$((n_ok + 1))
    fi
  done <<< "$(cd "$r" && find spec -name '*.almd' | sort | ci_slice_filter gen-check-manifest)"
done
rm -f /tmp/chk-err.$$
sort -t$'\t' -k3 -o "$MANIFEST" "$MANIFEST"
sort -o "$EXCLUDED" "$EXCLUDED"

ndet=0
while IFS=$'\t' read -r want _rc f; do
  got="$(hash_out "$(check_json "$(root_of "$f")" "$f" 2>/dev/null)")"
  [ "$got" = "$want" ] || { echo "::error::nondeterministic check output for $f"; ndet=$((ndet + 1)); }
done <<< "$(head -25 "$MANIFEST")"
[ "$ndet" -eq 0 ] || exit 1
stamp_oracle_header "$MANIFEST"

echo "manifest: $n_ok files, exclusions: $n_skip (see $EXCLUDED)"
