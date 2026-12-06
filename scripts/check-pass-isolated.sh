#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

ALMIDE="${ALMIDE:-${ALMIDE_BIN:-almide}}"
fail=0
count=0

for f in spec/pass_isolated/*.almd; do
  count=$((count + 1))
  pass=$(grep -m1 '^// @pass:' "$f" | sed 's|^// @pass:[[:space:]]*||')
  case "$pass" in
    fold|dce|propagate|none) ;;
    *) echo "::error::pass-isolated: $f declares no valid // @pass: header (fold|dce|propagate|none)"; fail=1; continue ;;
  esac

  full=$("$ALMIDE" run "$f" 2>/dev/null); full_rc=$?
  if [ $full_rc -ne 0 ]; then
    echo "::error::pass-isolated: $f fails under the FULL pipeline (rc=$full_rc):"
    echo "$full" | head -5
    fail=1
    continue
  fi

  abl=$(ALMIDE_DISABLE_OPT=1 "$ALMIDE" run "$f" 2>/dev/null); abl_rc=$?
  if [ $abl_rc -ne $full_rc ] || [ "$abl" != "$full" ]; then
    echo "::error::pass-isolated: $f diverges under ABLATION (a perf pass is load-bearing for semantics):"
    diff <(echo "$full") <(echo "$abl") | head -6
    fail=1
  fi

  if [ "$pass" != "none" ]; then
    iso=$(ALMIDE_ONLY_PASS="$pass" "$ALMIDE" run "$f" 2>/dev/null); iso_rc=$?
    if [ $iso_rc -ne $full_rc ] || [ "$iso" != "$full" ]; then
      echo "::error::pass-isolated: $f diverges under ONLY-$pass (the pass changes semantics in isolation):"
      diff <(echo "$full") <(echo "$iso") | head -6
      fail=1
    fi
  fi

  wasm=$("$ALMIDE" run --target wasm "$f" 2>/dev/null); wasm_rc=$?
  if [ $wasm_rc -ne 0 ] || [ "$wasm" != "$full" ]; then
    echo "::error::pass-isolated: $f wasm leg diverges from native (rc=$wasm_rc):"
    diff <(echo "$full") <(echo "$wasm") | head -6
    fail=1
  fi
done

if [ $fail -ne 0 ]; then
  echo "::error::pass-isolated gate FAILED"
  exit 1
fi
echo "pass-isolated: $count fixture(s), each byte-identical across full/ablated/only-pass and native==wasm"
