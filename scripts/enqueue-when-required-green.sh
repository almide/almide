#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
PR="${1:?pr number}"
WAIT="${2:-}"
REPO="${GH_REPO:-almide/almide}"
BASE="$(gh pr view "$PR" --repo "$REPO" --json baseRefName --jq .baseRefName)"

required="$(gh api "repos/$REPO/branches/$BASE/protection" --jq '.required_status_checks.contexts[]' | sort -u)"
[ -n "$required" ] || { echo "::error::no required checks found for $BASE — refusing to guess"; exit 2; }

verdict() {
  gh pr view "$PR" --repo "$REPO" --json statusCheckRollup --jq '.statusCheckRollup[]|"\(.name // .context)\t\(.conclusion // .status // "?")\t\(.startedAt // .createdAt // "")"' \
    | REQUIRED="$required" python3 -c '
import os, sys
want = set(l for l in os.environ["REQUIRED"].split("\n") if l)
latest = {}
for line in sys.stdin:
    name, state, started = (line.rstrip("\n").split("\t") + ["", ""])[:3]
    if name not in latest or started >= latest[name][1]:
        latest[name] = (state, started)
seen, bad, pend, bad_any = set(), [], 0, []
for name, (state, _) in sorted(latest.items()):
    if name not in want:
        if state.upper() in ("FAILURE", "TIMED_OUT"):
            bad_any.append(name)
        continue
    seen.add(name); s = state.upper()
    if s in ("SUCCESS", "SKIPPED", "NEUTRAL"):
        pass
    elif s in ("FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED"):
        bad.append(name)
    else:
        pend += 1
miss = sorted(want - seen)
print("pending=%d" % pend); print("failed=%s" % ", ".join(bad + ["%s (not required)" % n for n in bad_any])); print("missing=%s" % ", ".join(miss))'
}

enqueue() {
  local id out; id="$(gh pr view "$PR" --repo "$REPO" --json id --jq .id)"
  if out="$(gh api graphql -f query="mutation{enqueuePullRequest(input:{pullRequestId:\"$id\"}){clientMutationId}}" 2>&1)"; then
    echo "enqueued #$PR — required set green ($(echo "$required" | wc -l | tr -d ' ') contexts); the mutation sweep judges develop after landing"
  elif grep -qi "already in the queue" <<<"$out"; then
    echo "#$PR is already in the queue (an armed auto-merge entered it) — nothing to do"
  else
    echo "::error::enqueue of #$PR failed: $out"; return 1
  fi
}

while :; do
  v="$(verdict)"
  pend="$(echo "$v" | sed -n 's/^pending=//p')"
  failed="$(echo "$v" | sed -n 's/^failed=//p')"
  missing="$(echo "$v" | sed -n 's/^missing=//p')"
  if [ -n "$failed" ]; then echo "::error::#$PR has a FAILED check: $failed — not enqueuing"; exit 1; fi
  if [ "$pend" = "0" ] && [ -z "$missing" ]; then enqueue; exit 0; fi
  echo "#$PR: required pending=$pend missing=[$missing] ($(date -u +%H:%M:%SZ))"
  [ "$WAIT" = "--wait" ] || exit 3
  sleep 60
done
