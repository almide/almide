#!/usr/bin/env bash
set -uo pipefail

export LC_ALL=C
cd "$(dirname "$0")/.."

FIXTURE_DIR="${1:-spec/wasm_cross}"
HARNESS="tools/wasmgen-harness"
LEDGER="${DETERMINISM_WALLED_LEDGER:-proofs/determinism-walled-baseline.txt}"
source scripts/lib/determinism-walled.sh
source scripts/lib/determinism-select.sh
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

WASMTIME="$(command -v wasmtime || echo "$HOME/.wasmtime/bin/wasmtime")"
[ -x "$WASMTIME" ] || { echo "::error::wasmtime not found"; exit 2; }

echo "==> Building harness (native)"
cargo build --release --manifest-path "$HARNESS/Cargo.toml" -q || { echo "::error::native harness build failed"; exit 2; }
echo "==> Building harness (wasm32-wasip1)"
cargo build --release --target wasm32-wasip1 --manifest-path "$HARNESS/Cargo.toml" -q || { echo "::error::wasm32 harness build failed"; exit 2; }

NATIVE_BIN="$HARNESS/target/release/wasmgen-harness"
WASM_BIN="$HARNESS/target/wasm32-wasip1/release/wasmgen-harness.wasm"

fail=0; n=0
WALL_RC=3
walled=0
: > "$WORK/walled.txt"
determinism_select "$FIXTURE_DIR" "$WORK/selected.txt"
JOBS="${DETERMINISM_JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)}"
compile_one() {
  d="$WORK/fix/$1"; mkdir -p "$d"
  [ -e "$2" ] || return 0
  cp "$2" "$d/in.almd"
  "$NATIVE_BIN" "$d/in.almd" "$d/native.wasm" 2>"$d/native.err"; echo $? > "$d/nrc"
  "$WASMTIME" run --dir "$d::/w" "$WASM_BIN" /w/in.almd /w/wasm32.wasm >/dev/null 2>&1; echo $? > "$d/wrc"
}
export -f compile_one
export WORK NATIVE_BIN WASM_BIN WASMTIME
awk '{ print NR; print $0 }' "$WORK/selected.txt" | tr '\n' '\0' \
  | xargs -0 -n 2 -P "$JOBS" bash -c 'compile_one "$1" "$2"' _
echo "==> compiled $(wc -l < "$WORK/selected.txt" | tr -d ' ') fixture(s) on $JOBS worker(s)"
i=0
while read -r fix <&3; do
  i=$((i+1))
  [ -e "$fix" ] || continue
  name="$(basename "$fix")"
  d="$WORK/fix/$i"
  cp "$d/native.err" "$WORK/native.err"
  [ -e "$d/native.wasm" ] && cp "$d/native.wasm" "$WORK/native.wasm" || rm -f "$WORK/native.wasm"
  [ -e "$d/wasm32.wasm" ] && cp "$d/wasm32.wasm" "$WORK/wasm32.wasm" || rm -f "$WORK/wasm32.wasm"
  nrc=$(cat "$d/nrc"); wrc=$(cat "$d/wrc")
  if [ "$nrc" -eq "$WALL_RC" ] && [ "$wrc" -eq "$WALL_RC" ]; then
    echo "skip  $name (structural wall on both hosts — $(grep -m1 -o 'why: "[^"]*"' "$WORK/native.err" | sed 's/why: //'), $LEDGER)"
    echo "$name" >> "$WORK/walled.txt"
    walled=$((walled+1)); continue
  fi
  if [ "$nrc" -ne "$wrc" ]; then
    echo "FAIL  $name — HOST-DEPENDENT wall (native rc=$nrc, wasm32 rc=$wrc)"
    fail=1; continue
  fi
  if [ "$nrc" -ne 0 ]; then echo "FAIL  $name (harness errored rc=$nrc)"; fail=1; continue; fi
  if cmp -s "$WORK/native.wasm" "$WORK/wasm32.wasm"; then
    echo "ok    $name ($(wc -c < "$WORK/native.wasm" | tr -d ' ') bytes, identical)"
  else
    echo "FAIL  $name — host-arch codegen DIVERGENCE (native $(wc -c < "$WORK/native.wasm" | tr -d ' ')B vs wasm32 $(wc -c < "$WORK/wasm32.wasm" | tr -d ' ')B)"
    fail=1
  fi
  n=$((n+1))
done 3< "$WORK/selected.txt"

echo "----"
if [ "$fail" -ne 0 ]; then
  echo "::error::host-architecture codegen determinism FAILED — the compiler emits different WASM on 32-bit vs 64-bit hosts (the playground runs wasm32). Sort any HashMap/HashSet whose iteration order reaches emitted bytes."
  exit 1
fi

MAX_WALLED=0
corpus=$(wc -l < "$WORK/selected.txt" | tr -d ' ')
if [ "$corpus" -eq 0 ] || [ $((n + walled)) -ne "$corpus" ]; then
  echo "::error::host-determinism: compared $n + walled $walled != corpus $corpus in $FIXTURE_DIR — the scan went blind (#985)"
  exit 1
fi
if [ "$walled" -gt "$MAX_WALLED" ]; then
  echo "::error::host-determinism: $walled fixtures walled (ceiling $MAX_WALLED) — coverage shrank; fix the wall or raise MAX_WALLED consciously in the same change (#985)"
  exit 1
fi
rows="$(walled_ledger_rows "$LEDGER")"
if [ "$rows" -ne "$MAX_WALLED" ]; then
  echo "::error::host-determinism: MAX_WALLED=$MAX_WALLED but $LEDGER has $rows rows — the ceiling and the named walls must move together"
  exit 1
fi
check_walled_ledger "$LEDGER" "$WORK/walled.txt" host-determinism "$WORK/selected.txt" || exit 1
echo "host-architecture codegen determinism: $n/$corpus emitted fixtures byte-identical across x86-64 and wasm32 ($walled walled, ceiling $MAX_WALLED)"
