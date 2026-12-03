#!/usr/bin/env bash
# Probe only, not a gate: does the module's own execution
# (proofs/GuardPartModExec.v's `mfun`: a call RUNS the function called), over
# the trees the kernel reads of a module, end where a real engine's run of
# the same bytes ends -- through calls made one after another, each from the
# state the one before left?
#
# scripts/probe-yardstick/mod_follow.py takes, from kept modules, the
# routines the theorems of the heap's invariant are about (the empty keyed
# table, the put, the join of two strings, the push of eight bytes, the
# routine that keeps room, the allocator) and every function they reach,
# byte for byte and each at its own index, in a module with one page of
# memory and an image of static keys, strings and a list; one exported
# function a case runs a list of steps -- calls with the results of earlier
# calls as operands, stores, `global.set` -- and folds every result, every
# global and every byte of the page into one number. The kernel reads THE
# BYTES OF THAT MODULE (`module_trees`, the globals, the data segment) and
# runs `mfun` through the same steps (proofs/GuardPartModDiff.v). A
# statement compiles when every case's number is the engine's, and `mfun`
# has no state where the engine trapped.
#
# The control: the engine's module with the two rotations' bodies exchanged.
#
# Three tests of every set of bodies (and up to four more, below): one page; FOUR pages, for the edges of the
# largest size class (blocks of 65,523 / 65,524 / 65,525 bytes, a class's
# free list empty, of one and of two, tables whose put asks for a block at
# and past the last class); and, KEPT APART, calls handed an address past
# the end of memory -- there an engine traps and the model, whose memory is
# every address, goes on: that test says only that the engine trapped in
# every case, and the kernel prints how `mfun` ends them. Of the cases the
# engine trapped in at the end of its memory, the kernel also prints how
# `mfun` ends when its environment answers one page more than there is.
# Besides: a memory that grows; a test AS SHIPPED (the image, the globals and
# the pages the shipped module starts with, read by the kernel of the shipped
# module's bytes: GuardPartModDiff.v's `ships_as`); a test that KEEPS THE
# MODULE'S IMPORTS (the bodies at their indices after them); and ONE test in
# all, of one page, of a table of real contents through 150 puts. The test as
# shipped and the test that keeps the imports are written of the first set of
# each combination of routines that has such a start (such imports).
#
#   scripts/probe-mod-follow.sh <out dir> <kept corpus dir (m/<name>.wasm)>
#
# The yardstick's chain (through proofs/GuardProvClosed.v) is compiled first
# in proofs/; this script compiles the routine files through
# proofs/GuardPartHeapStart.v after it. Engines: node (always; its V8), and wasmtime when it is on
# PATH. MOD_TESTS (12: how many distinct sets of bodies, spread over the
# combinations of routines they hold; four to seven tests each), JOBS,
# MOD_FILE_SECONDS (2400: a test's statement). Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-mod-follow.sh <out dir> <kept corpus dir>}"
CORPUS="${2:?usage: scripts/probe-mod-follow.sh <out dir> <kept corpus dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
YARD="$ROOT/scripts/probe-yardstick"
PROOFS="$ROOT/proofs"
export PROOFS
export LIMIT="${MOD_FILE_SECONDS:-2400}"

[ -f proofs/GuardProvClosed.vo ] || { echo "proofs/GuardProvClosed.vo is not there: the yardstick's chain is compiled first"; exit 1; }
t0=$(date +%s)
# The routine files in scripts/probe-parts.sh's order, THROUGH proofs/GuardPartHeapStart.v: a test as shipped asks
# the kernel that file's `start_ok` of the shipped module (its start is a heap in the invariant). Then
# proofs/GuardPartModDiff.v.
CHAIN="$(grep -o 'coqc -Q \. AlmideTrust [A-Za-z0-9]*\.v' "$ROOT/scripts/probe-parts.sh" | sed 's/^coqc -Q \. AlmideTrust //' | awk '{print} $0 == "GuardPartHeapStart.v" {exit}')"
[ "$(printf '%s\n' "$CHAIN" | tail -n 1)" = "GuardPartHeapStart.v" ] || { echo "the order of the routine files was not read of scripts/probe-parts.sh"; exit 1; }
: > "$OUT/coqc-mod.log"
# MOD_BOUNDED (`also`, `only`): the same tests in a memory that ends too, or those alone -- statements of their
# own (MB_<id>; scripts/probe-yardstick/mod_follow.py's `goals` and `bverdict`) over proofs/GuardPartBounded.v's
# `mfunb` and proofs/GuardPartModDiffB.v's instruments. Not set: as before, nothing of it is compiled or asked.
BFILES=""
[ -z "${MOD_BOUNDED:-}" ] || BFILES="GuardPartBounded.v GuardPartModDiffB.v"
for f in $CHAIN GuardPartModDiff.v $BFILES; do
  if ! (cd proofs && coqc -Q . AlmideTrust "$f") >> "$OUT/coqc-mod.log" 2>&1; then
    echo "a file the module's own execution stands on does not compile: $f"; tail -n 60 "$OUT/coqc-mod.log"; exit 1
  fi
done
echo "== the routine files through proofs/GuardPartHeapStart.v ($(printf '%s\n' "$CHAIN" | wc -l | tr -d ' ') file(s)) and proofs/GuardPartModDiff.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
echo "   what the theorems and the examples stand on (\`Print Assumptions\`; the statements of the tests stand on the machine's 63-bit numbers besides, which fold the page):"
grep -n 'Closed under the global context\|Axioms:' "$OUT/coqc-mod.log" | sed 's/^/   /' | tail -n 12
if grep -q 'Axioms:' "$OUT/coqc-mod.log"; then echo "an assumption is printed"; exit 1; fi
[ -f "$CORPUS/revision.txt" ] && echo "== the corpus: $(tr '\n' ' ' < "$CORPUS/revision.txt")"

SPECS=()
while IFS= read -r w; do
  SPECS+=("$(basename "${w%.wasm}")=$w")
done < <(find "$CORPUS/m" -name '*.wasm' | sort)
echo "== kept modules: ${#SPECS[@]}"
[ "${#SPECS[@]}" -gt 0 ] || { echo "nothing to ask"; exit 1; }
python3 -I "$YARD/mod_follow.py" gen "$TOOLS" "$OUT/o" "${MOD_TESTS:-12}" "${SPECS[@]}" | sed 's/^/   /' || exit 1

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
  local rc=0
  python3 -I "$YARD/mod_follow.py" goals "$TOOLS" "$OUT/o" "$2" "$3" "$4" | sed 's/^/   /' || return 1
  if [ "${MOD_BOUNDED:-}" != "only" ]; then
    t1=$(date +%s)
    find "$4" -name 'MF_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
    echo "   the kernel answered $(find "$4" -name 'MF_*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t1 )) s"
    python3 -I "$YARD/mod_follow.py" verdict "$TOOLS" "$OUT/o" "$4" "$1" || rc=1
  else
    echo "   MOD_BOUNDED=only: the statements over \`mfun\` (MF_<id>) are written and NOT asked in this run"
  fi
  if [ -n "${MOD_BOUNDED:-}" ]; then
    t1=$(date +%s)
    find "$4" -name 'MB_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
    echo "   in a memory that ends: the kernel answered $(find "$4" -name 'MB_*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t1 )) s"
    python3 -I "$YARD/mod_follow.py" bverdict "$TOOLS" "$OUT/o" "$4" "$1" || rc=1
  fi
  return "$rc"
}

NODE="node $(node --version) (V8 $(node -p process.versions.v8))"
echo "== the engine: $NODE"
TRAP_PLACES="$OUT/answers-node-traps.tsv" node "$TOOLS/diff_ref_node.js" "$OUT/o" "$OUT/answers-node.tsv" 10 | sed 's/^/   /' || exit 1
echo "   traps whose place the engine reported: $(wc -l < "$OUT/answers-node-traps.tsv" | tr -d ' ') ($(cut -f3 "$OUT/answers-node-traps.tsv" | sort | uniq -c | tr -s ' ' | tr '\n' ';'))"
node "$TOOLS/diff_ref_node.js" "$OUT/o/x" "$OUT/answers-x-node.tsv" 10 | sed 's/^/   the control: /' || exit 1
bad=0
judge "$NODE" "$OUT/answers-node.tsv" "$OUT/answers-x-node.tsv" "$OUT/g-node" || bad=1

if command -v wasmtime > /dev/null 2>&1; then
  WT="$(wasmtime --version)"
  echo "== the engine: $WT"
  TRAP_PLACES="$OUT/answers-wasmtime-traps.tsv" python3 -I "$TOOLS/diff_ref.py" wasmtime "$OUT/o" "$(command -v wasmtime)" "${JOBS:-4}" "$OUT/answers-wasmtime.tsv" | sed 's/^/   /' || exit 1
  echo "   traps whose place the engine reported: $(wc -l < "$OUT/answers-wasmtime-traps.tsv" | tr -d ' ') ($(cut -f3 "$OUT/answers-wasmtime-traps.tsv" | sort | uniq -c | tr -s ' ' | tr '\n' ';'))"
  python3 -I "$TOOLS/diff_ref.py" wasmtime "$OUT/o/x" "$(command -v wasmtime)" "${JOBS:-4}" "$OUT/answers-x-wasmtime.tsv" | sed 's/^/   the control: /' || exit 1
  judge "$WT" "$OUT/answers-wasmtime.tsv" "$OUT/answers-x-wasmtime.tsv" "$OUT/g-wasmtime" || bad=1
else
  echo "== wasmtime is not on PATH: one engine only"
fi
( cd "$OUT" && tar -czf mod-follow.tgz --exclude='*.vo' --exclude='*.vok' --exclude='*.vos' --exclude='*.glob' --exclude='.*.aux' o g-node $( [ -d g-wasmtime ] && echo g-wasmtime ) answers-*.tsv ) || exit 1
echo "   mod-follow.tgz: $(du -k "$OUT/mod-follow.tgz" | cut -f1) KB"
exit "$bad"
