#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
tool="${1:-}"
case "$tool" in
  miri) k="${MIRI_SLICE_K:-12}"; runner=scripts/miri-generated.sh
        always=(scripts/lib/unsafe-boundary-asan.almd) ;;
  asan) k="${ASAN_SLICE_K:-4}"; runner=scripts/asan-generated.sh
        always=(scripts/lib/unsafe-boundary-asan.almd scripts/lib/sys-ffi-asan.almd) ;;
  *) echo "usage: $0 miri|asan" >&2; exit 2 ;;
esac
rot="${MIRI_ASAN_ROTATION:-0}"
case "$rot" in ''|*[!0-9]*) echo "::error::miri-asan-slice: MIRI_ASAN_ROTATION=$rot is not a run counter" >&2; exit 2 ;; esac

. scripts/lib/ci-slice.sh
seed="$(printf '%x' $(( rot % (k * 1000000) )))"
list="$(mktemp)"
ls spec/wasm_cross/*.almd | ALMIDE_CI_SLICE="$k" ALMIDE_CI_SEED="$seed" ci_slice_filter "$tool-slice" > "$list" || {
  echo "::error::miri-asan-slice: the slice could not be selected (see above)"; exit 2; }
for f in "${always[@]}"; do
  [ -f "$f" ] || { echo "::error::miri-asan-slice: $f is gone — the slice's fixed program must exist"; exit 2; }
  echo "$f" >> "$list"
done
echo "$tool-slice: rotation $rot, offset $(( rot % k )) of $k; $(grep -c . "$list") program(s), the fixed ones: ${always[*]}"
mapfile -t files < "$list"; rm -f "$list"
exec bash "$runner" "${files[@]}"
