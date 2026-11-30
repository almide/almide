#!/usr/bin/env bash
# Probe only, not a gate: over the structural wall's certified fixtures, does
# the kernel's view rule (proofs/GuardView.v) accept every function? The rule
# refuses a function that carries a value it read from a counted global, with
# no share, into a call that may rebind that global. The cutter only proposes
# the list of the functions that may rebind each global
# (scripts/probe-path-rule/cut_views.py, untrusted); the kernel checks that
# list against every function body and judges every function itself.
#
#   scripts/probe-view-rule.sh <dir>
#
# Builds every fixture of crates/almide-wasm/tests/golden/witness-fixtures.txt
# as the wall does (ONLY_FIRST=<n>: the first n), cuts each module, compiles
# the proofs and asks the kernel every statement, VIEW_GOAL_SECONDS (300)
# each. Writes <dir>/modules.tsv and <dir>/functions.tsv and prints the
# totals. Needs coqc.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-view-rule.sh <dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
PROOFS="$ROOT/proofs"
export OUT TOOLS PROOFS
export LIMIT="${VIEW_GOAL_SECONDS:-300}"

TD="${CARGO_TARGET_DIR:-$ROOT/target}/debug"
ALMIDE="$TD/almide"
PRODUCER="$TD/examples/emit_structural_bundle"
t0=$(date +%s)
cargo build -q --bin almide && cargo build -q -p almide-wasm --example emit_structural_bundle \
  || { echo "the tree does not build"; exit 1; }
echo "== revision $(git rev-parse HEAD); the compiler and the bundle producer built in $(( $(date +%s) - t0 )) s"
mkdir -p "$OUT/mods" "$OUT/cut" "$OUT/goals" "$OUT/tagcut" "$OUT/taggoals" "$OUT/staticcut" "$OUT/staticgoals" \
         "$OUT/relcut" "$OUT/relgoals" "$OUT/staticcutc" "$OUT/staticgoalsc"
grep -v -E '^(#|$)' crates/almide-wasm/tests/golden/witness-fixtures.txt \
  | awk '{ printf "m%04d\t%s\n", NR, $0 }' > "$OUT/listed.tsv"
[ -z "${ONLY_FIRST:-}" ] || { head -n "$ONLY_FIRST" "$OUT/listed.tsv" > "$OUT/listed.cut"; mv "$OUT/listed.cut" "$OUT/listed.tsv"; }
echo "== $(wc -l < "$OUT/listed.tsv" | tr -d ' ') fixture(s) listed"
# Programs that are NOT fixtures of the wall, judged the same way and counted
# apart (labels x…): a function that rebinds the module-level var it was
# passed. On the wasm target the second of them reads freed memory.
ls scripts/probe-callee-rebinds/*.almd 2>/dev/null | awk '{ printf "x%04d\t%s\n", NR, $0 }' >> "$OUT/listed.tsv"
echo "== $(grep -c '^x' "$OUT/listed.tsv") program(s) more, counted apart"
t0=$(date +%s)
while IFS=$'\t' read -r m f; do
  d="$OUT/mods/$m"
  mkdir -p "$d"
  if ! "$ALMIDE" build "$f" --target wasm -o "$d/a.wasm" > "$d/build.err" 2>&1; then
    echo "build-refused" > "$d/status"; continue
  fi
  if ! "$PRODUCER" "$f" --artifact "$d/a.wasm" --anchors "$d/a.anchors" > "$d/a.bundle" 2> "$d/producer.err"; then
    echo "producer-refused" > "$d/status"; continue
  fi
  if ! python3 -I "$TOOLS/cut_views.py" "$d/a.wasm" "$d/a.anchors" > "$OUT/cut/$m.cut" 2> "$d/cut.err"; then
    echo "view-cutter-failed" > "$d/status"; continue
  fi
  if ! python3 -I "$TOOLS/cut_tags.py" "$d/a.wasm" "$d/a.bundle" "$d/a.anchors" > "$OUT/tagcut/$m.cut" 2> "$d/tagcut.err"; then
    echo "tag-cutter-failed" > "$d/status"; continue
  fi
  if ! python3 -I "$TOOLS/cut_static.py" "$d/a.wasm" "$d/a.anchors" > "$OUT/staticcut/$m.cut" 2> "$d/staticcut.err"; then
    echo "static-cutter-failed" > "$d/status"; continue
  fi
  # the accesses no window of bytes shows at a constant address, by a window that
  # passes a call (asked of the function's tree: proofs/GuardStaticTree.v)
  if ! python3 -I "$TOOLS/cut_static.py" "$d/a.wasm" "$d/a.anchors" --calls > "$OUT/staticcutc/$m.cut" 2> "$d/staticcutc.err"; then
    echo "static-calls-cutter-failed" > "$d/status"; continue
  fi
  # `--first`, `--global`: a frame the cut leaves a call of with no event is cut once more with
  # every call of a function that hands back its first parameter read as leaving it, and if
  # that places nothing more, with a global the record names read as a local (lines of their
  # own: the frame's RELEASE line is what it was).
  if ! python3 -I "$TOOLS/cut_releases.py" "$d/a.wasm" "$d/a.anchors" --first --global > "$OUT/relcut/$m.cut" 2> "$d/relcut.err"; then
    echo "release-cutter-failed" > "$d/status"; continue
  fi
  echo "ok" > "$d/status"
done < "$OUT/listed.tsv"
echo "== built, anchored and cut in $(( $(date +%s) - t0 )) s"
: > "$OUT/modules.tsv"
CUTS=()
while IFS=$'\t' read -r m f; do
  d="$OUT/mods/$m"
  st="$(cat "$d/status" 2>/dev/null || echo missing)"
  globals=0
  [ "$st" != ok ] || globals="$(grep -c '^GLOBAL ' "$OUT/cut/$m.cut" || true)"
  printf '%s\t%s\t%s\t%s\n' "$m" "$f" "$st" "$globals" >> "$OUT/modules.tsv"
  # a module with no counted global has nothing to state
  if [ "$st" = ok ] && [ "$globals" -gt 0 ]; then CUTS+=("$m=$OUT/cut/$m.cut"); fi
done < "$OUT/listed.tsv"
echo "== modules by status: $(cut -f3 "$OUT/modules.tsv" | sort | uniq -c | tr '\n' ' ')"
awk -F'\t' '$3 != "ok" { print "   not cut: " $1 " " $2 " (" $3 ")" }' "$OUT/modules.tsv" | head -n 40
echo "== modules with a counted global: ${#CUTS[@]}"
awk -F'\t' '$4 > 0 { print "   " $1 " " $2 " (" $4 " counted global(s))" }' "$OUT/modules.tsv"
[ "${#CUTS[@]}" -gt 0 ] || { echo "no module has a counted global"; exit 0; }
python3 -I "$TOOLS/view_goals.py" "$OUT/goals" "${CUTS[@]}" | sed 's/^/   /' || exit 1
# The tag rule (proofs/GuardTag.v), over the wall's fixtures only: an access
# the FIELDS witness locates of a variant's field past the tag stands where
# the block's tag word is the field's case.
TAGS=()
while IFS=$'\t' read -r m f st _; do
  case "$m" in m*) ;; *) continue ;; esac
  if [ "$st" = ok ] && grep -q '^TAGS ' "$OUT/tagcut/$m.cut"; then TAGS+=("$m=$OUT/tagcut/$m.cut"); fi
done < "$OUT/modules.tsv"
echo "== fixtures with an access of a variant's field past the tag: ${#TAGS[@]}"
if [ "${#TAGS[@]}" -gt 0 ]; then
  python3 -I "$TOOLS/tag_goals.py" "$OUT/taggoals" "${TAGS[@]}" | sed 's/^/   /' || exit 1
fi
# The static-area rule (proofs/GuardStatic.v), over the wall's fixtures only:
# a load or a store at a constant address touches bytes below the heap's
# start (the initial value of the global the allocator advances).
STATICS=()
while IFS=$'\t' read -r m f st _; do
  case "$m" in m*) ;; *) continue ;; esac
  if [ "$st" = ok ] && grep -q '^STATIC ' "$OUT/staticcut/$m.cut"; then STATICS+=("$m=$OUT/staticcut/$m.cut"); fi
done < "$OUT/modules.tsv"
echo "== fixtures with an access at a constant address: ${#STATICS[@]}"
if [ "${#STATICS[@]}" -gt 0 ]; then
  python3 -I "$TOOLS/static_goals.py" "$OUT/staticgoals" "${STATICS[@]}" | sed 's/^/   /' || exit 1
fi
# The same rule asked of the function's TREE, a call on the way or not
# (proofs/GuardStaticTree.v): only the accesses the windows above do not show.
STATICSC=()
while IFS=$'\t' read -r m f st _; do
  case "$m" in m*) ;; *) continue ;; esac
  if [ "$st" = ok ] && grep -q '^STATICT ' "$OUT/staticcutc/$m.cut"; then STATICSC+=("$m=$OUT/staticcutc/$m.cut"); fi
done < "$OUT/modules.tsv"
echo "== fixtures with an access at a constant address that only a path through a call shows: ${#STATICSC[@]}"
if [ "${#STATICSC[@]}" -gt 0 ]; then
  python3 -I "$TOOLS/static_goals.py" --tree "$OUT/staticgoalsc" "${STATICSC[@]}" | sed 's/^/   /' || exit 1
fi
# The release rule (proofs/GuardRelease.v), over the wall's fixtures only:
# every live call of a release routine in a recorded frame is one recorded
# event of a kind that may be a release, and a call given an event that names
# a local is handed what that name stands for. The cutter proposes the event
# of each call; the kernel finds the calls itself.
RELS=()
while IFS=$'\t' read -r m f st _; do
  case "$m" in m*) ;; *) continue ;; esac
  if [ "$st" = ok ] && grep -q '^RELEASE ' "$OUT/relcut/$m.cut"; then RELS+=("$m=$OUT/relcut/$m.cut"); fi
done < "$OUT/modules.tsv"
echo "== fixtures with a live release call in a recorded frame: ${#RELS[@]}"
if [ "${#RELS[@]}" -gt 0 ]; then
  python3 -I "$TOOLS/release_goals.py" "$OUT/relgoals" "${RELS[@]}" | sed 's/^/   /' || exit 1
fi

t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
      && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardAcquire.v \
      && coqc -Q . AlmideTrust GuardView.v && coqc -Q . AlmideTrust GuardTag.v \
      && coqc -Q . AlmideTrust GuardStatic.v && coqc -Q . AlmideTrust GuardRelease.v \
      && coqc -Q . AlmideTrust GuardSigs.v && coqc -Q . AlmideTrust GuardReleaseNone.v \
      && coqc -Q . AlmideTrust GuardPathHist.v && coqc -Q . AlmideTrust GuardWasmRef.v \
      && coqc -Q . AlmideTrust GuardWasmFrame.v && coqc -Q . AlmideTrust GuardPathAdequate.v \
      && coqc -Q . AlmideTrust GuardApart.v && coqc -Q . AlmideTrust GuardReleaseTree.v \
      && coqc -Q . AlmideTrust GuardHeader.v && coqc -Q . AlmideTrust GuardRulesAdequate.v \
      && coqc -Q . AlmideTrust GuardModule.v && coqc -Q . AlmideTrust GuardWrites.v \
      && coqc -Q . AlmideTrust GuardThrough.v && coqc -Q . AlmideTrust GuardOwnTree.v \
      && coqc -Q . AlmideTrust GuardReleaseTreeNone.v \
      && coqc -Q . AlmideTrust GuardCalleeFirst.v && coqc -Q . AlmideTrust GuardReturnsFirst.v \
      && coqc -Q . AlmideTrust GuardReleaseFirst.v \
      && coqc -Q . AlmideTrust GuardGlobalLocal.v && coqc -Q . AlmideTrust GuardReleaseGlobal.v \
      && coqc -Q . AlmideTrust GuardCalleeExec.v && coqc -Q . AlmideTrust GuardFrameExec.v \
      && coqc -Q . AlmideTrust GuardReleaseExec.v \
      && coqc -Q . AlmideTrust GuardProv.v && coqc -Q . AlmideTrust GuardProvExample.v \
      && coqc -Q . AlmideTrust GuardStaticTree.v) > "$OUT/coqc.log" 2>&1; then
  echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
fi
echo "== proofs/GuardView.v, GuardTag.v, GuardStatic.v and what they read compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
grep -n -B1 -A2 'Closed under the global context\|Axioms:' "$OUT/coqc.log" | tail -n 16
one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  t1=$(date +%s)
  timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one
# The frames the release cut left a call of with no event, asked once more: with every call of
# a function that hands back its first parameter read as leaving it
# (`FD_`, proofs/GuardReleaseFirst.v's `release_frame_first`), or with a global the record
# names read as a local (`GD_`, proofs/GuardReleaseGlobal.v's `release_frame_global`, with
# GuardView.v's closed list of the functions that may assign the global and no call of the
# body among them). Each file also asks that the rule REFUSES the same certificates under the
# frame as it is.
first_frames() {
  local t1
  t1=$(date +%s)
  find "$OUT/relgoals" -maxdepth 1 \( -name 'FD_*.v' -o -name 'GD_*.v' \) | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "== release rule under another reading of the body: the kernel answered $(find "$OUT/relgoals" -maxdepth 1 \( -name 'FD_*.rc' -o -name 'GD_*.rc' \) | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t1 )) s"
  python3 -I "$TOOLS/release_first_verdicts.py" "$OUT/relgoals" | sed 's/^/   /'
}
# FIRST_ONLY=1: those statements alone (every other rule's are written and not asked).
if [ -n "${FIRST_ONLY:-}" ]; then
  if [ "${#RELS[@]}" -gt 0 ]; then first_frames; fi
  exit 0
fi
t0=$(date +%s)
find "$OUT/goals" -maxdepth 1 -name '[WVC]_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
echo "== the kernel answered $(find "$OUT/goals" -maxdepth 1 -name '*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t0 )) s"
cat "$OUT"/goals/*.rc | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " %d s of kernel time, the slowest %d s (0 compiled, 124 out of time, other: did not compile)\n", t, mx }'
python3 -I "$TOOLS/view_verdicts.py" "$OUT/goals" "$OUT/functions.tsv" > "$OUT/verdicts.txt" || exit 1
totals() { # <label prefix> <what>
  awk -F'\t' -v p="$1" -v what="$2" 'substr($1, 1, 1) == p { v[$6]++; n += $5; f++ }
    END { printf "== view rule, %s: %d function(s) with a call that may rebind a counted global (%d call(s)):\n", what, f, n
          for (k in v) printf "   %-18s %5d\n", k, v[k] }' "$OUT/functions.tsv"
  awk -v p="$1" 'substr($1, 1, 1) == p && /counted global\(s\) with a closed list/ { m++; c += $2; t += $4 }
    END { printf "   modules judged: %d; lists of the functions that may rebind a counted global: %d closed of %d\n", m, c, t }' "$OUT/verdicts.txt"
}
totals m "the wall's fixtures"
totals x "the programs counted apart"
echo "== per module (x…: counted apart), and every function not accepted:"
cat "$OUT/verdicts.txt"
if [ "${#TAGS[@]}" -gt 0 ]; then
  t0=$(date +%s)
  find "$OUT/taggoals" -maxdepth 1 -name 'T_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "== tag rule: the kernel answered $(find "$OUT/taggoals" -maxdepth 1 -name '*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t0 )) s"
  python3 -I "$TOOLS/tag_verdicts.py" "$OUT/taggoals" "$OUT/tag-frames.tsv" | sed 's/^/   /' || exit 1
fi
if [ "${#STATICS[@]}" -gt 0 ]; then
  t0=$(date +%s)
  find "$OUT/staticgoals" -maxdepth 1 -name 'K_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "== static-area rule: the kernel answered $(find "$OUT/staticgoals" -maxdepth 1 -name '*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t0 )) s"
  python3 -I "$TOOLS/static_verdicts.py" "$OUT/staticgoals" "$OUT/static-functions.tsv" | sed 's/^/   /' || exit 1
fi
if [ "${#STATICSC[@]}" -gt 0 ]; then
  t0=$(date +%s)
  find "$OUT/staticgoalsc" -maxdepth 1 -name 'KT_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "== static-area rule on the function's tree (a path that may pass a call; the accesses below are NOT among the ones above): the kernel answered $(find "$OUT/staticgoalsc" -maxdepth 1 -name '*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t0 )) s"
  python3 -I "$TOOLS/static_verdicts.py" "$OUT/staticgoalsc" "$OUT/static-tree-functions.tsv" | sed 's/^/   /' || exit 1
fi
if [ "${#RELS[@]}" -gt 0 ]; then
  t0=$(date +%s)
  # `TD_`, `TN_`: the same frames put to the rule that reads the function's
  # tree alone (proofs/GuardReleaseTreeNone.v).
  # `TC_`: what the tree offers each call of a frame the cutter left a call of
  # with no event; `TP_`: certificates made of that, put to the tree's rule.
  find "$OUT/relgoals" -maxdepth 1 \( -name 'D_*.v' -o -name 'N_*.v' -o -name 'TD_*.v' -o -name 'TN_*.v' -o -name 'TC_*.v' \) | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  python3 -I "$TOOLS/release_tree_propose.py" "$OUT/relgoals" | sed 's/^/   /'
  find "$OUT/relgoals" -maxdepth 1 -name 'TP_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "== release rule: the kernel answered $(find "$OUT/relgoals" -maxdepth 1 -name '*.rc' | wc -l | tr -d ' ') statement(s) in $(( $(date +%s) - t0 )) s"
  python3 -I "$TOOLS/release_verdicts.py" "$OUT/relgoals" "$OUT/release-frames.tsv" | sed 's/^/   /' || exit 1
  echo "== release rule, frames not accepted (the first sixty):"
  awk -F'\t' '$6 != "accepted" { printf "   %s position %s fn %s: %s (%s of %s call(s) given an event)\n", $1, $2, $3, $6, $5, $4 }' "$OUT/release-frames.tsv" | head -n 60
  first_frames
fi
