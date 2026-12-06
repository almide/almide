#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

WORKFLOW=".github/workflows/ci.yml"
missing=0

for f in tests/*.rs; do
  grep -q 'cfg_attr(debug_assertions, ignore' "$f" || continue
  target="$(basename "$f" .rs)"
  if ! grep -q -- "--test $target" "$WORKFLOW"; then
    echo "::error::$f is release-only but no CI step names \`--test $target\` — it would run in NO job (the shards skip it under debug_assertions). Add it to the release-only step in $WORKFLOW."
    missing=$((missing + 1))
  fi
done

grep -q 'cargo test --release --locked -p almide-wasm' "$WORKFLOW" || {
  echo "::error::the commissioned wasm gates no longer run almide-wasm in release — the seven release-only tests there now run nowhere"
  missing=$((missing + 1))
}

[ "$missing" -eq 0 ] || exit 1
echo "release-only tests: OK — every release-only root test is named by a release CI step"
