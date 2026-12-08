#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

ALMIDE="${ALMIDE_BIN:-target/release/almide}"
LEDGER="proofs/native-v1-perf-ledger.txt"
MAX_RATIO="${NATIVE_V1_PERF_MAX_RATIO:-1.03}"
MIN_IR="${NATIVE_V1_PERF_MIN_IR:-1000000}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
command -v valgrind >/dev/null || { echo "native-v1-perf-small: valgrind is not installed"; exit 2; }
command -v callgrind_annotate >/dev/null || { echo "native-v1-perf-small: callgrind_annotate is not installed"; exit 2; }
[ -x "$ALMIDE" ] || { echo "native-v1-perf-small: no compiler at $ALMIDE"; exit 2; }

ir() {
  timeout 900 valgrind --tool=cachegrind --fair-sched=yes --cache-sim=no --cachegrind-out-file=/dev/null "$1" </dev/null 2>&1 >/dev/null \
    | awk '/I *refs:/ { gsub(",", "", $NF); print $NF }'
}
source scripts/lib/native-v1-perf-in-main.sh
ratio() { awk -v a="$1" -v b="$2" 'BEGIN { if (a > 0) printf "%.3f", b / a; else print "inf" }'; }

printf 'fn main() -> Unit = ()\n' > "$WORK/empty.almd"
if ! log=$(ALMIDE_VERIFIED_DEBUG=1 "$ALMIDE" build "$WORK/empty.almd" -o "$WORK/empty.v1" 2>&1) \
  || ! grep -q "native: v1 trust-spine render" <<<"$log"; then
  echo "native-v1-perf-small: the empty program did not render certified"; exit 2
fi
ALMIDE_NO_VERIFIED_OK=1 "$ALMIDE" build "$WORK/empty.almd" --no-verified -o "$WORK/empty.v0" >/dev/null 2>&1 \
  || { echo "native-v1-perf-small: the empty program did not build on v0"; exit 2; }
g0=$(in_main "$WORK/empty.v0"); g1=$(in_main "$WORK/empty.v1")
if [ -z "$g0" ] || [ -z "$g1" ] || [ "$g0" -le 0 ] || [ "$g1" -le 0 ]; then
  echo "native-v1-perf-small: the entry toggle collected nothing on the empty program (v0=${g0:-none} v1=${g1:-none})"; exit 2
fi
echo "glue v0=$g0 v1=$g1"

declare -A listed
while IFS=$'\t' read -r prog r _found _plan; do
  case "$prog" in ''|'#'*) continue ;; esac
  listed["$prog"]="$r"
done < "$LEDGER"

declare -A time_bound
while IFS=$'\t' read -r prog sc _reads _why; do
  case "$prog" in ''|'#'*) continue ;; esac
  time_bound["$prog"]="$sc"
done < proofs/native-v1-perf-time-bound.txt

fail=0; gated=0; rows=()
while read -r f; do
  n="$(echo "$f" | tr '/.' '__')"
  if ! log=$(ALMIDE_VERIFIED_DEBUG=1 timeout 600 "$ALMIDE" build "$f" -o "$WORK/$n.v1" 2>&1); then
    echo "BUILD-FAIL v1 $f"; fail=1; continue
  fi
  grep -q "native: v1 trust-spine render" <<<"$log" || { rows+=("UNCERTIFIED $f"); continue; }
  if ! ALMIDE_NO_VERIFIED_OK=1 timeout 600 "$ALMIDE" build "$f" --no-verified -o "$WORK/$n.v0" >/dev/null 2>&1; then
    rows+=("v1-only $f"); continue
  fi
  a=$(ir "$WORK/$n.v0")
  [ -n "$a" ] || { echo "RUN-FAIL $f (v0)"; fail=1; continue; }
  [ "$a" -ge "$MIN_IR" ] && continue
  [ -n "${time_bound[$f]:-}" ] && continue
  m0=$(in_main "$WORK/$n.v0"); m1=$(in_main "$WORK/$n.v1")
  if ! [[ "$m0" =~ ^[0-9]+$ ]] || ! [[ "$m1" =~ ^[0-9]+$ ]]; then
    echo "MEASURE-FAIL $f (v0=${m0:-none} v1=${m1:-none}): \`main\` was never entered"; fail=1; continue
  fi
  w0=$((m0 - g0)); w1=$((m1 - g1))
  [ "$w0" -ge 1 ] || w0=1
  [ "$w1" -ge 1 ] || w1=1
  gated=$((gated + 1))
  r=$(ratio "$w0" "$w1")
  over=$(awk -v r="$r" -v m="$MAX_RATIO" 'BEGIN { print (r > m) ? 1 : 0 }')
  if [ -n "${listed[$f]:-}" ]; then
    worse=$(awk -v r="$r" -v m="${listed[$f]}" 'BEGIN { print (r > m + 0.005) ? 1 : 0 }')
    if [ "$over" = 0 ]; then echo "CLEAN $f reads $r — remove its row from $LEDGER"; fail=1
    elif [ "$worse" = 1 ]; then echo "WORSE $f reads $r, ledger says ${listed[$f]}"; fail=1
    else rows+=("debt $f work ratio=$r (ledger ${listed[$f]})"); fi
  elif [ "$over" = 1 ]; then
    echo "LOSS $f: v1 $w1 vs v0 $w0 program instructions = ${r}x (> $MAX_RATIO)"; fail=1
  else
    rows+=("ok $f work v0=$w0 v1=$w1 ratio=$r")
  fi
done < <(source scripts/lib/native-v1-perf-corpus.sh; native_v1_perf_programs)

for r in "${rows[@]}"; do echo "$r"; done
if [ "$gated" -lt 20 ]; then echo "native-v1-perf-small: only $gated gated programs — the scan is blind"; exit 1; fi
if [ "$fail" != 0 ]; then echo "native-v1-perf-small: FAILED ($gated gated)"; exit 1; fi
echo "native-v1-perf-small: ok ($gated gated)"
