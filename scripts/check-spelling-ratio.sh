#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

BIN="${ALMIDE_BIN:-target/release/almide}"
BUDGET="${SPELLING_RATIO_BUDGET:-2.0}"
LEGS="${SPELLING_RATIO_LEGS:-spelling,profile}"
case "$(uname -m)" in
  aarch64|arm64) RELEASE_DEFAULT_BUDGET=1.15 ;;
  *)             RELEASE_DEFAULT_BUDGET=1.10 ;;
esac
RELEASE_BUDGET="${SPELLING_RELEASE_BUDGET:-$RELEASE_DEFAULT_BUDGET}"
N="${SPELLING_RATIO_N:-1200}"
RUNS="${SPELLING_RATIO_RUNS:-5}"

[ -x "$BIN" ] || { echo "::error::spelling-ratio: no compiler at $BIN (build it first)"; exit 1; }

if [[ ",$LEGS," == *",spelling,"* ]]; then
python3 research/benchmark/perf/spectralnorm/compare.py \
  --almide "$BIN" --n "$N" --runs "$RUNS" --max-ratio "$BUDGET" > /tmp/spelling-ratio.json || {
    echo "::error::spelling-ratio: a spelling exceeded ${BUDGET}x its imperative twin, or the six artifacts disagreed on output"
    python3 - <<'PY'
import json
try:
    d = json.load(open("/tmp/spelling-ratio.json"))
except (OSError, ValueError):
    raise SystemExit(0)
for target, spellings in d.get("targets", {}).items():
    for name, s in spellings.items():
        print(f"  {target:7} {name:11} {s['median_ms']:8.2f} ms  {s['ratio']:.2f}x")
PY
    exit 1
  }

python3 - <<'PY'
import json
d = json.load(open("/tmp/spelling-ratio.json"))
print(f"spelling-ratio: OK — n={d['n']}, {d['runs']} samples, outputs identical")
for target, spellings in d.get("targets", {}).items():
    row = "  ".join(f"{n} {s['ratio']:.2f}x" for n, s in spellings.items())
    print(f"  {target:7} {row}")
PY
fi

if [[ ",$LEGS," == *",profile,"* ]]; then
status=0
python3 research/benchmark/perf/spectralnorm/compare.py --profile-pair \
  --almide "$BIN" --n "$N" --runs "$RUNS" --max-release-ratio "$RELEASE_BUDGET" \
  > /tmp/spelling-profile.json || status=$?
python3 - "$status" "$RELEASE_BUDGET" "$(uname -m)" <<'PY'
import json, sys
status, budget, arch = int(sys.argv[1]), sys.argv[2], sys.argv[3]
try:
    d = json.load(open("/tmp/spelling-profile.json"))
except (OSError, ValueError):
    print(f"::error::spelling-ratio (#3604): the profile pair disagreed on output or did not build ({arch})")
    raise SystemExit(1)
verdict = "OK" if status == 0 else "FAILED"
print(f"spelling-ratio profile leg: {verdict} — {arch}, release/default budget {budget}x, "
      f"n={d['n']}, {d['runs']} samples, outputs identical")
for name, s in d["spellings"].items():
    print(f"  {name:11} default {s['default_ms']:8.2f} ms  release {s['release_ms']:8.2f} ms  {s['ratio']:.2f}x")
if status:
    print(f"::error::spelling-ratio (#3604): a spelling's --release build ran slower than "
          f"{budget}x its default build on {arch}")
raise SystemExit(1 if status else 0)
PY
fi
