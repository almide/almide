#!/usr/bin/env bash
# Probe only, not a gate: runtime routines whose BODY has a theorem on the
# reference run (proofs/GuardPartPrint.v, GuardPartCopy.v, GuardPartConcat.v,
# GuardPartStrEq.v, GuardPartItoa.v, GuardPartRot.v, GuardPartSay.v, GuardPartEval.v, GuardPartRepos.v,
# GuardPartBal.v, GuardPartBalExec.v, GuardPartBalRuns.v, GuardPartIns.v, GuardPartPush8.v, GuardPartMSet.v,
# GuardPartResv.v, GuardPartFuel.v, GuardPartCmp.v, GuardPartCmpOn.v, GuardPartCopyRuns.v, GuardPartGrow.v,
# GuardPartInsWhole.v, GuardPartInsFrame.v, GuardPartMNew.v, GuardPartTabRoom.v, GuardPartFirstPut.v, GuardPartInsRuns.v, GuardPartPutRuns.v, GuardPartInsState.v, GuardPartPutTwice.v, GuardPartPutSame.v, GuardPartInsStr.v, GuardFreeRun.v, GuardAllocRun.v, GuardPartFreeTop.v, GuardPartEvalTame.v, GuardPartAllocTree.v, GuardPartAllocRuns.v, GuardPartAllocGl.v, GuardPartFreeRuns.v, GuardPartHeapCalls.v, GuardPartDec.v, GuardPartPutHeap.v, GuardPartGrowHeap.v, GuardPartMNewHeap.v, GuardPartConcatHeap.v, GuardPartPutFullRuns.v, GuardPartMNewRuns.v, GuardPartGrowRuns.v, GuardPartConcatRuns.v, GuardPartAllocPop.v, GuardPartAllocGrow.v, GuardPartAsks.v, GuardPartHash.v, GuardPartHashWalk.v, GuardPartChars.v, GuardPartSHash.v, GuardPartSHashReal.v, GuardPartSHashExt.v, GuardPartBalDiff.v, GuardPartReposEx.v, GuardPartTree.v, GuardPartTreeBal.v, GuardPartTreeIns.v, GuardPartTreeTab.v, GuardPartTreeGrow.v, GuardPartTreeInv.v, GuardPartModExec.v, GuardPartModPut.v, GuardPartModBack.v, GuardPartStrictNew.v, GuardPartStrictBal.v, GuardPartStrictIns.v, GuardPartStrictPut.v, GuardPartStrictFull.v, GuardPartDecEnd.v, GuardPartStrictGrow.v, GuardPartStrictConcat.v, GuardPartHeap.v, GuardPartHeapCount.v, GuardPartHeapAlloc.v, GuardPartHeapNew.v, GuardPartHeapPut.v, GuardPartGloKept.v, GuardPartHeapConcat.v, GuardPartHeapGrow.v, GuardPartHeapDrop.v, GuardPartHeapFree.v, GuardPartInc.v, GuardPartHeapList.v, GuardPartHeapSeq.v, GuardPartHeapStart.v, GuardPartHeapWorld.v, GuardPartHeapThere.v, GuardPartReal.v, GuardPartOwnRun.v, GuardPartRunInv.v, GuardPartRoomAsk.v, GuardPartOnce.v),
# on kept modules.
#
# The four proven routines of the spine are each read into a small language of
# their own. Here the routine is the tree GuardFunction.v's `module_tree` reads
# from the module's own bytes, and the theorem is about GuardWasmRef.v's run of
# that tree: the routine that prints a line hands the host a slice inside the
# string it was called with and then a newline; the routine that copies bytes
# leaves the destination's bytes the source's and every other byte as it was;
# the routine that joins two strings leaves the first's bytes and then the
# second's past the header of what the function it called returned; the
# routine that compares two strings writes nothing and returns 1 exactly when
# the lengths and the bytes are the same; the routine that writes a number in
# decimal writes inside the twenty bytes below address 48 and nowhere else.
# The later files say the same kind of thing of more routines, each file's
# head saying what its theorem says and does NOT say: the two rotations of the
# keyed table's tree and the routine that balances a node of it (with the
# rotations followed into their own runs, and such an execution shown to be
# there); the routine a string is printed through; the routine that orders two
# strings, the one that counts a string's characters and the one that hashes
# a string's bytes (no premise); the
# routines that add an eight-byte value to a list and make room in one (under
# a premise on the allocator's answer); the hash table's put and look-up over
# its places (under the premise that the walk ends); and, a row of its own,
# the insert routine and the routine above it (a part of a frame only; with
# the table's room in the premise, GuardPartTabRoom.v, the put's writes lie in
# the block the table was asked the allocator for; and the first put into an
# empty tree has an execution, GuardPartFirstPut.v, as has the insertion on any
# node of a tree without a cycle, GuardPartInsRuns.v, and the put into such a
# table with room, GuardPartPutRuns.v; and when the comparison is the strings'
# order the state the insertion ends in is said whole, GuardPartInsState.v).
# This asks the kernel, per kept module, which of its functions ARE those trees
# (`prints_all`, `copies_all`, `concats_all`, `streqs_all`, `itoas_all`, `rots_all`, `says_print`, `bals_all`,
# `inss_whole`, `push8s_all`, `msets_whole`, `resvs_all`, `cmps_all`, `hputs_all`, `hgets_all`, `chars_all`, `shashes_all`, `mnews_all`, and of the insert routine's and the put's
# candidates `inss_string`, `msets_string`; of the candidates of the routines that call the allocator, whether
# the allocator's own body and the free routine's are the proven trees too, `msets_heap`, `push8s_heap`,
# `resvs_heap`, `mnews_heap`, `concats_heap`; of the functions that call the routine that makes an empty keyed
# table, what room they pass, `rooms_asked` and `room_counts`; of the functions named as an allocator, whether
# the memory the module starts with is a heap in the invariant, `starts_ok`; and three numbers with no statement:
# the bodies a module's code section holds, the trees read of them, and the bytes from the frontier's start to
# the end of the memory the module starts with).
# The scripts under scripts/probe-yardstick/ (part_goals.py, part_verdicts.py) choose what to ask and
# count the answers.
#
#   scripts/probe-parts.sh <dir> <kept corpus dir (m/<name>.wasm)>
#
# These files stand on the yardstick's chain (through proofs/GuardProvClosed.v):
# this is run after `scripts/probe-yardstick.sh reprov` or `judge` has compiled it
# in proofs/. PART_GOAL_SECONDS (a module's statement, default 300), JOBS,
# PART_MUTANTS (<n>: every <n>th module is asked again with one byte of every
# candidate's body changed, five ways). Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-parts.sh <dir> <kept corpus dir>}"
CORPUS="${2:?usage: scripts/probe-parts.sh <dir> <kept corpus dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
YARD="$ROOT/scripts/probe-yardstick"
PROOFS="$ROOT/proofs"
export OUT PROOFS
export LIMIT="${PART_GOAL_SECONDS:-300}"

[ -f proofs/GuardProvClosed.vo ] || { echo "proofs/GuardProvClosed.vo is not there: the yardstick's chain is compiled first (scripts/probe-yardstick.sh reprov or judge)"; exit 1; }
t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardPartPrint.v && coqc -Q . AlmideTrust GuardPartCopy.v \
        && coqc -Q . AlmideTrust GuardPartConcat.v && coqc -Q . AlmideTrust GuardPartStrEq.v \
        && coqc -Q . AlmideTrust GuardPartItoa.v && coqc -Q . AlmideTrust GuardPartRot.v \
        && coqc -Q . AlmideTrust GuardPartSay.v && coqc -Q . AlmideTrust GuardPartEval.v \
        && coqc -Q . AlmideTrust GuardPartRepos.v \
        && coqc -Q . AlmideTrust GuardPartBal.v && coqc -Q . AlmideTrust GuardPartBalExec.v \
        && coqc -Q . AlmideTrust GuardPartBalRuns.v \
        && coqc -Q . AlmideTrust GuardPartIns.v \
        && coqc -Q . AlmideTrust GuardPartPush8.v && coqc -Q . AlmideTrust GuardPartMSet.v \
        && coqc -Q . AlmideTrust GuardPartResv.v && coqc -Q . AlmideTrust GuardPartFuel.v \
        && coqc -Q . AlmideTrust GuardPartCmp.v && coqc -Q . AlmideTrust GuardPartCmpOn.v && coqc -Q . AlmideTrust GuardPartCopyRuns.v \
        && coqc -Q . AlmideTrust GuardPartGrow.v && coqc -Q . AlmideTrust GuardPartInsWhole.v \
        && coqc -Q . AlmideTrust GuardPartInsFrame.v && coqc -Q . AlmideTrust GuardPartMNew.v && coqc -Q . AlmideTrust GuardPartTabRoom.v && coqc -Q . AlmideTrust GuardPartFirstPut.v && coqc -Q . AlmideTrust GuardPartInsRuns.v && coqc -Q . AlmideTrust GuardPartPutRuns.v && coqc -Q . AlmideTrust GuardPartInsState.v && coqc -Q . AlmideTrust GuardPartPutTwice.v && coqc -Q . AlmideTrust GuardPartPutSame.v \
        && coqc -Q . AlmideTrust GuardPartInsStr.v \
        && coqc -Q . AlmideTrust GuardFreeRun.v && coqc -Q . AlmideTrust GuardAllocRun.v && coqc -Q . AlmideTrust GuardPartFreeTop.v && coqc -Q . AlmideTrust GuardPartEvalTame.v && coqc -Q . AlmideTrust GuardPartAllocTree.v && coqc -Q . AlmideTrust GuardPartAllocRuns.v && coqc -Q . AlmideTrust GuardPartAllocGl.v && coqc -Q . AlmideTrust GuardPartFreeRuns.v && coqc -Q . AlmideTrust GuardPartHeapCalls.v && coqc -Q . AlmideTrust GuardPartDec.v && coqc -Q . AlmideTrust GuardPartPutHeap.v && coqc -Q . AlmideTrust GuardPartGrowHeap.v && coqc -Q . AlmideTrust GuardPartMNewHeap.v && coqc -Q . AlmideTrust GuardPartConcatHeap.v && coqc -Q . AlmideTrust GuardPartPutFullRuns.v && coqc -Q . AlmideTrust GuardPartMNewRuns.v && coqc -Q . AlmideTrust GuardPartGrowRuns.v && coqc -Q . AlmideTrust GuardPartConcatRuns.v && coqc -Q . AlmideTrust GuardPartAllocPop.v && coqc -Q . AlmideTrust GuardPartAllocGrow.v \
        && coqc -Q . AlmideTrust GuardPartAsks.v \
        && coqc -Q . AlmideTrust GuardPartHash.v && coqc -Q . AlmideTrust GuardPartHashWalk.v && coqc -Q . AlmideTrust GuardPartChars.v && coqc -Q . AlmideTrust GuardPartSHash.v \
        && coqc -Q . AlmideTrust GuardWasmRefDiff.v && coqc -Q . AlmideTrust GuardPartSHashReal.v && coqc -Q . AlmideTrust GuardPartSHashExt.v \
        && coqc -Q . AlmideTrust GuardPartBalDiff.v && coqc -Q . AlmideTrust GuardPartReposEx.v \
        && coqc -Q . AlmideTrust GuardPartTree.v && coqc -Q . AlmideTrust GuardPartTreeBal.v && coqc -Q . AlmideTrust GuardPartTreeIns.v && coqc -Q . AlmideTrust GuardPartTreeTab.v && coqc -Q . AlmideTrust GuardPartTreeGrow.v && coqc -Q . AlmideTrust GuardPartTreeInv.v && coqc -Q . AlmideTrust GuardPartModExec.v && coqc -Q . AlmideTrust GuardPartModPut.v && coqc -Q . AlmideTrust GuardPartModBack.v && coqc -Q . AlmideTrust GuardPartModMono.v && coqc -Q . AlmideTrust GuardPartGloModule.v && coqc -Q . AlmideTrust GuardPartStrictNew.v && coqc -Q . AlmideTrust GuardPartStrictBal.v && coqc -Q . AlmideTrust GuardPartStrictIns.v && coqc -Q . AlmideTrust GuardPartStrictPut.v && coqc -Q . AlmideTrust GuardPartStrictFull.v && coqc -Q . AlmideTrust GuardPartDecEnd.v && coqc -Q . AlmideTrust GuardPartStrictGrow.v && coqc -Q . AlmideTrust GuardPartStrictConcat.v && coqc -Q . AlmideTrust GuardPartHeap.v && coqc -Q . AlmideTrust GuardPartHeapCount.v && coqc -Q . AlmideTrust GuardPartHeapAlloc.v && coqc -Q . AlmideTrust GuardPartHeapNew.v && coqc -Q . AlmideTrust GuardPartHeapPut.v && coqc -Q . AlmideTrust GuardPartGloKept.v && coqc -Q . AlmideTrust GuardPartHeapConcat.v && coqc -Q . AlmideTrust GuardPartHeapGrow.v && coqc -Q . AlmideTrust GuardPartHeapDrop.v && coqc -Q . AlmideTrust GuardPartHeapFree.v && coqc -Q . AlmideTrust GuardPartInc.v && coqc -Q . AlmideTrust GuardPartHeapList.v && coqc -Q . AlmideTrust GuardPartHeapSeq.v && coqc -Q . AlmideTrust GuardPartSegs.v && coqc -Q . AlmideTrust GuardPartHeapStart.v && coqc -Q . AlmideTrust GuardPartHeapWorld.v && coqc -Q . AlmideTrust GuardPartReadOnly.v && coqc -Q . AlmideTrust GuardPartLeaves.v && coqc -Q . AlmideTrust GuardPartLeafSteps.v && coqc -Q . AlmideTrust GuardPartShareRead.v && coqc -Q . AlmideTrust GuardPartShareAsk.v && coqc -Q . AlmideTrust GuardPartOwnShape.v && coqc -Q . AlmideTrust GuardPartTrail.v && coqc -Q . AlmideTrust GuardPartTrailWide.v && coqc -Q . AlmideTrust GuardPartTrailRef.v && coqc -Q . AlmideTrust GuardPartTrailCall.v && coqc -Q . AlmideTrust GuardPartWithin.v && coqc -Q . AlmideTrust GuardPartAllocEnd.v && coqc -Q . AlmideTrust GuardPartEnd.v && coqc -Q . AlmideTrust GuardPartBounded.v && coqc -Q . AlmideTrust GuardPartBoundedFirst.v && coqc -Q . AlmideTrust GuardPartBoundedOwn.v && coqc -Q . AlmideTrust GuardPartHeapThere.v && coqc -Q . AlmideTrust GuardPartReal.v && coqc -Q . AlmideTrust GuardPartOwnRun.v && coqc -Q . AlmideTrust GuardPartRefRun.v && coqc -Q . AlmideTrust GuardPartCallRun.v && coqc -Q . AlmideTrust GuardPartCallCount.v && coqc -Q . AlmideTrust GuardPartWithinRun.v && coqc -Q . AlmideTrust GuardPartRunInv.v && coqc -Q . AlmideTrust GuardPartRoomAsk.v && coqc -Q . AlmideTrust GuardPartOnce.v) > "$OUT/coqc-part.log" 2>&1; then
  echo "one of the routine files (the list the line above compiles, in order) does not compile:"; tail -n 60 "$OUT/coqc-part.log"; exit 1
fi
echo "== the routine files of proofs/ (every file the line above compiles, in order: GuardPartPrint.v to GuardPartOnce.v, GuardFreeRun.v and GuardAllocRun.v among them) compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
echo "   what their closing theorems stand on (their number, checked below: $(grep -c 'Closed under the global context' "$OUT/coqc-part.log")) (\`Print Assumptions\`: per routine its theorem, the theorem of a module's function, and the soundness of the list -- print_hands, copy_ends, concat_ends, streq_ends, itoa_ends, ...; the decimal routine's digits under the one hypothesis that the remainder instruction is the remainder, itoa_digits and module_itoa_digits; the rotations' rot_ends, rot_halts, rot_frame, rot_words and their three of a module; the say routine's say_hands, say_halts and its two of a module; the run without fuel's run_evals and evals_run; the balancing routine's bal_ends, bal_halts and its two of a module, and with its two rotations FOLLOWED (an execution in which a call is a run of the function called) bal_turns and bals_all_turns; the insert routine's ins_ends, ins_halts and its two of a module, and with its calls followed however deep, under the premise that the child words of the table's slots hold numbers no greater than its count, where it writes: ins_frame and inss_whole_frame, and the same of the keyed table's put with the root word in the premise, the premise kept: mset_frame, msets_whole_frame, and of the table it grows into, grown_tab_ok; the empty tree's mnew_ends, mnew_halts, its two of a module, and that the table it makes meets that premise, new_tab_ok; the same with the table's ROOM in the premise (the count no more than the room, the room one or more), where the put then writes only inside the block the table was asked the allocator for, on the path with room and on the path that grows, and the table made with a room of one or more meeting it: mset_room, msets_whole_room and new_tab_room; that the FIRST put into a table whose tree is empty HAS an execution following its call of the insert routine, and the state it ends in -- root 1, count 1, slot 1 the entry with no children and the height 1, no other byte written: first_put_runs, first_put_words, and of a module's function on the table the empty-tree routine makes, fresh_first_put; that the insertion on ANY node has an execution following the comparison, itself and the balancing routine, under the premise that the table's child words lead round in no cycle (a number for every slot, smaller at each child), with the globals at its three calls: ins_glo, ins_runs, and of a module's insert routine whose comparison is the strings' order, inss_string_runs; and the same of the put into a table that has room, with the table's room kept and no byte outside its block written at the end of the execution that is there: put_room_runs and msets_string_room_runs; THE STATE the insertion ends in, said whole when the comparison is the strings' order -- the memory and the slot returned are a function, ins_fun, of the state entered, in every execution that follows its calls, so two such executions end the same -- ins_state_at, ins_same, the same of the put, mset_state, and of a module's functions inss_string_state and msets_string_state; that the premise of no cycle is not empty -- two puts into a table just made, with a room of two or more, both have an execution: second_put_runs and fresh_two_puts; that two executions of a put with room, from the same state, end the same: mset_same_room and msets_string_same_room; the same theorems from ONE row of the kernel's own list of an insert routine (a put) whose comparison is the strings' order: inss_str_state and msets_str_state; the sizes the eight-byte add and the make-room ask for, p8_asks and rv_asks, the elements as the list held them on entry, p8_grown_entry and rv_grown_entry, and what the strings' order is decided by, cmp_val_ext; that the hash table's walk comes to a place it stops at when the mask is a power of two less one and some place holds the key or 0, walk_comes, hput_runs_room and hget_runs_room, and that a look-up in the memory a put leaves finds the value put, get_after_put and hget_res_after_put; two bodies that are not the shipped bytes and that the comparison up to start bytes answers true for, computed, long_index and tail_call; and the same four each of the eight-byte add, the keyed table's put and the list's make-room; the fuel's run_mono, run_one, loop_forward, run_free_then, run_free_stop and run_block_then; the strings' order's cmp_runs, cmp_ends and its two of a module, the same entered on any stack, cmp_runs_on and cmp_ends_on, and a followed call of it, call_cmp; the count of a string's characters' chars_runs, chars_ends and its two of a module; the hash of a string's bytes' shash_runs, shash_ends and its two of a module, and with the engines' meaning of the two operations sh_val_real and module_shash_real; that the count of characters and, with the engines' meaning, the hash are decided by the string's length word and its bytes below that length, whatever else the memory holds: chars_val_ext and rval_ext; and that the lists asked together, the module read once, are the lists: all_print, all_bal, all_ins, all_shash, all_mnew, all_insstr):"
grep -n 'Closed under the global context\|Axioms:' "$OUT/coqc-part.log" | sed 's/^/   /'
if grep -q 'Axioms:' "$OUT/coqc-part.log" || [ "$(grep -c 'Closed under the global context' "$OUT/coqc-part.log")" -ne 542 ]; then
  echo "an assumption is printed, or a closing theorem is missing"; tail -n 20 "$OUT/coqc-part.log"; exit 1
fi
# PART_COMPILE_ONLY: a run that asks no statement of the routines (the files are compiled for the steps after)
if [ -n "${PART_COMPILE_ONLY:-}" ]; then
  echo "== compiled only (PART_COMPILE_ONLY): no statement of the routines is written or asked in this run"
  exit 0
fi

SPECS=()
while IFS= read -r w; do
  SPECS+=("$(basename "${w%.wasm}")=$w")
done < <(find "$CORPUS/m" -name '*.wasm' | sort)
echo "== kept modules: ${#SPECS[@]}"
[ "${#SPECS[@]}" -gt 0 ] || { echo "nothing to ask"; exit 1; }
mkdir -p "$OUT/part"
python3 -I "$YARD/part_goals.py" "$TOOLS" "$OUT/part" ${PART_MUTANTS:+--mutants=$PART_MUTANTS} ${PART_START_ALL:+--start-all} "${SPECS[@]}" | sed 's/^/   /' || exit 1

one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  t1=$(date +%s)
  timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one

[ -n "$(find "$OUT/part" -maxdepth 1 -name 'PT_*.v' | head -n 1)" ] || { echo "no statement was written"; exit 1; }
t0=$(date +%s)
find "$OUT/part" -maxdepth 1 -name 'PT_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
echo "== the kernel answered in $(( $(date +%s) - t0 )) s"
# The answers are packed whatever the verdicts say. A control that was not refused is written to
# <dir>/part-verdicts.rc and does NOT stop this script: the run that calls it sums first and fails at its
# last step (.github/workflows/probe-yardstick-reprov.yml), so that the tables are not lost with it.
python3 -I "$YARD/part_verdicts.py" "$OUT/part"; vrc=$?
( cd "$OUT" && tar -czf part-answers.tgz --exclude='*.v' --exclude='*.vo' --exclude='*.vok' --exclude='*.vos' --exclude='*.glob' --exclude='.*.aux' part ) || exit 1
echo "   part-answers.tgz: $(du -k "$OUT/part-answers.tgz" | cut -f1) KB"
echo "$vrc" > "$OUT/part-verdicts.rc"
[ "$vrc" -eq 0 ] || echo "!! NOT EVERY CONTROL CHANGE WAS REFUSED (part_verdicts.py answered $vrc): the run fails at its last step"
