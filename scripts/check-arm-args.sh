#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

SRC=crates/almide-wasm/src
NOT_ARMS=(
  calls.rs
)

fail=0
checked=0
files=0
for f in "$SRC"/*.rs; do
  base=$(basename "$f")
  grep -q -- '-> ArmResult' "$f" || continue
  skip=0
  for n in "${NOT_ARMS[@]}"; do [ "$n" = "$base" ] && skip=1; done
  [ "$skip" = 1 ] && continue
  files=$((files + 1))
  checked=$((checked + $(grep -c 'lower_arg(' "$f" || true)))
  if [ "$base" != prim.rs ] && grep -q 'ArgMode::Raw' "$f"; then
    echo "FAIL: $f declares ArgMode::Raw — only prim.rs may (the raw-address rule is the prim floor's)"
    fail=1
  fi
  while IFS=: read -r ln text; do
    if grep -qE 'self\.lower\((body|fold_body|arm),' <<<"$text"; then continue; fi
    echo "FAIL: $f:$ln lowers an argument without declaring its mode (use lower_arg(.., ArgMode::Borrow | ArgMode::Retain))"
    echo "    | $text"
    fail=1
  done < <(grep -nE 'self\.lower\(' "$f" || true)
done

if [ "$fail" -ne 0 ]; then
  echo "arm-args: an arm lowers an argument through the bare lower( — declare Borrow (the arm only reads the block) or Retain (the arm stores or returns it) at the site"
  exit 1
fi
echo "arm-args: OK — $checked declared argument site(s) across $files arm file(s), none undeclared"
