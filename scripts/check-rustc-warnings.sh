#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

BASELINE_FILE="scripts/rustc-warnings-baseline.txt"
CARGO="${CARGO:-cargo}"
UNIT_FLOOR=40

json="$(mktemp)"
err="$(mktemp)"
trap 'rm -f "$json" "$err"' EXIT

if ! "$CARGO" check --release --workspace --all-targets --message-format=json > "$json" 2> "$err"; then
  cat "$err" >&2
  echo "::error::rustc-warnings: \`cargo check --workspace --all-targets\` FAILED."
  echo "This gate counts warnings; it cannot do that on a tree that does not compile."
  exit 1
fi

python3 - "$json" "$BASELINE_FILE" "$UNIT_FLOOR" <<'PY'
import json as jsonlib
import os
import sys

stream_path, baseline_path, unit_floor = sys.argv[1], sys.argv[2], int(sys.argv[3])
root = os.getcwd()

units = 0
warnings = {}
for line in open(stream_path, encoding="utf-8"):
    line = line.strip()
    if not line.startswith("{"):
        continue
    try:
        rec = jsonlib.loads(line)
    except ValueError:
        continue
    manifest = rec.get("manifest_path") or ""
    if not manifest.startswith(root + os.sep):
        continue
    reason = rec.get("reason")
    if reason == "compiler-artifact":
        units += 1
        continue
    if reason != "compiler-message":
        continue
    msg = rec.get("message") or {}
    if msg.get("level") != "warning":
        continue
    if not msg.get("primary_span_text") and not msg.get("spans"):
        continue
    spans = msg.get("spans") or []
    primary = next((s for s in spans if s.get("is_primary")), spans[0] if spans else None)
    if primary:
        where = f"{primary['file_name']}:{primary['line_start']}:{primary['column_start']}"
    else:
        where = "?"
    code = (msg.get("code") or {}).get("code") or "-"
    text = msg.get("message", "").splitlines()[0]
    warnings[(where, code, text)] = f"{where}  [{code}] {text}"

if units < unit_floor:
    print(f"::error::rustc-warnings: only {units} workspace units checked (floor {unit_floor})"
          " — the scan went blind (#976 class): the cargo invocation no longer reaches the"
          " workspace targets. Fix the invocation; do not lower the floor to make this pass.",
          file=sys.stderr)
    sys.exit(1)

count = len(warnings)
baseline = int(open(baseline_path, encoding="utf-8").read().strip())
print(f"rustc-warnings: {count} warning(s) over {units} workspace units (baseline {baseline})")

if count > baseline:
    for w in sorted(warnings.values()):
        print(f"  {w}")
    print(f"::error::rustc-warnings: {count} warnings exceeds the baseline {baseline}.",
          file=sys.stderr)
    print("Read each one before silencing it — an unused variable can be a computed value"
          " dropped on the floor, an unused `mut` a mutation that never happens, an unused"
          " import a code path deleted whose replacement was never wired, a never-used fn a"
          " dead feature (delete it, do not #[allow] it). Reach for #[allow(...)] only when"
          " the warning is genuinely wrong, and say why in a comment. If a new lint from a"
          " toolchain upgrade fires tree-wide, raise the baseline in the SAME change with the"
          " reason in the commit message — then burn it back down.", file=sys.stderr)
    sys.exit(1)

if count < baseline:
    print(f"::error::rustc-warnings: {count} warnings is BELOW the baseline {baseline} —"
          f" ratchet {baseline_path} down to {count} in the SAME change. The ledger only"
          " shrinks, and it has to say so.", file=sys.stderr)
    sys.exit(1)
PY
