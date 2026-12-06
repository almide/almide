#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

BASELINE_FILE="scripts/clippy-warnings-baseline.txt"
UNIT_FLOOR=40

PINNED_TOOLCHAIN="1.97.0"
VERDICT=1
if rustup toolchain list 2>/dev/null | grep -q "^${PINNED_TOOLCHAIN}"; then
  CARGO="rustup run ${PINNED_TOOLCHAIN} cargo"
elif [ "${CLIPPY_REQUIRE_PIN:-}" = "1" ]; then
  echo "::error::clippy-warnings: pinned toolchain ${PINNED_TOOLCHAIN} not installed" >&2
  exit 1
else
  CARGO="${CARGO:-cargo}"
  echo "clippy-warnings: pinned toolchain ${PINNED_TOOLCHAIN} not installed —"
  echo "counting under $(rustc --version 2>/dev/null || echo unknown) for information only (no verdict)."
  VERDICT=0
fi

json="$(mktemp)"
err="$(mktemp)"
trap 'rm -f "$json" "$err"' EXIT

if ! $CARGO clippy --release --workspace --all-targets --message-format=json > "$json" 2> "$err"; then
  cat "$err" >&2
  python3 - "$json" <<'PY' >&2 || true
import json, sys
for line in open(sys.argv[1], encoding="utf-8"):
    if not line.startswith("{"):
        continue
    m = json.loads(line)
    if m.get("reason") == "compiler-message" and m["message"].get("level") == "error":
        print(m["message"].get("rendered") or m["message"].get("message"))
PY
  echo "::error::clippy-warnings: \`cargo clippy --workspace --all-targets\` FAILED."
  echo "This gate counts warnings; it cannot do that on a tree that does not compile."
  exit 1
fi

python3 - "$json" "$BASELINE_FILE" "$UNIT_FLOOR" "$VERDICT" <<'PY'
import json as jsonlib
import os
import sys

stream_path, baseline_path, unit_floor = sys.argv[1], sys.argv[2], int(sys.argv[3])
verdict = sys.argv[4] == "1"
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
    print(f"::error::clippy-warnings: only {units} workspace units checked (floor {unit_floor})"
          " — the scan went blind (#976 class): the cargo invocation no longer reaches the"
          " workspace targets. Fix the invocation; do not lower the floor to make this pass.",
          file=sys.stderr)
    sys.exit(1)

count = len(warnings)
if os.environ.get("CLIPPY_RATCHET_COUNT_OVERRIDE"):
    count = int(os.environ["CLIPPY_RATCHET_COUNT_OVERRIDE"])
    verdict = True
    print(f"clippy-warnings: NEGATIVE-CONTROL count override {count}")
baseline = int(open(baseline_path, encoding="utf-8").read().strip())
print(f"clippy-warnings: {count} warning(s) over {units} workspace units (baseline {baseline})")

if not verdict:
    print("clippy-warnings: NON-PINNED toolchain — count printed for information; the"
          " pinned-toolchain run in CI is the verdict.")
    sys.exit(0)

if count > baseline:
    for w in sorted(warnings.values()):
        print(f"  {w}")
    print(f"::error::clippy-warnings: {count} warnings exceeds the baseline {baseline}.",
          file=sys.stderr)
    print("Read each one before silencing it — clippy findings are usually a simpler or"
          " more correct spelling of the same intent. Reach for #[allow(clippy::...)] only"
          " when the lint is genuinely wrong for the site, and say why in a comment. If a"
          " toolchain upgrade lights a new lint tree-wide, raise the baseline in the SAME"
          " change with the reason in the commit message — then burn it back down.",
          file=sys.stderr)
    sys.exit(1)

if count < baseline:
    if os.environ.get("CLIPPY_RATCHET_WRITE") == "1":
        open(baseline_path, "w", encoding="utf-8").write(f"{count}\n")
        print(f"clippy-warnings: baseline ratcheted {baseline} -> {count} in {baseline_path}")
        sys.exit(0)
    if os.environ.get("CLIPPY_RATCHET_STRICT") == "1":
        print(f"::error::clippy-warnings: {count} warnings is BELOW the baseline {baseline} —"
              f" the ledger only shrinks, and it has to say so: run"
              " CLIPPY_RATCHET_WRITE=1 bash scripts/check-clippy-warnings.sh and commit"
              f" {baseline_path}.", file=sys.stderr)
        sys.exit(1)
    print(f"::warning::clippy-warnings: {count} warnings is BELOW the baseline {baseline}"
          " (a PR measures itself merged with develop, so this is expected while sibling"
          " PRs land); the nightly clippy-baseline workflow ratchets the file down.")
    sys.exit(0)
PY
