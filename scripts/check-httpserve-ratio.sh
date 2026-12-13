#!/usr/bin/env bash
# The http server against hyper (#5139): Almide's http.serve_keep_alive and
# hyper's HTTP/1.1 server answer the same echo of 300 bytes, 1, 8 and 32
# connections at once, in interleaved rounds on this machine
# (research/benchmark/perf/httpserve/bench.py): on kept connections, and with
# one request a connection. For each count Almide's median requests a second
# must be at least the floor times hyper's, and its median p99 at most the
# ceiling times hyper's.
#
# Both servers run on the same runner in the same rounds, so a slow runner
# slows both: the gate reads the relation, not a rate.
#
#   HTTPSERVE_FLOOR        (default 0.90)  kept: Almide's rps over hyper's, at least
#   HTTPSERVE_CLOSE_FLOOR  (default 0.80)  one request a connection: the same
#   HTTPSERVE_CEILING      (default 1.25)  Almide's p99 over hyper's, at most
#   HTTPSERVE_RUNS         (default 7)     interleaved rounds
#
# A request a connection is the one place a server of a thread a connection
# answers fewer than hyper: under 4 CPUs at 32 connections 0.89 of hyper's
# rate on GCE (its p99 1.07 of hyper's), and the floor is set below that.
set -euo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

FLOOR="${HTTPSERVE_FLOOR:-0.90}"
CLOSE_FLOOR="${HTTPSERVE_CLOSE_FLOOR:-0.80}"
CEILING="${HTTPSERVE_CEILING:-1.25}"
RUNS="${HTTPSERVE_RUNS:-7}"
keep=$(mktemp -t httpserve-keep.XXXXXX.json)
close=$(mktemp -t httpserve-close.XXXXXX.json)
trap 'rm -f "$keep" "$close" "$close".*' EXIT

B=research/benchmark/perf/httpserve/bench.py
# --requests bounds a round: a runner's small connection tables must not
# start refusing connections (bench.py's docstring). A closed connection stays
# in the kernel's table of tracked connections for two minutes, and a full
# table drops new ones for both servers, so each closed count waits until the
# table has room for its rounds, which open about 5000 connections each.
room() {
  local now=/proc/sys/net/netfilter/nf_conntrack_count most=/proc/sys/net/netfilter/nf_conntrack_max waited=0
  [ -r "$now" ] && [ -r "$most" ] || return 0
  while [ "$(cat "$now")" -gt $(($(cat "$most") / 4)) ] && [ "$waited" -lt 180 ]; do
    sleep 5
    waited=$((waited + 5))
  done
  echo "connections tracked: $(cat "$now") of $(cat "$most") after waiting ${waited} s"
}
python3 "$B" --runs "$RUNS" --seconds 1 --conns 1,8,32 --modes keep --requests 200000 --out "$keep"
for conns in 1 8 32; do
  room
  python3 "$B" --runs "$RUNS" --seconds 1 --conns "$conns" --modes close --requests 2000 --out "$close.$conns"
done

python3 - "$keep" "$close" "$FLOOR" "$CLOSE_FLOOR" "$CEILING" <<'PY'
import json, sys
keep, close, floor, close_floor, ceiling = sys.argv[1], sys.argv[2], *map(float, sys.argv[3:6])
bad = []
for paths, mode, least in (([keep], "keep", floor), ([f"{close}.{c}" for c in (1, 8, 32)], "close", close_floor)):
    rows = [r for path in paths for r in json.load(open(path))["results"]]
    by = {(r["conns"], r["server"]): r for r in rows}
    for conns in sorted({r["conns"] for r in rows}):
        a, h = by[(conns, "almide")], by[(conns, "hyper")]
        rps = a["rps"]["median"] / h["rps"]["median"]
        p99 = a["p99_us"]["median"] / h["p99_us"]["median"]
        ok = rps >= least and p99 <= ceiling
        print(f"{mode:5} c={conns:<3} rps almide/hyper {rps:5.2f} (floor {least:.2f})   p99 almide/hyper {p99:5.2f} (ceiling {ceiling:.2f})   {'ok' if ok else 'FAIL'}")
        if not ok:
            bad.append(f"{mode} {conns}")
if bad:
    sys.exit(f"httpserve ratio: Almide fell behind hyper at {', '.join(bad)} connection(s) (#5139)")
print("httpserve ratio OK")
PY
