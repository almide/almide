#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

ALMIDE="${ALMIDE_BIN:-target/release/almide}"
LEDGER="proofs/native-v1-perf-ledger.txt"
MAX_RATIO="${NATIVE_V1_PERF_MAX_RATIO:-1.03}"
MIN_IR="${NATIVE_V1_PERF_MIN_IR:-1000000}"
TIME_IR="${NATIVE_V1_PERF_TIME_IR:-20000000}"
RUNS="${NATIVE_V1_PERF_RUNS:-9}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
command -v valgrind >/dev/null || { echo "native-v1-perf: valgrind is not installed"; exit 2; }
[ -x "$ALMIDE" ] || { echo "native-v1-perf: no compiler at $ALMIDE"; exit 2; }

ir() {
  timeout 900 valgrind --tool=cachegrind --fair-sched=yes --cache-sim=no --cachegrind-out-file=/dev/null "$1" </dev/null 2>&1 >/dev/null \
    | awk '/I *refs:/ { gsub(",", "", $NF); print $NF }'
}
best_time() {
  local t
  t=$( { TIMEFORMAT=%R; time "$1" </dev/null >/dev/null 2>&1; } 2>&1 )
  echo "$t"
}

programs() {
  if [ -n "${NATIVE_V1_PERF_ONLY_SHAPES:-}" ]; then
    native_v1_perf_programs --shapes-only
  else
    native_v1_perf_programs
  fi
}
source scripts/lib/native-v1-perf-corpus.sh

source scripts/lib/native-v1-perf-in-main.sh
declare -A tb_sc tb_reads
while IFS=$'\t' read -r prog sc reads _why; do
  case "$prog" in ''|'#'*) continue ;; esac
  tb_sc["$prog"]="$sc"; tb_reads["$prog"]="$reads"
done < proofs/native-v1-perf-time-bound.txt
declare -A glue empty_calls
time_bound_glue() {
  [ -n "${glue[v0]:-}" ] && return 0
  command -v callgrind_annotate >/dev/null || { echo "native-v1-perf: callgrind_annotate is not installed"; exit 2; }
  printf 'fn main() -> Unit = ()\n' > "$WORK/empty.almd"
  if ! l=$(ALMIDE_VERIFIED_DEBUG=1 "$ALMIDE" build "$WORK/empty.almd" -o "$WORK/empty.v1" 2>&1) \
    || ! grep -q "native: v1 trust-spine render" <<<"$l"; then
    echo "native-v1-perf: the empty program did not render certified"; exit 2
  fi
  ALMIDE_NO_VERIFIED_OK=1 "$ALMIDE" build "$WORK/empty.almd" --no-verified -o "$WORK/empty.v0" >/dev/null 2>&1 \
    || { echo "native-v1-perf: the empty program did not build on v0"; exit 2; }
  glue[v0]=$(in_main "$WORK/empty.v0"); glue[v1]=$(in_main "$WORK/empty.v1")
  if ! [[ "${glue[v0]}" =~ ^[0-9]+$ ]] || ! [[ "${glue[v1]}" =~ ^[0-9]+$ ]]; then
    echo "native-v1-perf: the entry toggle collected nothing on the empty program (v0=${glue[v0]:-none} v1=${glue[v1]:-none})"; exit 2
  fi
}

fail=0; gated=0; warns=(); rows=()
declare -A listed
while IFS=$'\t' read -r prog ratio found plan; do
  case "$prog" in ''|'#'*) continue ;; esac
  listed["$prog"]="$ratio"
done < "$LEDGER"

while read -r f; do
  n="$(echo "$f" | tr '/.' '__')"
  if ! log=$(ALMIDE_VERIFIED_DEBUG=1 timeout 600 "$ALMIDE" build "$f" -o "$WORK/$n.v1" 2>&1); then
    echo "BUILD-FAIL v1 $f"; echo "$log" | head -5; fail=1; continue
  fi
  if ! grep -q "native: v1 trust-spine render" <<<"$log"; then
    rows+=("UNCERTIFIED $f"); continue
  fi
  if ! ALMIDE_NO_VERIFIED_OK=1 timeout 600 "$ALMIDE" build "$f" --no-verified -o "$WORK/$n.v0" >/dev/null 2>&1; then
    rows+=("v1-only $f"); continue
  fi
  if [ -n "${tb_sc[$f]:-}" ]; then
    time_bound_glue
    sc="${tb_sc[$f]}"; rd="${tb_reads[$f]}"
    for leg in v0 v1; do
      [ -n "${empty_calls[$leg.$sc]:-}" ] || empty_calls[$leg.$sc]=$(syscall_calls "$WORK/empty.$leg" "$sc")
    done
    read -r a pa _ <<<"$(per_pass_work "$WORK/$n.v0" "${glue[v0]}" "$sc" "$rd" "${empty_calls[v0.$sc]}")"
    read -r b pb _ <<<"$(per_pass_work "$WORK/$n.v1" "${glue[v1]}" "$sc" "$rd" "${empty_calls[v1.$sc]}")"
    if [ -z "${a:-}" ] || [ -z "${b:-}" ]; then echo "MEASURE-FAIL $f: \`main\` was never entered (v0=${a:-none} v1=${b:-none})"; fail=1; continue; fi
    if awk -v x="$pa" -v y="$pb" 'BEGIN { exit !(x < 100 || y < 100) }'; then
      echo "MEASURE-FAIL $f: $pa / $pb passes of $rd ${sc} read(s) each — the time-bound row no longer describes the program"; fail=1; continue
    fi
    gated=$((gated + 1))
    r=$(awk -v a="$a" -v b="$b" 'BEGIN { printf "%.3f", b / a }')
    over=$(awk -v r="$r" -v m="$MAX_RATIO" 'BEGIN { print (r > m) ? 1 : 0 }')
    if [ -n "${listed[$f]:-}" ]; then
      worse=$(awk -v r="$r" -v m="${listed[$f]}" 'BEGIN { print (r > m + 0.005) ? 1 : 0 }')
      if [ "$over" = 0 ]; then echo "CLEAN $f reads $r per pass — remove its row from $LEDGER"; fail=1
      elif [ "$worse" = 1 ]; then echo "WORSE $f reads $r per pass, ledger says ${listed[$f]}"; fail=1
      else rows+=("debt $f per-pass ratio=$r (ledger ${listed[$f]})"); fi
    elif [ "$over" = 1 ]; then
      echo "LOSS $f: v1 $b vs v0 $a instructions per pass (${pb} / ${pa} passes) = ${r}x (> $MAX_RATIO)"; fail=1
    else
      rows+=("ok $f time-bound per-pass v0=$a v1=$b (${pa} / ${pb} passes) ratio=$r")
    fi
    continue
  fi
  a=$(ir "$WORK/$n.v0"); b=$(ir "$WORK/$n.v1")
  if [ -z "$a" ] || [ -z "$b" ]; then echo "RUN-FAIL $f (v0=${a:-none} v1=${b:-none})"; fail=1; continue; fi
  r=$(awk -v a="$a" -v b="$b" 'BEGIN { printf "%.3f", b / a }')
  if [ "$a" -lt "$MIN_IR" ]; then rows+=("small $f v0=$a v1=$b ratio=$r"); continue; fi
  gated=$((gated + 1))
  over=$(awk -v r="$r" -v m="$MAX_RATIO" 'BEGIN { print (r > m) ? 1 : 0 }')
  if [ -n "${listed[$f]:-}" ]; then
    worse=$(awk -v r="$r" -v m="${listed[$f]}" 'BEGIN { print (r > m + 0.005) ? 1 : 0 }')
    if [ "$over" = 0 ]; then echo "CLEAN $f reads $r — remove its row from $LEDGER"; fail=1
    elif [ "$worse" = 1 ]; then echo "WORSE $f reads $r, ledger says ${listed[$f]}"; fail=1
    else rows+=("debt $f ratio=$r (ledger ${listed[$f]})"); fi
  elif [ "$over" = 1 ]; then
    echo "LOSS $f: v1 $b vs v0 $a instructions = ${r}x (> $MAX_RATIO)"; fail=1
  else
    rows+=("ok $f ratio=$r")
  fi
  if [ "$a" -ge "$TIME_IR" ]; then
    t0=9e9; t1=9e9
    for _ in $(seq "$RUNS"); do
      t=$(best_time "$WORK/$n.v0"); t0=$(awk -v x="$t" -v y="$t0" 'BEGIN { print (x < y) ? x : y }')
      t=$(best_time "$WORK/$n.v1"); t1=$(awk -v x="$t" -v y="$t1" 'BEGIN { print (x < y) ? x : y }')
    done
    tr=$(awk -v a="$t0" -v b="$t1" 'BEGIN { if (a > 0) printf "%.3f", b / a; else print "n/a" }')
    rows+=("time $f v0=${t0}s v1=${t1}s ratio=$tr")
    if awk -v r="$tr" 'BEGIN { exit !(r + 0 > 1.10) }'; then warns+=("WARNING wall time $f: v1 ${t1}s vs v0 ${t0}s = ${tr}x"); fi
  fi
done < <(programs)

for r in "${rows[@]}"; do echo "$r"; done
for w in "${warns[@]}"; do echo "$w"; done
if [ -n "${GITHUB_STEP_SUMMARY:-}" ] && [ "${#warns[@]}" -gt 0 ]; then
  printf '%s\n' "${warns[@]}" >> "$GITHUB_STEP_SUMMARY"
fi
if [ -z "${NATIVE_V1_PERF_ONLY_SHAPES:-}" ] && [ "$gated" -lt 5 ]; then echo "native-v1-perf: only $gated gated programs — the scan is blind"; exit 1; fi
if [ "$fail" != 0 ]; then echo "native-v1-perf: FAILED ($gated gated)"; exit 1; fi
echo "native-v1-perf: ok ($gated gated, ${#warns[@]} wall-time warning(s))"
