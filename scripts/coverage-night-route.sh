#!/usr/bin/env bash

set -euo pipefail
export LC_ALL=C

RUN="${1:?run id}"
DRY=0
[ "${2:-}" = "--dry-run" ] && DRY=1
REPO="${GITHUB_REPOSITORY:-almide/almide}"
LABEL="coverage-ratchet"

# shellcheck source=scripts/lib/gh-job-log.sh
. "$(cd "$(dirname "$0")" && pwd)/lib/gh-job-log.sh"

run_meta="$(gh api "repos/$REPO/actions/runs/$RUN" --jq '[.head_branch, .head_sha[0:9], .event, .html_url] | @tsv')"
IFS=$'\t' read -r ref sha event run_url <<< "$run_meta"

jobs="$(gh api --paginate "repos/$REPO/actions/runs/$RUN/jobs?per_page=100" \
  --jq '.jobs[] | select(.name | endswith("(#566)")) | [.id, (.conclusion // "unfinished"), .name, .html_url] | @tsv')"
if [ -z "$jobs" ]; then
    echo "::error::coverage-night-route: run $RUN has no '(#566)' job — renamed or removed; the routing went blind"
    exit 1
fi

existing="$(gh issue list -R "$REPO" --label "$LABEL" --state open --json number --jq '.[0].number // empty')"

red=""
unjudged=0
while IFS=$'\t' read -r id concl name url; do
    case "$concl" in success) continue ;; skipped) unjudged=1; continue ;; esac
    red="$red$id"$'\t'"$concl"$'\t'"$name"$'\t'"$url"$'\n'
done <<< "$jobs"

if [ -z "$red" ]; then
    echo "coverage-night-route: every #566 job of run $RUN succeeded or was skipped — no red to route"
    if [ -n "$existing" ] && [ "$ref" = "develop" ] && [ "$unjudged" = "0" ]; then
        if [ "$DRY" = "1" ]; then
            echo "DRY RUN: would close #$existing"
        else
            gh issue close -R "$REPO" "$existing" --comment "Every nightly coverage gate passes again on \`develop\` ($sha): [run]($run_url)."
        fi
    fi
    exit 0
fi

body="$(mktemp)"
trap 'rm -f "$body"' EXIT
{
    echo "The nightly coverage gates went red on \`$ref\` ($sha, $event): [run]($run_url)."
    echo
    while IFS=$'\t' read -r id concl name url; do
        [ -n "$id" ] || continue
        echo "### [$name]($url): $concl"
        echo
        echo '```'
        log="$(gh_job_log "$REPO" "$id" | sed -E 's/^[0-9T:.Z-]+ //; s/\x1b\[[0-9;]*m//g' || true)"
        hits="$(printf '%s\n' "$log" | grep -E 'COVERAGE RATCHET FAIL|SAFETY COVERAGE FAIL|TOTAL line coverage|^coverage: |^::error::|##\[error\]|mutant|SURVIV' | head -25 || true)"
        if [ -n "$hits" ]; then printf '%s\n' "$hits"; else printf '%s\n' "$log" | tail -15; fi
        echo '```'
        echo
    done <<< "$red"
    echo "The per-file table is in each job's log under \"per-file coverage\". Restore the coverage with tests or a workload; lower a floor only for deleted code, per file, in its own commit (proofs/COVERAGE.md)."
} > "$body"

title="Nightly coverage gate red on $ref"
if [ "$DRY" = "1" ]; then
    if [ -n "$existing" ]; then echo "DRY RUN: would comment on #$existing (label $LABEL)"
    else echo "DRY RUN: would create \"$title\" with label $LABEL"; fi
    echo "----- body -----"
    cat "$body"
    exit 0
fi

if [ -n "$existing" ]; then
    gh issue comment -R "$REPO" "$existing" --body-file "$body"
else
    gh label create -R "$REPO" "$LABEL" --color B60205 --description "A nightly #566 coverage gate is red (line ratchet, per-condition ratchet, MC/DC mutants)" 2>/dev/null || true
    gh issue create -R "$REPO" --title "$title" --body-file "$body" --label "$LABEL"
fi
