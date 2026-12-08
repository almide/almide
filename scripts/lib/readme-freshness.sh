#!/usr/bin/env bash

# shellcheck source=readme-targets.sh
. scripts/lib/readme-targets.sh

README_FRESHNESS_MAX_DAYS="${MAX_DAYS:-90}"

README_MEASURED_SECTIONS=(
  '## LLM writability'
)

readme_to_epoch() {
  date -u -d "$1" +%s 2>/dev/null || date -u -j -f '%Y-%m-%d' "$1" +%s
}

readme_section_date() {
  awk -v h="$1" -v lvl="$2" '
    $0 == h { on = 1; next }
    on && /^#+ / { n = match($0, /^#+/); if (RLENGTH <= lvl) exit }
    on && match($0, /20[0-9][0-9]-[0-9][0-9]-[0-9][0-9]/) { print substr($0, RSTART, RLENGTH); exit }
  ' "$README_MEASURED_PAGE"
}

readme_days_since() {
  local now
  now=$(readme_to_epoch "$(date -u +%Y-%m-%d)")
  echo $(( (now - $(readme_to_epoch "$1")) / 86400 ))
}

readme_msr_report() {
  local fail=0 n=0 hit lineno text d age
  while IFS= read -r hit; do
    n=$((n + 1))
    lineno=${hit%%:*}
    text=${hit#*:}
    d=$(printf '%s' "$text" | grep -oE '20[0-9][0-9]-[0-9][0-9]-[0-9][0-9]' | head -1 || true)
    if [ -z "$d" ]; then
      echo "::error::$README_MEASURED_PAGE:$lineno: this line cites an almide-dojo run but carries no YYYY-MM-DD — the run and the date it was measured belong on the same line, or the scorecard's age gets read off some other measurement's date"
      fail=1
      continue
    fi
    age=$(readme_days_since "$d")
    if [ "$age" -gt "$README_FRESHNESS_MAX_DAYS" ]; then
      echo "::error::$README_MEASURED_PAGE:$lineno: the MSR scorecard cites a run measured $d — $age days ago, above the $README_FRESHNESS_MAX_DAYS-day line. Re-measure (almide-dojo owns it, #1617: 'make msr' or its Cross-language MSR Run workflow, neither of which needs an Anthropic key) and replace the table, the date and the sha together; do not edit the date alone."
      fail=1
    else
      echo "readme-numbers: MSR scorecard ($README_MEASURED_PAGE:$lineno) measured $d, $age days ago, line $README_FRESHNESS_MAX_DAYS"
    fi
  done < <(grep -nE 'almide-dojo@[0-9a-f]{7,40}' "$README_MEASURED_PAGE" || true)
  if [ "$n" -eq 0 ]; then
    echo "::error::$README_MEASURED_PAGE: no line cites an almide-dojo@<sha> run — the LLM-writability scorecard must name the committed run it came from (#1617, #2146 item 4), so a reader can recompute it from that repo's runs/ instead of believing it"
    fail=1
  fi
  return "$fail"
}

readme_freshness_report() {
  local fail=0 heading level d age
  for heading in "${README_MEASURED_SECTIONS[@]}"; do
    level=$(printf '%s' "$heading" | sed -E 's/^(#+).*/\1/' | wc -c | tr -d ' ')
    level=$((level - 1))
    d=$(readme_section_date "$heading" "$level")
    if [ -z "$d" ]; then
      echo "::error::$README_MEASURED_PAGE: section '$heading' carries no YYYY-MM-DD measurement date (check-readme-numbers.sh should have refused this)"
      fail=1
      continue
    fi
    age=$(readme_days_since "$d")
    if [ "$age" -gt "$README_FRESHNESS_MAX_DAYS" ]; then
      echo "::error::$README_MEASURED_PAGE: '$heading' was measured on $d — $age days ago, above the $README_FRESHNESS_MAX_DAYS-day line. Re-run the measurement (almide-dojo owns it: #1617) and replace the table and its date; do not edit the date alone."
      fail=1
    else
      echo "readme-freshness: '$heading' measured $d ($age days ago, line $README_FRESHNESS_MAX_DAYS)"
    fi
  done
  return "$fail"
}
