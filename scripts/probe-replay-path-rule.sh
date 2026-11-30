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
      && coqc -Q . AlmideTrust GuardRelease.v && coqc -Q . AlmideTrust GuardSigs.v \
      && coqc -Q . AlmideTrust GuardReleaseNone.v && coqc -Q . AlmideTrust GuardAcquireNone.v \
      && coqc -Q . AlmideTrust GuardPathHist.v && coqc -Q . AlmideTrust GuardWasmRef.v \
      && coqc -Q . AlmideTrust GuardWasmFrame.v && coqc -Q . AlmideTrust GuardPathAdequate.v \
      && coqc -Q . AlmideTrust GuardWasmRefDiff.v && coqc -Q . AlmideTrust GuardEscape.v \
      && coqc -Q . AlmideTrust GuardApart.v && coqc -Q . AlmideTrust GuardReleaseTree.v \
      && coqc -Q . AlmideTrust GuardPathRefute.v && coqc -Q . AlmideTrust GuardPathDiff.v \
      && coqc -Q . AlmideTrust GuardPathFalse.v \
      && coqc -Q . AlmideTrust GuardTag.v && coqc -Q . AlmideTrust GuardStatic.v \
      && coqc -Q . AlmideTrust GuardHeader.v && coqc -Q . AlmideTrust GuardRulesAdequate.v \
      && coqc -Q . AlmideTrust GuardModule.v && coqc -Q . AlmideTrust GuardWrites.v \
      && coqc -Q . AlmideTrust GuardThrough.v && coqc -Q . AlmideTrust GuardOwnTree.v \
      && coqc -Q . AlmideTrust GuardReleaseTreeNone.v && coqc -Q . AlmideTrust GuardAcquireTree.v \
      && coqc -Q . AlmideTrust Subset.v && coqc -Q . AlmideTrust OwnershipChecker.v \
      && coqc -Q . AlmideTrust RuntimeModel.v && coqc -Q . AlmideTrust LargeList.v \
      && coqc -Q . AlmideTrust LargeTree.v && coqc -Q . AlmideTrust StructuralRuntime.v \
      && coqc -Q . AlmideTrust StructuralAlloc.v && coqc -Q . AlmideTrust StructuralDecode.v \
      && coqc -Q . AlmideTrust StructuralShipped.v && coqc -Q . AlmideTrust GuardFunction.v \
      && coqc -Q . AlmideTrust GuardOwnAdequate.v && coqc -Q . AlmideTrust GuardReleaseTreeClosed.v \
      && coqc -Q . AlmideTrust GuardEscapeClosed.v) > "$OUT/coqc.log" 2>&1; then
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
# One module's closed statements (scripts/probe-adequacy.sh's `own` does the
# same): the sections, the module's bytes, the kernel's reading of the bytes
# against the sections, then a file a function.
ownmod() {
  local d="$1" v c f t1 rc
  cd "$d" || return 0
  ls O_*.v > /dev/null 2>&1 || return 0
  if ! { coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W M.v > M.log 2>&1 \
         && coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W Wasm.v > Wasm.log 2>&1 \
         && coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W OwnOk.v > OwnOk.log 2>&1; }; then
    for v in O_*.v; do echo "1 0" > "${v%.v}.rc"; done
    return 0
  fi
  for v in O_*.v; do
    c="${v%.v}"; f="${c#O_}"
    if [ ! -f "B_$f.vo" ] && ! coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "B_$f.v" > "B_$f.log" 2>&1; then
      echo "1 0" > "$c.rc"; continue
    fi
    t1=$(date +%s)
    timeout "$LIMIT" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "$v" > "$c.log" 2>&1
    rc=$?
    echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
    grep '^OWN ' "$c.log" > "$c.adq" || true
  done
}

: > "$OUT/summary.tsv"
build || { echo "the unpatched tree does not build"; exit 1; }
for p in proofs/fixtures/heap-check/reinject/*.patch proofs/fixtures/history-replay/*.patch; do
  name="$(basename "$p" .patch)"
  case " ${ONLY:-$name} " in *" $name "*) ;; *) continue ;; esac
  issue="${name%%-*}"
  repro="$(ls proofs/fixtures/heap-check/reinject/"$issue"-*.almd 2>/dev/null | head -1)"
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
  # thirty; first the ones whose counterpart in the unpatched module it
  # proved): `not proved` does not say a statement is false. Where
  # proofs/fixtures/history-replay/refuted/ holds a proof that the very same
  # statement is FALSE (proofs/GuardPathFalse.v's `path_false`: the bytes are
  # a path, and in one state, its memory given as bytes, every test on the
  # path passes and the range lies outside the block), the kernel checks it,
  # and the statement is REFUTED.
  if [ -s "$OUT/$name.ranges.tsv.lost" ]; then
    nref=0; npaired=0; nrefpaired=0
    nentry=0; ntop=0; npathonly=0; npath=0; nnone=0; nnoans=0; nasked=0; nescref=0; mentry=0; mtop=0; mpath=0
    nenteredasked=0; nentered=0; mentered=0
    while IFS= read -r g; do
      paired=no
      if grep -qx "$g" "$OUT/$name.ranges.tsv.lost-paired" 2>/dev/null; then paired=yes; npaired=$((npaired + 1)); fi
      echo "   LOST-STATEMENT $name $g (its counterpart in the unpatched module proved: $paired):"
      sed -n '/^Example c/,/^Proof/p' "$G/$g.v" | sed 's/^/   | /'
      r="$(python3 -I "$TOOLS/find_refuted.py" "$G/$g.v" "$PROOFS/fixtures/history-replay/refuted")"
      if [ -n "$r" ]; then
        cp "$r" "$G/N_$g.v"
        one "$G/N_$g.v"
        if [ "$(cut -d' ' -f1 "$G/N_$g.rc")" = 0 ]; then
          echo "   REFUTED $name $g: the kernel checked a proof that this statement is FALSE ($(basename "$r"))"
          nref=$((nref + 1)); [ "$paired" = yes ] && nrefpaired=$((nrefpaired + 1))
          # The same refutation as a reference RUN (proofs/GuardEscape.v), from the
          # refutation's state, in two forms that are different things: the WHOLE
          # function from its first instruction (`entry` when every local the state
          # names is a parameter, `top` when it names one that is not), and the list
          # headed by the PATH's first instruction (`path`: the rest of a block, which
          # a function that guards the access has too -- by itself not evidence of a
          # defect). Each statement is counted under the strongest form that escapes.
          emsg="$(python3 -I "$TOOLS/escape_goals.py" "$G" "$g" "$r" "$OUT/$name.bug/a.anchors.wasm" "$OUT/$name.bug.cut" "$G/E_$g.v" --entered "$G/EE_$g.v" 2>&1 | tail -n 1 || true)"
          if [ -f "$G/E_$g.v" ]; then
            LIMIT="${ESCAPE_GOAL_SECONDS:-600}" one "$G/E_$g.v"
            esc="$(sed -n 's/^ESC //p' "$G/E_$g.log" | tr '\n' ',' | sed 's/,$//; s/,/, /g' || true)"
            echo "   ESCAPE $name $g ($emsg): ${esc:-no answer} [exit code and seconds: $(cat "$G/E_$g.rc")]"
            # When the state names a local that is not a parameter: one more run, of the
            # function ENTERED with the parameters it names and every other local zero.
            if [ -f "$G/EE_$g.v" ]; then
              LIMIT="${ESCAPE_GOAL_SECONDS:-600}" one "$G/EE_$g.v"
              ent="$(sed -n 's/^ESC //p' "$G/EE_$g.log" | tr '\n' ',' | sed 's/,$//; s/,/, /g' || true)"
              echo "   ESCAPE-ENTERED $name $g (the parameters the state names, every other local zero): ${ent:-no answer} [exit code and seconds: $(cat "$G/EE_$g.rc")]"
              nenteredasked=$((nenteredasked + 1))
              if grep -qx 'ESC entered escapes' "$G/EE_$g.log"; then nentered=$((nentered + 1)); fi
              if grep -qx 'ESC entered module' "$G/EE_$g.log"; then mentered=$((mentered + 1)); fi
            fi
            nasked=$((nasked + 1))
            if grep -qx 'ESC path escapes' "$G/E_$g.log"; then npath=$((npath + 1)); fi
            if grep -qx 'ESC entry escapes' "$G/E_$g.log"; then nentry=$((nentry + 1))
            elif grep -qx 'ESC top escapes' "$G/E_$g.log"; then ntop=$((ntop + 1))
            elif grep -qx 'ESC path escapes' "$G/E_$g.log"; then npathonly=$((npathonly + 1))
            elif grep -qE '^ESC (entry|top) no-escape$' "$G/E_$g.log" && grep -qx 'ESC path no-escape' "$G/E_$g.log"; then nnone=$((nnone + 1))
            else nnoans=$((nnoans + 1)); fi   # the file ran out of time before both runs were answered
            if grep -qE '^ESC (entry|top|path) refutes$' "$G/E_$g.log"; then nescref=$((nescref + 1)); fi
            if grep -qx 'ESC entry module' "$G/E_$g.log"; then mentry=$((mentry + 1)); fi
            if grep -qx 'ESC top module' "$G/E_$g.log"; then mtop=$((mtop + 1)); fi
            if grep -qx 'ESC path module' "$G/E_$g.log"; then mpath=$((mpath + 1)); fi
          else
            echo "   ESCAPE $name $g: $emsg"
          fi
        else
          echo "   the refutation on file for $g did not compile ($(basename "$r")): $(tail -n 3 "$G/N_$g.log" | tr '\n' ' ' | cut -c1-300)"
        fi
      else
        echo "   no refutation on file for $g"
      fi
    done < <(head -n 30 "$OUT/$name.ranges.tsv.lost")
    echo "   REFUTATIONS $name: of the $(wc -l < "$OUT/$name.ranges.tsv.lost" | tr -d ' ') statement(s) of the defect module the kernel did not accept, $nref shown false; of the $npaired whose counterpart in the unpatched module it proved, $nrefpaired shown false"
    echo "   ESCAPES $name: of the $nref statement(s) shown false, $nasked put to a reference run from the refutation's state. The run comes to the access with the range outside the block -- the function ENTERED (every local the state names a parameter): $nentry; else the function from its FIRST INSTRUCTION in a state that names a local that is not a parameter: $ntop; else only the REST OF THE BLOCK the path starts in (by itself not evidence of a defect): $npathonly; in neither, both runs answered: $nnone; NO ANSWER, the file ran out of time before both runs were answered: $nnoans. (The rest-of-the-block run escapes for $npath in all.) The run refutes the statement (escapes_refutes) for $nescref. Proved of the module's own bytes (function_escapes): entered $mentry, first instruction $mtop, rest of the block $mpath"
    echo "   ESCAPES-ENTERED $name: of the $nenteredasked statement(s) whose state names a local that is not a parameter, the function ENTERED with only the parameters it names (every other local zero, the same memory and answers) comes to the access with the range outside the block for $nentered; proved of the module's own bytes for $mentered"
  fi
  # The acquire rule (proofs/GuardAcquire.v): per frame of the anchor file's
  # `rc` line, every named acquire (`a<local>`) has its own call of the rc_inc
  # routine (`rcfns`, first index) that is handed the value that local holds.
  # The cutter proposes the calls; the kernel evaluates `acquire_frame`
  # (proofs/GuardAcquireNone.v: every named acquire of the record has its
  # certificate, each call's holder is one its acquire's name stands for,
  # windows within the bound). Where an acquire has no call, the kernel is
  # asked to try every window itself and say that no certificates exist
  # (`acquire_none`), or, failing a proposal for that, to count the rc_inc
  # calls itself (`acquire_short`).
  A="$OUT/$name.acquire"
  mkdir -p "$A"
  python3 -I "$TOOLS/cut_acquires.py" "$OUT/$name.base/a.anchors.wasm" "$OUT/$name.base/a.anchors" > "$A/base.cut" || { echo "   the acquire cutter failed on the unpatched module"; continue; }
  python3 -I "$TOOLS/cut_acquires.py" "$OUT/$name.bug/a.anchors.wasm" "$OUT/$name.bug/a.anchors" > "$A/bug.cut" || { echo "   the acquire cutter failed on the defect module"; continue; }
  python3 -I "$TOOLS/acquire_goals.py" "$A" "unpatched=$A/base.cut" "defect=$A/bug.cut" | sed 's/^/   /'
  # `TA_`, `TN_`: the same frames put to the rule that reads the function's
  # tree alone (proofs/GuardAcquireTree.v).
  find "$A" -maxdepth 1 \( -name '[ANS]_*.v' -o -name 'T[AN]_*.v' \) | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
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
    # `TD_`, `TN_`: the same frames put to the rule that reads the function's
    # tree alone (proofs/GuardReleaseTreeNone.v).
    # `TC_`: what the tree offers each call of a frame the cutter left a call
    # of with no event; `TP_`: certificates made of that, put to the tree's rule.
    find "$RL" -maxdepth 1 \( -name 'D_*.v' -o -name 'N_*.v' -o -name 'TD_*.v' -o -name 'TN_*.v' -o -name 'TC_*.v' \) | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
    python3 -I "$TOOLS/release_tree_propose.py" "$RL" | sed 's/^/   /'
    find "$RL" -maxdepth 1 -name 'TP_*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
    python3 -I "$TOOLS/release_verdicts.py" "$RL" "$OUT/$name.release-frames.tsv" --replay "$name" | sed 's/^/   /'
  else
    echo "   the release cutter failed: $(head -n 1 "$RL/base.err" "$RL/bug.err" 2>/dev/null | cut -c1-200 | tr '\n' ' ')"
    echo "   VERDICT $name: the release rule gives no verdict: the cutter failed"
  fi
  # The two ownership rules' answers once more, as CLOSED statements: about
  # the tree the kernel reads for each function out of the MODULE'S OWN BYTES
  # (proofs/GuardReleaseTreeClosed.v). Above, the body and the sections a
  # frame is asked with are the cutter's. scripts/probe-path-rule/own_goals.py
  # writes, per function: what each call is handed in every run; the frame
  # whole, accepted by the rule that reads the tree alone; and, for a frame
  # the cutter could not certify, its refusal -- no certificates at all make
  # that rule accept (the `REFUSAL` lines: in the defect module, the defect).
  OW="$OUT/$name.own"
  mkdir -p "$OW"
  [ -f "$RL/base.cut" ] || : > "$RL/base.cut"
  [ -f "$RL/bug.cut" ] || : > "$RL/bug.cut"
  if python3 -I "$TOOLS/own_goals.py" "$OW" \
       "unpatched=$OUT/$name.base/a.anchors.wasm=$RL/base.cut=$A/base.cut" \
       "defect=$OUT/$name.bug/a.anchors.wasm=$RL/bug.cut=$A/bug.cut" > "$OW/goals.log" 2>&1; then
    sed 's/^/   /' "$OW/goals.log"
    for d in "$OW/unpatched" "$OW/defect"; do
      [ -d "$d" ] && ( ownmod "$d" )
    done
    echo "   closed statements about each module's own bytes (unpatched, defect):"
    python3 -I "$TOOLS/own_verdicts.py" "$OW" 2>&1 | sed 's/^/   /'
  else
    echo "   the closed statements were not written: $(tail -n 1 "$OW/goals.log" | cut -c1-200)"
  fi
done
echo "== view rule summary (replay, module, sha, counted globals, with a closed list, functions with a call that may rebind one, such calls, accepted, refused, out of time)"
cat "$OUT/view-summary.tsv" 2>/dev/null
echo "== acquire rule summary (replay, module, sha, frames with a named acquire, acquires, accepted, too few calls by the kernel's count, refused, with an acquire not placed, out of time)"
cat "$OUT/acquire-summary.tsv" 2>/dev/null
echo "== summary (replay, module, sha, ranges, proved, proved but not carried, not proved, no guess, header words, out of time, accesses with no path)"
cat "$OUT/summary.tsv"
