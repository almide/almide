#!/usr/bin/env bash
# FOUR FAMILIES OF STATEMENTS THAT REQUIRE A MODULE'S OTHER COMPILED STATEMENTS.
#
#   scripts/probe-kinds.sh <dir> [<seconds the kernel may take in all>]
#
# <dir> is the directory scripts/probe-yardstick.sh (judge or reprov) and scripts/probe-parts.sh wrote
# their statements in, in THIS job: <dir>/prov holds a module's statement of the fifth rule (PV_<n>.v,
# compiled: its kernel computed and accepted the lists `ASKS`, and `stated` is the proposition it
# accepted), <dir>/part its statement of the routines (PT_<m>.v, compiled: its kernel computed the answers
# `ANS`).
#
# (1) AN EXECUTION, COMPUTED (scripts/probe-yardstick/run_goals.py, RV_<n>.v; proofs/GuardPartOwnRun.v).
#     Per module whose statement of the fifth rule counted an exported function of the wider shape that
#     holds a store: the kernel computes which of the functions the module exports run, from the state
#     the module starts in and with every local 0, to a state with the allocator's premises holding at
#     each call of it; and `own_runs_e_chain` says of each, with no premise left, that the state it ends in
#     is one the chain comes to from the module's start and that the heap's invariant holds in it. The kernel
#     also compares the frontier each execution ends with with the pages the module starts with, and
#     `own_runs_within` (proofs/GuardPartWithinRun.v) says of those within: every store of the function's own
#     tree, in that execution, writes within those pages.
#     scripts/probe-yardstick/run_verdicts.py sums.
#
# (2) THE FIFTH RULE'S LISTS AGAINST THE KINDS OF WHAT IS CALLED (kind_goals.py, KV_<n>.v;
#     proofs/GuardPartOnce.v's `own_kinds`). Per module: the stores of the code, each store once, by what
#     the fifth rule's statement says of its address; the trees of the code that hold a store, and those a
#     theorem is about; the functions kept outside the shape by a call of another function, by what that
#     function is. Last, `own_reach`: how far a rule that follows calls into functions of the code could
#     reach, at eight levels of what a function may hold (an upper bound; no theorem is about those
#     functions). kind_verdicts.py sums the answers and compares, per module, the numbers two statements
#     both give.
#
# (3) AN EXECUTION THAT MEETS THE ENTRY CONDITION, COMPUTED (ref_goals.py, RW_<n>.v; proofs/GuardPartRefRun.v).
#     Per module whose statement of (2) counted a tree of proofs/GuardPartTrailRef.v's shape `own_ref`: from
#     the state the module starts in the module's own allocator is run for a block, and each such function
#     entered with the pointer it answered in every parameter; `ref_runs_closed` says of each that runs so to
#     a state, with no premise left, that the state is one of the chain. Written AFTER (2) is answered (it
#     reads which modules to ask from those answers) and asked with what is left of the clock.
#     ref_verdicts.py sums.
#
# (4) A CALLER'S EXECUTION THROUGH ITS CALLEES, COMPUTED (call_goals.py, CW_<n>.v; proofs/GuardPartCallRun.v).
#     Per module: of each listed function that calls functions of the shape of (3) or of the wider shape -- a
#     first test of the tree alone picks which are asked --, the kernel computes the execution of (3) with the
#     premises of proofs/GuardPartTrailCall.v's `own_call_chain`, those along each called function's own
#     execution among them; `call_runs_closed` says of each that runs so to a state, with no premise left and
#     NONE ASKED OF THE STATE A CALLED FUNCTION IS ENTERED IN, that the state is one of the chain. Asked last,
#     with what is left of the clock. call_verdicts.py sums.
#
# A statement that stands on an assumption, or a module where two statements disagree, is written to
# <dir>/kind-verdicts.rc and does NOT stop this script: the run that calls it sums first.
#
# The step has ONE CLOCK (the second argument, 1800 s when not given), the families asked in that order: a
# statement the kernel has not answered when it runs out is counted "not answered", and the sums are of
# the modules answered. That is printed. Within a family the statements are asked in the order of their
# numbers.
#
# CALL_ONLY=1: only family (4) is written and asked, with the whole clock (a run that spreads it over
# several jobs: the family alone takes the kernel some forty hours over the kept modules). CALL_SHARD=<i>/<n>:
# of its statements, only those whose number leaves i when divided by n are asked here; the sums then say
# how many statements were another job's. CALL_LABELS=<regular expression>: only the statements of the modules whose
# name (the second column of <dir>/call/index.tsv) matches are asked -- a choice of what to ask, as every proposal is.
#
# Needs coqc, and the proof files compiled where the two steps before left them.
set -u
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-kinds.sh <dir> [<seconds>]}"
OUT="$(cd "$OUT" && pwd)"
BUDGET="${2:-1800}"
YARD="$ROOT/scripts/probe-yardstick"
PROOFS="$ROOT/proofs"
export OUT PROOFS
export LIMIT_RUN="${RUN_GOAL_SECONDS:-600}"
export LIMIT_KIND="${KIND_GOAL_SECONDS:-120}"

[ -f proofs/GuardPartOnce.vo ] || { echo "proofs/GuardPartOnce.vo is not there: scripts/probe-parts.sh compiles it first"; exit 1; }
[ -f proofs/GuardPartOwnRun.vo ] || { echo "proofs/GuardPartOwnRun.vo is not there: scripts/probe-parts.sh compiles it first"; exit 1; }
[ -f proofs/GuardPartRefRun.vo ] || { echo "proofs/GuardPartRefRun.vo is not there: scripts/probe-parts.sh compiles it first"; exit 1; }
[ -f proofs/GuardPartWithinRun.vo ] || { echo "proofs/GuardPartWithinRun.vo is not there: scripts/probe-parts.sh compiles it first"; exit 1; }
[ -f proofs/GuardPartCallRun.vo ] || { echo "proofs/GuardPartCallRun.vo is not there: scripts/probe-parts.sh compiles it first"; exit 1; }
[ -f proofs/GuardPartCallCount.vo ] || { echo "proofs/GuardPartCallCount.vo is not there: scripts/probe-parts.sh compiles it first"; exit 1; }
[ -s "$OUT/prov/index.tsv" ] || { echo "$OUT/prov/index.tsv is not there: no statement of the fifth rule was written in this job"; exit 1; }
# KIND_HEAP=<the kept modules' directory>: a run WITHOUT statements of the routines. The statements of (2) then
# hand the kernel the tool's candidates for the five routines and the kernel computes the five heap lists of
# them itself (kind_goals.py --heap; proofs/GuardPartOnce.v's `own_trio_heap`), and no number is compared with
# a statement of the routines (there is none).
mkdir -p "$OUT/run" "$OUT/kind" "$OUT/ref" "$OUT/call" "$OUT/part"
if [ -n "${CALL_ONLY:-}" ]; then
  : # the first two families are neither written nor asked
elif [ -n "${KIND_HEAP:-}" ]; then
  python3 -I "$YARD/run_goals.py" "$OUT/prov" "$OUT/run" | sed 's/^/   /' || exit 1
  python3 -I "$YARD/kind_goals.py" "$OUT/prov" - "$OUT/kind" --heap "$ROOT/scripts/probe-path-rule" "$KIND_HEAP" | sed 's/^/   /' || exit 1
else
  python3 -I "$YARD/run_goals.py" "$OUT/prov" "$OUT/run" | sed 's/^/   /' || exit 1
  [ -s "$OUT/part/index.tsv" ] || { echo "$OUT/part/index.tsv is not there: no statement of the routines was written in this job"; exit 1; }
  python3 -I "$YARD/kind_goals.py" "$OUT/prov" "$OUT/part" "$OUT/kind" | sed 's/^/   /' || exit 1
fi

one() {
  local v="$1" c t1 rc limit
  c="${v%.v}"
  case "$(basename "$v")" in RV_*|RW_*|CW_*) limit="$LIMIT_RUN" ;; *) limit="$LIMIT_KIND" ;; esac
  t1=$(date +%s)
  # the two families' compiled statements are libraries without a prefix: their directories map to the empty one
  timeout "$limit" coqc -noglob -Q "$PROOFS" AlmideTrust -Q "$OUT/prov" "" -Q "$OUT/part" "" "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
every() {
  { find "$OUT/run" -maxdepth 1 -name 'RV_*.v' | sort; find "$OUT/kind" -maxdepth 1 -name 'KV_*.v' | sort; } \
    | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
}
thirds() {
  find "$OUT/ref" -maxdepth 1 -name 'RW_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
}
fourths() {
  find "$OUT/call" -maxdepth 1 -name 'CW_*.v' | sort \
    | awk -v s="${CALL_SHARD:-0/1}" 'BEGIN { split(s, a, "/") } { n = $0; sub(/.*CW_0*/, "", n); sub(/\.v$/, "", n); if ((n + 0) % a[2] == a[1] + 0) print }' \
    | while IFS= read -r v; do
        if [ -z "${CALL_LABELS:-}" ]; then echo "$v"; continue; fi
        g="$(basename "$v" .v)"
        [ "$(awk -F'\t' -v g="$g" '$1 == g { print $2 }' "$OUT/call/index.tsv" | grep -c -E "$CALL_LABELS")" -gt 0 ] && echo "$v"
      done \
    | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
}
export -f one every thirds fourths

if [ -n "${CALL_ONLY:-}" ]; then
  python3 -I "$YARD/call_goals.py" "$OUT/prov" "$OUT/call" | sed 's/^/   /' || exit 1
  t0=$(date +%s)
  timeout "$BUDGET" bash -c fourths; trc4=$?
  echo "== the kernel answered in $(( $(date +%s) - t0 )) s (the step's clock: $BUDGET s$([ "$trc4" -eq 124 ] && echo '; IT RAN OUT: the statements not answered are counted so below'); only the fourth family was asked, of its statements those of job ${CALL_SHARD:-0/1})"
  python3 -I "$YARD/call_verdicts.py" "$OUT/call"; crc=$?
  ( cd "$OUT" && tar -czf call-answers.tgz --exclude='*.v' --exclude='*.vo' --exclude='*.vok' --exclude='*.vos' --exclude='*.glob' --exclude='.*.aux' call ) || exit 1
  echo "   call-answers.tgz: $(du -k "$OUT/call-answers.tgz" | cut -f1) KB"
  echo "$crc" > "$OUT/kind-verdicts.rc"
  exit 0
fi

t0=$(date +%s)
timeout "$BUDGET" bash -c every; trc=$?
# the third family: which modules to ask is read from what the second answered
python3 -I "$YARD/ref_goals.py" "$OUT/kind" "$OUT/prov" "$OUT/ref" | sed 's/^/   /' || exit 1
left=$(( BUDGET - ( $(date +%s) - t0 ) ))
trc3=0
if [ "$left" -ge 30 ]; then timeout "$left" bash -c thirds; trc3=$?; else trc3=124; fi
# the fourth family: every module with a stated proposition, with what is left of the clock
python3 -I "$YARD/call_goals.py" "$OUT/prov" "$OUT/call" | sed 's/^/   /' || exit 1
left=$(( BUDGET - ( $(date +%s) - t0 ) ))
trc4=0
if [ "$left" -ge 30 ]; then timeout "$left" bash -c fourths; trc4=$?; else trc4=124; fi
echo "== the kernel answered in $(( $(date +%s) - t0 )) s (the step's clock: $BUDGET s$([ "$trc" -eq 124 ] || [ "$trc3" -eq 124 ] || [ "$trc4" -eq 124 ] && echo '; IT RAN OUT: the statements not answered are counted so below'))"
python3 -I "$YARD/run_verdicts.py" "$OUT/run" "$OUT/prov"; rrc=$?
if [ -n "${KIND_HEAP:-}" ]; then python3 -I "$YARD/kind_verdicts.py" "$OUT/kind" "$OUT/prov"; krc=$?
else python3 -I "$YARD/kind_verdicts.py" "$OUT/kind" "$OUT/prov" "$OUT/part"; krc=$?; fi
python3 -I "$YARD/ref_verdicts.py" "$OUT/ref"; frc=$?
python3 -I "$YARD/call_verdicts.py" "$OUT/call"; crc=$?
( cd "$OUT" && tar -czf kind-answers.tgz --exclude='*.v' --exclude='*.vo' --exclude='*.vok' --exclude='*.vos' --exclude='*.glob' --exclude='.*.aux' run kind ref call ) || exit 1
echo "   kind-answers.tgz: $(du -k "$OUT/kind-answers.tgz" | cut -f1) KB"
vrc=$(( rrc > krc ? rrc : krc ))
vrc=$(( vrc > frc ? vrc : frc ))
vrc=$(( vrc > crc ? vrc : crc ))
echo "$vrc" > "$OUT/kind-verdicts.rc"
[ "$vrc" -eq 0 ] || echo "!! A STATEMENT STANDS ON AN ASSUMPTION, OR TWO STATEMENTS OF A MODULE DISAGREE (run_verdicts.py answered $rrc, kind_verdicts.py $krc, ref_verdicts.py $frc, call_verdicts.py $crc): the run fails at its last step"
exit 0
