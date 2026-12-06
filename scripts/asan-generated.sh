#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
ALMIDE_BIN="${ALMIDE_BIN:-$ROOT/target/release/almide}"
ASAN_TOOLCHAIN="${ASAN_TOOLCHAIN:-nightly-2026-08-01}"
ASAN_JOBS="${ASAN_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)}"
[ -x "$ALMIDE_BIN" ] || { echo "::error::asan-generated: $ALMIDE_BIN is not executable (cargo build --release)"; exit 2; }
HOST="$(rustc "+$ASAN_TOOLCHAIN" -vV 2>/dev/null | sed -n 's/^host: //p')"
[ -n "$HOST" ] || { echo "::error::asan-generated: no $ASAN_TOOLCHAIN toolchain (rustup toolchain install $ASAN_TOOLCHAIN)"; exit 2; }

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

one_inner() {
  local f="$1" d
  d="$WORK/$(printf '%s' "$f" | tr '/.' '__')"
  mkdir -p "$d"
  if ! ALMIDE_NO_RTLIB=1 ALMIDE_RUN_PROJECT_DIR="$d" "$ALMIDE_BIN" build "$f" -o "$d/bin" >"$d/build.log" 2>&1; then
    echo "no-build $f"; return
  fi
  if ! (cd "$d" && RUSTFLAGS="-Zsanitizer=address -Awarnings" cargo "+$ASAN_TOOLCHAIN" build -q --target "$HOST" >"$d/asan-build.log" 2>&1); then
    echo "no-asan $f"; rm -rf "$d/target"; return
  fi
  local exe
  exe="$(find "$d/target/$HOST/debug" -maxdepth 1 -type f -perm -u+x | head -1)"
  local limit=()
  command -v timeout >/dev/null 2>&1 && limit=(timeout "${ASAN_TIMEOUT:-300}")
  (cd "$d" && ASAN_OPTIONS="detect_leaks=0:allocator_may_return_null=1:${ASAN_OPTIONS:-}" ${limit[@]+"${limit[@]}"} "$exe" </dev/null >"$d/out" 2>"$d/err")
  local code=$?
  if grep -q 'ERROR: AddressSanitizer' "$d/err"; then
    echo "ASAN $f"
    grep -m1 -A8 'ERROR: AddressSanitizer' "$d/err" | sed 's/^/    /' >&2
  elif [ "$code" = 124 ]; then
    echo "timeout $f"
  else
    echo "ok $f"
  fi
  rm -rf "$d/target"
}
one() {
  local t0=$SECONDS v
  v="$(one_inner "$1")"
  echo "$v"
  [ -z "${GEN_TIMES:-}" ] || echo "$((SECONDS - t0)) $v" >> "$GEN_TIMES"
}
export -f one one_inner
export WORK ALMIDE_BIN ASAN_TOOLCHAIN HOST

ctl="$WORK/control.almd"
cat > "$ctl" <<'EOF'
import ffi
@extern(c, "c", "malloc")
@region(len = 64, release = "free")
fn c_malloc(n: UInt64) -> Region
effect fn main() -> Unit = {
  let small = c_malloc(4)
  let leaked = ffi.read(small, 0, 64)!
  println(int.to_string(bytes.len(leaked)))
}
EOF
v="$(one "$ctl" 2>/dev/null)"
if [ "${v%% *}" != ASAN ]; then
  echo "::error::asan-generated: the control (a 64-byte read of a 4-byte block through a lying @region length) came back '${v%% *}', not ASAN — the sanitizer is not instrumenting, so no verdict below would mean anything."
  exit 1
fi
echo "control: a 64-byte read past a 4-byte block through a lying @region length is a heap-buffer-overflow under AddressSanitizer, as it must be"

if [ "$#" -gt 0 ]; then printf '%s\n' "$@"; else ls spec/wasm_cross/*.almd; fi > "$WORK/list"
xargs -P "$ASAN_JOBS" -I{} bash -c 'one "$1"' _ {} < "$WORK/list" > "$WORK/verdicts"

sort -o "$WORK/verdicts" "$WORK/verdicts"
for k in ok ASAN timeout no-build no-asan; do
  printf '  %-9s %s\n' "$k" "$(grep -c "^$k " "$WORK/verdicts")"
done
grep -E '^(timeout|no-asan) ' "$WORK/verdicts" | sed 's/^/  /' || true
if grep -q '^ASAN ' "$WORK/verdicts"; then
  grep '^ASAN ' "$WORK/verdicts" | sed 's/^ASAN /::error::asan-generated: AddressSanitizer error in /'
  exit 1
fi
echo "asan-generated: $(wc -l < "$WORK/list" | tr -d ' ') program(s), no AddressSanitizer error"
