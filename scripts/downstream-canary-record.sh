#!/usr/bin/env bash
set -euo pipefail

run=${1:?usage: downstream-canary-record.sh <run-id> [--baseline-tag vX.Y.Z] [--unclean]}
shift
tag_args=() unclean=""
while [ $# -gt 0 ]; do
  case $1 in
    --baseline-tag) tag_args=(--baseline-tag "$2"); shift 2 ;;
    --unclean) unclean=yes; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
repo=${GH_REPO:-almide/almide}
root=$(cd "$(dirname "$0")/.." && pwd)

read -r name status conclusion < <(gh run view "$run" -R "$repo" --json workflowName,status,conclusion \
  -q '[(.workflowName|gsub(" ";"_")), .status, .conclusion] | join(" ")')
[ "$name" = Downstream_Canary ] || { echo "run $run is '$name', not a Downstream Canary run" >&2; exit 1; }
[ "$status" = completed ] || { echo "run $run is still $status" >&2; exit 1; }
if [ "$conclusion" != success ] && [ -z "$unclean" ]; then
  echo "run $run concluded '$conclusion' — record only after a clean canary (or pass --unclean to seed from its baseline side)" >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
gh run download "$run" -R "$repo" -p 'canary-*' -D "$tmp/dl" >/dev/null
mkdir -p "$tmp/results"
for d in "$tmp"/dl/canary-*/*; do cp -R "$d" "$tmp/results/"; done
python3 "$root/scripts/downstream-canary.py" record "$tmp/results" "${tag_args[@]}"
