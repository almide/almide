#!/usr/bin/env bash
# Probe only, not a gate: for how many of the paths the path rule judges
# (proofs/GuardPath.v) is the theorem that ties its reading of a window to a
# run of the function (proofs/GuardPathAdequate.v, over proofs/GuardWasmRef.v
# and proofs/GuardWasmFrame.v) about that path?
#
# The rule reads a path off the window's BYTES. The theorem is about a path
# read off the function's TREE. Per path the kernel is asked whether the two
# are one (`same_reading`), per function whether its body is a tree and no
# two instructions start at one byte. The cutters only propose
# (scripts/probe-path-rule/, untrusted).
#
#   scripts/probe-adequacy.sh proofs <dir>
#       Compile the proofs and print what each printed theorem assumes.
#   scripts/probe-adequacy.sh cut <dir>
#       Build every fixture of crates/almide-wasm/tests/golden/witness-fixtures.txt
#       as the wall does, cut each module's paths, and write the path rule's
#       statements (<dir>/goals) and the per-function files (<dir>/adq), and
#       <dir>/adequacy-goals.tgz holding all of it; the modules themselves go
#       to <dir>/adequacy-modules.tgz.
#   scripts/probe-adequacy.sh judge <dir> <shard> <of>
#       Compile the proofs, then ask the kernel every path statement whose
#       number is <shard> modulo <of> (PATH_GOAL_SECONDS, 45, each) and every
#       module's function files whose module number is <shard> modulo <of>
#       (ADQ_SECONDS, 300, each; one that comes to hold more than ADQ_KB
#       kilobytes, 3300000, is stopped and answers 96: four at a time must fit
#       the runner, and a runner out of memory loses the whole shard).
#       Writes <dir>/rc-<shard>.tgz.
#   scripts/probe-adequacy.sh sum <dir>
#       With every shard's answers in place: the totals.
#   scripts/probe-adequacy.sh own <dir>
#       On its own, one job: build and anchor every fixture, cut the release
#       calls and the acquires of each, and ask the kernel, per call the two
#       ownership rules gave a holder, the statement about every run of the
#       function (proofs/GuardOwnAdequate.v; OWN_FILE_SECONDS, 300, a file).
#       Writes <dir>/own-answers.tgz.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
CMD="${1:?usage: scripts/probe-adequacy.sh proofs|cut|judge|sum <dir> ...}"
OUT="${2:?usage: scripts/probe-adequacy.sh proofs|cut|judge|sum <dir> ...}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
PROOFS="$ROOT/proofs"
export OUT TOOLS PROOFS

compile_proofs() {
  local t0
  t0=$(date +%s)
  if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
        && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardSigs.v \
        && coqc -Q . AlmideTrust GuardPathHist.v && coqc -Q . AlmideTrust GuardWasmRef.v \
        && coqc -Q . AlmideTrust GuardWasmFrame.v && coqc -Q . AlmideTrust GuardPathAdequate.v \
        && coqc -Q . AlmideTrust GuardModule.v && coqc -Q . AlmideTrust GuardAcquire.v \
        && coqc -Q . AlmideTrust GuardTag.v && coqc -Q . AlmideTrust GuardStatic.v \
        && coqc -Q . AlmideTrust GuardHeader.v && coqc -Q . AlmideTrust GuardRulesAdequate.v \
        && coqc -Q . AlmideTrust GuardWrites.v \
        && coqc -Q . AlmideTrust Subset.v && coqc -Q . AlmideTrust OwnershipChecker.v \
        && coqc -Q . AlmideTrust RuntimeModel.v && coqc -Q . AlmideTrust LargeList.v \
        && coqc -Q . AlmideTrust LargeTree.v && coqc -Q . AlmideTrust StructuralRuntime.v \
        && coqc -Q . AlmideTrust StructuralAlloc.v && coqc -Q . AlmideTrust StructuralDecode.v \
        && coqc -Q . AlmideTrust StructuralShipped.v \
        && coqc -Q . AlmideTrust GuardFunction.v && coqc -Q . AlmideTrust GuardCompose.v \
        && coqc -Q . AlmideTrust GuardSet.v && coqc -Q . AlmideTrust GuardCalls.v \
        && coqc -Q . AlmideTrust GuardComposeArgs.v && coqc -Q . AlmideTrust GuardParts.v \
        && coqc -Q . AlmideTrust GuardFreeRun.v && coqc -Q . AlmideTrust GuardFreeSet.v \
        && coqc -Q . AlmideTrust GuardAllocRun.v && coqc -Q . AlmideTrust GuardPartsRun.v \
        && coqc -Q . AlmideTrust GuardPartsExample.v \
        && coqc -Q . AlmideTrust GuardBlocks.v \
        && coqc -Q . AlmideTrust GuardThrough.v \
        && coqc -Q . AlmideTrust GuardRelease.v && coqc -Q . AlmideTrust GuardOwnTree.v \
        && coqc -Q . AlmideTrust GuardOwnAdequate.v \
        && coqc -Q . AlmideTrust GuardReleaseNone.v && coqc -Q . AlmideTrust GuardApart.v \
        && coqc -Q . AlmideTrust GuardReleaseTree.v && coqc -Q . AlmideTrust GuardReleaseTreeNone.v \
        && coqc -Q . AlmideTrust GuardAcquireNone.v && coqc -Q . AlmideTrust GuardAcquireTree.v \
        && coqc -Q . AlmideTrust GuardReleaseTreeClosed.v) > "$OUT/coqc.log" 2>&1; then
    echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
  fi
  echo "== proofs/GuardPath.v, GuardSigs.v, GuardPathHist.v, GuardWasmRef.v, GuardWasmFrame.v, GuardPathAdequate.v, GuardModule.v, the header, tag and static rules, GuardRulesAdequate.v and GuardWrites.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
  echo "== what each printed theorem assumes (in the order the files print them):"
  grep -n 'Closed under the global context\|Axioms:' "$OUT/coqc.log"
  if grep -q 'Axioms:' "$OUT/coqc.log"; then
    echo "a theorem assumes an axiom:"; grep -n -A6 'Axioms:' "$OUT/coqc.log"; exit 1
  fi
}

case "$CMD" in
proofs)
  compile_proofs
  ;;

cut)
  TD="${CARGO_TARGET_DIR:-$ROOT/target}/debug"
  ALMIDE="$TD/almide"
  PRODUCER="$TD/examples/emit_structural_bundle"
  t0=$(date +%s)
  cargo build -q --bin almide && cargo build -q -p almide-wasm --example emit_structural_bundle \
    || { echo "the tree does not build"; exit 1; }
  echo "== the compiler and the bundle producer built in $(( $(date +%s) - t0 )) s"
  mkdir -p "$OUT/mods" "$OUT/cut" "$OUT/goals" "$OUT/adq"
  grep -v -E '^(#|$)' crates/almide-wasm/tests/golden/witness-fixtures.txt \
    | awk '{ printf "m%04d\t%s\n", NR, $0 }' > "$OUT/listed.tsv"
  echo "== $(wc -l < "$OUT/listed.tsv") fixture(s) listed"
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
    echo "built" > "$d/status"
  done < "$OUT/listed.tsv"
  echo "== built and anchored in $(( $(date +%s) - t0 )) s"
  cutone() {
    local m="$1" d="$OUT/mods/$1" alloc
    [ "$(cat "$d/status" 2>/dev/null)" = built ] || return 0
    alloc="$(awk '$1 == "alloc" { print $2 }' "$d/a.anchors")"
    case "$alloc" in ''|*[!0-9]*) alloc=- ;; esac
    if ! python3 -I "$TOOLS/cut_paths.py" "$d/a.wasm" "$alloc" > "$OUT/cut/$m.cut" 2> "$d/cut.err"; then
      echo "path-cutter-failed" > "$d/status"; return 0
    fi
    # What the header, the tag and the static-address rules are asked of the
    # same module (adequacy_goals.py reads them beside the path cut). A
    # cutter that fails leaves the rule nothing to be asked here.
    python3 -I "$TOOLS/cut_headers.py" "$d/a.wasm" "$d/a.anchors" > "$OUT/cut/$m.hdr" 2> "$d/hdr.err" || : > "$OUT/cut/$m.hdr"
    python3 -I "$TOOLS/cut_tags.py" "$d/a.wasm" "$d/a.bundle" "$d/a.anchors" > "$OUT/cut/$m.tag" 2> "$d/tag.err" || : > "$OUT/cut/$m.tag"
    python3 -I "$TOOLS/cut_static.py" "$d/a.wasm" "$d/a.anchors" > "$OUT/cut/$m.sta" 2> "$d/sta.err" || : > "$OUT/cut/$m.sta"
    # The writes' paths again, a call of another function passed on the way
    # (proofs/GuardThrough.v reads them off the tree; GuardPath.v's own rule
    # has no such window, so path_goals.py is not handed these).
    python3 -I "$TOOLS/cut_paths.py" "$d/a.wasm" "$alloc" --calls --writes > "$OUT/cut/$m.cutc" 2> "$d/cutc.err" || : > "$OUT/cut/$m.cutc"
    echo "ok" > "$d/status"
  }
  export -f cutone
  t0=$(date +%s)
  cut -f1 "$OUT/listed.tsv" | xargs -P "${JOBS:-4}" -I{} bash -c 'cutone "$1"' _ {}
  echo "== cut in $(( $(date +%s) - t0 )) s"
  : > "$OUT/modules.tsv"
  PATHS=(); ADQS=()
  while IFS=$'\t' read -r m f; do
    d="$OUT/mods/$m"
    st="$(cat "$d/status" 2>/dev/null || echo missing)"
    if [ -f "$d/a.wasm" ]; then
      printf '%s\t%s\t%s\t%s\t%s\n' "$m" "$f" "$st" "$(sha256sum < "$d/a.wasm" | cut -c1-64)" "$(wc -c < "$d/a.wasm" | tr -d ' ')" >> "$OUT/modules.tsv"
    else
      printf '%s\t%s\t%s\t-\t0\n' "$m" "$f" "$st" >> "$OUT/modules.tsv"
    fi
    if [ "$st" = ok ]; then
      PATHS+=("$m=$OUT/cut/$m.cut"); ADQS+=("$m=$d/a.wasm=$OUT/cut/$m.cut")
    fi
  done < "$OUT/listed.tsv"
  echo "== modules by status: $(cut -f3 "$OUT/modules.tsv" | sort | uniq -c | tr '\n' ' ')"
  awk -F'\t' '$3 != "ok" { print "   not cut: " $1 " " $2 " (" $3 ")" }' "$OUT/modules.tsv" | head -n 40
  [ "${#PATHS[@]}" -gt 0 ] || { echo "no module was cut"; exit 1; }
  echo "== path rule statements"
  python3 -I "$TOOLS/path_goals.py" "$OUT/goals" "${PATHS[@]}" | sed 's/^/   /' || exit 1
  echo "== per-function files"
  python3 -I "$TOOLS/adequacy_goals.py" "$OUT/adq" "${ADQS[@]}" | sed 's/^/   /' || exit 1
  echo "   $(find "$OUT/goals" -maxdepth 1 -name 'P_*.v' | wc -l | tr -d ' ') path statement file(s), $(du -sm "$OUT/goals" | cut -f1) MB; $(find "$OUT/adq" -name 'F_*.v' | wc -l | tr -d ' ') function file(s), $(du -sm "$OUT/adq" | cut -f1) MB"
  tar -C "$OUT" -czf "$OUT/adequacy-goals.tgz" goals adq modules.tsv || exit 1
  echo "   adequacy-goals.tgz: $(du -m "$OUT/adequacy-goals.tgz" | cut -f1) MB"
  # The modules themselves, for scripts/probe-diff-ref.sh (list.tsv: fixture,
  # label; m/<label>.wasm), each with its anchors (m/<label>.anchors: the
  # cutters read the allocator's index and the heap's start off them).
  mkdir -p "$OUT/keep/m"
  awk -F'\t' '$3 == "ok" { print $2 "\t" $1 }' "$OUT/modules.tsv" > "$OUT/keep/list.tsv"
  while IFS=$'\t' read -r _f m; do
    cp "$OUT/mods/$m/a.wasm" "$OUT/keep/m/$m.wasm" && cp "$OUT/mods/$m/a.anchors" "$OUT/keep/m/$m.anchors" || exit 1
  done < "$OUT/keep/list.tsv"
  git rev-parse HEAD > "$OUT/keep/revision.txt"
  tar -C "$OUT/keep" -czf "$OUT/adequacy-modules.tgz" list.tsv m revision.txt || exit 1
  echo "   adequacy-modules.tgz: $(wc -l < "$OUT/keep/list.tsv" | tr -d ' ') module(s), $(du -m "$OUT/adequacy-modules.tgz" | cut -f1) MB"
  ;;

judge)
  SHARD="${3:?judge <dir> <shard> <of>}"
  OF="${4:?judge <dir> <shard> <of>}"
  export LIMIT="${PATH_GOAL_SECONDS:-45}"
  export ALIMIT="${ADQ_SECONDS:-300}"
  export AMEM="${ADQ_KB:-3300000}"
  compile_proofs
  DEADLINE=$(( $(date +%s) + ${JUDGE_BUDGET_SECONDS:-18000} ))
  export DEADLINE
  one() {
    local v="$1" c t1 rc
    c="${v%.v}"
    if [ "$(date +%s)" -ge "$DEADLINE" ]; then echo "97 0" > "$c.rc"; return 0; fi
    t1=$(date +%s)
    timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
    rc=$?
    echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
  }
  # One module's files, in order: its sections first (M.v), its own bytes
  # (Wasm.v) and what the closed theorems about its functions share (Ok.v:
  # the sections are the module's, one 32-bit unshared memory, the code
  # section's entries), then per function its body (B_<f>.v), its paths
  # (F_<f>_<n>.v), ONE closed theorem about it (T_<f>.v) and, where that did
  # not compile, which of its writes is not judged (K_<f>.v); a function with
  # no writing instruction that a set closed under calls may hold (N_<f>.v);
  # then the set closed_set.py proposes from what compiled, as ONE theorem
  # about the module (S.v, proofs/GuardSet.v); then the module's bytes read
  # against every body asked about (Mod.v).
  adqone() {
    local d="$1" v c f t1 rc pid stop fam kb pids q okrc
    cd "$d" || return 0
    if ! coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W M.v > M.log 2>&1; then
      for v in F_*.v T_*.v N_*.v K_*.v; do [ -f "$v" ] && echo "1 0" > "${v%.v}.rc"; done
      return 0
    fi
    t1=$(date +%s)
    okrc=1
    if coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W Wasm.v > Wasm.log 2>&1; then
      timeout "$ALIMIT" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W Ok.v > Ok.log 2>&1
      okrc=$?
    fi
    echo "$okrc $(( $(date +%s) - t1 ))" > Ok.rc
    for v in F_*.v T_*.v N_*.v K_*.v; do
      [ -f "$v" ] || continue
      c="${v%.v}"
      if [ "$(date +%s)" -ge "$DEADLINE" ]; then echo "97 0" > "$c.rc"; continue; fi
      # F_<function>_<n> (its paths and the three rules), T_<function> (the
      # closed theorem), N_<function> (no writing instruction) and
      # K_<function> (the function as a whole, write by write): the
      # function's body is B_<function>, compiled once.
      case "$c" in
        F_*) f="${c#F_}"; f="${f%_*}" ;;
        T_*) f="${c#T_}" ;;
        N_*) f="${c#N_}" ;;
        *) f="${c#K_}" ;;
      esac
      case "$c" in
        # No closed theorem for a module whose Ok.v did not compile.
        T_*|N_*) if [ "$okrc" -ne 0 ]; then echo "95 0" > "$c.rc"; : > "$c.adq"; continue; fi ;;
        # The write-by-write file only says why a theorem did not compile.
        K_*) if [ -f "T_$f.rc" ] && [ "$(cut -d' ' -f1 "T_$f.rc")" = 0 ]; then continue; fi ;;
      esac
      if [ ! -f "B_$f.vo" ] && ! coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "B_$f.v" > "B_$f.log" 2>&1; then
        echo "1 0" > "$c.rc"; continue
      fi
      t1=$(date +%s)
      # Watched five times a second, with everything it started (`fam`: the
      # kilobytes they hold, then their pids): stopped at ALIMIT seconds (124)
      # or at AMEM kilobytes resident (96).
      coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "$v" > "$c.log" 2>&1 &
      pid=$!
      stop=0
      while kill -0 "$pid" 2>/dev/null; do
        fam="$(ps -e -o pid=,ppid=,rss= | awk -v root="$pid" '
          { pp[$1] = $2; r[$1] = $3 }
          END { for (p in pp) { q = p; n = 0
                                while (q != root && (q in pp) && n < 64) { q = pp[q]; n++ }
                                if (q == root) { s += r[p]; l = l " " p } }
                print s + 0 l }')"
        read -r kb pids <<< "$fam"
        if [ "${kb:-0}" -gt "$AMEM" ]; then stop=96
        elif [ $(( $(date +%s) - t1 )) -ge "$ALIMIT" ]; then stop=124
        fi
        if [ "$stop" -ne 0 ]; then
          for q in $pids "$pid"; do kill -9 "$q" 2>/dev/null; done
          break
        fi
        sleep 0.2
      done
      wait "$pid"
      rc=$?
      [ "$stop" -ne 0 ] && rc=$stop
      echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
      grep -E '^(ADQ|RULE|BASE|WRITE|WHOLE|THM|CALLS|NOW) |^Closed under the global context|^Axioms:' "$c.log" > "$c.adq" || true
    done
    # The set closed under calls: proposed from the T and N files that
    # compiled (closed_set.py, untrusted), then asked of the kernel as one
    # theorem. No S.v when the set proposed is empty.
    if [ "$okrc" -eq 0 ] && [ "$(date +%s)" -lt "$DEADLINE" ]; then
      python3 -I "$TOOLS/closed_set.py" "$(dirname "$d")" "$(basename "$d")" > S.gen 2>&1 || true
      # S: members that write only what they allocated (proofs/GuardSet.v).
      # SA: members may also write the twelve bytes at an address they were
      # handed (proofs/GuardComposeArgs.v). SP: besides, a member may call an
      # import or the proven free routine, a premise at each such call
      # (proofs/GuardParts.v). SF: SP's members where they call the free
      # routine, each such call a run of the routine's own tree and no premise
      # (proofs/GuardFreeSet.v). SR: the allocator's calls too, runs of the
      # tree the kernel reads for it off this module (proofs/GuardPartsRun.v).
      for c in S SA SP SF SR; do
        [ -f "$c.v" ] || continue
        t1=$(date +%s)
        timeout "$ALIMIT" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "$c.v" > "$c.log" 2>&1
        echo "$? $(( $(date +%s) - t1 ))" > "$c.rc"
        grep -E '^SET[APFR]? |^Closed under the global context|^Axioms:' "$c.log" > "$c.adq" || true
      done
    fi
    t1=$(date +%s)
    timeout "$ALIMIT" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W Mod.v > Mod.log 2>&1
    echo "$? $(( $(date +%s) - t1 ))" > Mod.rc
    grep '^MOD ' Mod.log > Mod.mod || true
  }
  export -f one adqone
  # A module goes to the shard that so far holds the fewest bytes of
  # questions, the heaviest modules first (by module number one shard held
  # the corpus's largest functions and ran half as long again as the rest).
  # Every shard computes the same split from the same files: the bytes of the
  # .v files, the module's name to break a tie.
  find "$OUT/adq" -mindepth 1 -maxdepth 1 -type d | sort | while IFS= read -r d; do
    printf '%s\t%s\n' "$(find "$d" -maxdepth 1 -name '*.v' -printf '%s\n' | awk '{ t += $1 } END { print t + 0 }')" "$d"
  done | sort -t$'\t' -k1,1nr -k2,2 \
    | awk -F'\t' -v s="$SHARD" -v of="$OF" '
        { best = 0; for (i = 1; i < of; i++) if (load[i] + 0 < load[best] + 0) best = i
          load[best] += $1; if (best == s) print $2 }' | sort > "$OUT/adq-mine-$SHARD.txt"
  echo "== shard $SHARD of $OF: $(wc -l < "$OUT/adq-mine-$SHARD.txt" | tr -d ' ') module(s) of function files, $ALIMIT s each file"
  t0=$(date +%s)
  xargs -P "${JOBS:-4}" -I{} bash -c 'adqone "$1"' _ {} < "$OUT/adq-mine-$SHARD.txt"
  echo "== the kernel answered the function files in $(( $(date +%s) - t0 )) s"
  while IFS= read -r d; do cat "$d"/F_*.rc 2>/dev/null; done < "$OUT/adq-mine-$SHARD.txt" \
    | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   function files by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " slowest %d s; %d s of kernel time (0 compiled, 124 out of time, 96 out of memory, 97 not reached)\n", mx, t }'
  while IFS= read -r d; do cat "$d"/T_*.rc 2>/dev/null; done < "$OUT/adq-mine-$SHARD.txt" \
    | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   closed-theorem files by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " slowest %d s; %d s of kernel time (0 the theorem compiled, 95 the module has no Ok.v, other: it did not)\n", mx, t }'
  while IFS= read -r d; do cat "$d"/K_*.rc 2>/dev/null; done < "$OUT/adq-mine-$SHARD.txt" \
    | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   write-by-write files (functions with no closed theorem) by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " slowest %d s; %d s of kernel time\n", mx, t }'
  while IFS= read -r d; do cat "$d"/Ok.rc 2>/dev/null; done < "$OUT/adq-mine-$SHARD.txt" \
    | awk '{ c[$1]++; t += $2 } END { printf "   modules by Ok.v exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " %d s of kernel time\n", t }'
  while IFS= read -r d; do cat "$d"/N_*.rc 2>/dev/null; done < "$OUT/adq-mine-$SHARD.txt" \
    | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   no-write function files by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " slowest %d s; %d s of kernel time\n", mx, t }'
  while IFS= read -r d; do cat "$d"/S.rc "$d"/SA.rc "$d"/SP.rc "$d"/SF.rc "$d"/SR.rc 2>/dev/null; done < "$OUT/adq-mine-$SHARD.txt" \
    | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   set theorems (five a module at most) by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " slowest %d s; %d s of kernel time\n", mx, t }'
  find "$OUT/goals" -maxdepth 1 -name 'P_*.v' | sort \
    | awk -v s="$SHARD" -v of="$OF" '{ n = $0; sub(/.*_/, "", n); sub(/\.v$/, "", n); if ((n + 0) % of == s) print }' > "$OUT/mine-$SHARD.txt"
  echo "== shard $SHARD of $OF: $(wc -l < "$OUT/mine-$SHARD.txt" | tr -d ' ') path statement(s), $LIMIT s each"
  t0=$(date +%s)
  xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {} < "$OUT/mine-$SHARD.txt"
  echo "== the kernel answered the path statements in $(( $(date +%s) - t0 )) s"
  sed 's/\.v$/.rc/' "$OUT/mine-$SHARD.txt" | while IFS= read -r r; do [ -f "$r" ] && cat "$r"; done \
    | awk '{ c[$1]++; t += $2 } END { printf "   path statements by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " %d s of kernel time (0 compiled, 124 out of time, 97 not reached, other: did not compile)\n", t }'
  ( cd "$OUT" && { sed "s|^$OUT/||; s/\.v$/.rc/" "mine-$SHARD.txt"
                   while IFS= read -r d; do find "$d" -name 'F_*.rc' -o -name 'F_*.adq' -o -name 'K_*.rc' -o -name 'K_*.adq' -o -name 'T_*.rc' -o -name 'T_*.adq' -o -name 'N_*.rc' -o -name 'N_*.adq' -o -name 'S.rc' -o -name 'S.adq' -o -name 'S.tsv' -o -name 'S.why' -o -name 'S.gen' -o -name 'SA.rc' -o -name 'SA.adq' -o -name 'SA.tsv' -o -name 'SA.why' -o -name 'SP.rc' -o -name 'SP.adq' -o -name 'SP.tsv' -o -name 'SP.why' -o -name 'SP.prem' -o -name 'SF.rc' -o -name 'SF.adq' -o -name 'SF.tsv' -o -name 'SF.why' -o -name 'SF.prem' -o -name 'SR.rc' -o -name 'SR.adq' -o -name 'SR.tsv' -o -name 'SR.why' -o -name 'SR.prem' -o -name 'Ok.rc' -o -name 'Mod.rc' -o -name 'Mod.mod'; done < "adq-mine-$SHARD.txt" | sed "s|^$OUT/||"; } \
      | tar -czf "rc-$SHARD.tgz" -T - ) || exit 1
  echo "   rc-$SHARD.tgz: $(du -k "$OUT/rc-$SHARD.tgz" | cut -f1) KB"
  ;;

own)
  # The two ownership rules' calls, asked on the function's tree
  # (proofs/GuardOwnAdequate.v): build and anchor every fixture as `cut` does,
  # cut its release calls and its acquires (untrusted cutters), write the
  # questions (own_goals.py) and ask the kernel. One job.
  compile_proofs
  # Beside: the execution through a call worked in proofs/GuardExecExample.v,
  # and the same two functions run by an engine as one module
  # (exec_example.py: the memory the engine leaves, put to the kernel).
  if (cd proofs && coqc -Q . AlmideTrust GuardExecExample.v) > "$OUT/exec-coqc.log" 2>&1; then
    echo "== proofs/GuardExecExample.v compiles: $(grep -c 'Closed under the global context' "$OUT/exec-coqc.log") theorem(s) printed closed; axioms: $(grep -c 'Axioms:' "$OUT/exec-coqc.log")"
    python3 -I "$TOOLS/exec_example.py" "$OUT/exec" "$ROOT/proofs" | sed 's/^/   /'
  else
    echo "== proofs/GuardExecExample.v does not compile:"; tail -n 20 "$OUT/exec-coqc.log"
  fi
  TD="${CARGO_TARGET_DIR:-$ROOT/target}/debug"
  ALMIDE="$TD/almide"
  PRODUCER="$TD/examples/emit_structural_bundle"
  t0=$(date +%s)
  cargo build -q --bin almide && cargo build -q -p almide-wasm --example emit_structural_bundle \
    || { echo "the tree does not build"; exit 1; }
  echo "== the compiler and the bundle producer built in $(( $(date +%s) - t0 )) s"
  mkdir -p "$OUT/mods" "$OUT/cut" "$OUT/adq"
  grep -v -E '^(#|$)' crates/almide-wasm/tests/golden/witness-fixtures.txt \
    | awk '{ printf "m%04d\t%s\n", NR, $0 }' > "$OUT/listed.tsv"
  echo "== $(wc -l < "$OUT/listed.tsv") fixture(s) listed"
  t0=$(date +%s)
  OWNS=()
  while IFS=$'\t' read -r m f; do
    d="$OUT/mods/$m"
    mkdir -p "$d"
    "$ALMIDE" build "$f" --target wasm -o "$d/a.wasm" > "$d/build.err" 2>&1 || continue
    "$PRODUCER" "$f" --artifact "$d/a.wasm" --anchors "$d/a.anchors" > "$d/a.bundle" 2> "$d/producer.err" || continue
    python3 -I "$TOOLS/cut_releases.py" "$d/a.wasm" "$d/a.anchors" > "$OUT/cut/$m.rel" 2> "$d/rel.err" || : > "$OUT/cut/$m.rel"
    python3 -I "$TOOLS/cut_acquires.py" "$d/a.wasm" "$d/a.anchors" > "$OUT/cut/$m.acq" 2> "$d/acq.err" || : > "$OUT/cut/$m.acq"
    OWNS+=("$m=$d/a.wasm=$OUT/cut/$m.rel=$OUT/cut/$m.acq")
  done < "$OUT/listed.tsv"
  echo "== built, anchored and cut in $(( $(date +%s) - t0 )) s: ${#OWNS[@]} module(s)"
  [ "${#OWNS[@]}" -gt 0 ] || { echo "no module was built"; exit 1; }
  python3 -I "$TOOLS/own_goals.py" "$OUT/adq" "${OWNS[@]}" | sed 's/^/   /' || exit 1
  # A module's files one after another (they share M.vo and the bodies),
  # the modules four at a time.
  ownmod() {
    local d="$1" v c f t1 rc
    cd "$d" || return 0
    ls O_*.v > /dev/null 2>&1 || return 0
    # The sections, the module's own bytes, and the kernel's reading of the
    # bytes against the sections (once a module): what every question about
    # one of its functions stands on.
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
      timeout "${OWN_FILE_SECONDS:-300}" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "$v" > "$c.log" 2>&1
      rc=$?
      echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
      grep '^OWN ' "$c.log" > "$c.adq" || true
    done
  }
  export -f ownmod
  t0=$(date +%s)
  find "$OUT/adq" -mindepth 1 -maxdepth 1 -type d | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'ownmod "$1"' _ {}
  echo "== the kernel answered $(find "$OUT/adq" -name 'O_*.rc' | wc -l | tr -d ' ') file(s) in $(( $(date +%s) - t0 )) s"
  python3 -I "$TOOLS/own_verdicts.py" "$OUT/adq" || exit 1
  ( cd "$OUT" && { echo adq/own.tsv; find adq -name 'O_*.rc' -o -name 'O_*.adq'; } | tar -czf own-answers.tgz -T - ) || exit 1
  ;;

tree)
  # The four rules that read a function's tree, a call on the path or not
  # (GuardStaticTree.v, GuardHeaderTree.v, GuardHeaderFreshTree.v,
  # GuardThrough.v), asked as CLOSED statements about each module's bytes
  # (proofs/GuardTreeClosed.v): build and anchor the fixtures as `own` does
  # (SHARD of SHARDS: the fixtures whose number in the list leaves that
  # remainder), cut (untrusted cutters), write the questions (tree_goals.py)
  # and ask the kernel. Writes <dir>/tree-answers.tgz.
  compile_proofs
  if ! (cd proofs && coqc -Q . AlmideTrust GuardStaticTree.v && coqc -Q . AlmideTrust GuardHeaderTree.v \
        && coqc -Q . AlmideTrust GuardHeaderFreshTree.v && coqc -Q . AlmideTrust GuardTreeClosed.v) > "$OUT/coqc-tree.log" 2>&1; then
    echo "the tree rules do not compile:"; tail -n 40 "$OUT/coqc-tree.log"; exit 1
  fi
  echo "== the tree rules and their closed statements compile: $(grep -c 'Closed under the global context' "$OUT/coqc-tree.log") theorem(s) printed closed; axioms: $(grep -c 'Axioms:' "$OUT/coqc-tree.log")"
  if grep -q 'Axioms:' "$OUT/coqc-tree.log"; then
    echo "a theorem assumes an axiom:"; grep -n -A6 'Axioms:' "$OUT/coqc-tree.log"; exit 1
  fi
  TD="${CARGO_TARGET_DIR:-$ROOT/target}/debug"
  ALMIDE="$TD/almide"
  PRODUCER="$TD/examples/emit_structural_bundle"
  t0=$(date +%s)
  cargo build -q --bin almide && cargo build -q -p almide-wasm --example emit_structural_bundle \
    || { echo "the tree does not build"; exit 1; }
  echo "== revision $(git rev-parse HEAD); the compiler and the bundle producer built in $(( $(date +%s) - t0 )) s"
  mkdir -p "$OUT/mods" "$OUT/cut" "$OUT/adq"
  grep -v -E '^(#|$)' crates/almide-wasm/tests/golden/witness-fixtures.txt \
    | awk '{ printf "m%04d\t%s\n", NR, $0 }' > "$OUT/listed.all"
  awk -F'\t' -v s="${SHARD:-0}" -v n="${SHARDS:-1}" '((NR - 1) % n) == s' "$OUT/listed.all" > "$OUT/listed.tsv"
  echo "== $(wc -l < "$OUT/listed.tsv" | tr -d ' ') of $(wc -l < "$OUT/listed.all" | tr -d ' ') fixture(s) (shard ${SHARD:-0} of ${SHARDS:-1})"
  t0=$(date +%s)
  TREES=()
  while IFS=$'\t' read -r m f; do
    d="$OUT/mods/$m"
    mkdir -p "$d"
    "$ALMIDE" build "$f" --target wasm -o "$d/a.wasm" > "$d/build.err" 2>&1 || continue
    "$PRODUCER" "$f" --artifact "$d/a.wasm" --anchors "$d/a.anchors" > "$d/a.bundle" 2> "$d/producer.err" || continue
    alloc="$(awk '$1 == "alloc" { print $2 }' "$d/a.anchors")"
    case "$alloc" in ''|*[!0-9]*) alloc=- ;; esac
    python3 -I "$TOOLS/cut_static.py" "$d/a.wasm" "$d/a.anchors" --calls > "$OUT/cut/$m.stcc" 2> "$d/stcc.err" || : > "$OUT/cut/$m.stcc"
    python3 -I "$TOOLS/cut_header_start.py" "$d/a.wasm" "$d/a.anchors" > "$OUT/cut/$m.hsc" 2> "$d/hsc.err" || : > "$OUT/cut/$m.hsc"
    python3 -I "$TOOLS/cut_paths.py" "$d/a.wasm" "$alloc" > "$OUT/cut/$m.cut" 2> "$d/cut.err" || : > "$OUT/cut/$m.cut"
    python3 -I "$TOOLS/cut_paths.py" "$d/a.wasm" "$alloc" --calls > "$OUT/cut/$m.cutc" 2> "$d/cutc.err" || : > "$OUT/cut/$m.cutc"
    TREES+=("$m=$d/a.wasm=$OUT/cut/$m.stcc=$OUT/cut/$m.hsc=$OUT/cut/$m.cut=$OUT/cut/$m.cutc")
  done < "$OUT/listed.tsv"
  echo "== built, anchored and cut in $(( $(date +%s) - t0 )) s: ${#TREES[@]} module(s)"
  [ "${#TREES[@]}" -gt 0 ] || { echo "no module was built"; exit 1; }
  python3 -I "$TOOLS/tree_goals.py" "$OUT/adq" "${TREES[@]}" | sed 's/^/   /' || exit 1
  # A module's files one after another (they share M.vo, the module's bytes
  # and the bodies), the modules four at a time.
  #
  # Every compile is WATCHED: a shard of this run was shut down with its runner
  # three times (no message: memory, by the look of it), and a runner that is
  # shut down loses every answer of the shard. `watched <seconds> <kilobytes>
  # <log> <command...>` looks at the command and everything it started five
  # times a second and stops them at <seconds> (exit 124) or when they hold
  # more than <kilobytes> resident (exit 96).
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
  export TLIM="${TREE_FILE_SECONDS:-600}"
  export TMEM="${TREE_KB:-5500000}"
  # The limit itself, checked before it is relied on: a compile that runs for
  # seconds and holds more than a hundred megabytes, under a limit of 20 MB,
  # must be stopped with 96; under the limit of this run it must end by itself.
  mkdir -p "$OUT/watch"
  cat > "$OUT/watch/Held.v" <<'HELD'
From Stdlib Require Import List ZArith.
Fixpoint spin (n : nat) (a : Z) : Z :=
  match n with
  | O => a
  | S m => spin m (a + Z.of_nat (length (repeat a 1000000)))%Z
  end.
Eval vm_compute in (spin 60 0%Z).
HELD
  ( cd "$OUT/watch" && watched 120 20000 Held-small.log coqc -noglob Held.v ); small=$?
  ( cd "$OUT/watch" && watched 120 "$TMEM" Held-run.log coqc -noglob Held.v ); own=$?
  ( cd "$OUT/watch" && watched 1 "$TMEM" Held-time.log coqc -noglob Held.v ); timed=$?
  echo "== the watch: a compile under a 20 MB limit ended with $small (96: stopped for memory); under this run's limit of $TMEM kB with $own (0: ended by itself); under a limit of one second with $timed (124: stopped for time)"
  [ "$small" -eq 96 ] && [ "$own" -eq 0 ] && [ "$timed" -eq 124 ] || { echo "the watch does not do what the answers below rely on"; exit 1; }
  treemod() {
    local d="$1" v c f t1 rc s
    cd "$d" || return 0
    ls C_*.v > /dev/null 2>&1 || return 0
    rc=0
    for s in M Wasm TreeOk; do
      watched "$TLIM" "$TMEM" "$s.log" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "$s.v"; rc=$?
      [ "$rc" -eq 0 ] || break
    done
    if [ "$rc" -ne 0 ]; then
      # stopped (96, 124) is kept apart from "did not compile" (1)
      case "$rc" in 96|124) echo "$rc $s" > shared.stopped ;; *) rc=1 ;; esac
      for v in C_*.v; do echo "$rc 0" > "${v%.v}.rc"; done
      return 0
    fi
    # the allocator and the heap's start: a module this does not compile for has
    # no statement that needs them (those files then do not compile either)
    if [ -f TreeHeap.v ]; then
      watched "$TLIM" "$TMEM" TreeHeap.log coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W TreeHeap.v || echo "1" > TreeHeap.failed
    fi
    for v in C_*.v; do
      c="${v%.v}"; f="${c#C_}"; f="${f%%_*}"
      if [ ! -f "B_$f.vo" ]; then
        watched "$TLIM" "$TMEM" "B_$f.log" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "B_$f.v"; rc=$?
        if [ "$rc" -ne 0 ]; then
          case "$rc" in 96|124) : ;; *) rc=1 ;; esac
          echo "$rc 0" > "$c.rc"; continue
        fi
      fi
      t1=$(date +%s)
      watched "$TLIM" "$TMEM" "$c.log" coqc -noglob -Q "$PROOFS" AlmideTrust -Q . W "$v"
      rc=$?
      echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
      grep '^TREE ' "$c.log" > "$c.adq" || true
    done
  }
  export -f treemod
  t0=$(date +%s)
  find "$OUT/adq" -mindepth 1 -maxdepth 1 -type d | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'treemod "$1"' _ {}
  echo "== the kernel answered $(find "$OUT/adq" -name 'C_*.rc' | wc -l | tr -d ' ') file(s) in $(( $(date +%s) - t0 )) s; modules whose allocator was not shown to be the proven one: $(find "$OUT/adq" -name 'TreeHeap.failed' | wc -l | tr -d ' ')"
  echo "== stopped for the memory they came to hold (limit $TMEM kB): $(find "$OUT/adq" -name 'C_*.rc' -exec grep -l '^96 ' {} + 2>/dev/null | wc -l | tr -d ' ') file(s); modules whose shared files were stopped: $(find "$OUT/adq" -name 'shared.stopped' | wc -l | tr -d ' ')"
  find "$OUT/adq" -name 'C_*.rc' -exec grep -l '^96 ' {} + 2>/dev/null | head -n 12 | sed "s|^$OUT/adq/|   |"
  find "$OUT/adq" -name 'shared.stopped' | head -n 12 | while IFS= read -r p; do echo "   $(basename "$(dirname "$p")"): $(cat "$p")"; done
  find "$OUT/adq" -name 'C_*.rc' -exec cat {} + | awk '{ c[$1]++; t += $2; if ($2 > mx) mx = $2 } END { printf "   files by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " slowest %d s; %d s of kernel time\n", mx, t }'
  python3 -I "$TOOLS/tree_verdicts.py" "$OUT/adq" "$OUT/mods" || exit 1
  ( cd "$OUT" && { echo adq/asks.tsv; echo adq/tree.tsv; find adq -name 'C_*.rc' -o -name 'C_*.adq' -o -name 'TreeHeap.failed'; } | tar -czf "tree-answers-${SHARD:-0}.tgz" -T - ) || exit 1
  ;;

sum)
  missing=0
  for v in "$OUT"/goals/P_*.v; do
    [ -e "$v" ] || continue
    [ -f "${v%.v}.rc" ] || { echo "98 0" > "${v%.v}.rc"; missing=$((missing + 1)); }
  done
  echo "== path statements with no answer file (their shard was lost): $missing"
  python3 -I "$TOOLS/path_verdicts.py" "$OUT/goals" "$OUT/ranges.tsv" > "$OUT/path-by-module.txt" \
    || { echo "path_verdicts.py failed"; tail -n 5 "$OUT/path-by-module.txt"; exit 1; }
  echo "== the path rule's ranges, by verdict:"
  cut -f7 "$OUT/ranges.tsv" | sort | uniq -c | sed 's/^/   /'
  python3 -I "$TOOLS/adequacy_verdicts.py" "$OUT/adq" "$OUT/ranges.tsv" "$OUT/paths.tsv" || exit 1
  python3 -I "$TOOLS/whole_verdicts.py" "$OUT/adq" "$OUT/whole.tsv" || exit 1
  # Every load and store once: with a theorem about every run that the kernel
  # checked for that access in THIS run, or not (the listing is the cut step's).
  python3 -I "$TOOLS/access_sum.py" "$OUT/adq" "$OUT/range-verdicts.tsv" "$OUT/rule-verdicts.tsv" "$OUT/whole.tsv" || exit 1
  python3 -I "$TOOLS/set_verdicts.py" "$OUT/adq" "$OUT/sets.tsv" || exit 1
  python3 -I "$TOOLS/module_seconds.py" "$OUT" || exit 1
  echo "== whole functions with a closed theorem and a writing instruction (label, function, writes, which), first 40:"
  awk -F'\t' '($4 == "theorem" || $4 == "theorem-args") && $3 > 0 { print "   " $1 " " $2 " " $3 " " $4 }' "$OUT/whole.tsv" | head -n 40
  echo "== whole functions with a write not judged or not covered (label, function, writes, verdict), first 40:"
  awk -F'\t' '$4 == "a write not judged" || $4 == "not covered" { print "   " $1 " " $2 " " $3 " " $4 }' "$OUT/whole.tsv" | head -n 40
  echo "== paths that differ (label, function, instruction), first 40:"
  awk -F'\t' '$4 == "differs" { print "   " $1 " " $2 " " $3 }' "$OUT/paths.tsv" | head -n 40
  for why in "not a tree" "not the module's bytes" "out of time" "out of memory" "no answer"; do
    echo "== functions $why (label, function, its paths), first 30:"
    awk -F'\t' -v why="$why" '$4 == why { n[$1 " " $2]++ } END { for (k in n) print "   " k " " n[k] }' "$OUT/paths.tsv" | sort | head -n 30
  done
  ;;

*)
  echo "usage: scripts/probe-adequacy.sh proofs|cut|judge|sum <dir> ..."; exit 2 ;;
esac
