#!/usr/bin/env bash
# Probe only, not a gate: do the proofs that tie the path rule's reading of a
# window (proofs/GuardPath.v) to a run of the function as a tree
# (proofs/GuardWasmRef.v, proofs/GuardPathHist.v, proofs/GuardPathAdequate.v)
# compile under the kernel CI uses, and what do they assume?
#
#   scripts/probe-adequacy.sh <out-dir>
#
# Writes <out-dir>/coqc.log. Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
OUT="${1:?usage: scripts/probe-adequacy.sh <out-dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
      && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardSigs.v \
      && coqc -Q . AlmideTrust GuardPathHist.v && coqc -Q . AlmideTrust GuardWasmRef.v \
      && coqc -Q . AlmideTrust GuardWasmFrame.v && coqc -Q . AlmideTrust GuardPathAdequate.v) > "$OUT/coqc.log" 2>&1; then
  echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
fi
echo "== proofs/GuardPath.v, GuardSigs.v, GuardPathHist.v, GuardWasmRef.v, GuardWasmFrame.v and GuardPathAdequate.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
echo "== what each printed theorem assumes (in the order the files print them):"
grep -n 'Closed under the global context\|Axioms:' "$OUT/coqc.log"
if grep -q 'Axioms:' "$OUT/coqc.log"; then
  echo "a theorem assumes an axiom:"; grep -n -A6 'Axioms:' "$OUT/coqc.log"; exit 1
fi
