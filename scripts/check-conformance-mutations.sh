#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")/.."

MUTATIONS_TARGET_DIR="${CARGO_TARGET_DIR:-target}/mutations"
unset CARGO_TARGET_DIR
RUNNER=(cargo test --release --target-dir "$MUTATIONS_TARGET_DIR" --test kernel_conformance_test)
PATCH_DIR=proofs/conformance-mutations

if ! command -v wasmtime >/dev/null 2>&1 && ! command -v node >/dev/null 2>&1; then
  echo "FAIL: no wasm runtime (wasmtime/node) on PATH — the wasm-leg mutant (m5) cannot be judged" >&2
  exit 1
fi

if ! git diff --quiet; then
  echo "FAIL: working tree has unstaged changes — the gate applies/reverts patches and refuses to mix with them" >&2
  exit 1
fi

applied=""
cleanup() {
  if [ -n "$applied" ]; then
    git apply -R "$applied" 2>/dev/null || echo "WARN: could not revert $applied — working tree needs manual cleanup" >&2
  fi
}
trap cleanup EXIT

RUNNER_LOG="$MUTATIONS_TARGET_DIR/conformance-mutations.log"
mkdir -p "$MUTATIONS_TARGET_DIR"
run_runner() {
  local log="$1"
  shift
  "${RUNNER[@]}" "$@" >"$log" 2>&1
}
report_failure() {
  local log="$1" title="$2"
  echo "---- runner output (last 80 lines of $log) ----" >&2
  tail -n 80 "$log" >&2
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    {
      echo "## conformance mutation gate: $title"
      echo
      echo '```'
      tail -n 80 "$log"
      echo '```'
    } >>"$GITHUB_STEP_SUMMARY"
  fi
}

echo "== positive control: unmutated tree must pass the corpus runner (target dir $MUTATIONS_TARGET_DIR) =="
if ! run_runner "$RUNNER_LOG"; then
  echo "FAIL: the unmutated tree does not pass the corpus runner — fix that before judging mutants" >&2
  report_failure "$RUNNER_LOG" "positive control failed (unmutated tree)"
  exit 1
fi
grep -E "^kernel_conformance:|^test result:" "$RUNNER_LOG" || true

survived=()
unbuilt=()
total=0
for patch in "$PATCH_DIR"/m*.patch; do
  name=$(basename "$patch")
  total=$((total + 1))
  echo "== mutant $name =="
  if ! git apply "$patch"; then
    echo "FAIL: $name no longer applies — the mutated code moved; regenerate the patch against the current tree" >&2
    exit 1
  fi
  applied="$patch"
  mutant_log="$MUTATIONS_TARGET_DIR/conformance-mutations-${name%.patch}.log"
  if ! run_runner "$mutant_log" --no-run; then
    unbuilt+=("$name")
    echo "   DID NOT BUILD (rustc rejected the mutant — that is not a corpus kill)"
    report_failure "$mutant_log" "$name did not build"
  elif run_runner "$mutant_log"; then
    survived+=("$name")
    echo "   SURVIVED (runner stayed green under the seeded bug)"
  else
    echo "   killed"
  fi
  git apply -R "$patch"
  applied=""
done

if [ "$total" -eq 0 ]; then
  echo "FAIL: no mutants found under $PATCH_DIR — an empty net catches nothing" >&2
  exit 1
fi

if [ "${#unbuilt[@]}" -gt 0 ]; then
  echo "FAIL: ${#unbuilt[@]} mutant(s) did not build: ${unbuilt[*]}" >&2
  echo "Re-seed them so the compiler builds and the CORPUS is what kills them." >&2
  exit 1
fi

if [ "${#survived[@]}" -gt 0 ]; then
  echo "FAIL: ${#survived[@]} mutant(s) survived: ${survived[*]}" >&2
  echo "The conformance corpus does not protect those emit paths — extend the generator or the corpus before trusting it." >&2
  exit 1
fi

echo "conformance mutation gate: $total/$total mutants killed (built under $MUTATIONS_TARGET_DIR)"
