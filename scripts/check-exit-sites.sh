#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

SRC=crates/almide-wasm/src
NOT_FRAMES=(
  runtime.rs runtime_alloc.rs runtime_str.rs runtime_line.rs
  runtime_large.rs
  runtime_alloc_cow.rs
  map_index.rs matrix_scalars.rs
  map_holes.rs
  map_ordered.rs
  utf8_helpers.rs value_helpers.rs
  display.rs
  display_helpers.rs
  runtime_push.rs
  runtime_grow.rs
  value_set_path.rs
  region_export.rs
  deep_walk.rs
  fuel.rs
)
WINDOW=4

fail=0
checked=0
for f in "$SRC"/*.rs; do
  base=$(basename "$f")
  skip=0
  for n in "${NOT_FRAMES[@]}"; do [ "$n" = "$base" ] && skip=1; done
  [ "$skip" = 1 ] && continue
  [ "$base" = exit_plan.rs ] && continue
  while IFS=: read -r ln _; do
    checked=$((checked + 1))
    start=$((ln - WINDOW)); [ "$start" -lt 1 ] && start=1
    if ! sed -n "${start},${ln}p" "$f" | grep -q 'emit_exit('; then
      echo "FAIL: $f:$ln ends the frame without the ExitPlan renderer (no emit_exit( within $WINDOW lines above)"
      sed -n "${start},${ln}p" "$f" | sed 's/^/    | /'
      fail=1
    fi
  done < <(grep -nE '\.return_\(\)|\.return_call\(|\.return_call_indirect\(' "$f" || true)
done

if [ "$fail" -ne 0 ]; then
  echo "exit-sites: an exit edge bypasses exit_plan.rs — route it through emit_exit(&self.exit_plan(..)) or, for a hand-written helper body, list the file in NOT_FRAMES with its reason"
  exit 1
fi
echo "exit-sites: OK — $checked frame exit(s) in $SRC go through the ExitPlan renderer"
