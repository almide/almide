#!/usr/bin/env bash
# STRUCTURAL CORPUS WALL (#2759, #1696 step 4): the corpus sweep of the leg
# that ships. corpus-wall.sh drives the MIR lowering, which no wasm artifact
# comes from since #2761; this twin drives the STRUCTURAL build — the
# product route `almide build --target wasm` takes (`almide::wasm_route`) —
# over every fixture golden/witness-fixtures.txt lists as fully certified
# (#2754: every frame of its shipped pass carries an ownership witness).
#
# Per fixture, the producer (crates/almide-wasm/examples/
# emit_structural_bundle.rs) writes one certificate bundle:
#   ownership        one witness per frame, recorded as the RC instructions
#                    were emitted (witness.rs)
#   call-modes       the program's call sites against their callees' frame
#                    conventions (witness_modes.rs)
#   names            per index space of the stock-WASI bytes the build ships,
#                    and per function's locals (cert_project.rs)
#   caps             per source-declared function: declared | transitive reach
#   caps-transitive  the whole call graph, the reach computed IN the proof
#
# ARTIFACT IDENTITY (#2760): each fixture is first built by the product path,
# `almide build --target wasm`, and the producer refuses unless that file is
# byte-for-byte the module its own route produced; the bundle then pins the
# file's SHA-256 (version-2 `artifact` record), and almide-verify recomputes
# the digest from the file and REJECTS a mismatch. The digests are written to
# proofs/structural-artifacts.sha256 (fixture -> SHA-256 of the shipped
# bytes; generated, not committed), cross-checked against `shasum -a 256` —
# the producer's sha2, almide-verify's own SHA-256 and shasum: three
# implementations of one number — and a drill flips one byte of a built
# artifact, which almide-verify must reject.
#
# ANCHORS (#4011 (d)): the producer also writes where in the shipped bytes
# each bounds and init event is, and almide-anchor-check (its own wasm
# decoder, no compiler code) holds every located event to the instruction
# there — a site's allocation size and its stores' width, offset and address
# local, a fill loop's exact shape, a check's compare-and-abort, an access's
# load or store — and each access's guard's OPERANDS (operands.rs): the
# compare tests this access's index against the count of the list it
# addresses. Every fixture must read ANCHORS OK: the events the proven
# checkers judge are the instructions the artifact contains.
#
# RC (#4277): the same check matches every rc_inc and release call of each
# certified frame against the ownership witness's recorded events (the anchor
# file's `rc` lines), and every recorded event against a call; a call or an
# event left over, or a check past the binary's deadline, is ANCHORS REJECT.
# No counted window class is left (#4278 B1: `element` retired by the slot
# consume `r`, `routine-internal` and `arm-internal` by the routines' and
# arms' own logged events; a release before an abort is matched like any
# other since sec-b2); the rebinds with no instruction and the judges with
# no rebind are totalled per run below,
# and so are the consumptions a runtime
# helper's checked signature accounts (`signed`, #4278 B1: no longer a
# trusted class — each helper's own `rc-sig` record is judged below).
#
# Every witness is judged by THREE independent verdicts, and all three must
# agree: the checker extracted from the Coq proof (proofs/checker), the Rocq
# KERNEL itself (a generated file of vm_compute goals, coqc'd), and
# almide-verify (the portable re-checker a binary distribution runs). The
# report gives acceptance per property. A witness may REJECT only if
# proofs/structural-wall-exceptions.txt names it (a shrink-only ledger: a
# listed witness that now accepts is stale and fails the gate).
#
# STDLIB-TEST LEG (`structural-wall.sh --stdlib-tests`, #4005 A4): the same
# judges over every spec/stdlib/*_test.almd as `almide test --target wasm`
# renders it (`almide::wasm_route::route_wasm_tests`, the test lane's one
# rendering, through the producer's `--tests` form). The wall corpus above is
# the list of fixtures certified on EVERY frame; the stdlib tests are what
# reaches the self-host bodies a program can link, so their `prim.load*` /
# `prim.store*` certificates (the bounds witness) are judged on the bodies
# that actually ship. There is no build artifact for a test file: the
# producer writes the stock-WASI bytes it judged, and the leg runs that file
# under wasmtime — the bytes judged are the bytes that pass the tests. A
# frame the leg could not certify is COUNTED (an `uncertified` record), not
# a failure; every witness present must be accepted by all three verdicts
# or named in proofs/structural-wall-tests-exceptions.txt (shrink-only).
# A test file the structural leg declines (it runs on native) or one that
# needs the embedded host (abort sites) has no stock artifact: counted, named.
# The poison legs below are corpus-independent and run in the default form.
set -euo pipefail
MODE=fixtures
if [ "${1:-}" = "--stdlib-tests" ]; then MODE=tests; fi
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
source "$ROOT/proofs/lib/stamp.sh"
stamp_toolchain "$ROOT" || exit 1

FIXTURES="$ROOT/crates/almide-wasm/tests/golden/witness-fixtures.txt"
EXCEPTIONS="$ROOT/proofs/structural-wall-exceptions.txt"
if [ "$MODE" = tests ]; then
  EXCEPTIONS="$ROOT/proofs/structural-wall-tests-exceptions.txt"
  WASMTIME="${WASMTIME:-$(command -v wasmtime || true)}"
  [ -n "$WASMTIME" ] || { echo "STRUCTURAL WALL FAIL: wasmtime is not on PATH (the stdlib-test leg runs each judged artifact)" >&2; exit 1; }
fi
COQC="${COQC:-$(command -v coqc || true)}"
[ -n "$COQC" ] || { echo "STRUCTURAL WALL FAIL: coqc is not on PATH (the kernel verdict needs it)" >&2; exit 1; }

echo "== build the compiler, the bundle producer, almide-verify and the kernel-proven checker =="
(cd "$ROOT" && cargo build -q --bin almide && cargo build -q -p almide-wasm --example emit_structural_bundle && cargo build -q -p almide-verify -p almide-anchor-check)
TD="${CARGO_TARGET_DIR:-$ROOT/target}/debug"
ALMIDE="$TD/almide"
PRODUCER="$TD/examples/emit_structural_bundle"
VERIFY="$TD/almide-verify"
ANCHORCHECK="$TD/almide-anchor-check"
# The linear prover searches (simplex, loop invariants): release, so its
# time budget is spent on search rather than on debug arithmetic.
(cd "$ROOT" && cargo build -q --release -p almide-lin-prove)
LINPROVE="${CARGO_TARGET_DIR:-$ROOT/target}/release/almide-lin-prove"
./build-checker.sh >/dev/null
HASHES="$ROOT/proofs/structural-artifacts.sha256"

OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

# The full certified list on a full run (a push to develop or main, a tag, a
# manual run, a PR into main). Under ALMIDE_CI_SLICE=k (a PR into develop) the
# commit-rotated 1-in-k slice plus the fixtures the change touches
# (scripts/lib/ci-slice.sh), so consecutive PRs certify different slices. A
# slice judges exceptions only for the fixtures it ran and does not rewrite
# the artifact digest file.
. "$ROOT/scripts/lib/ci-slice.sh"
if [ "$MODE" = tests ]; then
  (cd "$ROOT" && LC_ALL=C ls spec/stdlib/*_test.almd) > "$OUT/listed"
  (cd "$ROOT" && ci_slice_filter structural-wall-tests < "$OUT/listed") > "$OUT/selected"
  HASHES="$OUT/structural-artifacts.sha256"
  : > "$OUT/declined"; : > "$OUT/embedded-only"; : > "$OUT/run-failed"; : > "$OUT/anchor-rejects"; : > "$OUT/run-host-limited"
else
  grep -v -E '^(#|$)' "$FIXTURES" > "$OUT/listed"
  (cd "$ROOT" && ci_slice_filter structural-wall < "$OUT/listed") > "$OUT/selected"
  if ci_slice_active; then
    HASHES="$OUT/structural-artifacts.sha256"
  fi
fi
echo "== build each certified fixture (almide build --target wasm) and produce its bundle =="
N=0
SEEN=0
{
  echo "# fixture -> SHA-256 of the bytes 'almide build --target wasm' ships for it (#2760)."
  echo "# Generated by proofs/structural-wall.sh; each certificate bundle pins its row."
} > "$HASHES.tmp"
while IFS= read -r f; do
  case "$f" in ''|'#'*) continue ;; esac
  SEEN=$((SEEN + 1))
  N=$((N + 1))
  if [ "$MODE" = tests ]; then
    rc=0
    (cd "$ROOT" && "$PRODUCER" --tests "$f" --write-artifact "$OUT/$N.wasm" --anchors "$OUT/$N.anchors") > "$OUT/$N.bundle" 2> "$OUT/$N.err" || rc=$?
    case "$rc" in
      0) ;;
      3) echo "$f" >> "$OUT/embedded-only"; N=$((N - 1)); continue ;;
      *) printf '%s\t%s\n' "$f" "$(grep -m1 . "$OUT/$N.err" | cut -c1-160)" >> "$OUT/declined"; N=$((N - 1)); continue ;;
    esac
    # The judged bytes pass their tests on a stock runtime (the
    # `ALMIDE_TEST_WASM_RUNNER=wasmtime` lane's invocation).
    if ! (cd "$ROOT" && timeout 600 "$WASMTIME" --dir=/ -S inherit-env=y --env=ALMIDE_CWD="$ROOT" "$OUT/$N.wasm" < /dev/null) > "$OUT/$N.run" 2>&1; then
      # An import the stock runtime does not define (`almide:process/spawn`,
      # served by the embedded host only) is the host's limit, not a verdict
      # on the bytes: counted and named. Any other failure fails the leg.
      if grep -q 'unknown import' "$OUT/$N.run"; then
        printf '%s\t%s\n' "$f" "$(grep -m1 -o 'unknown import: `[^`]*`' "$OUT/$N.run")" >> "$OUT/run-host-limited"
      else
        echo "$f" >> "$OUT/run-failed"
      fi
    fi
  elif ! (cd "$ROOT" && "$ALMIDE" build "$f" --target wasm -o "$OUT/$N.wasm") > "$OUT/$N.err" 2>&1; then
    echo "STRUCTURAL WALL FAIL: 'almide build --target wasm' refused a certified fixture: $f" >&2
    sed 's/^/  /' "$OUT/$N.err" >&2
    exit 1
  fi
  if [ "$MODE" = fixtures ] && ! (cd "$ROOT" && "$PRODUCER" "$f" --artifact "$OUT/$N.wasm" --anchors "$OUT/$N.anchors") > "$OUT/$N.bundle" 2> "$OUT/$N.err"; then
    echo "STRUCTURAL WALL FAIL: the producer refused a certified fixture: $f" >&2
    sed 's/^/  /' "$OUT/$N.err" >&2
    exit 1
  fi
  printf '%s\t%s\n' "$N" "$f" >> "$OUT/index"
  # Verdict 3: almide-verify, one run per bundle (its per-witness lines are
  # read back in bundle order below); it also recomputes the artifact digest.
  rc=0
  "$VERIFY" bundle "$OUT/$N.bundle" > "$OUT/$N.verify" 2>&1 || rc=$?
  echo "$rc" > "$OUT/$N.verify.rc"
  # The third SHA-256 — shasum's — against the digest the bundle pins.
  sum="$(shasum -a 256 "$OUT/$N.wasm" | cut -d' ' -f1)"
  pinned="$(sed -n 's/^artifact sha256 \([0-9a-f]*\) .*/\1/p' "$OUT/$N.bundle")"
  if [ "$sum" != "$pinned" ]; then
    echo "STRUCTURAL WALL FAIL: $f: the bundle pins sha256 '$pinned', shasum reads $sum" >&2
    exit 1
  fi
  printf '%s  %s\n' "$sum" "$f" >> "$HASHES.tmp"
  # #4011 (d): every located bounds / init event is its instruction.
  arc=0
  "$ANCHORCHECK" "$OUT/$N.wasm" "$OUT/$N.bundle" "$OUT/$N.anchors" > "$OUT/$N.anchor" 2>&1 || arc=$?
  if [ "$arc" -ne 0 ] && [ "$MODE" = tests ]; then
    # The stdlib-test leg names each artifact whose events are not its
    # instructions (judged against the exception ledger's `anchors` rows
    # below) and judges the rest; its totals leave this artifact out.
    printf '%s\t%s\n' "$f" "$(grep -m1 'REJECT' "$OUT/$N.anchor" | cut -c1-200)" >> "$OUT/anchor-rejects"
    mv "$OUT/$N.anchor" "$OUT/$N.anchor-rejected"
  elif [ "$arc" -ne 0 ]; then
    echo "STRUCTURAL WALL FAIL: $f: a witness event is not the instruction the shipped bytes hold:" >&2
    sed 's/^/  /' "$OUT/$N.anchor" >&2
    exit 1
  fi
  # The runtime routines the anchor file names, as this artifact ships them:
  # the bytes the kernel reads with the proof script's shipped-form decoders
  # after the loop (check-shipped-routines.sh).
  if [ -f "$OUT/$N.anchor" ]; then
    printf 'MODULE %s\n' "$f" >> "$OUT/shipped-dump"
    if ! "$ANCHORCHECK" --proved-bytes "$OUT/$N.wasm" "$OUT/$N.anchors" >> "$OUT/shipped-dump" 2> "$OUT/$N.shipped-err"; then
      echo "STRUCTURAL WALL FAIL: $f: the named runtime routines could not be read out of the shipped bytes:" >&2
      tail -1 "$OUT/shipped-dump" | sed 's/^/  /' >&2
      sed 's/^/  /' "$OUT/$N.shipped-err" >&2
      exit 1
    fi
    # Which file the three sweeps below read for this label: a second decoder
    # re-derives every byte string they print from it (check-shipped-slices.sh).
    printf '%s\t%s\n' "$f" "$OUT/$N.wasm" >> "$OUT/slice-manifest"
    # The guarded-access windows of this artifact: every load and store is
    # swept, no witness read; the kernel judges the windows after the loop
    # (check-shipped-windows.sh).
    printf 'MODULE %s\n' "$f" >> "$OUT/window-dump"
    if ! "$ANCHORCHECK" --windows "$OUT/$N.wasm" >> "$OUT/window-dump" 2> "$OUT/$N.windows-err"; then
      echo "STRUCTURAL WALL FAIL: $f: the shipped bytes could not be swept for guarded-access windows:" >&2
      tail -1 "$OUT/window-dump" | sed 's/^/  /' >&2
      sed 's/^/  /' "$OUT/$N.windows-err" >&2
      exit 1
    fi
    # The accesses into a block this artifact has just allocated with a
    # constant size: the anchor file is read for the allocator's index only,
    # no bound is tested here, and the kernel judges each one after the loop
    # (check-shipped-fresh.sh).
    printf 'MODULE %s\n' "$f" >> "$OUT/fresh-dump"
    if ! "$ANCHORCHECK" --fresh "$OUT/$N.wasm" "$OUT/$N.anchors" >> "$OUT/fresh-dump" 2> "$OUT/$N.fresh-err"; then
      echo "STRUCTURAL WALL FAIL: $f: the shipped bytes could not be swept for fresh-block accesses:" >&2
      tail -1 "$OUT/fresh-dump" | sed 's/^/  /' >&2
      sed 's/^/  /' "$OUT/$N.fresh-err" >&2
      exit 1
    fi
    # The reads a loop's exit test guards against a count captured before
    # the loop: the anchor file is read for the increment routine's index
    # only, no bound is tested here, and the kernel judges each one after
    # the loop (check-shipped-loops.sh).
    printf 'MODULE %s\n' "$f" >> "$OUT/loops-dump"
    if ! "$ANCHORCHECK" --loops "$OUT/$N.wasm" "$OUT/$N.anchors" >> "$OUT/loops-dump" 2> "$OUT/$N.loops-err"; then
      echo "STRUCTURAL WALL FAIL: $f: the shipped bytes could not be swept for loop reads:" >&2
      tail -1 "$OUT/loops-dump" | sed 's/^/  /' >&2
      sed 's/^/  /' "$OUT/$N.loops-err" >&2
      exit 1
    fi
  fi
  # #4005 A4: the module's self-host prim accesses. The prover is untrusted;
  # what it certifies must be the translation of the shipped functions
  # (--lin-verify) and is judged as a bounds witness below. What it leaves
  # out stays in the counted class.
  if grep -q '^prims .' "$OUT/$N.anchors"; then
    if ! "$LINPROVE" "$OUT/$N.wasm" "$OUT/$N.anchors" > "$OUT/$N.lcert" 2> "$OUT/$N.lprove"; then
      echo "STRUCTURAL WALL FAIL: $f: the linear prover failed:" >&2
      sed 's/^/  /' "$OUT/$N.lprove" >&2
      exit 1
    fi
    if ! "$ANCHORCHECK" --lin-verify "$OUT/$N.wasm" "$OUT/$N.anchors" "$OUT/$N.lcert" > "$OUT/$N.lin" 2>&1; then
      echo "STRUCTURAL WALL FAIL: $f: the linear certificate is not the translation of the shipped functions:" >&2
      sed 's/^/  /' "$OUT/$N.lin" >&2
      exit 1
    fi
    rc=0
    "$VERIFY" bounds "$OUT/$N.lcert" > "$OUT/$N.lverify" 2>&1 || rc=$?
    echo "$rc" > "$OUT/$N.lverify.rc"
  fi
  # STRUCTURAL_WALL_CENSUS=1: the row-4 census (#4005) of each artifact, the
  # prim sites its verified linear certificate covers counted located. A
  # measurement, not a verdict; summed after the loop.
  if [ "${STRUCTURAL_WALL_CENSUS:-0}" = 1 ] && [ -f "$OUT/$N.anchor" ]; then
    lin=(); [ -s "$OUT/$N.lcert" ] && lin=(--lin "$OUT/$N.lcert")
    "$ANCHORCHECK" --census "${lin[@]}" "$OUT/$N.wasm" "$OUT/$N.bundle" "$OUT/$N.anchors" 2>&1 | grep '^CENSUS' >> "$OUT/census" || true
  fi
done < "$OUT/selected"
if [ "${STRUCTURAL_WALL_CENSUS:-0}" = 1 ]; then
  python3 - "$OUT/census" <<'PY'
import re, sys
tot = [0] * 10
rows = 0
for line in open(sys.argv[1]):
    n = [int(x) for x in re.findall(r"\d+", line)]
    if len(n) == 10:
        rows += 1
        tot = [a + b for a, b in zip(tot, n)]
print(f"  [census] {rows} artifact(s): frames {tot[0]} access(es), {tot[1]} located ({tot[2]} by the linear certificate), {tot[3]} header word(s), {tot[4]} bulk; "
      f"routines {tot[5]} access(es), {tot[6]} located ({tot[7]} by the linear certificate), {tot[8]} header word(s), {tot[9]} bulk")
PY
fi
[ "$N" -gt 0 ] || { echo "STRUCTURAL WALL FAIL: no certified fixture listed in $FIXTURES" >&2; exit 1; }
[ "$SEEN" -eq "$(wc -l < "$OUT/selected" | tr -d ' ')" ] || { echo "STRUCTURAL WALL FAIL: read $SEEN of the selected fixtures — the scan went blind" >&2; exit 1; }
mv "$HASHES.tmp" "$HASHES"
# SHIPPED ROUTINES: the proofs about `$inc` / `$dec_flat` / `$free` / `$alloc`
# are about instruction trees; check-structural-bytes.sh ties those trees to
# the bytes the EMITTER writes. Two passes run after the emitter (the stock-
# WASI transform puts an exit call in front of every trap; the prune and the
# transform renumber globals and functions), so here the Rocq kernel reads
# each judged artifact's routines AS SHIPPED with StructuralShipped.v's
# decoders and must answer the proven tree for every one, with one global in
# the `$line_end` role, `$dec_flat` freeing through the routine that decodes
# as `$free`, and every inserted exit call naming the `proc_exit` import.
echo "== the runtime routines as shipped, read by the proof script's decoders (Rocq kernel) =="
[ -s "$OUT/shipped-dump" ] || { echo "STRUCTURAL WALL FAIL: no artifact's runtime routines were dumped — the shipped-form check went blind" >&2; exit 1; }
bash "$ROOT/proofs/check-shipped-routines.sh" "$OUT/shipped-dump" "$OUT/shipped" | sed 's/^/  /'
# GUARDED ACCESSES FROM THE BYTES ALONE: the bounds witness is judged over a
# trace model and almide-anchor-check (unverified) holds its events to the
# instructions. Where a compare, its aborting arm and the access lie in one
# straight-line run of shipped instructions, no witness is needed: the Rocq
# kernel decodes that window's bytes with GuardWindow.v and `window_sound`
# puts the access inside the block's payload in every run. The cutter
# proposes the windows over EVERY load and store; a proposal the kernel
# refuses fails, and so does a count below the leg's floor. The floor counts
# the whole list: this gate and the two after it judge it on a full run, and
# under a CI slice print the slice's count with no verdict against it.
echo "== guarded accesses proven in bounds from the shipped bytes alone (Rocq kernel) =="
[ -s "$OUT/window-dump" ] || { echo "STRUCTURAL WALL FAIL: no artifact was swept for guarded-access windows — the check went blind" >&2; exit 1; }
bash "$ROOT/proofs/check-shipped-windows.sh" "$OUT/window-dump" "$OUT/windows" "$MODE" | sed 's/^/  /'
# ACCESSES INTO A BLOCK JUST ALLOCATED, FROM THE BYTES ALONE: the init and
# fields witnesses are judged over a trace model and almide-anchor-check
# (unverified) holds their events to the instructions by shape. Where a
# function allocates a constant size into a local, leaves the local alone and
# then reads or writes at that local plus a constant, the Rocq kernel reads
# the three byte strings with GuardFresh.v and `fresh_sound` puts the access
# inside the block's header and requested payload in every run. The cutter
# proposes every such access and tests no bound; a proposal the kernel refuses
# fails, and so does a count below the leg's floor (on a full run).
echo "== accesses into a block just allocated, proven inside it from the shipped bytes alone (Rocq kernel) =="
[ -s "$OUT/fresh-dump" ] || { echo "STRUCTURAL WALL FAIL: no artifact was swept for fresh-block accesses — the check went blind" >&2; exit 1; }
bash "$ROOT/proofs/check-shipped-fresh.sh" "$OUT/fresh-dump" "$OUT/fresh" "$MODE" | sed 's/^/  /'

# THE READS A LOOP'S EXIT TEST GUARDS, FROM THE BYTES ALONE: a `for` reads its
# count once, before the loop, so no straight-line window holds the length
# read and the access, and the bounds witness's loop-exit events are held to
# the instructions by almide-anchor-check's shapes. The Rocq kernel reads the
# capture, the test and the access, and every instruction in between with
# GuardLoop.v: `loop_sound` puts the access inside the payload in every run of
# the test and the access from locals in which the count's local holds the
# captured count, and `loop_class` says what stands behind the length word.
# The cutter proposes every access addressed by the captured block's local
# and the tested counter; a count of accepted reads below the leg's floor
# fails (on a full run), and so do more reads with nothing behind the length
# word, or more reads the kernel refuses, than the leg's ceilings (on every
# run: a slice over a ceiling puts the whole list over it).
echo "== the reads a loop's exit test guards, proven inside the looped block from the shipped bytes alone (Rocq kernel) =="
[ -s "$OUT/loops-dump" ] || { echo "STRUCTURAL WALL FAIL: no artifact was swept for loop reads — the check went blind" >&2; exit 1; }
bash "$ROOT/proofs/check-shipped-loops.sh" "$OUT/loops-dump" "$OUT/loops" "$MODE" | sed 's/^/  /'
# WHERE THOSE BYTES ARE: the three gates above judge byte strings that
# almide-anchor-check cut out of each artifact by the decoder library's
# offsets, and their theorems are about those bytes run as instructions of one
# function. A second decoder (check-shipped-slices.sh: the module's sections
# and every instruction's length, no library) re-derives every proposal from
# the artifact: the strings are the module's bytes, end to end, inside the one
# function body named, cut where instructions start. It also holds each module
# that has a proposal to ONE unshared 32-bit memory, which the three rules
# take for granted and the kernel is never shown. Then the drill: dumps
# with ONE proposal altered each (a start or a cut moved inside an
# instruction, a byte changed, another function named, a module's block
# removed), and the untouched dumps beside ONE module altered (a second memory
# added, its memory made shared; that forgery brings its own manifest), must
# every one be refused, for its own reason.
echo "== the byte strings the kernel judged are instruction runs of the functions they name (a second decoder) =="
bash "$ROOT/proofs/check-shipped-slices.sh" "$OUT/slice-manifest" "$OUT/window-dump" "$OUT/fresh-dump" "$OUT/loops-dump" | sed 's/^/  /'
# A slice may hold no proposal of one kind to forge from; a full run must.
partial=0
if ci_slice_active; then partial=1; fi
if ! SLICES_FORGE_PARTIAL="$partial" bash "$ROOT/proofs/check-shipped-slices.sh" --forge "$OUT/slices-forged" "$OUT/slice-manifest" "$OUT/window-dump" "$OUT/fresh-dump" "$OUT/loops-dump" > "$OUT/slices-forge.out" 2>&1; then
  echo "STRUCTURAL WALL FAIL: the drill on the byte strings could not be set up:" >&2
  sed 's/^/  /' "$OUT/slices-forge.out" >&2
  exit 1
fi
forged=0
for d in "$OUT"/slices-forged/*/; do
  [ -f "$d/expect" ] || continue
  rc=0
  # A forged MODULE comes with the manifest that names it.
  forged_manifest="$OUT/slice-manifest"
  if [ -f "$d/manifest" ]; then forged_manifest="$d/manifest"; fi
  bash "$ROOT/proofs/check-shipped-slices.sh" "$forged_manifest" "$d/window-dump" "$d/fresh-dump" "$d/loops-dump" > "$d/out" 2>&1 || rc=$?
  if [ "$rc" -ne 1 ] || ! grep -qF -- "$(cat "$d/expect")" "$d/out"; then
    echo "STRUCTURAL WALL FAIL: the forged input \`$(basename "$d")\` was not refused for its reason (exit $rc; want 1 and \`$(cat "$d/expect")\`):" >&2
    head -3 "$d/out" | sed 's/^/  /' >&2
    exit 1
  fi
  forged=$((forged + 1))
done
if [ "$forged" -eq 0 ]; then
  echo "STRUCTURAL WALL FAIL: no forged input was made — the drill on the byte strings would pass vacuously" >&2
  exit 1
fi
echo "  ok: $forged forged input(s), one proposal or one module altered in each, every one refused for its reason ($(ls "$OUT/slices-forged" | tr '\n' ' ' | sed 's/ $//'))"
if [ "$MODE" = tests ]; then
  echo "  $N of $SEEN stdlib test file(s) judged; $(wc -l < "$OUT/declined" | tr -d ' ') declined by the structural leg (they run on native), $(wc -l < "$OUT/embedded-only" | tr -d ' ') need the embedded host (no stock artifact)"
  sed 's/^/    declined: /' "$OUT/declined"
  sed 's/^/    embedded-only: /' "$OUT/embedded-only"
  if [ -s "$OUT/run-failed" ]; then
    echo "STRUCTURAL WALL FAIL: a judged artifact does not pass its tests under wasmtime:" >&2
    while IFS= read -r f; do
      echo "  $f" >&2
      k="$(awk -F'\t' -v f="$f" '$2 == f {print $1}' "$OUT/index")"
      tail -5 "$OUT/$k.run" | sed 's/^/    /' >&2
    done < "$OUT/run-failed"
    exit 1
  fi
  echo "  every other judged artifact passes its tests under wasmtime; $(wc -l < "$OUT/run-host-limited" | tr -d ' ') import what the stock runtime does not define:"
  sed 's/^/    /' "$OUT/run-host-limited"
  # Anchor rejects against the ledger's `anchors` rows (file<TAB>anchors<TAB>-<TAB>issue):
  # a reject the ledger does not name fails, and so does a row that no longer rejects.
  { grep -v -E '^(#|$)' "$EXCEPTIONS" 2>/dev/null || true; } | awk -F'\t' '$2 == "anchors" {print $1}' | LC_ALL=C sort -u > "$OUT/anchor-ledger"
  cut -f1 "$OUT/anchor-rejects" | LC_ALL=C sort -u > "$OUT/anchor-seen"
  echo "  [anchors] $(wc -l < "$OUT/anchor-seen" | tr -d ' ') of $N artifact(s) hold an event that is not its instruction:"
  sed 's/^/    /' "$OUT/anchor-rejects"
  unnamed="$(LC_ALL=C comm -23 "$OUT/anchor-seen" "$OUT/anchor-ledger")"
  stale="$(LC_ALL=C comm -13 "$OUT/anchor-seen" "$OUT/anchor-ledger" | while IFS= read -r f; do if grep -qxF "$f" "$OUT/selected"; then echo "$f"; fi; done)"
  if [ -n "$unnamed" ] || [ -n "$stale" ]; then
    [ -z "$unnamed" ] || { echo "STRUCTURAL WALL FAIL: ANCHORS REJECT on an artifact no exception names:" >&2; echo "$unnamed" | sed 's/^/  /' >&2; }
    [ -z "$stale" ] || { echo "STRUCTURAL WALL FAIL: STALE anchors exception (the artifact now reads ANCHORS OK — remove the row):" >&2; echo "$stale" | sed 's/^/  /' >&2; }
    exit 1
  fi
else
  echo "  $N fixture bundle(s); artifact digests in proofs/structural-artifacts.sha256"
fi
python3 - "$OUT" <<'PYEOF'
import os, re, sys
out = sys.argv[1]
keys = ["init_sites", "init_stores", "fills", "init_unlocated", "checks", "accesses", "bounds_unlocated", "operands"]
fkeys = ["f_sites", "f_stores", "f_accesses", "f_guarded", "f_tags", "f_unlocated"]
ftot = dict.fromkeys(fkeys, 0)
fpat = re.compile(r"FIELDS OK: (\d+) site\(s\) / (\d+) store\(s\), (\d+) access\(es\) \((\d+) case field\(s\) under their tag test\), (\d+) tag read\(s\), (\d+) unlocated")
tot = dict.fromkeys(keys, 0)
pat = re.compile(r"init (\d+) site\(s\) / (\d+) store\(s\), (\d+) fill\(s\), (\d+) unlocated; bounds (\d+) check\(s\), (\d+) access\(es\), (\d+) unlocated, (\d+) operand pair\(s\)")
for f in os.listdir(out):
    if f.endswith(".anchor"):
        text = open(os.path.join(out, f)).read()
        m = pat.search(text)
        if m:
            for k, v in zip(keys, m.groups()):
                tot[k] += int(v)
        m = fpat.search(text)
        if not m:
            sys.exit(f"STRUCTURAL WALL FAIL: {f} carries no FIELDS OK line — the fields witness was not held to the bytes")
        for k, v in zip(fkeys, m.groups()):
            ftot[k] += int(v)
if tot["operands"] != tot["accesses"]:
    sys.exit(f"STRUCTURAL WALL FAIL: {tot['accesses']} located access(es) but {tot['operands']} held to their guard's operands")
# #4277: and every matched release on a local held to that local's last
# read (anchor-check rc/after.rs) — a line without that count is no verdict.
rcpat = re.compile(r"RC OK: (\d+) frame\(s\), (\d+) event\(s\) matched to (\d+) call\(s\), (\d+) rebind\(s\) with no instruction, (\d+) judge\(s\) with no rebind, (\d+) signed consumption\(s\), (\d+) release\(s\) the last read of their local, (\d+) element take\(s\) held to their probe")
rk = ["frames", "events", "calls", "rebind", "judges", "signed", "last_reads", "takes"]
rc = dict.fromkeys(rk, 0)
for f in os.listdir(out):
    if f.endswith(".anchor"):
        m = rcpat.search(open(os.path.join(out, f)).read())
        if not m:
            sys.exit(f"STRUCTURAL WALL FAIL: {f}: no RC verdict — the anchor file carried no rc lines, or the check held no release to its last read")
        for k, v in zip(rk, m.groups()):
            rc[k] += int(v)
print(f"  [rc] RC OK on every artifact: {rc['frames']} frame(s), {rc['events']} event(s) matched to {rc['calls']} call(s); "
      f"{rc['signed']} signed consumption(s), {rc['last_reads']} release(s) held to their local's last read, {rc['takes']} element take(s) held to their probe; counted (#4278): "
      f"{rc['rebind']} rebind(s) with no instruction, {rc['judges']} judge(s) with no rebind")
print(f"  [anchors] ANCHORS OK on every artifact: {tot['init_sites']} site(s) / {tot['init_stores']} store(s) and {tot['fills']} fill(s), "
      f"{tot['checks']} check(s) and {tot['accesses']} access(es) held to the shipped bytes, every access's guard operands to it; unlocated (dead bodies): "
      f"{tot['init_unlocated']} site(s), {tot['bounds_unlocated']} bounds event(s)")
print(f"  [anchors] FIELDS OK on every artifact: {ftot['f_sites']} site(s) / {ftot['f_stores']} store(s), {ftot['f_accesses']} field access(es) "
      f"({ftot['f_guarded']} variant case field(s) held to their tag test), {ftot['f_tags']} tag read(s); unlocated (dead bodies): {ftot['f_unlocated']}")
PYEOF

echo "== drill: one byte of a shipped artifact changed — the verifier must reject =="
mkdir -p "$OUT/tamper"
sed 's|^artifact sha256 \([0-9a-f]*\) .*|artifact sha256 \1 app.wasm|' "$OUT/1.bundle" > "$OUT/tamper/1.bundle"
python3 -c 'import sys; b = bytearray(open(sys.argv[1], "rb").read()); b[len(b) // 2] ^= 1; open(sys.argv[2], "wb").write(b)' \
  "$OUT/1.wasm" "$OUT/tamper/app.wasm"
rc=0
"$VERIFY" bundle "$OUT/tamper/1.bundle" > "$OUT/tamper/verify" 2>&1 || rc=$?
if [ "$rc" -ne 1 ] || ! grep -q MISMATCH "$OUT/tamper/verify"; then
  echo "STRUCTURAL WALL FAIL: almide-verify did not reject an artifact one byte off (exit $rc)" >&2
  sed 's/^/  /' "$OUT/tamper/verify" >&2
  exit 1
fi
cp "$OUT/1.wasm" "$OUT/tamper/app.wasm"
rc=0
"$VERIFY" bundle "$OUT/tamper/1.bundle" > /dev/null 2>&1 || rc=$?
# The stdlib-test leg's bundle may declare uncertified frames: its untouched
# control is then INCOMPLETE (exit 3), the same outcome the leg requires of it.
want=0
if [ "$MODE" = tests ] && grep -aq '^uncertified ' "$OUT/1.bundle"; then want=3; fi
if [ "$rc" -ne "$want" ]; then
  echo "STRUCTURAL WALL FAIL: the drill's control (the untouched artifact) did not verify (exit $rc, want $want)" >&2
  exit 1
fi
echo "  ok: the flipped byte reads MISMATCH (exit 1); the untouched artifact verifies (exit 0)"

echo "== drill: a linear certificate with one proof emptied, and one held to another artifact, must be refused =="
# The first fixture whose certificate certifies a body, and the first other
# fixture whose certificate differs from it.
LA=""; LB=""
while IFS="$(printf '\t')" read -r k _; do
  [ -s "$OUT/$k.lcert" ] && grep -q '^certified' "$OUT/$k.lprove" || continue
  if [ -z "$LA" ]; then LA="$k"; elif ! cmp -s "$OUT/$LA.lcert" "$OUT/$k.lcert"; then LB="$k"; break; fi
done < "$OUT/index"
if [ -n "$LA" ]; then
  # Proof tamper: the first non-empty Farkas combination becomes the empty
  # one, which entails no fact that names a variable.
  python3 -c 'import re, sys; s = open(sys.argv[1]).read(); t = re.sub(r"\((\d+:\d+(?: \d+:\d+)*)\)(\d+)", "()1", s, count=1); assert t != s; open(sys.argv[2], "w").write(t)' \
    "$OUT/$LA.lcert" "$OUT/tamper/lin.cert"
  rc1=0; "$VERIFY" bounds "$OUT/tamper/lin.cert" > /dev/null 2>&1 || rc1=$?
  rc2=0; ./checker bounds "$OUT/tamper/lin.cert" > /dev/null 2>&1 || rc2=$?
  if [ "$rc1" -eq 0 ] || [ "$rc2" -ne 1 ]; then
    echo "STRUCTURAL WALL FAIL: a linear certificate with one proof emptied was not refused (almide-verify exit $rc1, extracted checker exit $rc2)" >&2
    exit 1
  fi
  echo "  ok: the emptied proof is refused by almide-verify (exit $rc1) and the extracted checker (exit $rc2)"
  if [ -n "$LB" ]; then
    rc=0; "$ANCHORCHECK" --lin-verify "$OUT/$LB.wasm" "$OUT/$LB.anchors" "$OUT/$LA.lcert" > "$OUT/tamper/lin" 2>&1 || rc=$?
    if [ "$rc" -ne 1 ] || ! grep -q 'LIN REJECT' "$OUT/tamper/lin"; then
      echo "STRUCTURAL WALL FAIL: a linear certificate held to another artifact was not refused (exit $rc)" >&2
      sed 's/^/  /' "$OUT/tamper/lin" >&2
      exit 1
    fi
    echo "  ok: the certificate held to another artifact is LIN REJECT ($(head -1 "$OUT/tamper/lin" | cut -c1-100))"
  fi
elif ! ci_slice_active; then
  echo "STRUCTURAL WALL FAIL: no fixture's linear certificate certifies a body — the drill has nothing to tamper" >&2
  exit 1
fi

echo "== the extracted checker judges every witness; the kernel files are generated =="
# SEVERAL FILES, one coqc each. A closed goal stays in the environment of the
# process that closed it, so one coqc over every goal grows with the corpus:
# measured on the 16 GB CI machine (2026-11-24), this leg's single process left
# 2.6 GB available a minute before its end, and the corpus wall's went past the
# machine's memory. The same goals, each with the same `Qed`, are written across
# files of at most KERNEL_PART_BYTES of goal text, and each file is compiled by
# its own process, KERNEL_JOBS at a time. Any file that fails fails the wall.
KERNEL_PART_BYTES="${KERNEL_PART_BYTES:-200000}"
KERNEL_JOBS="${KERNEL_JOBS:-2}"
KDIR="$(mktemp -d /tmp/KernelStructural_XXXXXX)"
set +e
python3 - "$OUT" "$ROOT/proofs/checker" "$EXCEPTIONS" "$KDIR" "$MODE" "$KERNEL_PART_BYTES" <<'PYEOF'
import os, subprocess, sys
out, checker, exceptions_path, kdir, mode = sys.argv[1:6]
budget = int(sys.argv[6])
FN = {"ownership": "check_xc", "names": "check_names_cert", "caps": "check_caps_cert",
      "caps-transitive": "check_prog_cert", "call-modes": "check_modes_cert",
      "bounds": "check_lbounds_cert", "init": "check_init_cert", "fields": "check_fields_cert", "rc-sig": "check_sig_cert"}

def parse(path):
    b = open(path, "rb").read()
    i, recs, uncert = b.index(b"\n") + 1, [], []
    while i < len(b):
        j = b.index(b"\n", i)
        line = b[i:j].decode()
        i = j + 1
        if line.startswith("witness "):
            _, prop, n, fn = line.split(" ", 3)
            n = int(n)
            recs.append((prop, fn, b[i:i + n].decode()))
            i += n + 1
        elif line.startswith("uncertified "):
            uncert.append(line)
    return recs, uncert

def verify_lines(path):
    got = []
    for line in open(path).read().splitlines():
        parts = line.split(None, 2)
        if len(parts) == 3 and parts[0] in ("ACCEPT", "REJECT"):
            got.append((parts[1], parts[2], parts[0] == "ACCEPT"))
    return got

exceptions = set()
if os.path.exists(exceptions_path):
    for line in open(exceptions_path):
        line = line.strip()
        if line and not line.startswith("#"):
            fx, prop, fn = line.split("\t")[:3]
            if prop != "anchors":  # the stdlib-test leg's artifact rows, judged in bash
                exceptions.add((fx, prop, fn))

fail = []
stats = {p: [0, 0] for p in FN}
fixtures_ok = 0
uncert_total, uncert_files, uncert_reasons = 0, 0, {}
rejected_seen = set()
accepts = {p: [] for p in FN}   # kernel: forallb f [...] = true
rejects = []                     # kernel: f w = false
one = os.path.join(out, "one.w")
for row in open(os.path.join(out, "index")):
    k, fx = row.rstrip("\n").split("\t")
    recs, uncert = parse(os.path.join(out, k + ".bundle"))
    if uncert and mode == "tests":
        # The stdlib-test leg counts what it could not certify (above).
        uncert_total += len(uncert)
        uncert_files += 1
        for u in uncert:
            r = u.split(" ", 2)[2] if u.count(" ") >= 2 else u
            r = r.split(":")[0][:60]
            uncert_reasons[r] = uncert_reasons.get(r, 0) + 1
    elif uncert:
        fail.append(f"{fx}: the bundle declares {len(uncert)} uncertified frame(s) — the fixture is listed as certified ({uncert[0]})")
    portable = verify_lines(os.path.join(out, k + ".verify"))
    vtext = open(os.path.join(out, k + ".verify")).read()
    vrc = open(os.path.join(out, k + ".verify.rc")).read().strip()
    if not any(l.startswith("ARTIFACT") and l.endswith(": MATCH") for l in vtext.splitlines()):
        fail.append(f"{fx}: almide-verify did not confirm the artifact's SHA-256")
    if len(portable) != len(recs):
        fail.append(f"{fx}: almide-verify judged {len(portable)} of {len(recs)} witnesses")
        continue
    all_ok = True
    for (prop, fn, w), (vp, vf, vok) in zip(recs, portable):
        if (vp, vf) != (prop, fn):
            fail.append(f"{fx}: almide-verify's verdict order drifted at [{prop}] {fn}")
            break
        with open(one, "w") as f:
            f.write(w)
        rc = subprocess.run([checker, prop, one], capture_output=True).returncode
        if rc not in (0, 1):
            fail.append(f"{fx}: the extracted checker gave no verdict (exit {rc}) on [{prop}] {fn}")
            continue
        ok = rc == 0
        if ok != vok:
            fail.append(f"{fx}: [{prop}] {fn}: extracted checker {'ACCEPT' if ok else 'REJECT'}, almide-verify {'ACCEPT' if vok else 'REJECT'}")
        stats[prop][1] += 1
        key = (fx, prop, fn)
        if ok:
            stats[prop][0] += 1
            accepts[prop].append(w)
        else:
            all_ok = False
            rejects.append((prop, w))
            rejected_seen.add(key)
            if key not in exceptions:
                fail.append(f"{fx}: [{prop}] {fn} REJECTED and no exception names it: {w[:200]!r}")
    fixtures_ok += all_ok
    # The stdlib-test leg: a bundle declaring uncertified frames is
    # INCOMPLETE (exit 3) by almide-verify's own reading, and exactly then.
    want = "3" if (mode == "tests" and uncert) else "0"
    if all_ok and vrc != want:
        fail.append(f"{fx}: every witness accepts, but almide-verify's bundle outcome is exit {vrc} (want {want})")
# #4005 A4: each module's linear certificate is one more bounds witness,
# judged by the same three verdicts. A refusal has no exception row: what the
# prover could not prove is left out of the certificate, never put in it.
lin = {"certified": [0, 0], "uncertified": [0, 0]}
effort = [0, 0, set()]  # pivots taken, the most any module took, the budgets
names = {"certified": {}, "uncertified": {}}
why = {}
for row in open(os.path.join(out, "index")):
    k, fx = row.rstrip("\n").split("\t")
    cpath = os.path.join(out, k + ".lcert")
    if not os.path.exists(cpath):
        continue
    for l in open(os.path.join(out, k + ".lprove")).read().splitlines():
        parts = l.split("\t")
        if parts[0] == "effort" and len(parts) == 5:
            effort[0] += int(parts[1]); effort[1] = max(effort[1], int(parts[1])); effort[2].add(parts[3])
        if parts[0] in lin and len(parts) >= 4:
            lin[parts[0]][0] += 1
            lin[parts[0]][1] += int(parts[3])
            # Distinct self-host bodies by name, each with its prim sites.
            names[parts[0]][parts[2]] = max(names[parts[0]].get(parts[2], 0), int(parts[3]))
            if parts[0] == "uncertified" and len(parts) >= 5:
                why[parts[4].split(":")[0][:60]] = why.get(parts[4].split(":")[0][:60], 0) + 1
    w = open(cpath).read().rstrip("\n")
    rc = subprocess.run([checker, "bounds", cpath], capture_output=True).returncode
    vok = open(os.path.join(out, k + ".lverify.rc")).read().strip() == "0"
    stats["bounds"][1] += 1
    if rc == 0 and vok:
        stats["bounds"][0] += 1
        accepts["bounds"].append(w)
    else:
        fail.append(f"{fx}: the linear certificate: extracted checker exit {rc}, almide-verify {'ACCEPT' if vok else 'REJECT'}")
print(f"  [bounds/linear] {lin['certified'][0]} self-host body(ies) certified ({lin['certified'][1]} prim site(s)), "
      f"{lin['uncertified'][0]} left in the counted class ({lin['uncertified'][1]} prim site(s)); "
      f"search budget {'/'.join(sorted(effort[2])) or '-'} pivot(s) per module, {effort[0]} taken, at most {effort[1]} by one module")
only_unc = {n: k for n, k in names["uncertified"].items() if n not in names["certified"]}
print(f"  [bounds/linear] distinct bodies: {len(names['certified'])} certified somewhere ({sum(names['certified'].values())} prim site(s)), "
      f"{len(only_unc)} never certified ({sum(only_unc.values())} prim site(s))")
for w, k in sorted(why.items(), key=lambda x: -x[1])[:8]:
    print(f"    uncertified because: {w} ({k})")
ran = {row.rstrip("\n").split("\t")[1] for row in open(os.path.join(out, "index"))}
for key in sorted(k for k in exceptions - rejected_seen if k[0] in ran):
    fail.append("STALE exception (no witness of that name rejects — remove the row): " + "\t".join(key))

def lit(s):
    return '"' + s.replace('"', '""') + '"'
HEADER = ("From AlmideTrust Require Import OwnershipChecker NameTotality CapabilityBound CapabilityReach CallModes HelperSig BoundsCert InitCert FieldCert RoutineBoundsCert RoutineProcsCert RoutineLinCert.\n"
          "From Stdlib Require Import String List.\nImport ListNotations.\nOpen Scope string_scope.\n")
class Parts:
    """The goals, in order, across files of at most `budget` bytes of goal text
    (a goal larger than that has a file to itself). Never zero files: with no
    goal at all there is still the header to compile, as before."""
    def __init__(self):
        self.files, self.goals, self.bytes, self.f, self.size = 0, 0, 0, None, 0
    def start(self):
        self.f = open(os.path.join(kdir, "Part%04d.v" % self.files), "w")
        self.f.write(HEADER)
        self.files, self.size = self.files + 1, 0
    def goal(self, text):
        if self.f is None:
            self.start()
        elif self.size and self.size + len(text) > budget:
            self.f.close()
            self.start()
        self.f.write(text)
        self.size, self.goals, self.bytes = self.size + len(text), self.goals + 1, self.bytes + len(text)
    def close(self):
        if self.f is None:
            self.start()
        self.f.close()
parts = Parts()
LIMIT = 60000  # literal bytes per goal: bounds the kernel's peak term
for prop, ws in accepts.items():
    chunk, size = [], 0
    for w in ws + [None]:
        if w is None or (chunk and size + len(w) > LIMIT):
            if chunk:
                parts.goal("Goal forallb %s [%s] = true.\nProof. vm_compute. reflexivity. Qed.\n" % (FN[prop], ";".join(lit(x) for x in chunk)))
            chunk, size = [], 0
        if w is not None:
            chunk.append(w)
            size += len(w)
for prop, w in rejects:
    parts.goal("Goal %s %s = false.\nProof. vm_compute. reflexivity. Qed.\n" % (FN[prop], lit(w)))
parts.close()
print("  kernel file: %d goal(s), %d byte(s) of goal text, in %d part(s) of at most %d byte(s)" % (parts.goals, parts.bytes, parts.files, budget))

for p, (a, t) in stats.items():
    print(f"  [{p}] {a}/{t} witness(es) accepted by the extracted checker and almide-verify")
# #4005 coverage: how many index-operator accesses the bounds witnesses
# record, and how many of them carry no check of their own token count
# (elided by #3345 and re-derived by the checker). Only accepted witnesses.
import re as _re
toks = {k: 0 for k in "acwse"}
for w in accepts["bounds"]:
    for t in _re.findall(r"[acwse](?=\d)", w):
        toks[t] += 1
print(f"  [bounds] recorded: {toks['a']} read(s), {toks['w']} write(s), {toks['c']} emitted check(s), {toks['e']} loop exit test(s), {toks['s']} kill(s), over {sum(1 for w in accepts['bounds'] if w.strip(';'))} non-empty witness(es)")
# #4013 coverage: the construction sites the init witnesses record (list
# literals today; every other allocation site records nothing).
sites = sum(len([x for x in w.split(";") if x.strip()]) for w in accepts["init"])
print(f"  [init] recorded: {sites} construction site(s), over {sum(1 for w in accepts['init'] if w.strip())} non-empty witness(es)")
# #4279 coverage: the record / tuple / variant sites, field accesses and tag
# reads the fields witnesses record.
ftoks = {k: 0 for k in "Lkat"}
for w in accepts["fields"]:
    for item in w.split(";"):
        item = item.strip()
        if item and item[0] in ftoks:
            ftoks[item[0]] += 1
print(f"  [fields] recorded: {ftoks['k']} construction site(s), {ftoks['a']} field access(es), {ftoks['t']} tag read(s) over {ftoks['L']} layout(s), in {sum(1 for w in accepts['fields'] if w.strip())} non-empty witness(es)")
n = sum(1 for _ in open(os.path.join(out, "index")))
print(f"  {fixtures_ok}/{n} fixture(s) accepted on every property; {len(rejects)} rejected witness(es), each named in the exception ledger")
if mode == "tests":
    print(f"  [uncertified] {uncert_total} frame(s) the leg could not certify, in {uncert_files} of {n} test file(s); by reason:")
    for r, c in sorted(uncert_reasons.items(), key=lambda kv: (-kv[1], kv[0]))[:25]:
        print(f"    {c:6d}  {r}")
for m in fail[:20]:
    print("  FAIL " + m)
sys.exit(1 if fail else 0)
PYEOF
PRC=$?
set -e
if [ "$PRC" -ne 0 ]; then
  rm -rf "$KDIR"
  echo "STRUCTURAL WALL FAIL: a certified fixture's witness is rejected, or the verdicts disagree (above)." >&2
  exit 1
fi

echo "== KERNEL ORACLE: the Rocq kernel re-derives every verdict above =="
KSTART=$(date +%s)
# One coqc per part. A part that fails ends xargs at once (exit 255), so the
# wall stops at the first failure with a non-zero status; and the verdict is
# OK only when every part written has its compiled file beside it.
KRC=0
(cd "$ROOT/proofs" && find "$KDIR" -name 'Part*.v' | sort \
  | xargs -P "$KERNEL_JOBS" -I{} sh -c '"$0" -Q . AlmideTrust "$1" >/dev/null 2>&1 || exit 255' "$COQC" {}) || KRC=$?
KPARTS="$(find "$KDIR" -name 'Part*.v' | wc -l | tr -d ' ')"
KDONE="$(find "$KDIR" -name 'Part*.vo' | wc -l | tr -d ' ')"
if [ "$KRC" -eq 0 ] && [ "$KPARTS" -ge 1 ] && [ "$KDONE" -eq "$KPARTS" ]; then
  echo "  KERNEL OK: every structural witness verdict certified by the Rocq kernel in $(( $(date +%s) - KSTART ))s (vm_compute, $KPARTS part(s), $KERNEL_JOBS at a time)"
  rm -rf "$KDIR"
else
  echo "STRUCTURAL WALL FAIL: the KERNEL disagrees with the extracted checker on a structural witness (extraction divergence)." >&2
  rm -rf "$KDIR"
  exit 1
fi

if [ "$MODE" = tests ]; then
  echo
  echo "STRUCTURAL WALL OK (stdlib-test leg): over the $N spec/stdlib test module(s) 'almide test --target wasm'"
  echo "renders on the structural leg, every ownership, call-mode, bounds, init, fields, name-totality, capability"
  echo "and call-graph witness is accepted — the extracted checker, the Rocq kernel and almide-verify agreeing —"
  echo "every located event is the instruction the judged bytes hold, and those bytes pass their tests under wasmtime."
  exit 0
fi

# POISON LEG (#3259), the negative side of the sweep above: the sweep only
# shows that honest structural witnesses ACCEPT. proofs/poisoned-certs/
# *structural*.cert are witnesses the structural recorder (witness.rs) writes
# for an unsafe emission, each of which every verdict must REJECT.
#   3259-structural-read-after-free.cert — an owned block read after its
#   release (`ibdb`). The recorder logs every read of a droppable local as
#   the `b` probe on the block it holds; before #3259 a read logged nothing,
#   so the line was a balanced `id`. witness_tests.rs pins this file to the
#   recorder's own output.
echo "== POISON LEG (#3259): every structural poisoned certificate is REJECTED by all three verdicts =="
SPOISONED=("$ROOT"/proofs/poisoned-certs/*structural*.cert)
if [ ! -e "${SPOISONED[0]}" ]; then
  echo "STRUCTURAL WALL FAIL: proofs/poisoned-certs/ holds no structural certificate — the poison leg would pass vacuously." >&2
  exit 1
fi
PGEN="$(mktemp /tmp/KernelStructuralPoison_XXXXXX).v"
python3 - "${SPOISONED[@]}" > "$PGEN" <<'PYEOF'
import sys
print("From AlmideTrust Require Import OwnershipChecker.")
print("From Stdlib Require Import String.")
print("Open Scope string_scope.")
for path in sys.argv[1:]:
    print('Goal check_xc "%s" = false.' % open(path).read().replace('"', '""'))
    print("Proof. vm_compute. reflexivity. Qed.")
PYEOF
for cert in "${SPOISONED[@]}"; do
  name="${cert#"$ROOT"/}"
  set +e
  ./checker ownership "$cert" >/dev/null 2>&1; XRC=$?
  "$VERIFY" ownership "$cert" >/dev/null 2>&1; PRC=$?
  set -e
  if [ "$XRC" -ne 1 ] || [ "$PRC" -ne 1 ]; then
    echo "STRUCTURAL WALL FAIL: $name was not rejected (extracted checker exit $XRC, almide-verify exit $PRC; want 1 and 1)." >&2
    rm -f "$PGEN"; exit 1
  fi
  echo "  REJECT $name (extracted checker + almide-verify)"
done
if (cd "$ROOT/proofs" && "$COQC" -Q . AlmideTrust "$PGEN" >/dev/null 2>&1); then
  echo "  KERNEL OK: the Rocq kernel rejects all ${#SPOISONED[@]} structural poisoned certificate(s)"
  rm -f "$PGEN" "${PGEN%.v}.vo" "${PGEN%.v}.vos" "${PGEN%.v}.vok" "${PGEN%.v}.glob"
else
  echo "STRUCTURAL WALL FAIL: the KERNEL did not reject a structural poisoned certificate (check_xc = false failed)." >&2
  rm -f "$PGEN"; exit 1
fi

# BOUNDS / INIT POISON LEG (#4005, #4013): proofs/poisoned-certs/<property>/*.cert
# are the witnesses the structural emitter writes with a bounds check or a
# slot store lost — scripts/witness-reinject.sh <property> re-injects each
# bug and pins its witness to
# these files. Every verdict must REJECT each one, on every run.
for prop in bounds init fields; do
  case "$prop" in bounds) PFN=check_lbounds_cert; PMOD=RoutineLinCert ;; init) PFN=check_init_cert; PMOD=InitCert ;; fields) PFN=check_fields_cert; PMOD=FieldCert ;; esac
  echo "== $(printf %s "$prop" | tr a-z A-Z) POISON LEG: every lost-${prop} witness is REJECTED by all three verdicts =="
  PPOISONED=("$ROOT"/proofs/poisoned-certs/$prop/*.cert)
  if [ ! -e "${PPOISONED[0]}" ]; then
    echo "STRUCTURAL WALL FAIL: proofs/poisoned-certs/$prop/ holds no certificate — the $prop poison leg would pass vacuously." >&2
    exit 1
  fi
  PGEN="$(mktemp /tmp/KernelPoison_XXXXXX).v"
  python3 - "$PMOD" "$PFN" "${PPOISONED[@]}" > "$PGEN" <<'PYEOF'
import sys
mod, fn = sys.argv[1], sys.argv[2]
print("From AlmideTrust Require Import %s." % mod)
print("From Stdlib Require Import String.")
print("Open Scope string_scope.")
for path in sys.argv[3:]:
    print('Goal %s "%s" = false.' % (fn, open(path).read().replace('"', '""')))
    print("Proof. vm_compute. reflexivity. Qed.")
PYEOF
  for cert in "${PPOISONED[@]}"; do
    name="${cert#"$ROOT"/}"
    set +e
    ./checker "$prop" "$cert" >/dev/null 2>&1; XRC=$?
    "$VERIFY" "$prop" "$cert" >/dev/null 2>&1; PRC=$?
    set -e
    if [ "$XRC" -ne 1 ] || [ "$PRC" -ne 1 ]; then
      echo "STRUCTURAL WALL FAIL: $name was not rejected (extracted checker exit $XRC, almide-verify exit $PRC; want 1 and 1)." >&2
      rm -f "$PGEN"; exit 1
    fi
    echo "  REJECT $name (extracted checker + almide-verify)"
  done
  if (cd "$ROOT/proofs" && "$COQC" -Q . AlmideTrust "$PGEN" >/dev/null 2>&1); then
    echo "  KERNEL OK: the Rocq kernel rejects all ${#PPOISONED[@]} $prop poisoned certificate(s)"
    rm -f "$PGEN" "${PGEN%.v}.vo" "${PGEN%.v}.vos" "${PGEN%.v}.vok" "${PGEN%.v}.glob"
  else
    echo "STRUCTURAL WALL FAIL: the KERNEL did not reject a $prop poisoned certificate ($PFN = false failed)." >&2
    rm -f "$PGEN"; exit 1
  fi
done

echo
echo "STRUCTURAL WALL OK: over the $N certified spec/wasm_cross fixtures, every ownership, call-mode,"
echo "bounds, init, fields, name-totality, capability and call-graph witness of the structural build is accepted —"
echo "the extracted checker, the Rocq kernel and almide-verify agreeing on every verdict — and"
echo "every bundle names the SHA-256 of the file 'almide build --target wasm' shipped for it."
