#!/usr/bin/env bash
set -uo pipefail

export LC_ALL=C

cd "$(dirname "$0")/.." || { echo "::error::cannot cd to repo root"; exit 2; }
if [ ! -d "crates/almide-codegen/src/emit_wasm" ]; then
  echo "rt-oracle-registry: RETIRED with the v0 wasm emitter (#782) — v1 self-hosts are gated by spec/wasm_cross + the interp oracle."
  exit 0
fi

EMIT_DIR="crates/almide-codegen/src/emit_wasm"
REGISTRY="crates/almide-codegen/rt-oracle-registry.toml"
CLASS_FILE="scripts/lib/contract-classes.txt"

[ -d "$EMIT_DIR" ] || { echo "::error::$EMIT_DIR not found (run from repo root)"; exit 2; }
[ -f "$REGISTRY" ] || { echo "::error::$REGISTRY not found"; exit 2; }
[ -f "$CLASS_FILE" ] || { echo "::error::$CLASS_FILE not found"; exit 2; }

STRUCTURAL_EXCLUDE="
functions.rs::compile_function
functions.rs::compile_module_function
functions.rs::compile_function_with_init
functions.rs::compile_function_inner
closures.rs::compile_lambda_bodies
mod_p4.rs::compile_init_globals
mod_p4.rs::compile_test_runner
mod_p4.rs::compile_main_runner
runtime.rs::compile_runtime
runtime_p2.rs::compile_alloc_pinned
rt_dragon.rs::compile_driver
rt_dragon.rs::compile_helpers
rt_dec2flt.rs::compile_helpers
rt_libm.rs::compile_helpers
"

EXCLUDE_LIST="$(printf '%s\n' "$STRUCTURAL_EXCLUDE" | grep . || true)"

actual_keys() {
  grep -rnoE 'fn compile_[A-Za-z0-9_]+' "$EMIT_DIR" \
    | sed -E 's#^.*/([^/:]+):[0-9]+:fn (compile_[A-Za-z0-9_]+)$#\1::\2#' \
    | grep -vxF -f <(printf '%s\n' "$EXCLUDE_LIST") \
    | sort -u
}

registry_keys() {
  awk '
    /^\[\[routine\]\]/ { if (f != "" && r != "") print f "::" r; f=""; r=""; next }
    /^file[ \t]*=/     { gsub(/^file[ \t]*=[ \t]*"/, ""); gsub(/".*$/, ""); f=$0; next }
    /^routine[ \t]*=/  { gsub(/^routine[ \t]*=[ \t]*"/, ""); gsub(/".*$/, ""); r=$0; next }
    END { if (f != "" && r != "") print f "::" r }
  ' "$REGISTRY" | sort -u
}

schema_violations() {
  awk '
    function flush() {
      if (f == "" && r == "") return
      key = f "::" r
      if (st != "verified" && st != "grandfathered")
        print key ": status \"" st "\" is not one of {verified, grandfathered}"
      else if (st == "verified" && t == "")
        print key ": status is \"verified\" but no test= is cited (verified REQUIRES a differential test)"
    }
    /^\[\[routine\]\]/ { flush(); f=""; r=""; st=""; t=""; next }
    /^file[ \t]*=/     { v=$0; gsub(/^file[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); f=v; next }
    /^routine[ \t]*=/  { v=$0; gsub(/^routine[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); r=v; next }
    /^status[ \t]*=/   { v=$0; gsub(/^status[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); st=v; next }
    /^test[ \t]*=/     { v=$0; gsub(/^test[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); t=v; next }
    END { flush() }
  ' "$REGISTRY"
}

verified_tests() {
  awk '
    /^\[\[routine\]\]/ { if (f!="" && r!="" && st=="verified" && t!="") print f"::"r"\t"t; f=""; r=""; st=""; t=""; next }
    /^file[ \t]*=/     { v=$0; gsub(/^file[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); f=v; next }
    /^routine[ \t]*=/  { v=$0; gsub(/^routine[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); r=v; next }
    /^status[ \t]*=/   { v=$0; gsub(/^status[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); st=v; next }
    /^test[ \t]*=/     { v=$0; gsub(/^test[ \t]*=[ \t]*"/, "", v); gsub(/".*$/, "", v); t=v; next }
    END { if (f!="" && r!="" && st=="verified" && t!="") print f"::"r"\t"t }
  ' "$REGISTRY"
}

ACTUAL="$(actual_keys)"
REGISTERED="$(registry_keys)"

fail=0

missing="$(comm -23 <(printf '%s\n' "$ACTUAL") <(printf '%s\n' "$REGISTERED"))"
if [ -n "$missing" ]; then
  fail=1
  echo "::error::WASM runtime routine(s) NOT registered in $REGISTRY:"
  while IFS= read -r key; do
    [ -z "$key" ] && continue
    echo "  - $key"
  done <<< "$missing"
  echo ""
  echo "Every 'fn compile_*' in $EMIT_DIR is a WASM runtime routine that must be paired"
  echo "with the native runtime/rs oracle it mirrors. Add an entry like:"
  echo ""
  echo '    [[routine]]'
  echo '    file = "<basename>.rs"        # e.g. rt_string.rs'
  echo '    routine = "compile_<name>"'
  echo '    status = "verified"           # NEW routines should ship a differential test'
  echo '    oracle = "runtime/rs/src/<module>.rs::<fn>  (what it must match)"'
  echo '    test = "<path>::<test-name>"  # required when status = "verified"'
  echo ""
  echo 'Do NOT add to the "grandfathered" backlog — that is the pre-existing drain set.'
  echo 'If the routine is a structural/orchestration emitter (not a runtime function),'
  echo "add it to STRUCTURAL_EXCLUDE in this script and the EXCLUDED block in the registry."
fi

stale="$(comm -13 <(printf '%s\n' "$ACTUAL") <(printf '%s\n' "$REGISTERED"))"
if [ -n "$stale" ]; then
  fail=1
  echo "::error::STALE registry entries in $REGISTRY — the routine no longer exists:"
  while IFS= read -r key; do
    [ -z "$key" ] && continue
    echo "  - $key"
  done <<< "$stale"
  echo "Remove the [[routine]] block(s) above so the registry stays honest."
fi

violations="$(schema_violations)"
if [ -n "$violations" ]; then
  fail=1
  echo "::error::Registry SCHEMA violations in $REGISTRY:"
  while IFS= read -r v; do
    [ -z "$v" ] && continue
    echo "  - $v"
  done <<< "$violations"
fi

while IFS=$'\t' read -r key spec; do
  [ -z "$key" ] && continue
  path="${spec%%::*}"
  name="${spec#*::}"
  if [ ! -f "$path" ]; then
    fail=1
    echo "::error::$key is 'verified' but its test path does not exist: $path"
    continue
  fi
  if ! grep -qE "fn[[:space:]]+${name}[[:space:]]*\(" "$path"; then
    fail=1
    echo "::error::$key is 'verified' but test '$name' was not found in $path"
  fi
done < <(verified_tests)

VALID_CLASSES="$(grep -vE '^[[:space:]]*(#|$)' "$CLASS_FILE")"
while IFS= read -r cls; do
  [ -z "$cls" ] && continue
  if ! printf '%s\n' "$VALID_CLASSES" | grep -qxF "$cls"; then
    fail=1
    echo "::error::registry has class \"$cls\" which is not a valid evidence class (see $CLASS_FILE: $(printf '%s' "$VALID_CLASSES" | paste -sd, -))"
  fi
done < <(grep -E '^class[ \t]*=' "$REGISTRY" | sed -E 's/^class[ \t]*=[ \t]*"//; s/".*$//' | sort -u)

n_actual="$(printf '%s\n' "$ACTUAL" | grep -c . || true)"
n_reg="$(printf '%s\n' "$REGISTERED" | grep -c . || true)"
n_ver="$(grep -c '^status = "verified"' "$REGISTRY" || true)"
n_grand="$(grep -c '^status = "grandfathered"' "$REGISTRY" || true)"

if [ "$((n_ver + n_grand))" -ne "$n_reg" ]; then
  fail=1
  echo "::error::status counts do not tile the registry: verified($n_ver) + grandfathered($n_grand) != entries($n_reg)"
fi

echo "----"
MAX_GRANDFATHERED=0
if [ "$n_grand" -gt "$MAX_GRANDFATHERED" ]; then
  fail=1
  echo "::error::grandfathered count $n_grand exceeds the ratchet ceiling $MAX_GRANDFATHERED — new routines must ship verified (see crates/almide-codegen/CLAUDE.md)"
fi
if [ "$fail" -ne 0 ]; then
  echo "::error::rt-oracle-registry gate FAILED — see messages above."
  exit 1
fi
echo "rt-oracle-registry: OK — $n_actual runtime routines, all registered ($n_reg entries)."
echo "  verified=$n_ver  grandfathered=$n_grand / ceiling $MAX_GRANDFATHERED  (grandfathered = Stage-2 drain backlog)"
