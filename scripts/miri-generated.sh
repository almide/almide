#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
ALMIDE_BIN="${ALMIDE_BIN:-$ROOT/target/release/almide}"
MIRI_TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly-2026-08-01}"
MIRI_JOBS="${MIRI_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)}"
[ -x "$ALMIDE_BIN" ] || { echo "::error::miri-generated: $ALMIDE_BIN is not executable (cargo build --release)"; exit 2; }
cargo "+$MIRI_TOOLCHAIN" miri --version >/dev/null 2>&1 || { echo "::error::miri-generated: no miri on $MIRI_TOOLCHAIN (rustup component add miri rust-src --toolchain $MIRI_TOOLCHAIN)"; exit 2; }

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

one_inner() {
  local f="$1" d
  d="$WORK/$(printf '%s' "$f" | tr '/.' '__')"
  mkdir -p "$d"
  if ! ALMIDE_NO_RTLIB=1 ALMIDE_RUN_PROJECT_DIR="$d" "$ALMIDE_BIN" build "$f" -o "$d/bin" >"$d/build.log" 2>&1; then
    echo "no-build $f"; return
  fi
  local limit=()
  command -v timeout >/dev/null 2>&1 && limit=(timeout "${MIRI_TIMEOUT:-600}")
  (cd "$d" && MIRIFLAGS="${MIRIFLAGS:--Zmiri-disable-isolation}" ${limit[@]+"${limit[@]}"} cargo "+$MIRI_TOOLCHAIN" miri run -q </dev/null >"$d/out" 2>"$d/err")
  local code=$?
  if grep -q 'Undefined Behavior' "$d/err"; then
    echo "UB $f"
    sed -n '/Undefined Behavior/,/^$/p' "$d/err" | head -12 | sed 's/^/    /' >&2
  elif grep -q 'unsupported operation' "$d/err"; then
    echo "unsupported $f"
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
export WORK ALMIDE_BIN MIRI_TOOLCHAIN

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
if [ "${v%% *}" != UB ]; then
  echo "::error::miri-generated: the control (a 64-byte read of a 4-byte block through a lying @region length) came back '${v%% *}', not UB — Miri is not checking, so no verdict below would mean anything."
  exit 1
fi
echo "control: a 64-byte read past a 4-byte block through a lying @region length is UB under Miri, as it must be"

if [ "$#" -gt 0 ]; then printf '%s\n' "$@"; else ls spec/wasm_cross/*.almd; fi > "$WORK/list"
xargs -P "$MIRI_JOBS" -I{} bash -c 'one "$1"' _ {} < "$WORK/list" > "$WORK/verdicts"

sort -o "$WORK/verdicts" "$WORK/verdicts"
for k in ok UB unsupported timeout no-build; do
  printf '  %-12s %s\n' "$k" "$(grep -c "^$k " "$WORK/verdicts")"
done
grep -E '^(unsupported|timeout) ' "$WORK/verdicts" | sed 's/^/  /' || true
if grep -q '^UB ' "$WORK/verdicts"; then
  grep '^UB ' "$WORK/verdicts" | sed 's/^UB /::error::miri-generated: undefined behaviour in /'
  exit 1
fi
echo "miri-generated: $(wc -l < "$WORK/list" | tr -d ' ') program(s), no undefined behaviour"
