#!/usr/bin/env bash

set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

CHECK=0
if [ "${1:-}" = "--check" ]; then
  CHECK=1
  shift
fi

RUN_ID="${1:-}"
if [ -z "$RUN_ID" ]; then
  # shellcheck source=lib/latest-built-develop-run.sh
  . "$(dirname "$0")/lib/latest-built-develop-run.sh"
  RUN_ID="$(latest_built_develop 'Test Rust \\(shard' '^Cargo tests$')" || exit 2
  echo "using the latest green develop ci.yml run whose shards ran: $RUN_ID"
fi

gh_escape_flag() {
  # shellcheck disable=SC2086
  if [[ "$(gh $1 --help 2>&1)" == *--allow-escape-sequences* ]]; then
    echo "--allow-escape-sequences"
  fi
}
API_ESC=$(gh_escape_flag api)
VIEW_ESC=$(gh_escape_flag "run view")

# shellcheck disable=SC2086
JOB_IDS=$(gh run view $VIEW_ESC "$RUN_ID" --json jobs --jq '.jobs[] | select(.name | test("Test Rust \\(shard")) | .databaseId')
if [ "$(echo "$JOB_IDS" | grep -c .)" -eq 0 ]; then
  echo "FAIL: run $RUN_ID has no 'Test Rust (shard N/M)' jobs" >&2
  exit 1
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

for job in $JOB_IDS; do
  # shellcheck disable=SC2086
  gh api $API_ESC "repos/{owner}/{repo}/actions/jobs/$job/logs" > "$TMP/$job.log"
done

python3 - "$TMP" "$CHECK" "${WEIGHTS_SKEW_RATIO:-1.4}" <<'EOF'
import os, re, sys
from collections import defaultdict

tmp = sys.argv[1]
check, skew_limit = sys.argv[2] == "1", float(sys.argv[3])
weights = defaultdict(float)
shard_totals = []
ansi = re.compile(r"\x1b\[[0-9;]*m")
running_test = re.compile(r"Running\s+tests/([A-Za-z0-9_]+)\.rs\s+\(")
running_unit = re.compile(r"Running\s+unittests\s+\S+\s+\(.*/deps/([A-Za-z0-9_]+)-[0-9a-f]{16}\)")
result = re.compile(r"test result: \w+\. .* finished in ([0-9.]+)s")
nextest = re.compile(r"^\s*(?:PASS|SLOW|FAIL|LEAK|TIMEOUT)\s+\[\s*([0-9.]+)s\]\s+\(\s*\d+/\d+\)\s+(\S+)\s+\S")
def nextest_target(binary_id):
    if "::" in binary_id:
        pkg, name = binary_id.split("::", 1)
        return name.split("/", 1)[1] if name.startswith("bin/") else name
    return binary_id.replace("-", "_")

for logf in sorted(os.listdir(tmp)):
    queue, total = [], 0.0
    with open(os.path.join(tmp, logf), errors="replace") as fh:
        for line in fh:
            line = ansi.sub("", line)
            line = re.sub(r"^\S+Z ", "", line)
            m = nextest.search(line)
            if m:
                secs = float(m.group(1))
                weights[nextest_target(m.group(2))] += secs
                total += secs
                continue
            m = running_test.search(line) or running_unit.search(line)
            if m:
                queue.append(m.group(1))
                continue
            m = result.search(line)
            if m and queue:
                secs = float(m.group(1))
                weights[queue.pop(0)] += secs
                total += secs
    if queue:
        print(f"WARN: {logf}: {len(queue)} Running line(s) without a result "
              f"(a crashed target?) — dropped: {', '.join(queue)}", file=sys.stderr)
    print(f"  shard {logf.split('.')[0]}: measured test time {total:.0f}s")
    shard_totals.append(total)

if check:
    expected = int(os.environ.get("CI_TEST_SHARDS", "6"))
    if len(shard_totals) < expected:
        print(f"::error::only {len(shard_totals)} shard log(s) parsed (expected {expected}) — "
              "cannot judge balance from a partial run", file=sys.stderr)
        sys.exit(1)
    lo, hi = min(shard_totals), max(shard_totals)
    ratio = hi / lo if lo > 0 else float("inf")
    print(f"shard balance: max {hi:.0f}s / min {lo:.0f}s = {ratio:.2f} (limit {skew_limit})")
    if ratio > skew_limit:
        print(f"::error::shard skew {ratio:.2f} exceeds {skew_limit} — the weights went "
              "stale; run scripts/refresh-ci-test-weights.sh and commit the refreshed "
              "scripts/ci-test-weights.txt", file=sys.stderr)
        sys.exit(1)
    sys.exit(0)

rows = sorted(((n, s) for n, s in weights.items() if s >= 5.0),
              key=lambda kv: -kv[1])
if not rows:
    print("FAIL: no measured targets at or above 5s — wrong logs?", file=sys.stderr)
    sys.exit(1)

path = os.environ.get("WEIGHTS_OUT", "scripts/ci-test-weights.txt")
with open(path if os.path.exists(path) else "scripts/ci-test-weights.txt") as fh:
    head = []
    for line in fh:
        if line.startswith("#"):
            head.append(line)
        else:
            break

import datetime
stamp = os.environ.get("WEIGHTS_DATE") or datetime.date.today().isoformat()
head = [l for l in head
        if not l.startswith("# Captured ") and not l.startswith("# Refreshed ")
        and not l.startswith("# shard logs (")]
head.append(f"# Refreshed {stamp} by scripts/refresh-ci-test-weights.sh from a CI run's own\n")
head.append("# shard logs (nextest per-test lines, or Running/finished-in pairs, summed per target across shards).\n")

with open(path, "w") as fh:
    fh.writelines(head)
    for name, secs in rows:
        fh.write(f"{name:<32} {secs:.0f}\n")
print(f"wrote {len(rows)} measured target(s) to {path}")
EOF
