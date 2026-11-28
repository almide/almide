#!/usr/bin/env bash
# Probe only, not a gate: where the loads and stores of the kept corpus sit.
#
#   scripts/probe-where-census.sh <kept dir> [<work dir>]
#
# <kept dir> is scripts/probe-keep-corpus.sh's output (m/<name>.{wasm,anchors,
# proved,windows,fresh,loops} and list.tsv). Three counts over every module,
# by readers that only count (scripts/probe-where/, nothing here is a verdict):
#
#   1. loads and stores by the kind of function they sit in: one of the four
#      runtime routines whose shipped bytes the kernel decodes to the proven
#      trees (proofs/check-shipped-routines.sh), another release routine of
#      the anchor file's `rcfns` line, a signed helper (`rchelpers`), a
#      function with an ownership record of its own (the `rc` line), or none
#      of these; and in which kind each proposal of the three shipped-access
#      checks (windows, fresh blocks, loops) sits;
#   2. the functions with no record of their own, by body (the same body up
#      to renumbered calls, globals and data addresses), ranked by the loads
#      and stores they carry;
#   3. the loads and stores at a static offset below 12, by what their
#      address is.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
KEPT="${1:?usage: scripts/probe-where-census.sh <kept dir> [<work dir>]}"
KEPT="$(cd "$KEPT" && pwd)"
WORK="${2:-$KEPT/where}"
mkdir -p "$WORK/where" "$WORK/body" "$WORK/header"
WORK="$(cd "$WORK" && pwd)"
T="$PWD/scripts/probe-where"
: > "$WORK/failed.txt"
export KEPT WORK T

one() {
  local n="$1" m="$KEPT/m/$1"
  python3 -I "$T/where_census.py" "$T" "$m.wasm" "$m.anchors" "$m.proved" > "$WORK/where/$n.json" 2> "$WORK/where/$n.err" \
    || echo "where $n" >> "$WORK/failed.txt"
  python3 -I "$T/body_census.py" "$T" "$m.wasm" "$m.anchors" "$m.proved" > "$WORK/body/$n.bodies" 2> "$WORK/body/$n.err" \
    || echo "body $n" >> "$WORK/failed.txt"
  python3 -I "$T/header_census.py" "$T" "$m.wasm" "$m.anchors" > "$WORK/header/$n.json" 2> "$WORK/header/$n.err" \
    || echo "header $n" >> "$WORK/failed.txt"
}
export -f one
t0=$(date +%s)
cut -f2 "$KEPT/list.tsv" | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
echo "== counted $(wc -l < "$KEPT/list.tsv" | tr -d ' ') module(s) in $(( $(date +%s) - t0 )) s; readers that failed: $(wc -l < "$WORK/failed.txt" | tr -d ' ')"
head -n 20 "$WORK/failed.txt"

echo "== 1. loads and stores by the kind of function"
python3 -I "$T/where_sum.py" "$WORK/where" | tee "$WORK/where.txt" || exit 1
ALL="$(awk 'NR == 1 { for (i = 1; i <= NF; i++) if ($i == "stores") { print $(i + 1); exit } }' "$WORK/where.txt" | tr -d ';')"
case "$ALL" in ''|*[!0-9]*) echo "could not read the total from where.txt"; exit 1 ;; esac
echo "== 2. the functions with no record of their own, by body"
python3 -I "$T/body_sum.py" "$WORK/body" "$ALL" 60 | tee "$WORK/body.txt" || exit 1
echo "== 3. loads and stores at a static offset below 12, by what the address is"
python3 -I "$T/header_sum.py" "$WORK/header" | tee "$WORK/header.txt" || exit 1
[ ! -s "$WORK/failed.txt" ] || { echo "a reader failed on a module: the totals above are short"; exit 1; }
