#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
MANIFEST=tools/loom-fan-gate/Cargo.toml
LOG="$(mktemp -d)"
trap 'rm -rf "$LOG"' EXIT

run() {
  LOOM_FAN_CONTROL="$1" cargo test --release --locked --manifest-path "$MANIFEST" -- --test-threads=3 >"$2" 2>&1
}

for control in nowait noreaders refparam; do
  start=$(date +%s)
  run "$control" "$LOG/$control.log"
  rc=$?
  if [ $rc -eq 0 ]; then
    echo "::error::loom-fan-gate: the $control control came back green — the model does not see that defect, so the unbroken run would prove nothing"
    tail -40 "$LOG/$control.log"
    exit 1
  fi
  if ! grep -q 'Causality violation' "$LOG/$control.log"; then
    echo "::error::loom-fan-gate: the $control control failed (exit $rc) without a loom causality violation — not the defect it plants"
    tail -60 "$LOG/$control.log"
    exit 1
  fi
  echo "loom-fan-gate: control $control red as required ($(( $(date +%s) - start ))s): $(grep -m1 -oE 'Causality violation[^.]*' "$LOG/$control.log")"
done

start=$(date +%s)
run "" "$LOG/model.log"
rc=$?
grep -E '^test .* \.\.\. (ok|FAILED)$' "$LOG/model.log" | sed 's/^/  /'
if [ $rc -ne 0 ]; then
  echo "::error::loom-fan-gate: the fan gate protocol failed under loom (exit $rc)"
  tail -80 "$LOG/model.log"
  exit 1
fi
echo "loom-fan-gate: every enumerated interleaving clean (LOOM_MAX_PREEMPTIONS=${LOOM_MAX_PREEMPTIONS:-per model}, $(( $(date +%s) - start ))s)"
