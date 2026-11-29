#!/usr/bin/env bash
# Probe only, not a gate: does the kernel's REFERENCE RUN of a function body
# (proofs/GuardWasmRef.v: blocks, branches by depth, loops, `br_table`, `if`,
# stores, calls that leave what an oracle says) agree with what real engines
# compute?
#
# proofs/GuardPathAdequate.v's theorem is about that run. The run is trusted:
# no theorem ties it to WebAssembly. Here it is put against engines, state by
# state. scripts/probe-path-rule/diff_ref.py takes whole function bodies of
# the corpus, byte for byte, puts each in a module where every function it
# calls is a stand-in that does what the oracle of proofs/GuardWasmRefDiff.v
# says, and has each engine run it from several states; the kernel computes
# the same run by its own definition. What is compared is one number folded
# from the values returned, every global, the number of calls made and the
# first 8192 bytes of memory. A file of statements agrees when every number
# in it is the engine's.
#
#   scripts/probe-diff-ref.sh <out-dir> <corpus dir (list.tsv and m/)>
#
# Engines: node (always; its V8), and wasmtime when it is on PATH. Needs coqc.
# MAX_TESTS (0: every distinct body), STATES (6), SEED, PER_FILE, JOBS, FUEL,
# MAX_WRONG (3000: the bodies made wrong for the control), CONTROL_FUEL (1500),
# REF_FILE_SECONDS, NODE_STATE_SECONDS.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-diff-ref.sh <out-dir> <corpus dir>}"
CORPUS="${2:?usage: scripts/probe-diff-ref.sh <out-dir> <corpus dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
PROOFS="$ROOT/proofs"
export PROOFS
export LIMIT="${REF_FILE_SECONDS:-900}"

t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
      && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardWasmRef.v \
      && coqc -Q . AlmideTrust GuardWasmRefDiff.v) > "$OUT/coqc.log" 2>&1; then
  echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
fi
echo "== proofs/GuardWasmRef.v and GuardWasmRefDiff.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
[ -f "$CORPUS/revision.txt" ] && echo "== the corpus: $(tr '\n' ' ' < "$CORPUS/revision.txt")"

python3 -I "$TOOLS/diff_ref.py" gen "$OUT/o" "${SEED:-1}" "${MAX_TESTS:-0}" "${STATES:-6}" "$CORPUS/list.tsv" "$CORPUS/m" || exit 1

one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  t1=$(date +%s)
  timeout "$LIMIT" coqc -noglob -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one

# judge <engine name> <answers.tsv> <goals dir> [<answers already asked>]
judge() {
  local t1
  python3 -I "$TOOLS/diff_ref.py" goals "$OUT/o" "$2" "$3" "${PER_FILE:-50}" "${FUEL:-6000}" ${4:+"$4"} || return 1
  t1=$(date +%s)
  find "$3" -name '*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "   the kernel answered $(find "$3" -name '*.rc' | wc -l | tr -d ' ') file(s) in $(( $(date +%s) - t1 )) s"
  find "$3" -name '*.rc' -exec cat {} + | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   files by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " slowest %d s; %d s of kernel time (0 compiled, 124 out of time)\n", mx, t }'
  python3 -I "$TOOLS/diff_ref.py" verdict "$OUT/o" "$3" "$1"
}

fail=0
NODE="node $(node --version) (V8 $(node -p process.versions.v8))"
echo "== $NODE"
t1=$(date +%s)
node "$TOOLS/diff_ref_node.js" "$OUT/o" "$OUT/answers-node.tsv" "${NODE_STATE_SECONDS:-2}" || exit 1
echo "   ran in $(( $(date +%s) - t1 )) s"
grep -m 3 'error:' "$OUT/answers-node.tsv" | cut -c1-300
judge "$NODE" "$OUT/answers-node.tsv" "$OUT/g-node" || fail=1

if command -v wasmtime > /dev/null; then
  WT="$(wasmtime --version)"
  echo "== $WT"
  t1=$(date +%s)
  python3 -I "$TOOLS/diff_ref.py" wasmtime "$OUT/o" "$(command -v wasmtime)" "${JOBS:-4}" "$OUT/answers-wasmtime.tsv" || exit 1
  echo "   ran in $(( $(date +%s) - t1 )) s"
  grep -m 3 'error:' "$OUT/answers-wasmtime.tsv" | cut -c1-300
  python3 -I "$TOOLS/diff_ref.py" engines "$OUT/answers-node.tsv" "$OUT/answers-wasmtime.tsv"
  # A state both engines answer with one number is one statement, asked above.
  judge "$WT, where its number is not node's" "$OUT/answers-wasmtime.tsv" "$OUT/g-wasmtime" "$OUT/answers-node.tsv" || fail=1
else
  echo "== no wasmtime on PATH: one engine only"
fi

# What a reader needs to check a line above: the tests, each engine's answers,
# and the kernel's answer per file (the statements themselves are those two
# put together again by `diff_ref.py goals`).
(
  cd "$OUT" || exit 1
  { echo o/tests.tsv; echo o/calls.tsv; echo o/wrong.tsv; echo o/image.txt; ls answers-*.tsv
    for d in g-node g-wasmtime; do
      [ -d "$d" ] && find "$d" \( -name '*.rc' -o -name '*.log' -o -name '*.tsv' \)
    done
    true
  } > kept.txt
  tar -czf diff-ref.tgz -T kept.txt
) || fail=1
exit "$fail"
