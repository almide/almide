latest_built_develop() {
  local job="$1" step="$2" limit="${3:-20}" id ran
  for id in $(gh run list --workflow ci.yml --branch develop --status success --limit "$limit" --json databaseId --jq '.[].databaseId'); do
    # shellcheck disable=SC2086
    ran=$(gh run view ${VIEW_ESC:-} "$id" --json jobs --jq \
      "[.jobs[] | select(.name | test(\"$job\")) | .steps[] | select((.name | test(\"$step\")) and .conclusion == \"success\")] | length" 2>/dev/null)
    if [ "${ran:-0}" -gt 0 ]; then
      echo "$id"
      return 0
    fi
    echo "skipping run $id: no '$job' job ran '$step' (a docs-only run skips them)" >&2
  done
  echo "::error::none of the last $limit green develop ci.yml runs ran '$step' in a '$job' job" >&2
  return 1
}
