#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

ALMIDE="${ALMIDE_BIN:-almide}"
BASELINE_FILE="scripts/compile-time-ratio-baseline.txt"
BUDGET_PCT="${COMPILE_RATIO_BUDGET_PCT:-20}"
RUNS="${COMPILE_RATIO_RUNS:-3}"
IR_BUDGET_PCT="${COMPILE_IR_BUDGET_PCT:-5}"
command -v valgrind >/dev/null || { echo "compile-time ratio: valgrind is not installed (the jsonround row counts instructions)"; exit 2; }
CORPUS=(
  examples/pid-kernel.almd
  spec/wasm_cross/codec_decode_field_order.almd
  spec/wasm_cross/codec_extra_keys.almd
  spec/wasm_cross/codec_int_float_boundaries.almd
  spec/wasm_cross/codec_list_default_field.almd
  spec/wasm_cross/codec_triple_list.almd
  spec/wasm_cross/effect_tail_carrier_family.almd
  spec/wasm_cross/effect_tco_err_rewrap.almd
  spec/wasm_cross/effect_unwrap_in_loop.almd
  spec/wasm_cross/gleam_records_tuples.almd
  spec/wasm_cross/leak_free_spread_produced_base.almd
  spec/wasm_cross/list_update_callback_result_ownership.almd
  spec/wasm_cross/match_box_pattern_backstop.almd
  spec/wasm_cross/mutual_tail_recursion.almd
  spec/wasm_cross/nested_payload_guard.almd
  spec/wasm_cross/ord_recursive.almd
  spec/wasm_cross/rbtree_balance_rotations.almd
  spec/wasm_cross/recursive_payload_closure_capture.almd
  spec/wasm_cross/string_count_truncation.almd
  spec/wasm_cross/string_repeat_empty.almd
  spec/wasm_cross/tm_list_opt_fn_pass.almd
  spec/wasm_cross/tm_tree_fn_pass.almd
  spec/wasm_cross/whilep_str.almd
  spec/wasm_cross/wide_function_body.almd
)

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

JSONROUND=research/benchmark/perf/jsonround/jsonround.almd
REF_BYTES=1000000

now_ns() { date +%s%N; }
wasm_build_ns() {
  local t0 t1
  t0=$(now_ns)
  "$ALMIDE" build "$1" --target wasm -o "$scratch/o.wasm" >/dev/null 2>&1 \
    || { echo "FAIL: almide build --target wasm $1" >&2; exit 1; }
  t1=$(now_ns)
  echo $((t1 - t0))
}
sum_front=0; sum_total=0; sum_wasm=0; sum_bytes=0
for f in "${CORPUS[@]}"; do
  best_total=""; best_front=""; best_bytes=""; best_wasm=""
  for _ in $(seq 1 "$RUNS"); do
    line=$("$ALMIDE" check --timings "$f" 2>&1 | grep '^almide-timings ' || true)
    [ -n "$line" ] || { echo "FAIL: no almide-timings line from 'almide check --timings $f'"; exit 1; }
    json=${line#almide-timings }
    read -r total front bytes < <(printf '%s' "$json" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["total_ns"], d["lex_ns"] + d["parse_ns"], d["bytes"])')
    wasm=$(wasm_build_ns "$f")
    if [ -z "$best_total" ] || [ "$total" -lt "$best_total" ]; then best_total=$total; best_front=$front; best_bytes=$bytes; fi
    if [ -z "$best_wasm" ] || [ "$wasm" -lt "$best_wasm" ]; then best_wasm=$wasm; fi
  done
  sum_front=$((sum_front + best_front)); sum_total=$((sum_total + best_total)); sum_wasm=$((sum_wasm + best_wasm))
  sum_bytes=$((sum_bytes + best_bytes))
done
best_json=""
for _ in $(seq 1 "$RUNS"); do
  t=$(wasm_build_ns "$JSONROUND")
  if [ -z "$best_json" ] || [ "$t" -lt "$best_json" ]; then best_json=$t; fi
done
json_ir=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
  "$ALMIDE" build "$JSONROUND" --target wasm -o "$scratch/o.wasm" 2>&1 >/dev/null \
  | awk '/I *refs:/ { gsub(",", "", $NF); print $NF }')
[ -n "$json_ir" ] || { echo "FAIL: no instruction count from cachegrind for $JSONROUND"; exit 1; }

read -r ref_ns check_ratio wasm_ratio json_ratio < <(python3 -c "
ref = $sum_front / $sum_bytes * $REF_BYTES
print('%d %.3f %.3f %.3f' % (ref, $sum_total / ref, $sum_wasm / ref, $best_json / ref))")
echo "compile-time ratio over ${#CORPUS[@]} files (min of $RUNS): lex+parse $((sum_front / 1000000))ms over $((sum_bytes / 1000))KB (1 MB at that speed: $((ref_ns / 1000000))ms), check total $((sum_total / 1000000))ms, wasm build $((sum_wasm / 1000000))ms, jsonround wasm build $((best_json / 1000000))ms"
echo "  check = $check_ratio   wasm = $wasm_ratio   jsonround = $json_ratio (reported, not judged)   jsonround_ir = $json_ir"

verdict_of() {
  python3 -c "
a, g, b = $1, $2, ${3:-$BUDGET_PCT}
print('high' if g > a * (1 + b / 100) else 'low' if g < a * 0.5 else 'ok')"
}

REGRESSED=(
  "check 27.0 develop-before(942e7b6c0,#4458)"
  "wasm 50.6 develop-before(942e7b6c0,#4458)"
  "jsonround_ir 1360000000 the-json-reader-landing(+32%)"
)

status=0
for row in check wasm jsonround_ir; do
  budget=$BUDGET_PCT
  [ "$row" = jsonround_ir ] && budget=$IR_BUDGET_PCT
  anchor=$(awk -v r="$row" '$1 == r { print $2 }' "$BASELINE_FILE")
  [ -n "$anchor" ] || { echo "FAIL: no '$row' anchor in $BASELINE_FILE"; exit 1; }
  for entry in "${REGRESSED[@]}"; do
    read -r r forged_high label <<<"$entry"
    [ "$r" = "$row" ] || continue
    [ "$(verdict_of "$anchor" "$forged_high" "$budget")" = high ] \
      || { echo "FAIL: negative control — the $row band reads $label's $forged_high as not high against $anchor"; exit 1; }
  done
  forged_low=$(python3 -c "print($anchor * 0.4)")
  [ "$(verdict_of "$anchor" "$forged_low" "$budget")" = low ] \
    || { echo "FAIL: negative control — the $row band reads $forged_low as not low against $anchor"; exit 1; }
  case $row in check) got=$check_ratio;; wasm) got=$wasm_ratio;; jsonround_ir) got=$json_ir;; esac
  verdict=$(verdict_of "$anchor" "$got" "$budget")
  case $verdict in
    ok) echo "  ok   $row $got (anchor $anchor, ceiling +$budget%)";;
    high) echo "  FAIL $row $got is more than $budget% above its anchor $anchor: compiling a small program got slower (#4289, #4317, #4458; jsonround_ir counts instructions, #5078)"; status=1;;
    low) echo "  FAIL $row $got is below half its anchor $anchor: the measurement broke, or a durable win should lower the anchor in the same change"; status=1;;
  esac
done
exit $status
