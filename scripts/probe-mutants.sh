#!/usr/bin/env bash
# Probe only, not a gate: mechanical defects in shipped modules, judged by the
# ownership rules with no healthy twin to compare with.
#
# scripts/probe-path-rule/mutants.py changes one instruction of one recorded
# function of a kept module (a share not taken; a share or a release handed
# another local; a release not made) and keeps every byte's place. The
# acquire rule (proofs/GuardAcquire.v, with the record's names) and the
# release rule (proofs/GuardRelease.v, as proofs/GuardReleaseNone.v freezes
# it: the kernel's own table of signatures, windows within a bound) are asked
# about the changed frame, and about the same frame unchanged. A mutant is
# refused when a rule that accepts the unchanged frame does not accept the
# changed one; for the release rule the kernel is also asked to show that NO
# certificates exist for the changed frame.
#
#   scripts/probe-mutants.sh <out-dir> <corpus dir (list.tsv and m/)>
#
# PER_KIND (mutants of each kind a program, default 4), SEED, ONLY_FIRST (the
# first that many programs), JOBS, MUTANT_SECONDS, MUTANT_KINDS (only these
# kinds, comma-separated: mutants.py says what that keeps of a run of every
# kind). Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-mutants.sh <out-dir> <corpus dir>}"
CORPUS="${2:?usage: scripts/probe-mutants.sh <out-dir> <corpus dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
PROOFS="$ROOT/proofs"
export PROOFS TOOLS OUT CORPUS
export LIMIT="${MUTANT_SECONDS:-300}"
export PER="${PER_KIND:-4}" SEED="${SEED:-1}"

t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
      && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardAcquire.v \
      && coqc -Q . AlmideTrust GuardRelease.v && coqc -Q . AlmideTrust GuardSigs.v \
      && coqc -Q . AlmideTrust GuardReleaseNone.v && coqc -Q . AlmideTrust GuardAcquireNone.v \
      && coqc -Q . AlmideTrust GuardPathHist.v && coqc -Q . AlmideTrust GuardWasmRef.v \
      && coqc -Q . AlmideTrust GuardWasmFrame.v && coqc -Q . AlmideTrust GuardPathAdequate.v \
      && coqc -Q . AlmideTrust GuardApart.v && coqc -Q . AlmideTrust GuardReleaseTree.v \
      && coqc -Q . AlmideTrust GuardTag.v && coqc -Q . AlmideTrust GuardStatic.v \
      && coqc -Q . AlmideTrust GuardHeader.v && coqc -Q . AlmideTrust GuardRulesAdequate.v \
      && coqc -Q . AlmideTrust GuardModule.v && coqc -Q . AlmideTrust GuardWrites.v \
      && coqc -Q . AlmideTrust GuardThrough.v && coqc -Q . AlmideTrust GuardOwnTree.v \
      && coqc -Q . AlmideTrust GuardReleaseTreeNone.v && coqc -Q . AlmideTrust GuardAcquireTree.v) > "$OUT/coqc.log" 2>&1; then
  echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
fi
echo "== proofs/GuardAcquire.v, GuardRelease.v, GuardSigs.v, GuardReleaseNone.v and GuardAcquireNone.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
[ -f "$CORPUS/revision.txt" ] && echo "== the corpus: $(tr '\n' ' ' < "$CORPUS/revision.txt")"

# one line a program: its number in the corpus's list, and its name; SHARD of
# SHARDS takes the programs whose number leaves that remainder
cut -f2 "$CORPUS/list.tsv" | nl -ba -w1 -s' ' > "$OUT/names.txt"
[ -n "${ONLY_FIRST:-}" ] && { head -n "$ONLY_FIRST" "$OUT/names.txt" > "$OUT/names.cut"; mv "$OUT/names.cut" "$OUT/names.txt"; }
if [ -n "${SHARDS:-}" ]; then
  awk -v s="${SHARD:-0}" -v n="$SHARDS" '($1 % n) == s' "$OUT/names.txt" > "$OUT/names.cut"; mv "$OUT/names.cut" "$OUT/names.txt"
fi
echo "== $(wc -l < "$OUT/names.txt" | tr -d ' ') program(s)${SHARDS:+ (shard ${SHARD:-0} of $SHARDS)}; up to $PER mutant(s) of each kind a program; seed $SEED"

makeone() {
  local i="$1" n="$2"
  [ -f "$CORPUS/m/$n.wasm" ] && [ -f "$CORPUS/m/$n.anchors" ] || return 0
  python3 -I "$TOOLS/mutants.py" make "$CORPUS/m/$n.wasm" "$CORPUS/m/$n.anchors" "$OUT/w/p$i" "p$i" "$PER" "$SEED" > "$OUT/w/p$i.log" 2>&1 \
    || echo "p$i $n" >> "$OUT/make-failed.txt"
}
export -f makeone
mkdir -p "$OUT/w"
t0=$(date +%s)
xargs -P "${JOBS:-4}" -L1 bash -c 'makeone "$0" "$1"' < "$OUT/names.txt"
echo "== mutants made and their frames cut in $(( $(date +%s) - t0 )) s: $(cat "$OUT"/w/p*/sites.tsv 2> /dev/null | wc -l | tr -d ' ') mutant(s) of $(ls -d "$OUT"/w/p*/ 2> /dev/null | wc -l | tr -d ' ') program(s)"
[ -s "$OUT/make-failed.txt" ] && { echo "   the maker failed on $(wc -l < "$OUT/make-failed.txt" | tr -d ' ') program(s):"; head -3 "$OUT/make-failed.txt"; head -5 "$OUT/w/$(head -1 "$OUT/make-failed.txt" | cut -d' ' -f1).log"; }

# MUTANT_BUDGET_SECONDS (default: none): the time the kernel is asked in all. A statement not
# reached by then is answered 97, which the reader counts as out of time (never as a refusal),
# and the count of such statements is printed: a shard that ran into its job's time limit
# before this existed left no line at all.
if [ "${MUTANT_BUDGET_SECONDS:-0}" -gt 0 ]; then DEADLINE=$(( $(date +%s) + MUTANT_BUDGET_SECONDS )); else DEADLINE=0; fi
export DEADLINE
one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  if [ "$DEADLINE" -gt 0 ] && [ "$(date +%s)" -ge "$DEADLINE" ]; then echo "97 0" > "$c.rc"; return 0; fi
  t1=$(date +%s)
  timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one
t0=$(date +%s)
# (not `TC_`: what the tree offers a frame the cutter left a call of with no
# event is asked by the probes of the unchanged corpus, not of each mutant)
find "$OUT/w" -name '*.v' ! -name 'TC_*' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
echo "== the kernel answered $(find "$OUT/w" -name '*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t0 )) s"
echo "   not reached within the budget (answered 97, counted as out of time): $(find "$OUT/w" -name '*.rc' -exec cat {} + | awk '$1 == 97' | wc -l | tr -d ' ')"

: > "$OUT/mutants.txt"
for d in "$OUT"/w/p*/; do
  python3 -I "$TOOLS/mutants.py" verdict "${d%/}" >> "$OUT/mutants.txt"
done
python3 -I "$TOOLS/mutants.py" sum "$OUT/mutants.txt"
