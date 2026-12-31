#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LEDGER_DIR="$ROOT/research/benchmark/fuzz-green"
LEDGER="$LEDGER_DIR/README.md"

# shellcheck source=scripts/lib/fuzz-night-line.sh
. "$ROOT/scripts/lib/fuzz-night-line.sh"
# shellcheck source=scripts/lib/gh-job-log.sh
. "$ROOT/scripts/lib/gh-job-log.sh"

REPO="almide/almide"
VERDICT_JOB="Night verdict"
LEGACY_JOB="Generative differential fuzz"

runs=$(gh api "repos/$REPO/actions/workflows/fuzz-nightly.yml/runs?per_page=60&status=completed" \
  --jq '.workflow_runs[] | [.id, (.conclusion // .status // "unknown"), .created_at] | @tsv')

json="["
sep=""
while IFS=$'\t' read -r id run_conc created; do
  [ -n "$id" ] || continue
  day="${created%%T*}"
  jobs=$(gh api "repos/$REPO/actions/runs/$id/jobs?per_page=100" \
    --jq '[.jobs[] | {id, name, conclusion}]' 2>/dev/null || echo '[]')
  vjob=$(jq -r "[.[] | select(.name == \"$VERDICT_JOB\")][0] // empty | \"\(.id)\t\(.conclusion // \"unknown\")\"" <<<"$jobs")
  if [ -n "$vjob" ]; then
    IFS=$'\t' read -r vid vconc <<<"$vjob"
    log=$(gh_job_log "$REPO" "$vid" || true)
    line=$(fuzz_night_line <(printf '%s\n' "$log"))
    [ "${FUZZ_NIGHT_RECOVER:-1}" = "0" ] || line=$(fuzz_night_recover "$REPO" "$jobs" "$line" "$day run $id")
    IFS=$'\t' read -r _full green _coverage _text <<<"$(fuzz_night_score "$vconc" "$line")"
    if [ "$green" -eq 1 ]; then v="success"
    elif [ "$vconc" != "success" ]; then v="$vconc"
    elif [ -z "$line" ]; then v="no-record"
    else v="partial"; fi
  else
    v=$(jq -r "[.[] | select(.name == \"$LEGACY_JOB\") | (.conclusion // \"unknown\")][0] // empty" <<<"$jobs")
    [ -n "$v" ] || v="$run_conc"
  fi
  json="$json$sep{\"c\": \"$v\", \"d\": \"$day\"}"
  sep=","
done <<< "$runs"
json="$json]"

read -r STREAK FIRST_GREEN LAST_DAY <<EOF
$(python3 - "$json" <<'PYEOF'
import json
import sys
from collections import OrderedDict

runs = json.loads(sys.argv[1])
by_day = OrderedDict()
for r in runs:  # newest first
    by_day.setdefault(r["d"], []).append(r["c"])

streak = 0
first_green = "-"
last_day = next(iter(by_day), "-")
for day, cs in by_day.items():  # newest -> oldest
    if all(c == "success" for c in cs):
        streak += 1
        first_green = day
    else:
        break
print(streak, first_green, last_day)
PYEOF
)
EOF

echo "fuzz true-green streak: ${STREAK} consecutive clean day(s) (latest run day: ${LAST_DAY}; streak start: ${FIRST_GREEN}; milestone: 90)"

last_recorded=""
if [ -f "$LEDGER" ]; then
    last_recorded=$(grep -E '^\| [0-9]{4}-' "$LEDGER" | tail -1 | awk -F'|' '{gsub(/ /,"",$3); print $3}')
fi
if [ "${1:-}" = "--update" ] && [ "$last_recorded" = "$STREAK" ]; then
    echo "ledger unchanged: the last recorded streak is already ${STREAK}"
elif [ "${1:-}" = "--update" ]; then
    mkdir -p "$LEDGER_DIR"
    TODAY=$(date -u +%Y-%m-%d)
    {
        echo "# Fuzz true-green streak (aviation-quality Stage 4)"
        echo
        echo "The metric a mission-critical auditor reads: not \"how fast do they fix"
        echo "it\" but \"how long has it stayed unbroken\". A calendar day is CLEAN only"
        echo "when its completed runs meet the scorer's clean rule. Sharded runs use the"
        echo "\`Night verdict\` job, with at least 75% of planned fuzz-minutes delivered and"
        echo "no findings (including recovered shard findings), not the workflow conclusion"
        echo "alone. A failing/partial day breaks the clean streak; a day without a run"
        echo "neither grows nor resets it. See \`scripts/fuzz-green-streak.sh\` and the shared"
        echo "\`scripts/lib/fuzz-night-line.sh\` scorer for legacy and missing-verdict cases."
        echo "First milestone: **90 consecutive clean days**."
        echo
        echo "Meter: \`scripts/fuzz-green-streak.sh\`. The nightly ledger-counts run calls it with"
        echo "\`--update\`, which appends a dated row whenever the streak differs from the last"
        echo "row, and the refresh it opens carries the row with the restamped counts."
        echo
        echo "| measured (UTC) | streak (days) | streak start | latest run day |"
        echo "|---|---|---|---|"
        if [ -f "$LEDGER" ]; then
            grep -E '^\| [0-9]{4}-' "$LEDGER" || true
        fi
        echo "| ${TODAY} | ${STREAK} | ${FIRST_GREEN} | ${LAST_DAY} |"
    } > "$LEDGER.tmp"
    mv "$LEDGER.tmp" "$LEDGER"
    echo "ledger updated: $LEDGER"
fi
