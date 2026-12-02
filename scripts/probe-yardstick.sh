#!/usr/bin/env bash
# Probe only, not a gate: ONE count, over the structural wall's certified
# fixtures as they ship, of which check judges each load and store, so that
# the same count can be taken before and after a change.
#
# The checks counted: the four runtime routines the kernel decodes to the
# proven trees (proofs/check-shipped-routines.sh), the three shipped-access
# checks (windows, fresh blocks, loops), and the probe rules of this branch
# (proofs/GuardPath.v, GuardField.v; GuardAcquire.v is about recorded shares,
# not accesses, and is totalled beside them). Every verdict is the kernel's;
# the cutters and the readers under scripts/probe-path-rule/ and
# scripts/probe-yardstick/ only propose and count.
#
#   scripts/probe-yardstick.sh cut   <dir>
#       Needs the release `almide`, `emit_structural_bundle` and
#       `almide-anchor-check` built. Keeps every fixture as it ships
#       (scripts/probe-keep-corpus.sh), lists its loads and stores, cuts it
#       for the three probe rules and writes their statements, and gathers the
#       dumps the four checks read. Writes <dir>/yard-goals.tgz.
#   scripts/probe-yardstick.sh gates <dir>
#       Compiles the proof spine and runs the four checks on the dumps; a
#       check that fails its own floor still leaves its verdicts. Writes
#       <dir>/gates.tgz (gates/{routines,windows,fresh,loops}.tsv).
#   scripts/probe-yardstick.sh judge <dir> <shard> <of>
#       Asks the kernel every probe statement whose number is <shard> modulo
#       <of>: PATH_GOAL_SECONDS (45) for a path, FRAME_GOAL_SECONDS (300) for
#       a frame's acquires or fields, JUDGE_BUDGET_SECONDS (18000) in all (a
#       statement not reached is code 97). Writes <dir>/rc-<shard>.tgz.
#   scripts/probe-yardstick.sh sum   <dir>
#       With the answers in place: each rule's totals, then the two columns.
#   scripts/probe-yardstick.sh control <dir> <kept corpus dir> [<every>]
#       A control of the rule about where an address came from: accesses the
#       kernel listed are pushed past what their sources allow in the module's
#       bytes, and must be listed no more (see the mode below).
#   scripts/probe-yardstick.sh reprov <dir> <kept corpus dir>
#       With an earlier run's statements and answers unpacked in <dir>: the
#       module statements (PV_) alone are written again with this revision's
#       rule and asked again; every other rule's answers stay that run's.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
CMD="${1:?usage: scripts/probe-yardstick.sh cut|gates|judge|sum <dir> ...}"
OUT="${2:?usage: scripts/probe-yardstick.sh cut|gates|judge|sum <dir> ...}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
YARD="$ROOT/scripts/probe-yardstick"
PROOFS="$ROOT/proofs"
export OUT TOOLS YARD PROOFS

case "$CMD" in
cut)
  KEEP="$OUT/keep"
  # beside the contract programs: programs nobody wrote with a check in view
  export EXTRA_DIRS="${EXTRA_DIRS-research/benchmark/perf examples}"
  bash "$ROOT/scripts/probe-keep-corpus.sh" "$KEEP" || { echo "the corpus could not be kept"; exit 1; }
  cp "$KEEP/list.tsv" "$KEEP/not-emitted.txt" "$KEEP/outside.txt" "$OUT/"
  git -C "$ROOT" rev-parse HEAD > "$OUT/revision.txt"
  mkdir -p "$OUT/cut" "$OUT/acq" "$OUT/fld" "$OUT/tagc" "$OUT/stc" "$OUT/hdc" "$OUT/relc" "$OUT/acc" "$OUT/st" \
           "$OUT/goals" "$OUT/acquire" "$OUT/field" "$OUT/tag" "$OUT/static" "$OUT/header" "$OUT/release" "$OUT/dumps" \
           "$OUT/stcc" "$OUT/hsc" "$OUT/statictree" "$OUT/headerstart" "$OUT/headerfresh" "$OUT/reach" \
           "$OUT/cutc" "$OUT/through" "$OUT/prov"
  export KEEP
  cutone() {
    local n="$1" m="$KEEP/m/$1" alloc
    alloc="$(awk '$1 == "alloc" { print $2 }' "$m.anchors")"
    case "$alloc" in ''|*[!0-9]*) alloc=- ;; esac
    python3 -I "$YARD/access_list.py" "$TOOLS" "$m.wasm" "$m.anchors" "$m.proved" > "$OUT/acc/$n.tsv" 2> "$OUT/st/$n.acc-err" \
      || { echo "access-lister-failed" > "$OUT/st/$n"; return 0; }
    python3 -I "$TOOLS/cut_paths.py" "$m.wasm" "$alloc" > "$OUT/cut/$n.cut" 2> "$OUT/st/$n.cut-err" \
      || { echo "path-cutter-failed" > "$OUT/st/$n"; return 0; }
    python3 -I "$TOOLS/cut_acquires.py" "$m.wasm" "$m.anchors" > "$OUT/acq/$n.cut" 2> "$OUT/st/$n.acq-err" \
      || { echo "acquire-cutter-failed" > "$OUT/st/$n"; return 0; }
    python3 -I "$TOOLS/cut_fields.py" "$m.wasm" "$m.bundle" "$m.anchors" > "$OUT/fld/$n.cut" 2> "$OUT/st/$n.fld-err" \
      || { echo "field-cutter-failed" > "$OUT/st/$n"; return 0; }
    python3 -I "$TOOLS/cut_tags.py" "$m.wasm" "$m.bundle" "$m.anchors" > "$OUT/tagc/$n.cut" 2> "$OUT/st/$n.tag-err" \
      || { echo "tag-cutter-failed" > "$OUT/st/$n"; return 0; }
    python3 -I "$TOOLS/cut_static.py" "$m.wasm" "$m.anchors" > "$OUT/stc/$n.cut" 2> "$OUT/st/$n.static-err" \
      || { echo "static-cutter-failed" > "$OUT/st/$n"; return 0; }
    # the two rules added last do not take a module out of the count when their proposer fails
    # on it: the module then has no proposal of theirs, and is named below
    python3 -I "$TOOLS/cut_headers.py" "$m.wasm" "$m.anchors" > "$OUT/hdc/$n.cut" 2> "$OUT/st/$n.header-err" \
      || { : > "$OUT/hdc/$n.cut"; echo "header" > "$OUT/st/$n.late-failed"; }
    python3 -I "$TOOLS/cut_releases.py" "$m.wasm" "$m.anchors" > "$OUT/relc/$n.cut" 2> "$OUT/st/$n.release-err" \
      || { : > "$OUT/relc/$n.cut"; echo "release" >> "$OUT/st/$n.late-failed"; }
    # the two rules asked of the function's tree (a path that may pass a call): the accesses
    # the two cutters above do not list
    python3 -I "$TOOLS/cut_static.py" "$m.wasm" "$m.anchors" --calls > "$OUT/stcc/$n.cut" 2> "$OUT/st/$n.statictree-err" \
      || { : > "$OUT/stcc/$n.cut"; echo "static-tree" >> "$OUT/st/$n.late-failed"; }
    python3 -I "$TOOLS/cut_header_start.py" "$m.wasm" "$m.anchors" > "$OUT/hsc/$n.cut" 2> "$OUT/st/$n.headerstart-err" \
      || { : > "$OUT/hsc/$n.cut"; echo "header-start" >> "$OUT/st/$n.late-failed"; }
    # a drafting list (judged by nothing): where the assignments that reach a header word lead.
    # Both lists are cut off per module (DRAFT_SECONDS): a module one of them does not finish
    # has no lines of that list, is named in `st/<module>.draft-cut`, and no count of judged
    # accesses reads either list.
    timeout "${DRAFT_SECONDS:-300}" python3 -I "$YARD/reach_list.py" "$TOOLS" "$m.wasm" "$m.anchors" "$OUT/hdc/$n.cut" > "$OUT/reach/$n.tsv" 2> "$OUT/st/$n.reach-err" \
      || { : > "$OUT/reach/$n.tsv"; echo "reach" > "$OUT/st/$n.draft-cut"; }
    # the same list with a call's result followed into the callee (a script's reading again)
    timeout "${DRAFT_SECONDS:-300}" python3 -I "$YARD/prov_list.py" "$TOOLS" "$m.wasm" "$m.anchors" > "$OUT/reach/$n.prov" 2>> "$OUT/st/$n.reach-err" \
      && cat "$OUT/reach/$n.prov" >> "$OUT/reach/$n.tsv" || echo "prov" >> "$OUT/st/$n.draft-cut"
    # the path rule's paths cut again with calls of other functions passed (GuardThrough.v)
    python3 -I "$TOOLS/cut_paths.py" "$m.wasm" "$alloc" --calls > "$OUT/cutc/$n.cut" 2> "$OUT/st/$n.cutc-err" \
      || { : > "$OUT/cutc/$n.cut"; echo "paths-through-calls" >> "$OUT/st/$n.late-failed"; }
    echo "ok" > "$OUT/st/$n"
  }
  export -f cutone
  t0=$(date +%s)
  cut -f2 "$OUT/list.tsv" | xargs -P "${JOBS:-4}" -I{} bash -c 'cutone "$1"' _ {}
  echo "== listed and cut in $(( $(date +%s) - t0 )) s"
  : > "$OUT/modules.tsv"
  PATHS=(); ACQS=(); FLDS=(); TAGS=(); STATICS=(); HEADERS=(); RELS=(); STATICTS=(); HSTARTS=(); HFRESHS=(); THROUGHS=(); PROVS=()
  while IFS=$'\t' read -r f n; do
    st="$(cat "$OUT/st/$n" 2>/dev/null || echo missing)"
    printf '%s\t%s\t%s\n' "$n" "$f" "$st" >> "$OUT/modules.tsv"
    if [ "$st" = ok ]; then
      PATHS+=("$n=$OUT/cut/$n.cut"); ACQS+=("$n=$OUT/acq/$n.cut"); FLDS+=("$n=$OUT/fld/$n.cut")
      # a module with nothing for a rule to judge prints no line for it
      if grep -q '^TAGS ' "$OUT/tagc/$n.cut"; then TAGS+=("$n=$OUT/tagc/$n.cut"); fi
      if grep -q '^STATIC ' "$OUT/stc/$n.cut"; then STATICS+=("$n=$OUT/stc/$n.cut"); fi
      if grep -q '^HEADER ' "$OUT/hdc/$n.cut"; then HEADERS+=("$n=$OUT/hdc/$n.cut"); fi
      if grep -q '^RELEASE ' "$OUT/relc/$n.cut"; then RELS+=("$n=$OUT/relc/$n.cut"); fi
      if grep -q '^STATICT ' "$OUT/stcc/$n.cut"; then STATICTS+=("$n=$OUT/stcc/$n.cut"); fi
      if grep -q '^HSTART ' "$OUT/hsc/$n.cut"; then HSTARTS+=("$n=$OUT/hsc/$n.cut"); fi
      if grep -q '^HFRESH ' "$OUT/hsc/$n.cut"; then HFRESHS+=("$n=$OUT/hsc/$n.cut"); fi
      if grep -q '^ACCESS ' "$OUT/cutc/$n.cut"; then THROUGHS+=("$n=$KEEP/m/$n.wasm,$OUT/cut/$n.cut,$OUT/cutc/$n.cut"); fi
      PROVS+=("$n=$KEEP/m/$n.wasm,$KEEP/m/$n.anchors,$OUT/stc/$n.cut")
    fi
  done < "$OUT/list.tsv"
  echo "== modules by status: $(cut -f3 "$OUT/modules.tsv" | sort | uniq -c | tr '\n' ' ')"
  echo "== modules on which the header or the release proposer failed (no proposal of that rule there): $(find "$OUT/st" -name '*.late-failed' | wc -l | tr -d ' ')"
  find "$OUT/st" -name '*.late-failed' | head -n 10 | while IFS= read -r f; do echo "   $(basename "$f" .late-failed): $(tr '\n' ' ' < "$f")"; done
  echo "== modules on which a drafting list was cut off or failed (no line of that list there; no count of judged accesses reads the lists): $(find "$OUT/st" -name '*.draft-cut' | wc -l | tr -d ' ')"
  find "$OUT/st" -name '*.draft-cut' | head -n 10 | while IFS= read -r f; do echo "   $(basename "$f" .draft-cut): $(tr '\n' ' ' < "$f")"; done
  echo "== functions the through-calls drafting list left out as too long to follow: $(cat "$OUT"/reach/*.tsv | grep -c '^PROVSPENT')"
  awk -F'\t' '$3 != "ok" { print "   not cut: " $1 " (" $3 ")" }' "$OUT/modules.tsv" | head -n 40
  [ "${#PATHS[@]}" -gt 0 ] || { echo "no module was cut"; exit 1; }
  echo "== loads and stores listed: $(cat "$OUT"/acc/*.tsv | grep -c -v -e '^UNREAD' -e '^ASSIGNS')"
  echo "== path rule statements"
  python3 -I "$TOOLS/path_goals.py" "$OUT/goals" "${PATHS[@]}" | sed 's/^/   /' || exit 1
  echo "== acquire rule statements"
  python3 -I "$TOOLS/acquire_goals.py" "$OUT/acquire" "${ACQS[@]}" | sed 's/^/   /' || exit 1
  echo "== field rule statements"
  python3 -I "$TOOLS/field_goals.py" "$OUT/field" "${FLDS[@]}" | sed 's/^/   /' || exit 1
  echo "== tag rule statements (${#TAGS[@]} module(s))"
  : > "$OUT/tag/index.tsv"; : > "$OUT/tag/acc.tsv"
  if [ "${#TAGS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/tag_goals.py" "$OUT/tag" "${TAGS[@]}" | sed 's/^/   /' || exit 1
  fi
  echo "== static-area rule statements (${#STATICS[@]} module(s))"
  : > "$OUT/static/index.tsv"; : > "$OUT/static/acc.tsv"
  if [ "${#STATICS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/static_goals.py" "$OUT/static" "${STATICS[@]}" | sed 's/^/   /' || exit 1
  fi
  echo "== header rule statements (${#HEADERS[@]} module(s))"
  : > "$OUT/header/index.tsv"; : > "$OUT/header/acc.tsv"
  if [ "${#HEADERS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/header_goals.py" "$OUT/header" "${HEADERS[@]}" | sed 's/^/   /' || exit 1
  fi
  echo "== static-area rule statements asked of the function's tree, a call on the path (${#STATICTS[@]} module(s))"
  : > "$OUT/statictree/index.tsv"; : > "$OUT/statictree/acc.tsv"
  if [ "${#STATICTS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/static_goals.py" --tree "$OUT/statictree" "${STATICTS[@]}" | sed 's/^/   /' || exit 1
  fi
  echo "== header words at what a never-assigned local held at the start, asked of the tree (${#HSTARTS[@]} module(s))"
  : > "$OUT/headerstart/index.tsv"; : > "$OUT/headerstart/acc.tsv"
  if [ "${#HSTARTS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/header_start_goals.py" "$OUT/headerstart" "${HSTARTS[@]}" | sed 's/^/   /' || exit 1
  fi
  echo "== header words at what an allocation returned, kept across a call, asked of the tree (${#HFRESHS[@]} module(s))"
  : > "$OUT/headerfresh/index.tsv"; : > "$OUT/headerfresh/acc.tsv"
  if [ "${#HFRESHS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/header_start_goals.py" --fresh "$OUT/headerfresh" "${HFRESHS[@]}" | sed 's/^/   /' || exit 1
  fi
  echo "== path rule statements about the function's tree, a call on the path (${#THROUGHS[@]} module(s))"
  : > "$OUT/through/acc.tsv"
  if [ "${#THROUGHS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/through_goals.py" "$OUT/through" "${THROUGHS[@]}" | sed 's/^/   /' || exit 1
  fi
  # where a header word's address came from, over the joins of the tree and through the calls
  # (GuardProv.v): one statement per module, the kernel proposing what it then checks. Stated
  # of the trees the kernel reads from the module's own bytes (GuardProvClosed.v).
  echo "== statements about where a header word's address came from, over joins and through calls (${#PROVS[@]} module(s))"
  : > "$OUT/prov/index.tsv"
  if [ "${#PROVS[@]}" -gt 0 ]; then
    python3 -I "$YARD/prov_goals.py" "$TOOLS" "$OUT/prov" --closed "${PROVS[@]}" | sed 's/^/   /' || exit 1
  fi
  echo "== release rule statements (${#RELS[@]} module(s))"
  : > "$OUT/release/index.tsv"
  if [ "${#RELS[@]}" -gt 0 ]; then
    python3 -I "$TOOLS/release_goals.py" "$OUT/release" "${RELS[@]}" | sed 's/^/   /' || exit 1
  fi
  # The dumps the four checks read: `MODULE <label>` and the cutter's output.
  : > "$OUT/dumps/shipped"; : > "$OUT/dumps/windows"; : > "$OUT/dumps/fresh"; : > "$OUT/dumps/loops"
  while IFS=$'\t' read -r f n; do
    for pair in shipped:proved windows:windows fresh:fresh loops:loops; do
      d="${pair%%:*}"; e="${pair##*:}"
      [ -f "$KEEP/m/$n.$e" ] || continue
      printf 'MODULE %s\n' "$n" >> "$OUT/dumps/$d"
      cat "$KEEP/m/$n.$e" >> "$OUT/dumps/$d"
    done
  done < "$OUT/list.tsv"
  echo "== dumps: $(wc -l "$OUT"/dumps/* | tr '\n' ' ')"
  echo "   statements: $(find "$OUT/goals" -maxdepth 1 -name 'P_*.v' | wc -l | tr -d ' ') path, $(find "$OUT/acquire" -maxdepth 1 -name '[AS]_*.v' | wc -l | tr -d ' ') acquire, $(find "$OUT/field" -maxdepth 1 -name 'F_*.v' | wc -l | tr -d ' ') field"
  echo "   more statements: $(find "$OUT/tag" -maxdepth 1 -name 'T_*.v' | wc -l | tr -d ' ') tag, $(find "$OUT/static" -maxdepth 1 -name 'K_*.v' | wc -l | tr -d ' ') static-area"
  echo "   and: $(find "$OUT/header" -maxdepth 1 -name 'H_*.v' | wc -l | tr -d ' ') header, $(find "$OUT/release" -maxdepth 1 -name 'D_*.v' | wc -l | tr -d ' ') release"
  echo "   and of the tree: $(find "$OUT/statictree" -maxdepth 1 -name 'KT_*.v' | wc -l | tr -d ' ') static-area through calls, $(find "$OUT/headerstart" -maxdepth 1 -name 'HS_*.v' | wc -l | tr -d ' ') header word at a start value"
  tar -C "$OUT" -czf "$OUT/yard-goals.tgz" goals acquire field tag static header release statictree headerstart headerfresh through prov reach acc dumps list.tsv not-emitted.txt outside.txt modules.tsv revision.txt || exit 1
  echo "   yard-goals.tgz: $(du -m "$OUT/yard-goals.tgz" | cut -f1) MB"
  ;;

gates)
  t0=$(date +%s)
  SPINE="$(awk '/^SPINE_FILES=\(/ { on = 1; next } on && /^\)/ { on = 0 } on { print }' "$PROOFS/check.sh" | tr '\n' ' ')"
  [ -n "$SPINE" ] || { echo "could not read the spine's file list from proofs/check.sh"; exit 1; }
  for f in $SPINE; do
    (cd "$PROOFS" && coqc -Q . AlmideTrust "$f") >> "$OUT/spine.log" 2>&1 || { echo "the spine does not compile at $f:"; tail -n 30 "$OUT/spine.log"; exit 1; }
  done
  echo "== the proof spine compiled in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
  mkdir -p "$OUT/gates"
  run() { # name, dump, script, leg or nothing
    local name="$1" dump="$2" script="$3" rc=0
    shift 3
    bash "$PROOFS/$script" "$OUT/dumps/$dump" "$OUT/w-$name" "$@" > "$OUT/w-$name.log" 2>&1 || rc=$?
    echo "== $script: exit $rc"
    tail -n 12 "$OUT/w-$name.log" | sed 's/^/   /'
    if [ -f "$OUT/w-$name/verdicts.tsv" ]; then
      cp "$OUT/w-$name/verdicts.tsv" "$OUT/gates/$name.tsv"
      echo "   verdicts: $(wc -l < "$OUT/gates/$name.tsv" | tr -d ' ') line(s)"
    else
      echo "   no verdicts file: this check counts nothing"
    fi
  }
  run routines shipped check-shipped-routines.sh
  run windows windows check-shipped-windows.sh fixtures
  run fresh fresh check-shipped-fresh.sh fixtures
  run loops loops check-shipped-loops.sh fixtures
  tar -C "$OUT" -czf "$OUT/gates.tgz" gates || exit 1
  ;;

judge)
  SHARD="${3:?judge <dir> <shard> <of>}"
  OF="${4:?judge <dir> <shard> <of>}"
  export LIMIT_PATH="${PATH_GOAL_SECONDS:-45}" LIMIT_FRAME="${FRAME_GOAL_SECONDS:-300}" LIMIT_MODULE="${MODULE_GOAL_SECONDS:-900}"
  t0=$(date +%s)
  if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
        && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardAcquire.v \
        && coqc -Q . AlmideTrust GuardField.v && coqc -Q . AlmideTrust GuardTag.v \
        && coqc -Q . AlmideTrust GuardStatic.v && coqc -Q . AlmideTrust GuardHeader.v \
        && coqc -Q . AlmideTrust GuardRelease.v) > "$OUT/coqc.log" 2>&1; then
    echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
  fi
  echo "== the probe rules compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
  grep -n -B1 -A2 'Closed under the global context\|Axioms:' "$OUT/coqc.log" | tail -n 26
  # The two rules asked of the function's tree, and what they stand on (the reference run, the
  # tree's reading, and -- for `never_set` -- the spine's files GuardFunction.v requires). Kept
  # apart: when this chain does not compile, every count above the tree rules' table is what it
  # would have been, and the tree rules' statements are all answered "did not compile".
  t0=$(date +%s)
  if (cd proofs && coqc -Q . AlmideTrust GuardSigs.v && coqc -Q . AlmideTrust GuardPathHist.v \
        && coqc -Q . AlmideTrust GuardWasmRef.v && coqc -Q . AlmideTrust GuardWasmFrame.v \
        && coqc -Q . AlmideTrust GuardPathAdequate.v && coqc -Q . AlmideTrust GuardRulesAdequate.v \
        && coqc -Q . AlmideTrust GuardModule.v && coqc -Q . AlmideTrust GuardWrites.v \
        && coqc -Q . AlmideTrust GuardThrough.v && coqc -Q . AlmideTrust GuardStaticTree.v \
        && coqc -Q . AlmideTrust GuardHeaderFreshTree.v \
        && coqc -Q . AlmideTrust Subset.v && coqc -Q . AlmideTrust OwnershipChecker.v \
        && coqc -Q . AlmideTrust RuntimeModel.v && coqc -Q . AlmideTrust LargeList.v \
        && coqc -Q . AlmideTrust LargeTree.v && coqc -Q . AlmideTrust StructuralRuntime.v \
        && coqc -Q . AlmideTrust StructuralAlloc.v && coqc -Q . AlmideTrust StructuralDecode.v \
        && coqc -Q . AlmideTrust StructuralShipped.v \
        && coqc -Q . AlmideTrust GuardFunction.v && coqc -Q . AlmideTrust GuardHeaderTree.v \
        && coqc -Q . AlmideTrust GuardTreeClosed.v) > "$OUT/coqc-tree.log" 2>&1; then
    echo "== the tree rules compile in $(( $(date +%s) - t0 )) s"
    grep -n -B1 -A2 'Closed under the global context\|Axioms:' "$OUT/coqc-tree.log" | tail -n 12
  else
    echo "== THE TREE RULES DO NOT COMPILE (their statements below are answered 'did not compile'):"; tail -n 30 "$OUT/coqc-tree.log"
  fi
  # Where a value came from, over joins and through calls (GuardProv.v) and the account of an
  # execution through the calls it stands on. Kept apart for the same reason.
  t0=$(date +%s)
  if (cd proofs && coqc -Q . AlmideTrust GuardCalleeFirst.v && coqc -Q . AlmideTrust GuardReturnsFirst.v \
        && coqc -Q . AlmideTrust GuardGlobalLocal.v && coqc -Q . AlmideTrust GuardCalleeExec.v \
        && coqc -Q . AlmideTrust GuardFrameExec.v && coqc -Q . AlmideTrust GuardProv.v \
        && coqc -Q . AlmideTrust GuardProvExample.v && coqc -Q . AlmideTrust GuardProvClosed.v \
        && coqc -Q . AlmideTrust GuardPartOwnShape.v) > "$OUT/coqc-prov.log" 2>&1; then
    echo "== the rule about where a value came from compiles in $(( $(date +%s) - t0 )) s"
    grep -n -B1 -A2 'Closed under the global context\|Axioms:' "$OUT/coqc-prov.log" | tail -n 12
  else
    echo "== THE RULE ABOUT WHERE A VALUE CAME FROM DOES NOT COMPILE (its statements below are answered 'did not compile'):"; tail -n 30 "$OUT/coqc-prov.log"
  fi
  # The acquire and the release statements (totalled beside the columns, in no tier) require
  # seven files more (four were added first, and statement_needs.py then named the other three:
  # run 46426591454). They were in no chain here, and every such statement of the runs before this
  # was answered "did not compile" (accepted: 0), which the totals printed as the rules' verdicts.
  t0=$(date +%s)
  if (cd proofs && coqc -Q . AlmideTrust GuardReleaseNone.v && coqc -Q . AlmideTrust GuardAcquireNone.v \
        && coqc -Q . AlmideTrust GuardApart.v && coqc -Q . AlmideTrust GuardReleaseTree.v \
        && coqc -Q . AlmideTrust GuardOwnTree.v && coqc -Q . AlmideTrust GuardReleaseTreeNone.v \
        && coqc -Q . AlmideTrust GuardAcquireTree.v) > "$OUT/coqc-own.log" 2>&1; then
    echo "== the files the acquire and the release statements require compile in $(( $(date +%s) - t0 )) s"
  else
    echo "== THE FILES THE ACQUIRE AND THE RELEASE STATEMENTS REQUIRE DO NOT COMPILE (those statements below are answered 'did not compile'):"; tail -n 30 "$OUT/coqc-own.log"
  fi
  # `judge <dir> compile 1`: the rules are compiled and nothing is asked (the `control` mode
  # below compiles them this way).
  if [ "$SHARD" = compile ]; then exit 0; fi
  # Does any kind of statement require a file no chain above compiled? Said before the kernel is
  # asked, so that a rule whose every statement cannot compile is named and not just counted.
  echo "== what the statements require:"
  python3 -I "$YARD/statement_needs.py" "$PROOFS" "$OUT/goals" "$OUT/acquire" "$OUT/field" "$OUT/tag" "$OUT/static" \
    "$OUT/header" "$OUT/release" "$OUT/statictree" "$OUT/headerstart" "$OUT/headerfresh" "$OUT/through" "$OUT/prov" || true
  # The module statements (PV_) are WATCHED for the memory they hold: a shard of an earlier run
  # was shut down with its runner while it asked them (no message: memory, by the look of it),
  # and a runner shut down loses every answer of its shard. `watched <seconds> <kilobytes> <log>
  # <command...>` looks at the command and everything it started five times a second and stops
  # them at <seconds> (exit 124) or when they hold more than <kilobytes> resident (exit 96).
  watched() {
    local lim="$1" mem="$2" log="$3" pid stop=0 t1 fam kb pids q rc
    shift 3
    t1=$(date +%s)
    "$@" > "$log" 2>&1 &
    pid=$!
    while kill -0 "$pid" 2>/dev/null; do
      fam="$(ps -e -o pid=,ppid=,rss= | awk -v root="$pid" '
        { pp[$1] = $2; r[$1] = $3 }
        END { for (p in pp) { q = p; n = 0
                              while (q != root && (q in pp) && n < 64) { q = pp[q]; n++ }
                              if (q == root) { s += r[p]; l = l " " p } }
              print s + 0 l }')"
      read -r kb pids <<< "$fam"
      if [ "${kb:-0}" -gt "$mem" ]; then stop=96
      elif [ $(( $(date +%s) - t1 )) -ge "$lim" ]; then stop=124
      fi
      if [ "$stop" -ne 0 ]; then
        for q in $pids "$pid"; do kill -9 "$q" 2>/dev/null; done
        break
      fi
      sleep 0.2
    done
    wait "$pid" 2>/dev/null
    rc=$?
    [ "$stop" -ne 0 ] && rc=$stop
    return "$rc"
  }
  export -f watched
  export PMEM="${MODULE_GOAL_KB:-3000000}"
  # Two things the module statements' answers rely on, checked here before they are relied on:
  #  - the watch: a compile under a 20 MB limit is stopped with 96, under this run's limit it
  #    ends by itself, under a limit of one second it is stopped with 124;
  #  - the form of proof the statements use (`vm_cast_no_check`: the computation is run once,
  #    by the kernel at `Qed`): a true statement in that form compiles and a FALSE one does not.
  # If either fails, no module statement is asked (each is answered 95).
  mkdir -p "$OUT/ctl"
  cat > "$OUT/ctl/Held.v" <<'HELD'
From Stdlib Require Import List ZArith.
Fixpoint spin (n : nat) (a : Z) : Z :=
  match n with
  | O => a
  | S m => spin m (a + Z.of_nat (length (repeat a 1000000)))%Z
  end.
Eval vm_compute in (spin 60 0%Z).
HELD
  printf 'From Stdlib Require Import Bool.\nExample held : negb false = true.\nProof. vm_cast_no_check (@eq_refl bool true). Qed.\n' > "$OUT/ctl/FormTrue.v"
  printf 'From Stdlib Require Import Bool.\nExample refused : negb true = true.\nProof. vm_cast_no_check (@eq_refl bool true). Qed.\n' > "$OUT/ctl/FormFalse.v"
  ( cd "$OUT/ctl" && watched 120 20000 Held-small.log coqc -noglob Held.v ); small=$?
  ( cd "$OUT/ctl" && watched 120 "$PMEM" Held-run.log coqc -noglob Held.v ); own=$?
  ( cd "$OUT/ctl" && watched 1 "$PMEM" Held-time.log coqc -noglob Held.v ); timed=$?
  ( cd "$OUT/ctl" && coqc -noglob FormTrue.v > FormTrue.log 2>&1 ); ftrue=$?
  ( cd "$OUT/ctl" && coqc -noglob FormFalse.v > FormFalse.log 2>&1 ); ffalse=$?
  echo "== the watch: a compile under a 20 MB limit ended with $small (96: stopped for memory); under this run's limit of $PMEM kB with $own (0: ended by itself); under a limit of one second with $timed (124: stopped for time)"
  echo "== the form of proof: a true statement compiled with $ftrue (0: accepted); a false one with $ffalse (not 0: refused)"
  export CTL_STATE="$OUT/ctl/state"
  echo held > "$CTL_STATE"
  if [ "$small" -ne 96 ] || [ "$own" -ne 0 ] || [ "$timed" -ne 124 ] || [ "$ftrue" -ne 0 ] || [ "$ffalse" -eq 0 ]; then
    echo "   !! A CONTROL FAILED: no module statement is asked in this shard (each is answered 95)"
    echo failed > "$CTL_STATE"
  fi
  DEADLINE=$(( $(date +%s) + ${JUDGE_BUDGET_SECONDS:-18000} ))
  export DEADLINE
  one() {
    local v="$1" c t1 rc limit
    c="${v%.v}"
    if [ "$(date +%s)" -ge "$DEADLINE" ]; then echo "97 0" > "$c.rc"; return 0; fi
    case "$(basename "$v")" in P_*) limit="$LIMIT_PATH" ;; PV_*) limit="$LIMIT_MODULE" ;; *) limit="$LIMIT_FRAME" ;; esac
    t1=$(date +%s)
    case "$(basename "$v")" in
      PV_*)
        if [ "$(cat "$CTL_STATE" 2>/dev/null)" != held ]; then echo "95 0" > "$c.rc"; return 0; fi
        watched "$limit" "$PMEM" "$c.log" coqc -Q "$PROOFS" AlmideTrust "$v"
        rc=$? ;;
      *)
        timeout "$limit" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
        rc=$? ;;
    esac
    # A statement that names a proof file this script did not compile is NOT a refusal: the kernel
    # never read the statement. It gets its own exit code (94), so the totals can say so.
    if [ "$rc" -ne 0 ] && grep -qE 'Cannot find a physical path|Unable to locate library|Cannot find library' "$c.log" 2>/dev/null; then rc=94; fi
    echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
  }
  export -f one
  ( find "$OUT/goals" -maxdepth 1 -name 'P_*.v'; find "$OUT/acquire" -maxdepth 1 -name '[ASN]_*.v'; find "$OUT/field" -maxdepth 1 -name 'F_*.v'
    find "$OUT/tag" -maxdepth 1 -name 'T_*.v'; find "$OUT/static" -maxdepth 1 -name 'K_*.v'
    find "$OUT/header" -maxdepth 1 -name 'H_*.v'; find "$OUT/release" -maxdepth 1 -name '[DN]_*.v'
    find "$OUT/statictree" -maxdepth 1 -name 'KT_*.v' 2>/dev/null; find "$OUT/headerstart" -maxdepth 1 -name 'HS_*.v' 2>/dev/null
    find "$OUT/headerfresh" -maxdepth 1 -name 'HF_*.v' 2>/dev/null
    find "$OUT/through" -maxdepth 1 -name 'PT_*.v' 2>/dev/null
    find "$OUT/prov" -maxdepth 1 -name 'PV_*.v' 2>/dev/null ) | sort \
    | awk -v s="$SHARD" -v of="$OF" -v only="${ONLY_PROV:-}" '
        only != "" && $0 !~ /\/PV_[0-9]*\.v$/ { next }      # `reprov`: the module statements alone
        { n = $0; sub(/.*_/, "", n); sub(/\.v$/, "", n); if ((n + 0) % of == s) print }' > "$OUT/mine-$SHARD.txt"
  echo "== shard $SHARD of $OF: $(wc -l < "$OUT/mine-$SHARD.txt" | tr -d ' ') statement(s)"
  t0=$(date +%s)
  xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {} < "$OUT/mine-$SHARD.txt"
  echo "== the kernel answered in $(( $(date +%s) - t0 )) s"
  sed 's/\.v$/.rc/' "$OUT/mine-$SHARD.txt" | while IFS= read -r r; do [ -f "$r" ] && cat "$r"; done \
    | awk '{ c[$1]++; t += $2 } END { printf "   by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " %d s of kernel time (0 compiled, 124 out of time, 96 a module statement stopped for memory, 95 a module statement not asked: a control failed, 97 not reached, 94 NOT READ: a proof file the statement names was not compiled, other: not accepted)\n", t }'
  # the answers; and, for the statements that print what the kernel proposed and then checked
  # (PV_), what it printed: the totals read the lists from there
  ( cd "$OUT" && sed "s|^$OUT/||; s/\.v$/.rc/" "mine-$SHARD.txt" > "pack-$SHARD.txt" \
      && { awk '/\/PV_[0-9]*\.v$/' "mine-$SHARD.txt" | sed "s|^$OUT/||; s/\.v$/.log/" \
             | while IFS= read -r l; do if [ -f "$l" ]; then echo "$l"; fi; done >> "pack-$SHARD.txt"; true; } \
      && tar -czf "rc-$SHARD.tgz" -T "pack-$SHARD.txt" ) || exit 1
  echo "   rc-$SHARD.tgz: $(du -k "$OUT/rc-$SHARD.tgz" | cut -f1) KB"
  ;;

sum)
  missing=0
  # `N_` of the acquire rule (a refusal the cutter proposes) is asked and listed too: the totals
  # stopped on its missing answer file when it was in neither list.
  for v in "$OUT"/goals/P_*.v "$OUT"/acquire/[ASN]_*.v "$OUT"/field/F_*.v "$OUT"/tag/T_*.v "$OUT"/static/K_*.v \
           "$OUT"/header/H_*.v "$OUT"/release/[DN]_*.v "$OUT"/statictree/KT_*.v "$OUT"/headerstart/HS_*.v "$OUT"/headerfresh/HF_*.v \
           "$OUT"/through/PT_*.v "$OUT"/prov/PV_*.v; do
    [ -e "$v" ] || continue
    [ -f "${v%.v}.rc" ] || { echo "98 0" > "${v%.v}.rc"; missing=$((missing + 1)); }
  done
  echo "== revision $(cat "$OUT/revision.txt" 2>/dev/null); statements with no answer file (their shard was lost): $missing"
  # Exit code 94: the statement names a proof file that was not compiled, so the kernel never read
  # it. The tables below have no word for that and print such a frame as `refused` or `not placed`;
  # this line is where it is told apart. Anything but 0 here means the compile chain is short.
  unread=$(find "$OUT" -mindepth 2 -maxdepth 2 -name '*.rc' -exec awk '$1 == 94 { print FILENAME }' {} + 2>/dev/null \
             | awk -F/ '{ d = $(NF - 1); n[d]++; t++ } END { printf "%d", t + 0; for (d in n) printf " (%s: %d)", d, n[d] }')
  echo "== statements the kernel NEVER READ, a proof file they name not being compiled (printed below as refused or not placed): $unread"
  python3 -I "$TOOLS/path_verdicts.py" "$OUT/goals" "$OUT/ranges.tsv" > "$OUT/path-by-module.txt" || { echo "path_verdicts.py failed"; tail -n 5 "$OUT/path-by-module.txt"; exit 1; }
  python3 -I "$TOOLS/acquire_verdicts.py" "$OUT/acquire" "$OUT/frames.tsv" > "$OUT/acquire-by-module.txt" || { echo "acquire_verdicts.py failed"; tail -n 5 "$OUT/acquire-by-module.txt"; exit 1; }
  python3 -I "$TOOLS/corpus_sum.py" "$OUT" || exit 1
  echo "== frames whose acquires the kernel did not accept:"
  awk -F'\t' '$6 != "accepted" { printf "   %s frame %s fn %s: %s (%s of %s placed; not placed: %s)\n", $1, $2, $3, $6, $5, $4, $7 }' "$OUT/frames.tsv" | head -n 80
  python3 -I "$TOOLS/field_verdicts.py" "$OUT/field" "$OUT/field-frames.tsv" || exit 1
  python3 -I "$TOOLS/tag_verdicts.py" "$OUT/tag" "$OUT/tag-frames.tsv" || exit 1
  python3 -I "$TOOLS/static_verdicts.py" "$OUT/static" "$OUT/static-functions.tsv" || exit 1
  python3 -I "$TOOLS/header_verdicts.py" "$OUT/header" "$OUT/header-functions.tsv" || exit 1
  python3 -I "$TOOLS/release_verdicts.py" "$OUT/release" "$OUT/release-frames.tsv" || exit 1
  # writes prov/acc.tsv, which the totals below read like every rule's list of accesses
  if [ -s "$OUT/prov/index.tsv" ]; then
    python3 -I "$YARD/prov_verdicts.py" "$OUT/prov" || exit 1
  else
    mkdir -p "$OUT/prov"
    : > "$OUT/prov/acc.tsv"
  fi
  echo "== release rule, frames by group of programs:"
  awk -F'\t' '{ g = ($1 ~ /^spec_/) ? "the contract programs" : "the outside programs"; n[g]++; v[g "\t" $6]++ }
              END { for (g in n) printf "   %s: %d frame(s): %d accepted, %d refused, %d not placed, %d out of time\n", g, n[g],
                      v[g "\taccepted"] + 0, v[g "\trefused"] + 0, v[g "\tnot placed"] + 0, v[g "\tout of time"] + 0 }' "$OUT/release-frames.tsv"
  echo "== frames with a named acquire, by group of programs:"
  awk -F'\t' '{ g = ($1 ~ /^spec_/) ? "the contract programs" : "the outside programs"; n[g]++; if ($6 == "accepted") a[g]++ }
              END { for (g in n) printf "   %s: %d of %d frame(s) accepted\n", g, a[g] + 0, n[g] }' "$OUT/frames.tsv"
  echo
  echo "######## THE CONTRACT PROGRAMS (the structural wall's fixtures: crates/almide-wasm/tests/golden/witness-fixtures.txt)"
  python3 -I "$YARD/yard_sum.py" "$OUT" --only spec_ || exit 1
  echo
  echo "######## THE OUTSIDE PROGRAMS (in no check's fixture list: ${EXTRA_DIRS-research/benchmark/perf examples})"
  if [ -f "$OUT/outside.txt" ] && [ -f "$OUT/not-emitted.txt" ]; then
    awk -F'\t' 'NR == FNR { out[$1] = 1; n++; next } ($2 in out) { bad++; why[$1]++ }
                END { printf "   %d outside program(s) with a main; %d of them not emitted for wasm (", n, bad + 0;
                      for (w in why) printf "%s: %d; ", w, why[w]; print "and so in no count below)" }' \
      "$OUT/outside.txt" "$OUT/not-emitted.txt"
  fi
  python3 -I "$YARD/yard_sum.py" "$OUT" --except spec_ || exit 1
  ;;

control)
  # A control of the rule about where an address came from (proofs/GuardProv.v), on kept
  # modules: every OTHER access the kernel listed, one of whose sources allows less than 128
  # bytes past it (a parameter or an allocation of unknown size: twelve; an allocation of the
  # constant size n: twelve and n; a constant: up to the heap's start) and whose offset is one
  # byte, gets the offset 127 in the module's bytes; the statement is made again of the changed
  # module, and the kernel is asked both. It fails when an access pushed out is still listed,
  # when an access not touched is lost, or when a statement of a changed module does not
  # compile. The heap's start is read from each module, changed or not, the way `cut` reads it.
  # Two more of the same modules: (1) the lists the kernel made of the UNCHANGED module are
  # checked of the CHANGED module's bytes (`all_ok`): the answer must be `false` -- the check
  # reads the module, not the proposer; (2) the constant size of an allocation is made smaller,
  # and an access through the one local that allocation is assigned to, at or past twelve and
  # the smaller size, must be listed no more (prov_control.py `old`, `shrink`); (3) the address
  # local of such an access is swapped for an i32 parameter the function never assigns: at
  # offset 12 or more it must be listed no more, at 4 or less it must stay listed with the
  # parameter for its source (`swap`).
  #   scripts/probe-yardstick.sh control <dir> <kept corpus dir (m/<name>.wasm, .anchors)> [<every nth module, default 8>]
  CORPUS="${3:?control <dir> <kept corpus dir> [<every>]}"
  EVERY="${4:-8}"
  bash "$ROOT/scripts/probe-yardstick.sh" judge "$OUT" compile 1 || { echo "the rules do not compile"; exit 1; }
  [ -f "$PROOFS/GuardProvClosed.vo" ] || { echo "the rule about where a value came from did not compile"; tail -n 30 "$OUT/coqc-prov.log"; exit 1; }
  # the module statements import it too (the shape they count beside the lists): without it none compiles, and a
  # control would read "refused" of a statement that was never asked
  [ -f "$PROOFS/GuardPartOwnShape.vo" ] || { echo "the shape the module statements count did not compile"; tail -n 30 "$OUT/coqc-prov.log"; exit 1; }
  # What no control below can show refused, because nothing in the rule looks: whether the block
  # is still allocated when the access comes. Stated as examples the kernel computes.
  if (cd "$PROOFS" && coqc -Q . AlmideTrust GuardProvLimit.v) > "$OUT/coqc-limit.log" 2>&1; then
    echo "== a stated limit, as $(grep -c '^Example ' "$PROOFS/GuardProvLimit.v") example(s) the kernel computes (proofs/GuardProvLimit.v): a block handed to a release and then read, and an old address read after a growth, are both STILL LISTED, with the sources they have without the call in the middle -- the rule does not say that a block is still allocated"
  else
    echo "proofs/GuardProvLimit.v does not compile:"; tail -n 20 "$OUT/coqc-limit.log"; exit 1
  fi
  export CORPUS
  find "$CORPUS/m" -name '*.wasm' | sort | awk -v e="$EVERY" 'NR % e == 1 || e == 1' > "$OUT/control-modules.txt"
  echo "== control: $(wc -l < "$OUT/control-modules.txt" | tr -d ' ') of $(find "$CORPUS/m" -name '*.wasm' | wc -l | tr -d ' ') kept module(s) (every ${EVERY}th)"
  mkdir -p "$OUT/control"
  ctlone() {
    local w="$1" lab d rc
    lab="$(basename "${w%.wasm}")"
    d="$OUT/control/$lab"; mkdir -p "$d/a" "$d/b" "$d/m"
    python3 -I "$TOOLS/cut_static.py" "$w" "${w%.wasm}.anchors" > "$d/a.cut" 2> /dev/null || : > "$d/a.cut"
    python3 -I "$YARD/prov_goals.py" "$TOOLS" "$d/a" --closed "$lab=$w,${w%.wasm}.anchors,$d/a.cut" > /dev/null 2>&1
    [ -f "$d/a/PV_00000.v" ] || { echo "$lab nothing-to-state" > "$d/line"; return 0; }
    python3 -I "$YARD/prov_control.py" tail "$d/a/PV_00000.v"
    timeout "${MODULE_GOAL_SECONDS:-900}" coqc -Q "$PROOFS" AlmideTrust "$d/a/PV_00000.v" > "$d/a/PV_00000.log" 2>&1; rc=$?
    [ "$rc" -eq 0 ] || { echo "$lab unchanged-exit $rc" > "$d/line"; return 0; }
    python3 -I "$YARD/prov_control.py" mutate "$TOOLS" "$w" "$d/a/PV_00000.log" "$d/m/x.wasm" > "$d/targets.txt"
    cp "${w%.wasm}.anchors" "$d/m/x.anchors"
    python3 -I "$TOOLS/cut_static.py" "$d/m/x.wasm" "$d/m/x.anchors" > "$d/b.cut" 2> /dev/null || : > "$d/b.cut"
    python3 -I "$YARD/prov_goals.py" "$TOOLS" "$d/b" --closed "$lab=$d/m/x.wasm,$d/m/x.anchors,$d/b.cut" > /dev/null 2>&1
    [ -f "$d/b/PV_00000.v" ] || { echo "$lab changed-not-stated" > "$d/line"; return 0; }
    python3 -I "$YARD/prov_control.py" tail "$d/b/PV_00000.v"
    timeout "${MODULE_GOAL_SECONDS:-900}" coqc -Q "$PROOFS" AlmideTrust "$d/b/PV_00000.v" > "$d/b/PV_00000.log" 2>&1; rc=$?
    local line orc flat alloc src
    line="$lab changed-exit $rc $(python3 -I "$YARD/prov_control.py" judge "$d/a/PV_00000.log" "$d/targets.txt" "$d/b/PV_00000.log" | head -n 1)"
    python3 -I "$YARD/prov_control.py" judge "$d/a/PV_00000.log" "$d/targets.txt" "$d/b/PV_00000.log" | grep 'STILL LISTED' > "$d/still.txt" || :
    # the lists the kernel made of the UNCHANGED module, checked of the CHANGED module's bytes
    if grep -q '^TARGET ' "$d/targets.txt"; then
      mkdir -p "$d/o"
      python3 -I "$YARD/prov_control.py" old "$d/a/PV_00000.v" "$d/b/PV_00000.v" "$d/o/PVX.v"
      timeout "${MODULE_GOAL_SECONDS:-900}" coqc -Q "$PROOFS" AlmideTrust "$d/o/PVX.v" > "$d/o/PVX.log" 2>&1; orc=$?
      flat="$(tr -d ' \n\t' < "$d/o/PVX.log")"
      line="$line OLD exit $orc changed $(echo "$flat" | grep -o '(7777,[a-z]*)' | head -n 1 | tr -d '()' | cut -d, -f2 | grep . || echo none) unchanged $(echo "$flat" | grep -o '(7778,[a-z]*)' | head -n 1 | tr -d '()' | cut -d, -f2 | grep . || echo none)"
    else
      line="$line OLD exit - changed none unchanged none"
    fi
    # an allocation's constant size made smaller: what was read or written past the smaller block
    mkdir -p "$d/s" "$d/sm"
    alloc="$(python3 -I "$YARD/prov_control.py" alloc "$d/a/PV_00000.v")"
    python3 -I "$YARD/prov_control.py" shrink "$TOOLS" "$w" "$d/a/PV_00000.log" "$alloc" "$d/sm/x.wasm" > "$d/shrink-targets.txt"
    if grep -q '^TARGET ' "$d/shrink-targets.txt"; then
      cp "${w%.wasm}.anchors" "$d/sm/x.anchors"
      python3 -I "$TOOLS/cut_static.py" "$d/sm/x.wasm" "$d/sm/x.anchors" > "$d/s.cut" 2> /dev/null || : > "$d/s.cut"
      python3 -I "$YARD/prov_goals.py" "$TOOLS" "$d/s" --closed "$lab=$d/sm/x.wasm,$d/sm/x.anchors,$d/s.cut" > /dev/null 2>&1
      if [ -f "$d/s/PV_00000.v" ]; then
        python3 -I "$YARD/prov_control.py" tail "$d/s/PV_00000.v"
        timeout "${MODULE_GOAL_SECONDS:-900}" coqc -Q "$PROOFS" AlmideTrust "$d/s/PV_00000.v" > "$d/s/PV_00000.log" 2>&1; src=$?
      else
        src=95
      fi
      line="$line SHRINK exit $src $(python3 -I "$YARD/prov_control.py" judge-shrink "$d/shrink-targets.txt" "$d/s/PV_00000.log" 2> /dev/null | head -n 1)"
    else
      line="$line SHRINK exit - SHRINK targets 0 still-listed 0"
    fi
    # the address local of such an access swapped for a parameter the function never assigns
    mkdir -p "$d/w" "$d/wm"
    python3 -I "$YARD/prov_control.py" swap "$TOOLS" "$w" "$d/a/PV_00000.log" "$alloc" "$d/wm/x.wasm" > "$d/swap-targets.txt"
    if grep -q '^TARGET ' "$d/swap-targets.txt"; then
      cp "${w%.wasm}.anchors" "$d/wm/x.anchors"
      python3 -I "$TOOLS/cut_static.py" "$d/wm/x.wasm" "$d/wm/x.anchors" > "$d/w.cut" 2> /dev/null || : > "$d/w.cut"
      python3 -I "$YARD/prov_goals.py" "$TOOLS" "$d/w" --closed "$lab=$d/wm/x.wasm,$d/wm/x.anchors,$d/w.cut" > /dev/null 2>&1
      if [ -f "$d/w/PV_00000.v" ]; then
        python3 -I "$YARD/prov_control.py" tail "$d/w/PV_00000.v"
        timeout "${MODULE_GOAL_SECONDS:-900}" coqc -Q "$PROOFS" AlmideTrust "$d/w/PV_00000.v" > "$d/w/PV_00000.log" 2>&1; src=$?
      else
        src=95
      fi
      line="$line SWAP exit $src $(python3 -I "$YARD/prov_control.py" judge-swap "$d/swap-targets.txt" "$d/w/PV_00000.log" 2> /dev/null | head -n 1)"
    else
      line="$line SWAP exit - SWAP out 0 still-listed 0 in 0 lost 0 still-an-allocation 0"
    fi
    echo "$line" > "$d/line"
  }
  export -f ctlone
  t0=$(date +%s)
  xargs -P "${JOBS:-4}" -I{} bash -c 'ctlone "$1"' _ {} < "$OUT/control-modules.txt"
  echo "== asked in $(( $(date +%s) - t0 )) s"
  cat "$OUT"/control/*/line > "$OUT/control-lines.txt"
  awk '
    $2 == "changed-exit" { n++; e[$3]++; tg += $6; st += $8; ob += $10; ol += $12; sz += $16; ot += $18
      if ($23 != "none") { on++; oe[$21]++; oc[$23]++; ou[$25]++ }
      if ($28 != "-") { sn++; se[$28]++; stg += $31; sst += $33 }
      if ($36 != "-") { wn++; we[$36]++; wo += $39; ws += $41; wi += $43; wl += $45; wb += $47 }
      next }
    { other[$2 " " $3]++ }
    END {
      printf "== control: %d module(s) asked both ways; statements of the changed modules by exit code:", n
      for (k in e) printf " %s: %d;", k, e[k]
      printf "\n   accesses pushed past what their sources allow: %d (every source an allocation of a known size: %d; a parameter, an allocation of unknown size or a constant among them: %d); of them STILL LISTED: %d\n", tg, sz, ot, st
      printf "   accesses listed and not touched: %d; of them LOST: %d\n", ob, ol
      for (k in other) printf "   not asked both ways (%s): %d\n", k, other[k]
      printf "== the lists made of the UNCHANGED module, checked of the CHANGED module (`all_ok`, the kernel computing): %d module(s) with an access pushed out; the answer `false`: %d; `true` (THE OLD LISTS STILL PASS): %d; no answer: %d; the same lists checked of the unchanged module `true`: %d\n", on, oc["false"], oc["true"], on - oc["false"] - oc["true"], ou["true"]
      printf "== an allocation'"'"'s constant size made smaller (accesses through a local assigned once, by that allocation, at or past twelve and the smaller size): %d module(s) with such an access; statements of the changed modules by exit code:", sn
      for (k in se) printf " %s: %d;", k, se[k]
      printf "\n   accesses now past their block: %d; of them STILL LISTED: %d\n", stg, sst
      printf "== the address local of such an access swapped for an i32 parameter the function never assigns: %d module(s) with such an access; statements of the changed modules by exit code:", wn
      for (k in we) printf " %s: %d;", k, we[k]
      printf "\n   at offset 12 or more (what a parameter held allows twelve bytes): %d; of them STILL LISTED: %d\n", wo, ws
      printf "   at offset 4 or less: %d; of them LOST: %d; still listed with an allocation alone for its source (THE SWAP NOT SEEN): %d\n", wi, wl, wb
      bad = st + ol + oc["true"] + (on - oc["false"] - oc["true"]) + (on - ou["true"]) + sst + ws + wl + wb
      for (k in e) if (k != 0) bad += e[k]
      for (k in se) if (k != 0) bad += se[k]
      for (k in we) if (k != 0) bad += we[k]
      if (n == 0 || tg == 0) { print "   !! the control pushed nothing: it shows nothing"; exit 1 }
      exit (bad > 0 ? 1 : 0)
    }' "$OUT/control-lines.txt" || { echo "THE CONTROL FAILED"; cat "$OUT"/control/*/still.txt 2> /dev/null | head -n 10; grep -h -E 'changed true|still-listed [1-9]' "$OUT/control-lines.txt" | cut -c1-300 | head -n 10; exit 1; }
  ;;

reprov)
  # The module statements (PV_: where the address of a load or a store came from,
  # proofs/GuardProv.v) written and asked AGAIN with this revision's rule, of the kept corpus of
  # an earlier run whose statements and answers are unpacked in <dir>. Every other rule's
  # statements and answers stay that run's, so the totals after this differ from that run's in
  # the module statements' rows alone. The earlier module statements and their answers are moved
  # to <dir>/prov-before; nothing is deleted. The heap's start each statement names is read
  # again from the kept module (cut_static.py), the way the `cut` mode reads it.
  #   scripts/probe-yardstick.sh reprov <dir> <kept corpus dir (m/<name>.wasm, .anchors)>
  CORPUS="${3:?reprov <dir> <kept corpus dir>}"
  [ -f "$OUT/modules.tsv" ] || { echo "no modules.tsv in $OUT: the earlier run's statements are not unpacked there"; exit 1; }
  [ ! -e "$OUT/prov-before" ] || { echo "$OUT/prov-before exists: this directory was asked again already"; exit 1; }
  if [ -d "$OUT/prov" ]; then mv "$OUT/prov" "$OUT/prov-before"; fi
  before="$(find "$OUT/prov-before" -maxdepth 1 -name 'PV_*.v' 2>/dev/null | wc -l | tr -d ' ')"
  mkdir -p "$OUT/prov" "$OUT/stc-again" "$OUT/st-again"
  export CORPUS
  stone() {
    local n="$1"
    timeout "${DRAFT_SECONDS:-300}" python3 -I "$TOOLS/cut_static.py" "$CORPUS/m/$n.wasm" "$CORPUS/m/$n.anchors" \
      > "$OUT/stc-again/$n.cut" 2> "$OUT/st-again/$n.err" || { : > "$OUT/stc-again/$n.cut"; echo failed > "$OUT/st-again/$n.failed"; }
  }
  export -f stone
  t0=$(date +%s)
  awk -F'\t' '$3 == "ok" { print $1 }' "$OUT/modules.tsv" > "$OUT/reprov-modules.txt"
  xargs -P "${JOBS:-4}" -I{} bash -c 'stone "$1"' _ {} < "$OUT/reprov-modules.txt"
  PROVS=(); absent=0
  while IFS= read -r n; do
    if [ ! -f "$CORPUS/m/$n.wasm" ] || [ ! -f "$CORPUS/m/$n.anchors" ]; then absent=$((absent + 1)); continue; fi
    PROVS+=("$n=$CORPUS/m/$n.wasm,$CORPUS/m/$n.anchors,$OUT/stc-again/$n.cut")
  done < "$OUT/reprov-modules.txt"
  echo "== asked again: $(wc -l < "$OUT/reprov-modules.txt" | tr -d ' ') module(s) the earlier run cut (it wrote $before module statement(s)); not in the kept corpus: $absent; the heap's start not read again (the statement then names none): $(find "$OUT/st-again" -name '*.failed' | wc -l | tr -d ' '); read in $(( $(date +%s) - t0 )) s"
  [ "${#PROVS[@]}" -gt 0 ] || { echo "nothing to state"; exit 1; }
  [ "$absent" -eq 0 ] || { echo "the kept corpus is not the earlier run's"; exit 1; }
  python3 -I "$YARD/prov_goals.py" "$TOOLS" "$OUT/prov" --closed "${PROVS[@]}" | sed 's/^/   /' || exit 1
  [ -s "$OUT/prov/index.tsv" ] || { echo "no module statement was written"; exit 1; }
  git -C "$ROOT" rev-parse HEAD > "$OUT/revision-reprov.txt"
  echo "== module statements written again at revision $(cat "$OUT/revision-reprov.txt"): $(find "$OUT/prov" -maxdepth 1 -name 'PV_*.v' | wc -l | tr -d ' ')"
  ONLY_PROV=1 bash "$ROOT/scripts/probe-yardstick.sh" judge "$OUT" 0 1 || exit 1
  ;;

*)
  echo "usage: scripts/probe-yardstick.sh cut|gates|judge|sum|control|reprov <dir> ..."; exit 2 ;;
esac
