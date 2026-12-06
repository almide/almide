#!/usr/bin/env bash

set -euo pipefail
export LC_ALL=C

# shellcheck source=scripts/lib/fuzz-night-line.sh
. "$(cd "$(dirname "$0")" && pwd)/lib/fuzz-night-line.sh"

DIR="${1:?usage: fuzz-night-verdict.sh <shard-dir> <minutes-per-shard> <shards-planned> <findings> [<slow>] [<leak>]}"
MINUTES="${2:?minutes-per-shard}"
PLANNED="${3:?shards-planned}"
FINDINGS="${4:?findings}"
SLOW="${5:-0}"
LEAK="${6:-0}"
CORRECTNESS=$((FINDINGS - SLOW - LEAK))
MINUTES_PLANNED=$((MINUTES * PLANNED))

emit_outputs() {
  [ -n "${GITHUB_OUTPUT:-}" ] || return 0
  {
    echo "reporting=$1"
    echo "missing=$2"
    echo "shards_planned=$PLANNED"
    echo "minutes_planned=$MINUTES_PLANNED"
    echo "minutes_delivered=$3"
    echo "delivered_pct=$4"
    echo "budget=$5"
    echo "recovered=${6:-none}"
    echo "findings_recovered=${7:-0}"
  } >> "$GITHUB_OUTPUT"
}

JOBS_JSON=""
if [ -z "${FUZZ_SHARD_LOG_DIR:-}" ] && [ -n "${GITHUB_REPOSITORY:-}" ] && [ -n "${GITHUB_RUN_ID:-}" ] \
  && command -v gh >/dev/null 2>&1; then
  JOBS_ERR=$(mktemp)
  JOBS_JSON=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?per_page=100" 2>"$JOBS_ERR") || {
    echo "could not list this run's jobs: $(tr '\n' ' ' <"$JOBS_ERR" | cut -c1-300)" >&2
    JOBS_JSON=""
  }
  rm -f "$JOBS_ERR"
fi
shard_job_log() {
  fuzz_shard_log "${GITHUB_REPOSITORY:-}" "$JOBS_JSON" "$1"
}

mapfile -t OUTS < <(find "$DIR" -name fuzz-output.txt -type f 2>/dev/null | sort)
REPORTING=${#OUTS[@]}

shard_of() {
  local out="$1" d n seed
  d=$(basename "$(dirname "$out")")
  n="${d##*-}"
  if [[ "$n" =~ ^[0-9]+$ ]]; then echo "$n"; return; fi
  n=$(grep -m1 -oE '^fuzz-shard: [0-9]+' "$out" 2>/dev/null | grep -oE '[0-9]+$' || true)
  if [ -n "$n" ]; then echo "$n"; return; fi
  seed=$(grep -oE "seed += +[0-9]+" "$out" 2>/dev/null | tr -s ' ' | cut -d' ' -f3 | head -1 || true)
  if [ -n "$seed" ] && [ -n "${GITHUB_RUN_ID:-}" ]; then
    n=$(awk -v s="$seed" -v r="$GITHUB_RUN_ID" 'BEGIN{d = s - r * 16; if (d >= 1 && d <= 15) printf "%d", d}')
    if [ -n "$n" ] && [ "$n" -le "$PLANNED" ]; then echo "$n"; return; fi
  fi
  echo "?"
}

SEEN=" "
UNNUMBERED=0
declare -A SHARD_OF=()
for out in "${OUTS[@]}"; do
  n=$(shard_of "$out")
  SHARD_OF["$out"]="$n"
  if [ "$n" != "?" ]; then SEEN="$SEEN$n "; else UNNUMBERED=1; fi
done
MISSING=""
if [ "$UNNUMBERED" -eq 1 ]; then
  MISSING="unknown"
else
  for ((i = 1; i <= PLANNED; i++)); do
    case "$SEEN" in *" $i "*) ;; *) MISSING="${MISSING:+$MISSING,}$i" ;; esac
  done
  [ -n "$MISSING" ] || MISSING="none"
fi

if [ "$REPORTING" -eq 0 ]; then
  LINE="fuzz-night: shards=0/$PLANNED reporting=0 recovered=none missing=$MISSING minutes_planned=$MINUTES_PLANNED minutes_delivered=0 delivered_pct=0 budget=partial generated=0 findings=$FINDINGS findings_recovered=0 correctness=$CORRECTNESS slow=$SLOW leak=$LEAK"
  echo "$LINE" >&2
  emit_outputs 0 "$MISSING" 0 0 partial none 0
  echo "## Nightly fuzz verdict — findings=$FINDINGS of 0/$PLANNED shards"
  echo ""
  echo '```'; echo "$LINE"; echo '```'
  echo ""
  echo "No shard reported: every runner was reclaimed before its campaign could"
  echo "upload. A night with zero evidence cannot be green — that would be the"
  echo "vacuous pass (#976 class) — so this is an INFRA failure, distinct from"
  echo "a finding."
  exit 1
fi

COMPLETED=0
GENERATED=0
ELAPSED=0
SEEDS=""
ROWS=""
for out in "${OUTS[@]}"; do
  n="${SHARD_OF[$out]}"
  seed=$(grep -oE "seed += +[0-9]+" "$out" | tr -s ' ' | cut -d' ' -f3 | head -1 || true)
  if grep -q "^=== campaign summary ===" "$out"; then
    COMPLETED=$((COMPLETED + 1))
    g=$(awk '/^  generated /{print $3; exit}' "$out")
    e=$(awk '/^  elapsed /{gsub(/s$/,"",$3); print $3; exit}' "$out")
    GENERATED=$((GENERATED + ${g:-0}))
    ELAPSED=$(awk -v a="$ELAPSED" -v b="${e:-0}" 'BEGIN{printf "%.1f", a+b}')
    ROWS="${ROWS}| $n | ${seed:-?} | complete | ${g:-?} | ${e:-?}s |"$'\n'
  else
    last=$(grep -E "^ *\[ *[0-9]+s\]" "$out" | tail -1 || true)
    g=$(echo "$last" | grep -oE 'generated=[0-9]+' | cut -d= -f2 || true)
    e=$(echo "$last" | grep -oE '\[ *[0-9]+s\]' | grep -oE '[0-9]+' || true)
    GENERATED=$((GENERATED + ${g:-0}))
    ELAPSED=$(awk -v a="$ELAPSED" -v b="${e:-0}" 'BEGIN{printf "%.1f", a+b}')
    ROWS="${ROWS}| $n | ${seed:-?} | truncated | ${g:-?} | ${e:-?}s |"$'\n'
  fi
  SEEDS="${SEEDS}${seed:-?} "
done

RECOVERED=""
RECOVERED_FINDINGS=0
RECOVERED_SECONDS=0
UNREADABLE=""
if [ "$MISSING" != "none" ] && [ "$MISSING" != "unknown" ]; then
  for n in ${MISSING//,/ }; do
    log=$(shard_job_log "$n" || true)
    read -r secs gen finds <<<"$(printf '%s\n' "$log" | fuzz_last_progress)" || true
    if [ -z "${secs:-}" ]; then
      UNREADABLE="${UNREADABLE:+$UNREADABLE,}$n"
      echo "could not read shard $n's log — its minutes and findings stay UNKNOWN, not zero" >&2
      continue
    fi
    seed=$(printf '%s\n' "$log" | grep -oE "seed += +[0-9]+" | tr -s ' ' | cut -d' ' -f3 | head -1 || true)
    RECOVERED="${RECOVERED:+$RECOVERED,}$n@${secs}s"
    RECOVERED_SECONDS=$((RECOVERED_SECONDS + secs))
    RECOVERED_FINDINGS=$((RECOVERED_FINDINGS + finds))
    GENERATED=$((GENERATED + gen))
    ELAPSED=$(awk -v a="$ELAPSED" -v b="$secs" 'BEGIN{printf "%.1f", a+b}')
    ROWS="${ROWS}| $n | ${seed:-?} | recovered | ${gen} | ${secs}s |"$'\n'
    SEEDS="${SEEDS}${seed:-?} "
  done
fi
[ -n "$RECOVERED" ] || RECOVERED="none"
case "$MISSING" in
  unknown) ;;
  *) MISSING="${UNREADABLE:-none}" ;;
esac
FINDINGS_TOTAL=$((FINDINGS + RECOVERED_FINDINGS))

DELIVERED=$(awk -v e="$ELAPSED" 'BEGIN{printf "%.1f", e/60}')
THROUGHPUT=$(awk -v g="$GENERATED" -v e="$ELAPSED" 'BEGIN{printf "%.1f", (e>0)? g*60/e : 0}')
PCT=$(awk -v p="$MINUTES_PLANNED" -v d="$DELIVERED" 'BEGIN{printf "%d", (p>0)? (100*d)/p : 0}')
if [ "$PCT" -ge "$FUZZ_NIGHT_BUDGET_PCT" ]; then BUDGET=full; else BUDGET=partial; fi
LINE="fuzz-night: shards=$COMPLETED/$PLANNED reporting=$REPORTING recovered=$RECOVERED missing=$MISSING minutes_planned=$MINUTES_PLANNED minutes_delivered=$DELIVERED delivered_pct=$PCT budget=$BUDGET generated=$GENERATED throughput=${THROUGHPUT}prog/min findings=$FINDINGS_TOTAL findings_recovered=$RECOVERED_FINDINGS correctness=$CORRECTNESS slow=$SLOW leak=$LEAK"

echo "$LINE" >&2
emit_outputs "$REPORTING" "$MISSING" "$DELIVERED" "$PCT" "$BUDGET" "$RECOVERED" "$RECOVERED_FINDINGS"

RECOVERED_N=0
case "$RECOVERED" in none) ;; *) RECOVERED_N=$(printf '%s' "$RECOVERED" | tr ',' '\n' | grep -c .) ;; esac
if [ "$RECOVERED_N" -gt 0 ]; then
  echo "## Nightly fuzz verdict — findings=$FINDINGS_TOTAL of $REPORTING/$PLANNED shards (+$RECOVERED_N recovered from job logs)"
else
  echo "## Nightly fuzz verdict — findings=$FINDINGS_TOTAL of $REPORTING/$PLANNED shards"
fi
echo ""
echo '```'
echo "$LINE"
echo '```'
echo ""
if [ "$RECOVERED_N" -gt 0 ]; then
  echo "**$RECOVERED_N** shard(s) uploaded nothing and were RECOVERED FROM THEIR JOB LOGS"
  echo "(${RECOVERED//,/, }): a reclaimed runner uploads nothing, but its log is not an"
  echo "upload — it outlives the job and still carries the campaign's last progress"
  echo "line. Their seconds, programs and findings are in the numbers above."
  echo ""
  echo "Each recovered count is **only up to the second it is tagged with**, never for"
  echo "that shard's whole budget: the shard fuzzed no further, so nothing after that"
  echo "second was examined at all."
  if [ "$RECOVERED_FINDINGS" -gt 0 ]; then
    echo ""
    echo "**$RECOVERED_FINDINGS finding(s) came back with them** (\`findings_recovered\`), and the"
    echo "fuzzer's progress counter does not say which class they are — so they are"
    echo "unclassified until someone reads those logs, and this night is NOT green."
    echo "The repro is the derived seed: \`xtarget-fuzz replay --seed <run_id * 16 + shard>\`."
  else
    echo "No finding had been recorded in any of those logs by the second it stops at;"
    echo "what happened afterwards was not run, so it is not a claim about it."
  fi
  echo ""
  echo "::notice::$RECOVERED_N of $PLANNED fuzz shard(s) uploaded nothing and were recovered from their job logs ($RECOVERED); findings_recovered=$RECOVERED_FINDINGS, counted only to the second named" >&2
fi
MISSING_N=0
case "$MISSING" in
  none) ;;
  unknown) MISSING_N=$((PLANNED - REPORTING)) ;;
  *) MISSING_N=$(printf '%s' "$MISSING" | tr ',' '\n' | grep -c .) ;;
esac
if [ "$MISSING_N" -gt 0 ]; then
  echo "**$FINDINGS_TOTAL** finding(s) collected from **$REPORTING of $PLANNED** shards plus"
  case "$MISSING" in
    unknown)
      WHICH=""
      echo "**$RECOVERED_N** recovered log(s) — **$MISSING_N** shard(s) returned nothing, and this"
      echo "shard layout carries no shard numbers, so no job log could be looked up for"
      echo "them. Their findings, if any, are NOT in this count and their minutes are"
      echo "UNKNOWN, not zero."
      ;;
    *)
      WHICH=" (shards ${MISSING//,/, })"
      echo "**$RECOVERED_N** recovered log(s) — **$MISSING_N** shard(s)${WHICH} returned nothing AND"
      echo "their job log could not be read either, so their findings, if any, are NOT in"
      echo "this count and their minutes are UNKNOWN, not zero. Those logs, if they come"
      echo "back, still hold every \`** FINDING\` line, and the seed is derived"
      echo "(\`run_id * 16 + shard\`), so the missing evidence is replayable from the run alone."
      ;;
  esac
  echo ""
  echo "::warning::$MISSING_N of $PLANNED fuzz shard(s) yielded nothing at all${WHICH} — neither an artifact nor a readable job log; findings=$FINDINGS_TOTAL does not include them" >&2
fi
echo "Delivered **$DELIVERED** of **$MINUTES_PLANNED** planned fuzz-minutes (**$PCT%**, budget=$BUDGET"
echo "at the ${FUZZ_NIGHT_BUDGET_PCT}% line #924 counts a streak night by)."
echo ""
if [ "$COMPLETED" -lt "$PLANNED" ]; then
  echo "**$((PLANNED - COMPLETED))** of **$PLANNED** shard(s) did not finish their budget"
  echo "(runner reclaimed). The night still has a verdict — coverage is reduced,"
  echo "not absent. This is reported, never fatal: only findings fail the night."
  echo ""
fi
if [ "$SLOW" -gt 0 ] && [ "$CORRECTNESS" -eq 0 ]; then
  echo "**$SLOW** perf-class Slow finding(s) (#1235: over budget but completed"
  echo "byte-identical at 10x) — tracked under the perf label, night stays green."
  echo ""
fi
if [ "$LEAK" -gt 0 ] && [ "$CORRECTNESS" -eq 0 ]; then
  echo "**$LEAK** LeakAtExit finding(s) (wasm heap blocks live at exit — native"
  echo "drops them) — tracked under the fuzz-leak label, night stays green."
  echo ""
fi
echo "| shard | seed | budget | programs | elapsed |"
echo "|------:|------|--------|---------:|--------:|"
printf '%s' "$ROWS"
echo ""
echo "Replay any finding with \`xtarget-fuzz replay --seed S --index I\` (seeds above)."
