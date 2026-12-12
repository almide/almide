#!/usr/bin/env bash
# The http server against hyper (#5139): Almide's http.serve_keep_alive and
# hyper's HTTP/1.1 server answer the same echo of 300 bytes on kept
# connections, 1, 8 and 32 at once, in interleaved rounds on this machine
# (research/benchmark/perf/httpserve/bench.py). For each count Almide's
# median requests a second must be at least FLOOR times hyper's, and its
# median p99 at most CEILING times hyper's.
#
# Both servers run on the same runner in the same rounds, so a slow runner
# slows both: the gate reads the relation, not a rate.
#
#   HTTPSERVE_FLOOR    (default 0.90)  Almide's rps over hyper's, at least
#   HTTPSERVE_CEILING  (default 1.25)  Almide's p99 over hyper's, at most
#   HTTPSERVE_RUNS     (default 7)     interleaved rounds
set -euo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

FLOOR="${HTTPSERVE_FLOOR:-0.90}"
CEILING="${HTTPSERVE_CEILING:-1.25}"
RUNS="${HTTPSERVE_RUNS:-7}"
out=$(mktemp -t httpserve-ratio.XXXXXX.json)
trap 'rm -f "$out"' EXIT

# --requests bounds a round: a runner's small connection tables must not
# start refusing connections (bench.py's docstring).
python3 research/benchmark/perf/httpserve/bench.py \
  --runs "$RUNS" --seconds 1 --conns 1,8,32 --modes keep --requests 200000 --out "$out"

python3 - "$out" "$FLOOR" "$CEILING" <<'PY'
import json, sys
path, floor, ceiling = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
rows = json.load(open(path))["results"]
by = {(r["conns"], r["server"]): r for r in rows}
bad = []
for conns in sorted({r["conns"] for r in rows}):
    a, h = by[(conns, "almide")], by[(conns, "hyper")]
    rps = a["rps"]["median"] / h["rps"]["median"]
    p99 = a["p99_us"]["median"] / h["p99_us"]["median"]
    ok = rps >= floor and p99 <= ceiling
    print(f"keep c={conns:<3} rps almide/hyper {rps:5.2f} (floor {floor:.2f})   p99 almide/hyper {p99:5.2f} (ceiling {ceiling:.2f})   {'ok' if ok else 'FAIL'}")
    if not ok:
        bad.append(conns)
if bad:
    sys.exit(f"httpserve ratio: Almide fell behind hyper at {', '.join(map(str, bad))} kept connection(s) (#5139)")
print("httpserve ratio OK")
PY
