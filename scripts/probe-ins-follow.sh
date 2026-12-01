#!/usr/bin/env bash
# Probe only, not a gate: does the function the keyed table's insertion is
# said to be (proofs/GuardPartInsState.v's `ins_fun`: every execution of the
# insert routine that follows its calls ends in the memory, and with the
# slot, it computes from the state entered) end where a real engine's run of
# the same shipped bytes ends?
#
# scripts/probe-yardstick/ins_follow.py takes the insert routine of kept
# modules, byte for byte, puts it in a module with THE OWN BYTES of every
# function it reaches -- the comparison, itself, the balancing routine and
# that routine's two rotations -- and has each engine run it from states over
# tables and strings it makes; the kernel computes `ins_fun` from the same
# states (proofs/GuardPartInsDiff.v) and reads the five bodies as the five
# trees the theorems are about. What is compared is one number folded from
# the slot returned and every byte of the page of memory. A statement
# compiles when every number in it is the engine's.
#
# The control: the engine's module with the two rotations' bodies exchanged.
#
#   scripts/probe-ins-follow.sh <out dir> <kept corpus dir (m/<name>.wasm)>
#
# The yardstick's chain (through proofs/GuardProvClosed.v) is compiled first
# in proofs/. Engines: node (always; its V8), and wasmtime when it is on
# PATH. INS_TESTS (12: how many distinct sets of five bodies; two images
# each), JOBS, INS_FILE_SECONDS (1800: a test's statement). Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-ins-follow.sh <out dir> <kept corpus dir>}"
CORPUS="${2:?usage: scripts/probe-ins-follow.sh <out dir> <kept corpus dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
YARD="$ROOT/scripts/probe-yardstick"
PROOFS="$ROOT/proofs"
export PROOFS
export LIMIT="${INS_FILE_SECONDS:-1800}"

[ -f proofs/GuardProvClosed.vo ] || { echo "proofs/GuardProvClosed.vo is not there: the yardstick's chain is compiled first"; exit 1; }
t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardPartPrint.v && coqc -Q . AlmideTrust GuardPartCopy.v \
        && coqc -Q . AlmideTrust GuardPartRot.v && coqc -Q . AlmideTrust GuardPartEval.v \
        && coqc -Q . AlmideTrust GuardPartRepos.v && coqc -Q . AlmideTrust GuardPartBal.v \
        && coqc -Q . AlmideTrust GuardPartBalExec.v && coqc -Q . AlmideTrust GuardPartBalRuns.v \
        && coqc -Q . AlmideTrust GuardPartIns.v && coqc -Q . AlmideTrust GuardPartPush8.v \
        && coqc -Q . AlmideTrust GuardPartMSet.v && coqc -Q . AlmideTrust GuardPartResv.v \
        && coqc -Q . AlmideTrust GuardPartFuel.v && coqc -Q . AlmideTrust GuardPartCmp.v \
        && coqc -Q . AlmideTrust GuardPartCmpOn.v && coqc -Q . AlmideTrust GuardPartCopyRuns.v \
        && coqc -Q . AlmideTrust GuardPartGrow.v && coqc -Q . AlmideTrust GuardPartInsWhole.v \
        && coqc -Q . AlmideTrust GuardPartInsFrame.v && coqc -Q . AlmideTrust GuardPartMNew.v \
        && coqc -Q . AlmideTrust GuardPartTabRoom.v && coqc -Q . AlmideTrust GuardPartFirstPut.v \
        && coqc -Q . AlmideTrust GuardPartInsRuns.v && coqc -Q . AlmideTrust GuardPartInsState.v \
        && coqc -Q . AlmideTrust GuardWasmRefDiff.v && coqc -Q . AlmideTrust GuardPartBalDiff.v \
        && coqc -Q . AlmideTrust GuardPartInsDiff.v) > "$OUT/coqc-ins.log" 2>&1; then
  echo "a file of the insert routine's does not compile:"; tail -n 60 "$OUT/coqc-ins.log"; exit 1
fi
echo "== proofs/GuardPartInsState.v and GuardPartInsDiff.v (and what they stand on) compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
echo "   what the theorems stand on (\`Print Assumptions\`: among them ins_state_at, ins_same, mset_state and the two of a module, and those of the files before):"
grep -n 'Closed under the global context\|Axioms:' "$OUT/coqc-ins.log" | sed 's/^/   /' | tail -n 12
if grep -q 'Axioms:' "$OUT/coqc-ins.log"; then echo "an assumption is printed"; exit 1; fi
[ -f "$CORPUS/revision.txt" ] && echo "== the corpus: $(tr '\n' ' ' < "$CORPUS/revision.txt")"

SPECS=()
while IFS= read -r w; do
  SPECS+=("$(basename "${w%.wasm}")=$w")
done < <(find "$CORPUS/m" -name '*.wasm' | sort)
echo "== kept modules: ${#SPECS[@]}"
[ "${#SPECS[@]}" -gt 0 ] || { echo "nothing to ask"; exit 1; }
python3 -I "$YARD/ins_follow.py" gen "$TOOLS" "$OUT/o" "${INS_TESTS:-12}" "${SPECS[@]}" | sed 's/^/   /' || exit 1

one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  t1=$(date +%s)
  timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one

# judge <engine name> <answers.tsv> <the control's answers.tsv> <goals dir>
judge() {
  local t1
  python3 -I "$YARD/ins_follow.py" goals "$TOOLS" "$OUT/o" "$2" "$3" "$4" | sed 's/^/   /' || return 1
  t1=$(date +%s)
  find "$4" -name 'IF_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "   the kernel answered $(find "$4" -name '*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t1 )) s"
  python3 -I "$YARD/ins_follow.py" verdict "$TOOLS" "$OUT/o" "$4" "$1"
}

NODE="node $(node --version) (V8 $(node -p process.versions.v8))"
echo "== the engine: $NODE"
node "$TOOLS/diff_ref_node.js" "$OUT/o" "$OUT/answers-node.tsv" 10 | sed 's/^/   /' || exit 1
node "$TOOLS/diff_ref_node.js" "$OUT/o/x" "$OUT/answers-x-node.tsv" 10 | sed 's/^/   the control: /' || exit 1
bad=0
judge "$NODE" "$OUT/answers-node.tsv" "$OUT/answers-x-node.tsv" "$OUT/g-node" || bad=1

if command -v wasmtime > /dev/null 2>&1; then
  WT="$(wasmtime --version)"
  echo "== the engine: $WT"
  python3 -I "$TOOLS/diff_ref.py" wasmtime "$OUT/o" "$(command -v wasmtime)" "${JOBS:-4}" "$OUT/answers-wasmtime.tsv" | sed 's/^/   /' || exit 1
  python3 -I "$TOOLS/diff_ref.py" wasmtime "$OUT/o/x" "$(command -v wasmtime)" "${JOBS:-4}" "$OUT/answers-x-wasmtime.tsv" | sed 's/^/   the control: /' || exit 1
  judge "$WT" "$OUT/answers-wasmtime.tsv" "$OUT/answers-x-wasmtime.tsv" "$OUT/g-wasmtime" || bad=1
else
  echo "== wasmtime is not on PATH: one engine only"
fi
( cd "$OUT" && tar -czf ins-follow.tgz --exclude='*.vo' --exclude='*.vok' --exclude='*.vos' --exclude='*.glob' --exclude='.*.aux' o g-node $( [ -d g-wasmtime ] && echo g-wasmtime ) answers-*.tsv ) || exit 1
echo "   ins-follow.tgz: $(du -k "$OUT/ins-follow.tgz" | cut -f1) KB"
exit "$bad"
