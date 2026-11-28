#!/usr/bin/env bash
# A measurement, not a gate: does a function that is passed a module-level var
# and rebinds that var read its parameter as the value it was passed (operands
# are values, C-258), on both targets?
#
#   probe-callee-rebinds.sh <almide binary> <work dir>
#
# Runs every program under scripts/probe-callee-rebinds/ natively and on the
# wasm target, prints both outputs and says per program whether they agree.
# Always exits 0 when the programs could be run at all: the lines it prints
# are the result.
set -u
bin="${1:?usage: probe-callee-rebinds.sh <almide binary> <work dir>}"
work="${2:?usage: probe-callee-rebinds.sh <almide binary> <work dir>}"
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$work" || exit 1
echo "== compiler: $("$bin" --version 2>&1 | head -n 1); revision $(git -C "$here" rev-parse HEAD 2>/dev/null || echo unknown)"
same=0; differ=0
for src in "$here"/probe-callee-rebinds/*.almd; do
  name="$(basename "$src" .almd)"
  "$bin" run "$src" > "$work/$name.native.out" 2> "$work/$name.native.err"; nrc=$?
  "$bin" run "$src" --target wasm > "$work/$name.wasm.out" 2> "$work/$name.wasm.err"; wrc=$?
  echo "== $name: native exit $nrc, wasm exit $wrc"
  echo "-- native stdout"; cat "$work/$name.native.out"
  [ "$nrc" -eq 0 ] || { echo "-- native stderr (last lines)"; tail -n 12 "$work/$name.native.err"; }
  echo "-- wasm stdout"; cat "$work/$name.wasm.out"
  [ "$wrc" -eq 0 ] || { echo "-- wasm stderr (last lines)"; tail -n 12 "$work/$name.wasm.err"; }
  if [ "$nrc" -eq "$wrc" ] && cmp -s "$work/$name.native.out" "$work/$name.wasm.out"; then
    echo "   RESULT $name: the two targets agree"
    same=$((same + 1))
  else
    echo "   RESULT $name: the two targets DIFFER"
    diff "$work/$name.native.out" "$work/$name.wasm.out" | head -n 20
    differ=$((differ + 1))
  fi
done
echo "== programs: $((same + differ)); agree $same; differ $differ"
