#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
[ -x target/release/almide ] || cargo build --release --bin almide
(cd tools/xtarget-fuzz && cargo build --release -q)
FUZZ=tools/xtarget-fuzz/target/release/xtarget-fuzz
case "${1:-}" in
  run|replay|ladder|gen|stats|-h|--help|help) exec "$FUZZ" "$@" ;;
esac
args=("$@")
printf '%s\n' "${args[@]}" | grep -qE '^--(minutes|count)$' || args=(--minutes 5 "${args[@]}")
exec "$FUZZ" run --repo "$ROOT" --almide "$ROOT/target/release/almide" "${args[@]}"
