#!/usr/bin/env bash
# Probe only, not a gate: does the kernel's path rule (proofs/GuardPath.v)
# tell the module a fixed compiler emits from the module the same compiler
# emits with a historical memory bug put back?
#
# For each replay patch (the ones scripts/probe-replay-history.sh runs), the
# bug's own reproduction is emitted twice, by the unpatched compiler and by
# the compiler with the patch applied. Every load, store, `memory.copy` and
# `memory.fill` of both modules is cut with the longest run of its function
# before it that the rule reads (scripts/probe-path-rule/cut_paths.py,
# untrusted: it only proposes), and the kernel is asked, per access and per
# range (the bytes written, the bytes read), for a proof that the range lies
# in the payload of a block the cutter guessed: one a local holds, by its
# length word, or one the path allocated, by the size asked for. A range is
# `proved` when the file with one of its statements compiles.
#
#   scripts/probe-replay-path-rule.sh <out-dir>      (ONLY="<patch name> ..." to select)
#
# Writes <out-dir>/summary.tsv (replay, module, sha, ranges, proved, proved
# but not carried, not proved, no guess, header words, out of time, accesses
# with no path) and <out-dir>/<replay>.ranges.tsv. Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-replay-path-rule.sh <out-dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
T="${CARGO_TARGET_DIR:-$PWD/target}/debug"
TOOLS="$ROOT/scripts/probe-path-rule"
PROOFS="$ROOT/proofs"
export PROOFS
export LIMIT="${PATH_GOAL_SECONDS:-300}"

t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
      && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardPathShipped.v \
      && coqc -Q . AlmideTrust GuardAcquire.v && coqc -Q . AlmideTrust GuardView.v \
      && coqc -Q . AlmideTrust GuardField.v && coqc -Q . AlmideTrust GuardTag.v \
      && coqc -Q . AlmideTrust GuardRelease.v) > "$OUT/coqc.log" 2>&1; then
  echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
fi
echo "== proofs/GuardPath.v, GuardPathShipped.v, GuardAcquire.v and GuardView.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
grep -n -B1 -A2 'Closed under the global context\|Axioms:' "$OUT/coqc.log" | tail -n 12

build() { cargo build -q -p almide-wasm --example emit_structural_bundle; }
emit() {
  mkdir -p "$2"
  "$T/examples/emit_structural_bundle" "$1" --anchors "$2/a.anchors" > "$2/a.bundle" 2> "$2/producer.err"
}
one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  t1=$(date +%s)
  timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one

: > "$OUT/summary.tsv"
build || { echo "the unpatched tree does not build"; exit 1; }
# DRILL_DIRS="<dir> ...": instead of the replayed bugs, the re-injection
# drills of proofs/fixtures/<dir>/reinject/ (each a patch and a program of the
# same name, written to test the byte-level check). A drill is named
# <dir>.<patch name>.
if [ -n "${DRILL_DIRS:-}" ]; then
  PATCHES=()
  for d in $DRILL_DIRS; do
    for p in proofs/fixtures/"$d"/reinject/*.patch; do [ -f "$p" ] && PATCHES+=("$p"); done
  done
else
  PATCHES=(proofs/fixtures/heap-check/reinject/*.patch proofs/fixtures/history-replay/*.patch)
fi
for p in "${PATCHES[@]}"; do
  if [ -n "${DRILL_DIRS:-}" ]; then
    name="$(basename "$(dirname "$(dirname "$p")")").$(basename "$p" .patch)"
    repro="${p%.patch}.almd"
  else
    name="$(basename "$p" .patch)"
    issue="${name%%-*}"
    repro="$(ls proofs/fixtures/heap-check/reinject/"$issue"-*.almd 2>/dev/null | head -1)"
  fi
  case " ${ONLY:-$name} " in *" $name "*) ;; *) continue ;; esac
  [ -f "$repro" ] || { echo "== $name: no reproduction"; continue; }
  if ! git apply --check "$p" 2>/dev/null; then
    echo "== $name ($p): the patch no longer applies"
    continue
  fi
  echo "== $name ($p) on $repro"
  if ! emit "$repro" "$OUT/$name.base"; then
    echo "   unpatched: the producer refused: $(head -2 "$OUT/$name.base/producer.err" | cut -c1-300 | tr '\n' ' ')"
    continue
  fi
  git apply "$p"
  if build 2> "$OUT/$name.build.err"; then
    if ! emit "$repro" "$OUT/$name.bug"; then
      echo "   defect put back: the producer refused: $(head -2 "$OUT/$name.bug/producer.err" | cut -c1-300 | tr '\n' ' ')"
      git apply -R "$p"
      continue
    fi
  else
    echo "   defect put back: does not build ; $(grep -m3 -E '^error' "$OUT/$name.build.err" | cut -c1-300 | tr '\n' ' ')"
    git apply -R "$p"
    continue
  fi
  git apply -R "$p"
  if cmp -s "$OUT/$name.base/a.anchors.wasm" "$OUT/$name.bug/a.anchors.wasm"; then echo "   module: same bytes as unpatched"; else echo "   module: bytes DIFFER from unpatched"; fi
  G="$OUT/$name.goals"
  mkdir -p "$G"
  # the one function a path may call: the anchor file's `alloc` line
  abase="$(awk '$1 == "alloc" { print $2 }' "$OUT/$name.base/a.anchors")"
  abug="$(awk '$1 == "alloc" { print $2 }' "$OUT/$name.bug/a.anchors")"
  echo "   allocator index: unpatched ${abase:-none}, defect ${abug:-none}"
  python3 -I "$TOOLS/cut_paths.py" "$OUT/$name.base/a.anchors.wasm" "${abase:--}" > "$OUT/$name.base.cut" || { echo "   the cutter failed on the unpatched module"; continue; }
  python3 -I "$TOOLS/cut_paths.py" "$OUT/$name.bug/a.anchors.wasm" "${abug:--}" > "$OUT/$name.bug.cut" || { echo "   the cutter failed on the defect module"; continue; }
  python3 -I "$TOOLS/path_goals.py" "$G" "unpatched=$OUT/$name.base.cut" "defect=$OUT/$name.bug.cut" | sed 's/^/   /'
  t1=$(date +%s)
  find "$G" -maxdepth 1 -name 'P_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "   the kernel answered in $(( $(date +%s) - t1 )) s"
  python3 -I "$TOOLS/path_verdicts.py" "$G" "$OUT/$name.ranges.tsv" --replay "$name" \
    "unpatched=$(sha256sum < "$OUT/$name.base/a.anchors.wasm" | cut -c1-12)" \
    "defect=$(sha256sum < "$OUT/$name.bug/a.anchors.wasm" | cut -c1-12)" \
    "$OUT/summary.tsv" | sed 's/^/   /'
  # The defect module's statements the kernel did not accept, in full (at most
  # six): `not proved` does not say a statement is false, and a reader who
  # wants to show one false needs its bytes.
  if [ -s "$OUT/$name.ranges.tsv.lost" ]; then
    head -n 6 "$OUT/$name.ranges.tsv.lost" | while IFS= read -r g; do
      echo "   LOST-STATEMENT $name $g:"
      sed -n '/^Example c/,/^Proof/p' "$G/$g.v" | sed 's/^/   | /'
    done
  fi
  # The acquire rule (proofs/GuardAcquire.v): per frame of the anchor file's
  # `rc` line, every named acquire (`a<local>`) has its own call of the rc_inc
  # routine (`rcfns`, first index) that is handed the value that local holds.
  # The cutter proposes the calls; the kernel evaluates `acquire_ok`. Where
  # an acquire has no call and the body holds fewer rc_inc calls than the
  # frame has named acquires, the kernel is asked to count them itself
  # (`acquire_short`).
  A="$OUT/$name.acquire"
  mkdir -p "$A"
  python3 -I "$TOOLS/cut_acquires.py" "$OUT/$name.base/a.anchors.wasm" "$OUT/$name.base/a.anchors" > "$A/base.cut" || { echo "   the acquire cutter failed on the unpatched module"; continue; }
  python3 -I "$TOOLS/cut_acquires.py" "$OUT/$name.bug/a.anchors.wasm" "$OUT/$name.bug/a.anchors" > "$A/bug.cut" || { echo "   the acquire cutter failed on the defect module"; continue; }
  python3 -I "$TOOLS/acquire_goals.py" "$A" "unpatched=$A/base.cut" "defect=$A/bug.cut" | sed 's/^/   /'
  find "$A" -maxdepth 1 -name '[AS]_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  python3 -I "$TOOLS/acquire_verdicts.py" "$A" "$OUT/$name.frames.tsv" --replay "$name" \
    "unpatched=$(sha256sum < "$OUT/$name.base/a.anchors.wasm" | cut -c1-12)" \
    "defect=$(sha256sum < "$OUT/$name.bug/a.anchors.wasm" | cut -c1-12)" \
    "$OUT/acquire-summary.tsv" | sed 's/^/   /'
  # The view rule (proofs/GuardView.v): a function does not carry a value it
  # read from a counted global (one the `rc` line names as a holder), with no
  # share, into a call that may rebind that global. The cutter proposes, per
  # counted global, the functions that may rebind it; the kernel checks the
  # list against every function body (`rebinders_closed`), counts the calls
  # itself (`rebind_points`) and judges every function (`views_ok`).
  V="$OUT/$name.view"
  mkdir -p "$V"
  python3 -I "$TOOLS/cut_views.py" "$OUT/$name.base/a.anchors.wasm" "$OUT/$name.base/a.anchors" > "$V/base.cut" || { echo "   the view cutter failed on the unpatched module"; continue; }
  python3 -I "$TOOLS/cut_views.py" "$OUT/$name.bug/a.anchors.wasm" "$OUT/$name.bug/a.anchors" > "$V/bug.cut" || { echo "   the view cutter failed on the defect module"; continue; }
  python3 -I "$TOOLS/view_goals.py" "$V" "unpatched=$V/base.cut" "defect=$V/bug.cut" | sed 's/^/   /'
  find "$V" -maxdepth 1 -name '[WVC]_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  python3 -I "$TOOLS/view_verdicts.py" "$V" "$OUT/$name.views.tsv" --replay "$name" \
    "unpatched=$(sha256sum < "$OUT/$name.base/a.anchors.wasm" | cut -c1-12)" \
    "defect=$(sha256sum < "$OUT/$name.bug/a.anchors.wasm" | cut -c1-12)" \
    "$OUT/view-summary.tsv" | sed 's/^/   /'
  # The field rule (proofs/GuardField.v) and the tag rule (proofs/GuardTag.v):
  # every instruction the FIELDS witness locates is an access of its field
  # inside its layout, and a variant's field past the tag is accessed only
  # where the block's tag word is its case. Both read the bundle's witness.
  F="$OUT/$name.field"
  mkdir -p "$F"
  if python3 -I "$TOOLS/cut_fields.py" "$OUT/$name.base/a.anchors.wasm" "$OUT/$name.base/a.bundle" "$OUT/$name.base/a.anchors" > "$F/base.cut" 2> "$F/base.err" \
     && python3 -I "$TOOLS/cut_fields.py" "$OUT/$name.bug/a.anchors.wasm" "$OUT/$name.bug/a.bundle" "$OUT/$name.bug/a.anchors" > "$F/bug.cut" 2> "$F/bug.err"; then
    python3 -I "$TOOLS/field_goals.py" "$F" "unpatched=$F/base.cut" "defect=$F/bug.cut" | sed 's/^/   /'
    find "$F" -maxdepth 1 -name 'F_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
    python3 -I "$TOOLS/two_sided.py" field "$F" "$name" | sed 's/^/   /'
  else
    echo "   the field cutter failed: $(head -n 1 "$F/base.err" "$F/bug.err" 2>/dev/null | cut -c1-200 | tr '\n' ' ')"
    echo "   VERDICT $name: the field rule gives no verdict: the cutter could not read a witness"
  fi
  G2="$OUT/$name.tag"
  mkdir -p "$G2"
  if python3 -I "$TOOLS/cut_tags.py" "$OUT/$name.base/a.anchors.wasm" "$OUT/$name.base/a.bundle" "$OUT/$name.base/a.anchors" > "$G2/base.cut" 2> "$G2/base.err" \
     && python3 -I "$TOOLS/cut_tags.py" "$OUT/$name.bug/a.anchors.wasm" "$OUT/$name.bug/a.bundle" "$OUT/$name.bug/a.anchors" > "$G2/bug.cut" 2> "$G2/bug.err"; then
    python3 -I "$TOOLS/tag_goals.py" "$G2" "unpatched=$G2/base.cut" "defect=$G2/bug.cut" | sed 's/^/   /'
    find "$G2" -maxdepth 1 -name 'T_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
    python3 -I "$TOOLS/two_sided.py" tag "$G2" "$name" | sed 's/^/   /'
  else
    echo "   the tag cutter failed: $(head -n 1 "$G2/base.err" "$G2/bug.err" 2>/dev/null | cut -c1-200 | tr '\n' ' ')"
    echo "   VERDICT $name: the tag rule gives no verdict: the cutter could not read a witness"
  fi
  # The release rule (proofs/GuardRelease.v): every live call of a release
  # routine in a recorded frame is one recorded event of a kind that may be a
  # release, each call its own event (two calls in the two arms of one `if`
  # may share one), and a call given an event that names a local is handed
  # what that name stands for. The cutter proposes each call's event; the
  # kernel finds the calls itself (`rel_calls`) and evaluates `release_ok`.
  RL="$OUT/$name.release"
  mkdir -p "$RL"
  if python3 -I "$TOOLS/cut_releases.py" "$OUT/$name.base/a.anchors.wasm" "$OUT/$name.base/a.anchors" > "$RL/base.cut" 2> "$RL/base.err" \
     && python3 -I "$TOOLS/cut_releases.py" "$OUT/$name.bug/a.anchors.wasm" "$OUT/$name.bug/a.anchors" > "$RL/bug.cut" 2> "$RL/bug.err"; then
    python3 -I "$TOOLS/release_goals.py" "$RL" "unpatched=$RL/base.cut" "defect=$RL/bug.cut" | sed 's/^/   /'
    find "$RL" -maxdepth 1 -name 'D_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
    python3 -I "$TOOLS/release_verdicts.py" "$RL" "$OUT/$name.release-frames.tsv" --replay "$name" | sed 's/^/   /'
  else
    echo "   the release cutter failed: $(head -n 1 "$RL/base.err" "$RL/bug.err" 2>/dev/null | cut -c1-200 | tr '\n' ' ')"
    echo "   VERDICT $name: the release rule gives no verdict: the cutter failed"
  fi
done
echo "== view rule summary (replay, module, sha, counted globals, with a closed list, functions with a call that may rebind one, such calls, accepted, refused, out of time)"
cat "$OUT/view-summary.tsv" 2>/dev/null
echo "== acquire rule summary (replay, module, sha, frames with a named acquire, acquires, accepted, too few calls by the kernel's count, refused, with an acquire not placed, out of time)"
cat "$OUT/acquire-summary.tsv" 2>/dev/null
echo "== summary (replay, module, sha, ranges, proved, proved but not carried, not proved, no guess, header words, out of time, accesses with no path)"
cat "$OUT/summary.tsv"
