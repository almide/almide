#!/usr/bin/env bash
# Probe only, not a gate: the release routines the emitter writes per type, read
# as ONE family of trees (proofs/StructuralDrop.v), on kept modules.
#
# proofs/check-shipped-routines.sh has the kernel read four routines of every
# shipped module as the proven trees (`$inc`, `$dec_flat`, `$free`, `$alloc`).
# A type whose blocks hold other blocks gets a routine of its own: the five
# statements of `$dec_flat`, with the children handed on in front of the free.
# This asks the kernel, per kept module, which of its functions are such
# bodies (`release_ok`), in the same file that shows the module's own `dec` and
# `free` to be the proven ones. The scripts under scripts/probe-yardstick/
# (drop_goals.py, drop_verdicts.py) choose what to ask and count the answers.
#
#   scripts/probe-drop-family.sh <dir> <kept corpus dir (m/<name>.wasm, m/<name>.proved)>
#
# DROP_GOAL_SECONDS (a module's statement, default 300), JOBS, DROP_MUTANTS (set: the control
# of bodies with one byte changed). Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-drop-family.sh <dir> <kept corpus dir>}"
CORPUS="${2:?usage: scripts/probe-drop-family.sh <dir> <kept corpus dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
YARD="$ROOT/scripts/probe-yardstick"
PROOFS="$ROOT/proofs"
export OUT PROOFS
export LIMIT="${DROP_GOAL_SECONDS:-300}"

t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust Subset.v && coqc -Q . AlmideTrust OwnershipChecker.v \
      && coqc -Q . AlmideTrust RuntimeModel.v && coqc -Q . AlmideTrust LargeList.v \
      && coqc -Q . AlmideTrust LargeTree.v && coqc -Q . AlmideTrust StructuralRuntime.v \
      && coqc -Q . AlmideTrust StructuralAlloc.v && coqc -Q . AlmideTrust StructuralDecode.v \
      && coqc -Q . AlmideTrust StructuralShipped.v \
      && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardSigs.v \
      && coqc -Q . AlmideTrust GuardModule.v) > "$OUT/coqc-drop.log" 2>&1; then
  echo "the files the release family stands on do not compile:"; tail -n 60 "$OUT/coqc-drop.log"; exit 1
fi
# the family's own two files apart, so that what THEY print of their assumptions is read alone
if ! (cd proofs && coqc -Q . AlmideTrust StructuralDrop.v && coqc -Q . AlmideTrust StructuralDropClosed.v \
        && coqc -Q . AlmideTrust StructuralDropLayout.v) > "$OUT/coqc-drop-own.log" 2>&1; then
  echo "proofs/StructuralDrop.v, StructuralDropClosed.v or StructuralDropLayout.v does not compile:"; tail -n 60 "$OUT/coqc-drop-own.log"; exit 1
fi
echo "== the spine's routine files, proofs/StructuralDrop.v, StructuralDropClosed.v and StructuralDropLayout.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
echo "   what the family's eight closing theorems stand on (\`Print Assumptions\`: release_ok_sound, release_unique_quiet, release_shared_realizes_rt_dec, release_all_sound, release_unique_layout, release_layout_sound, layouts_all_sound, recorded_all_sound):"
grep -n 'Closed under the global context\|Axioms:' "$OUT/coqc-drop-own.log" | sed 's/^/   /'
if grep -q 'Axioms:' "$OUT/coqc-drop-own.log" || [ "$(grep -c 'Closed under the global context' "$OUT/coqc-drop-own.log")" -ne 8 ]; then
  echo "an assumption is printed, or a closing theorem is missing"; tail -n 20 "$OUT/coqc-drop-own.log"; exit 1
fi

SPECS=()
while IFS= read -r w; do
  n="$(basename "${w%.wasm}")"
  [ -f "${w%.wasm}.proved" ] || continue
  SPECS+=("$n=$w,${w%.wasm}.proved")
done < <(find "$CORPUS/m" -name '*.wasm' | sort)
echo "== kept modules with a dump of their proven routines: ${#SPECS[@]} of $(find "$CORPUS/m" -name '*.wasm' | wc -l | tr -d ' ')"
[ "${#SPECS[@]}" -gt 0 ] || { echo "nothing to ask"; exit 1; }
mkdir -p "$OUT/drop"
# DROP_MUTANTS: every candidate is also asked about with one byte of its body changed, eight ways
# (drop_goals.py --mutants): a control of what `release_ok` refuses and of what it does not look at
python3 -I "$YARD/drop_goals.py" "$TOOLS" "$OUT/drop" ${DROP_MUTANTS:+--mutants} "${SPECS[@]}" | sed 's/^/   /' || exit 1

one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  t1=$(date +%s)
  timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one

# A control before the answers are read: the first module's statement with the
# free's index changed by one must NOT compile (its `dec` then frees through
# another function than the one named, and `dec_ok` is refused).
first="$(find "$OUT/drop" -maxdepth 1 -name 'DR_*.v' | sort | head -n 1)"
[ -n "$first" ] || { echo "no statement was written"; exit 1; }
mkdir -p "$OUT/ctl-drop"
awk '/^Definition FR : Z := / { n = $6; sub(/\.$/, "", n); print "Definition FR : Z := " (n + 1) "."; next } { print }' "$first" > "$OUT/ctl-drop/Forged.v"
grep -q '^Definition FR : Z := ' "$OUT/ctl-drop/Forged.v" && ! cmp -s "$first" "$OUT/ctl-drop/Forged.v" || { echo "the control's statement was not made"; exit 1; }
timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$OUT/ctl-drop/Forged.v" > "$OUT/ctl-drop/Forged.log" 2>&1; forged=$?
cp "$first" "$OUT/ctl-drop/Honest.v"
timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$OUT/ctl-drop/Honest.v" > "$OUT/ctl-drop/Honest.log" 2>&1; honest=$?
echo "== the control: $(basename "$first") as written ended with $honest (0: accepted); with the free's index changed by one, with $forged (not 0: refused)"
if [ "$honest" -ne 0 ] || [ "$forged" -eq 0 ]; then echo "THE CONTROL FAILED"; tail -n 12 "$OUT/ctl-drop/Forged.log"; exit 1; fi

t0=$(date +%s)
find "$OUT/drop" -maxdepth 1 -name 'DR_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
echo "== the kernel answered in $(( $(date +%s) - t0 )) s"
python3 -I "$YARD/drop_verdicts.py" "$OUT/drop" || exit 1
( cd "$OUT" && tar -czf drop-answers.tgz --exclude='*.v' --exclude='*.vo' --exclude='*.vok' --exclude='*.vos' --exclude='*.glob' --exclude='.*.aux' drop ) || exit 1
echo "   drop-answers.tgz: $(du -k "$OUT/drop-answers.tgz" | cut -f1) KB"
