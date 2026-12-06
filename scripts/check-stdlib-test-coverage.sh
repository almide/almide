#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [ -n "${REPORT:-}" ]; then
  export ALMIDE_STDLIB_COVERAGE_REPORT="$REPORT"
fi
exec cargo test --release --locked --test stdlib_test_coverage_test -- --nocapture
