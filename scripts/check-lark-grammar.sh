#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

if ! python3 -c "import lark" 2>/dev/null; then
  echo 'LARK GRAMMAR GATE FAIL — the python `lark` package is missing.' >&2
  echo "  install it:  python3 -m pip install lark" >&2
  echo "  (CI: the step that runs this script must install it first)" >&2
  exit 1
fi

exec python3 "$ROOT/scripts/lib/lark-gate.py" "$ROOT" "$@"
