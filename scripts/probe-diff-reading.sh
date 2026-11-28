#!/usr/bin/env bash
# Probe only, not a gate: does the kernel's READING of straight-line code
# (proofs/GuardPath.v: what each instruction of a path does to the stack, the
# locals and the value computed) agree with what real engines compute?
#
# The reading is trusted: no theorem ties it to WebAssembly. Here it is put
# against engines, state by state. scripts/probe-path-rule/diff_windows.py
# writes the tests (one per entry of the kernel's meaning table, and every
# distinct run of straight-line code that ends in an access or a test in the
# kept corpus), each engine runs them and returns a value, and the kernel
# computes the same value from the same bytes by its own reading
# (proofs/GuardPathDiff.v). A file of statements compiles when every value in
# it is the engine's.
#
#   scripts/probe-diff-reading.sh <out-dir> <corpus dir (list.tsv and m/)>
#
# Engines: node (always; its V8), and wasmtime when it is on PATH. Needs coqc.
# MAX_TESTS (0: every distinct run), SEED, PER_FILE, JOBS, DIFF_FILE_SECONDS.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-diff-reading.sh <out-dir> <corpus dir>}"
CORPUS="${2:?usage: scripts/probe-diff-reading.sh <out-dir> <corpus dir>}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
PROOFS="$ROOT/proofs"
export PROOFS
export LIMIT="${DIFF_FILE_SECONDS:-600}"

t0=$(date +%s)
if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
      && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardPathDiff.v) > "$OUT/coqc.log" 2>&1; then
  echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
fi
echo "== proofs/GuardPath.v and GuardPathDiff.v compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
[ -f "$CORPUS/revision.txt" ] && echo "== the corpus: $(tr '\n' ' ' < "$CORPUS/revision.txt")"

python3 -I "$TOOLS/diff_windows.py" gen "$OUT/o" "${SEED:-1}" "${MAX_TESTS:-0}" "$CORPUS/list.tsv" "$CORPUS/m" || exit 1

one() {
  local v="$1" c t1 rc
  c="${v%.v}"
  t1=$(date +%s)
  timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
  rc=$?
  echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
}
export -f one

# judge <engine name> <answers.tsv> <goals dir>
judge() {
  local t1
  python3 -I "$TOOLS/diff_windows.py" goals "$OUT/o" "$2" "$3" "${PER_FILE:-400}" || return 1
  t1=$(date +%s)
  find "$3" -name '*.v' | sort | xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {}
  echo "   the kernel answered $(find "$3" -name '*.rc' | wc -l | tr -d ' ') file(s) in $(( $(date +%s) - t1 )) s"
  python3 -I "$TOOLS/diff_windows.py" verdict "$OUT/o" "$3" "$1"
}

fail=0
NODE="node $(node --version) (V8 $(node -p process.versions.v8))"
echo "== $NODE"
t1=$(date +%s)
node "$TOOLS/diff_run_node.js" "$OUT/o" "$OUT/answers-node.tsv" || exit 1
echo "   ran in $(( $(date +%s) - t1 )) s"
judge "$NODE" "$OUT/answers-node.tsv" "$OUT/g-node" || fail=1

if command -v wasmtime > /dev/null; then
  WT="$(wasmtime --version)"
  echo "== $WT"
  t1=$(date +%s)
  python3 -I "$TOOLS/diff_windows.py" wasmtime "$OUT/o" "$(command -v wasmtime)" "${JOBS:-4}" "$OUT/answers-wasmtime.tsv" || exit 1
  echo "   ran in $(( $(date +%s) - t1 )) s"
  grep -m 3 'error:' "$OUT/answers-wasmtime.tsv" | cut -c1-300
  judge "$WT" "$OUT/answers-wasmtime.tsv" "$OUT/g-wasmtime" || fail=1
  python3 -I "$TOOLS/diff_windows.py" engines "$OUT/answers-node.tsv" "$OUT/answers-wasmtime.tsv"
else
  echo "== no wasmtime on PATH: one engine only"
fi

# What a reader needs to check a line above: the tests, each engine's answers,
# and the kernel's answer per file (the statements themselves are those two
# put together again by `diff_windows.py goals`).
(
  cd "$OUT" || exit 1
  { echo o/tests.tsv; echo o/image.txt; ls answers-*.tsv
    for d in g-node g-wasmtime; do
      [ -d "$d" ] && find "$d" \( -name '*.rc' -o -name '*.log' -o -name '*.tsv' -o -name 'C_wrong.v' \)
    done
    true
  } > kept.txt
  tar -czf diff-reading.tgz -T kept.txt
) || fail=1
exit "$fail"
