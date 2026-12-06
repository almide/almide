#!/usr/bin/env bash

set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

BIN="${ALMIDE_BIN:-target/release/almide}"
"$BIN" --version >/dev/null || { echo "FAIL: almide binary not runnable: $BIN" >&2; exit 2; }
CAP="${1:-0}"

MANIFEST="crates/almide-spine/tests/golden/spec-run-manifest.txt"
[ -f "$MANIFEST" ] || { echo "FAIL: $MANIFEST missing" >&2; exit 2; }

command -v cargo >/dev/null || { echo "FAIL: cargo not on PATH" >&2; exit 2; }
echo "ferrocene-lane: generated-Rust compile under $(rustc --version)"
if [ -n "${RUSTUP_TOOLCHAIN:-}" ]; then
  echo "ferrocene-lane: RUSTUP_TOOLCHAIN=$RUSTUP_TOOLCHAIN (the qualified pin's upstream)"
fi

tmp_rs=$(mktemp)
trap 'rm -f "$tmp_rs"' EXIT

total=0
nightly=0
build_fail=0
walls=0
while IFS=$'\t' read -r _hash _exit path; do
  [ -n "$path" ] || continue
  [ -f "$path" ] || continue
  total=$((total + 1))
  if [ "$CAP" -gt 0 ] && [ "$total" -gt "$CAP" ]; then
    total=$((total - 1))
    break
  fi
  if ! "$BIN" "$path" --target rust > "$tmp_rs" 2>/dev/null; then
    continue
  fi
  if grep -q '^#!\[feature(' "$tmp_rs"; then
    echo "FAIL: $path — generated Rust carries a nightly feature gate" >&2
    nightly=$((nightly + 1))
    continue
  fi
  if ! out=$("$BIN" build "$path" -o /tmp/ferrocene-lane-out 2>&1); then
    if printf '%s
' "$out" | grep -qE 'error\[E[0-9]+|could not compile'; then
      echo "FAIL: $path — generated Rust did not build under the lane toolchain" >&2
      printf '%s
' "$out" | grep -B2 -A8 "error" | head -40 >&2
      build_fail=$((build_fail + 1))
    else
      walls=$((walls + 1))
    fi
  fi
done < "$MANIFEST"

echo "ferrocene-lane: $total fixture(s) — nightly-feature offences $nightly, build failures $build_fail, design-wall skips $walls"
if [ "$nightly" -ne 0 ] || [ "$build_fail" -ne 0 ]; then
  exit 1
fi
echo "ferrocene-lane OK"
