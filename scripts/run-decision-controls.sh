#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2

ids=("$@")
if [ ${#ids[@]} = 0 ]; then
  for p in proofs/decision-controls/*.patch; do ids+=("$(basename "$p" .patch)"); done
fi

run_test() {
  local file="${1%%::*}" fn="${1##*::}" pkg=()
  local unit=()
  case "$file" in
    src/*) unit=(--bin almide);;
    crates/*/src/*) unit=(-p "$(echo "$file" | cut -d/ -f2)" --lib);;
  esac
  if [ ${#unit[@]} -gt 0 ]; then
    local n
    n="$(cargo test --release -q "${unit[@]}" -- --list 2>/dev/null | grep -c "::$fn: test$")"
    [ "$n" = 1 ] || return 1
    cargo test --release -q "${unit[@]}" -- "::$fn" >/dev/null 2>&1
    return
  fi
  case "$file" in crates/*/tests/*) pkg=(-p "$(echo "$file" | cut -d/ -f2)");; esac
  cargo test --release -q "${pkg[@]}" --test "$(basename "$file" .rs)" -- --exact "$fn" >/dev/null 2>&1
}

fail=0
declare -A base
for id in "${ids[@]}"; do
  patch="proofs/decision-controls/$id.patch"
  test="$(sed -n 's/^# control_test: //p' "$patch" | head -1)"
  if [ -z "$test" ]; then
    echo "NO-TEST    $id: $patch names no control_test"; fail=1; continue
  fi
  if [ -z "${base[$test]:-}" ]; then
    if run_test "$test"; then base[$test]=green; else base[$test]=red; fi
  fi
  if [ "${base[$test]}" != green ]; then
    echo "BASE-RED   $id: $test fails on the tree itself"; fail=1; continue
  fi
  git apply "$patch" || { echo "NO-APPLY   $id"; fail=1; continue; }
  if run_test "$test"; then
    echo "DECORATIVE $id: $test stays green with $patch applied"; fail=1
  else
    echo "RED        $id: $test fails with the check removed"
  fi
  git apply -R "$patch" || { echo "::error::could not revert $patch — stop"; exit 2; }
done
exit $fail
