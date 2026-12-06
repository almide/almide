#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")/.."

FIXTURE_DIR="${1:-spec/wasm_cross}"
NATIVE_HARNESS="tools/wasmgen-harness"
UU_HARNESS="tools/wasmgen-harness-uu"
LEDGER="${DETERMINISM_WALLED_LEDGER:-proofs/determinism-walled-baseline.txt}"
source scripts/lib/determinism-walled.sh
source scripts/lib/determinism-select.sh
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT

missing_tool() {
  if [ "${CI:-}" = "true" ]; then
    echo "::error::browser-determinism: $1 not found — in CI a missing tool is a failure (#985)"
    exit 1
  fi
  echo "::warning::$1 not found — skipping browser-ABI determinism gate"
  exit 0
}
command -v wasm-pack >/dev/null || missing_tool wasm-pack
command -v node      >/dev/null || missing_tool node

echo "==> Building native harness"
cargo build --release --manifest-path "$NATIVE_HARNESS/Cargo.toml" -q || { echo "::error::native harness build failed"; exit 2; }
echo "==> Building browser harness (wasm32-unknown-unknown via wasm-pack)"
( cd "$UU_HARNESS" && wasm-pack --version && wasm-pack build --target nodejs --out-dir "$WORK/pkg" ) > "$WORK/uu-build.log" 2>&1 \
  || { echo "::error::wasm32-unknown-unknown harness build failed — log tail follows"; tail -100 "$WORK/uu-build.log"; exit 2; }

cat > "$WORK/batch.js" <<'JS'
const fs = require('fs');
const path = require('path');
const pkgDir = path.resolve(process.argv[2]);
const lines = fs.readFileSync(process.argv[3], 'utf8').split('\n').filter(Boolean);
const work = process.argv[4];
function fresh() {
  for (const k of Object.keys(require.cache)) if (k.startsWith(pkgDir)) delete require.cache[k];
  return require(pkgDir);
}
let errText = '';
console.error = (...a) => { errText += a.map(String).join(' ') + '\n'; };
for (const line of lines) {
  const tab = line.indexOf('\t');
  const dir = path.join(work, 'fix', line.slice(0, tab));
  const fixture = line.slice(tab + 1);
  errText = '';
  let rc = 0;
  try {
    const pkg = fresh();
    const bytes = pkg.compile_source_to_wasm(fs.readFileSync(fixture, 'utf8'));
    fs.writeFileSync(path.join(dir, 'uu.wasm'), Buffer.from(bytes));
  } catch (e) {
    errText += (e && e.stack ? e.stack : String(e)) + '\n';
    rc = 1;
  }
  fs.writeFileSync(path.join(dir, 'err'), errText);
  fs.writeFileSync(path.join(dir, 'brc'), rc + '\n');
}
JS

NATIVE_BIN="$NATIVE_HARNESS/target/release/wasmgen-harness"
fail=0; n=0
MAX_WALLED=0
walled=0
: > "$WORK/walled.txt"
determinism_select "$FIXTURE_DIR" "$WORK/selected.txt"
JOBS="${DETERMINISM_JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)}"
compile_native() {
  d="$WORK/fix/$1"; mkdir -p "$d"
  [ -e "$2" ] || return 0
  "$NATIVE_BIN" "$2" "$d/native.wasm" 2>"$d/native.err"; echo $? > "$d/nrc"
}
export -f compile_native
export WORK NATIVE_BIN
awk '{ print NR; print $0 }' "$WORK/selected.txt" | tr '\n' '\0' \
  | xargs -0 -n 2 -P "$JOBS" bash -c 'compile_native "$1" "$2"' _
for w in $(seq 0 $((JOBS - 1))); do
  awk -v w="$w" -v n="$JOBS" '(NR - 1) % n == w { if (system("test -e \"" $0 "\"") == 0) print NR "\t" $0 }' \
    "$WORK/selected.txt" > "$WORK/batch-$w.txt"
done
pids=()
for w in $(seq 0 $((JOBS - 1))); do
  node "$WORK/batch.js" "$WORK/pkg" "$WORK/batch-$w.txt" "$WORK" 2>"$WORK/batch-$w.err" &
  pids+=("$!")
done
for w in $(seq 0 $((JOBS - 1))); do
  if ! wait "${pids[$w]}"; then
    echo "::error::browser batch $w crashed outside a compile — its log follows"; cat "$WORK/batch-$w.err"; exit 2
  fi
done
echo "==> compiled $(wc -l < "$WORK/selected.txt" | tr -d ' ') fixture(s): native on $JOBS worker(s), browser in $JOBS node batch(es)"
i=0
while read -r fix <&3; do
  i=$((i+1))
  [ -e "$fix" ] || continue
  name="$(basename "$fix")"
  d="$WORK/fix/$i"
  cp "$d/native.err" "$WORK/native.err"; cp "$d/err" "$WORK/err"
  [ -e "$d/native.wasm" ] && cp "$d/native.wasm" "$WORK/native.wasm" || rm -f "$WORK/native.wasm"
  [ -e "$d/uu.wasm" ] && cp "$d/uu.wasm" "$WORK/uu.wasm" || rm -f "$WORK/uu.wasm"
  nrc=$(cat "$d/nrc"); brc=$(cat "$d/brc")
  if [ "$nrc" -eq 3 ]; then
    if [ "$brc" -ne 0 ] && grep -q 'wall: ' "$WORK/err"; then
      echo "skip  $name (structural wall on both ABIs — $(grep -m1 -o 'why: "[^"]*"' "$WORK/native.err" | sed 's/why: //'), $LEDGER)"
      echo "$name" >> "$WORK/walled.txt"
      walled=$((walled+1)); continue
    fi
    if [ "$brc" -ne 0 ]; then
      echo "FAIL  $name — native walls but the browser compile failed without a wall: $(grep -iE 'panic|unreachable|RuntimeError|Error' "$WORK/err" | head -1)"
      fail=1; continue
    fi
    echo "FAIL  $name — browser ABI rendered what the native harness walls"
    fail=1; continue
  fi
  if [ "$nrc" -ne 0 ]; then echo "FAIL  $name (native errored rc=$nrc)"; fail=1; continue; fi
  if [ "$brc" -ne 0 ]; then
    echo "FAIL  $name — browser compile PANICKED: $(grep -iE 'panic|unreachable|RuntimeError' "$WORK/err" | head -1)"
    fail=1; continue
  fi
  if cmp -s "$WORK/native.wasm" "$WORK/uu.wasm"; then
    echo "ok    $name ($(wc -c < "$WORK/native.wasm" | tr -d ' ') bytes, identical)"
  else
    echo "FAIL  $name — browser vs native codegen DIVERGENCE (native $(wc -c < "$WORK/native.wasm" | tr -d ' ')B vs browser $(wc -c < "$WORK/uu.wasm" | tr -d ' ')B)"
    fail=1
  fi
  n=$((n+1))
done 3< "$WORK/selected.txt"

echo "----"
if [ "$fail" -ne 0 ]; then
  echo "::error::browser-ABI codegen gate FAILED — the compiler panics or diverges when built to wasm32-unknown-unknown (the playground target). Common causes: unconditional std::time/Instant in the compile path, or HashMap iteration reaching emitted bytes."
  exit 1
fi
if [ "$walled" -gt "$MAX_WALLED" ]; then
  echo "::error::browser-determinism: $walled fixtures walled (ceiling $MAX_WALLED) — coverage shrank; fix the wall or raise MAX_WALLED consciously in the same change (#985)"
  exit 1
fi
rows="$(walled_ledger_rows "$LEDGER")"
if [ "$rows" -ne "$MAX_WALLED" ]; then
  echo "::error::browser-determinism: MAX_WALLED=$MAX_WALLED but $LEDGER has $rows rows — the ceiling and the named walls must move together"
  exit 1
fi
check_walled_ledger "$LEDGER" "$WORK/walled.txt" browser-determinism "$WORK/selected.txt" || exit 1
corpus=$(wc -l < "$WORK/selected.txt" | tr -d ' ')
if [ "$corpus" -eq 0 ] || [ "$((n + walled))" -ne "$corpus" ]; then
  echo "::error::browser-determinism: compared $n + skipped $walled of $corpus fixtures in $FIXTURE_DIR — the scan went blind (#985)"
  exit 1
fi
echo "browser-ABI determinism: $n compared + $walled tracked-skips of $corpus fixtures — byte-identical to native"
