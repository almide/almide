#!/usr/bin/env bash

set -euo pipefail

# shellcheck source=scripts/lib/fuzz-night-line.sh
. "$(cd "$(dirname "$0")" && pwd)/lib/fuzz-night-line.sh"
# shellcheck source=scripts/lib/gh-job-log.sh
. "$(cd "$(dirname "$0")" && pwd)/lib/gh-job-log.sh"

REPO="${FUZZ_REPO:-almide/almide}"
N="${1:-20}"

VERDICT_JOB="Night verdict"
LEGACY_JOB="Generative differential fuzz"
LEGACY_STEP="Run fuzz campaign"

runs=$(gh api "repos/$REPO/actions/workflows/fuzz-nightly.yml/runs?event=schedule&per_page=$N" \
  --jq '.workflow_runs[] | [.id, (.conclusion // .status), .created_at] | @tsv')

full_streak=0
green_streak=0
full_done=0
green_done=0

printf '%-12s %-13s %-11s %-13s %s\n' "date" "run" "conclusion" "coverage" "verdict"

while IFS=$'\t' read -r id conclusion created; do
  date="${created%%T*}"

  if [ "$conclusion" = "in_progress" ] || [ "$conclusion" = "queued" ]; then
    printf '%-12s %-13s %-11s %-13s %s\n' "$date" "$id" "$conclusion" "-" "IN PROGRESS (not scored)"
    continue
  fi

  jobs=$(gh api "repos/$REPO/actions/runs/$id/jobs?per_page=100")
  vjob=$(jq -r "[.jobs[] | select(.name == \"$VERDICT_JOB\") | .conclusion][0] // \"absent\"" <<<"$jobs")

  if [ "$vjob" = "absent" ]; then
    step=$(jq -r "[.jobs[] | select(.name == \"$LEGACY_JOB\") | .steps[] \
      | select(.name == \"$LEGACY_STEP\") | .conclusion][0] // \"absent\"" <<<"$jobs")
    if [ "$conclusion" = "success" ]; then verdict="GREEN"; full=1; green=1
    elif [ "$step" = "success" ]; then verdict="FINDINGS (full budget, red on findings)"; full=1; green=0
    else verdict="TRUNCATED (campaign step: $step)"; full=0; green=0; fi
    coverage="1/1"
  else
    vid=$(jq -r "[.jobs[] | select(.name == \"$VERDICT_JOB\") | .id][0]" <<<"$jobs")
    log=$(gh_job_log "$REPO" "$vid" || true)
    line=$(fuzz_night_line <(printf '%s\n' "$log"))
    [ "${FUZZ_NIGHT_RECOVER:-1}" = "0" ] || line=$(fuzz_night_recover "$REPO" "$jobs" "$line" "$date run $id")
    IFS=$'\t' read -r full green coverage verdict <<<"$(fuzz_night_score "$vjob" "$line")"
  fi

  if [ "$green" -eq 1 ]; then
    if [ "$green_done" -eq 0 ]; then green_streak=$((green_streak + 1)); fi
  else
    green_done=1
  fi
  if [ "$full" -eq 1 ]; then
    if [ "$full_done" -eq 0 ]; then full_streak=$((full_streak + 1)); fi
  else
    full_done=1
  fi

  printf '%-12s %-13s %-11s %-13s %s\n' "$date" "$id" "$conclusion" "${coverage:-?}" "$verdict"
done <<<"$runs"

echo
echo "verdict streak:     $full_streak/14  (#924 closes at 14: nights at >= ${FUZZ_NIGHT_BUDGET_PCT}% of planned fuzz-minutes)"
echo "green streak:       $green_streak/2   (#796 needs 2 consecutive)"
