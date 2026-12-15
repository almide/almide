#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
ALMIDE="${ALMIDE:-$ROOT/target/release/almide}"
mode="${1:-spec}"
. scripts/lib/ci-slice.sh
. scripts/lib/wasm-skip.sh
. scripts/lib/incomplete-verification.sh

arm() { ALMIDE_REGION_TRAP_STALE=1 "$@"; }
unarm() { env -u ALMIDE_REGION_TRAP_STALE "$@"; }
need_wasmtime() { command -v wasmtime >/dev/null || { echo "memory-traps: wasmtime not found" >&2; exit 2; }; }
need_almide() { [ -x "$ALMIDE" ] || { echo "memory-traps: $ALMIDE is not built" >&2; exit 2; }; }

case "$mode" in
spec)
  need_almide; need_wasmtime
  fail=0
  if ci_slice_active; then
    sel=$(mktemp)
    find spec -name '*.almd' -not -path '*/.*' | LC_ALL=C sort | xargs grep -l '^test ' \
      | ci_slice_filter memory-traps-spec > "$sel" || exit 2
    n=$(wc -l < "$sel" | tr -d ' ')
    [ "$n" -gt 0 ] || { echo "memory-traps: the CI slice selected 0 test files — a vacuous run is not a pass" >&2; exit 1; }
    one() {
      local reason
      if [ "$1" = wasm ] && reason=$(wasm_skip_reason "$2"); then
        printf 'SKIP %s (--target wasm: declared // wasm:skip: %s)\n' "$2" "$reason"; return 0
      fi
      local flag=(); [ "$1" = wasm ] && [ -n "$(incomplete_flag test "$2")" ] && flag=(--allow-incomplete-verification)
      local o code=0; o=$(ALMIDE_REGION_TRAP_STALE=1 "$ALMIDE" test "$2" --target "$1" ${flag[@]+"${flag[@]}"} 2>&1) || code=$?
      [ "$code" -eq 0 ] && return 0
      if [ "$1" = wasm ] && wasm_targets_skip "$2" "$code" "$o"; then
        printf 'SKIP %s (--target wasm: declared off wasm by @targets)\n' "$2"; return 0
      fi
      printf 'FAIL %s (--target %s):\n%s\n' "$2" "$1" "$o" | head -60; return 1
    }
    export -f one wasm_skip_reason wasm_targets_skip incomplete_flag; export ALMIDE INCOMPLETE_LEDGER
    for leg in rust wasm; do
      echo "== spec/ CI slice ($n test files) on $leg, ALMIDE_REGION_TRAP_STALE=1"
      xargs -P "$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)" -I{} bash -c 'one "$@"' _ "$leg" {} < "$sel" || fail=1
    done
    rm -f "$sel"
  else
  echo "== spec/ on native, ALMIDE_REGION_TRAP_STALE=1"
  arm "$ALMIDE" test spec/ --target rust || fail=1
  echo "== spec/ on wasm (the double-free trap is in every build)"
  wlog=$(mktemp)
  arm "$ALMIDE" test spec/ --target wasm --allow-incomplete-verification 2>&1 | tee "$wlog"; [ "${PIPESTATUS[0]}" = 0 ] || fail=1
  bash scripts/check-incomplete-verification.sh test "$wlog" || fail=1
  rm -f "$wlog"
  fi
  [ $fail = 0 ] && echo "memory-traps: spec/ passes on both legs with both traps armed"
  exit $fail
  ;;
fuzz)
  need_almide; need_wasmtime
  fail=0
  FUZZ_COUNT="$(ci_slice_count "${FUZZ_COUNT:-300}" 30 xtarget-fuzz)" || exit 2
  echo "== proofs/diff-fuzz.sh, seed ${FUZZ_SEED:-4023}, ${DIFF_FUZZ_N:-150} programs, region trap armed"
  PATH="$(dirname "$ALMIDE"):$PATH" arm bash proofs/diff-fuzz.sh "${DIFF_FUZZ_N:-150}" "${FUZZ_SEED:-4023}" || fail=1
  (cd tools/xtarget-fuzz && cargo build --release -q) || exit 2
  out=$(mktemp -d)
  echo "== xtarget-fuzz, seed ${FUZZ_SEED:-4023}, ${FUZZ_COUNT:-300} programs, region trap armed"
  arm tools/xtarget-fuzz/target/release/xtarget-fuzz run --repo "$ROOT" --almide "$ALMIDE" \
    --seed "${FUZZ_SEED:-4023}" --count "${FUZZ_COUNT:-300}" --jobs "${FUZZ_JOBS:-2}" --out "$out" \
    || { echo "memory-traps: xtarget-fuzz findings under $out"; fail=1; }
  [ $fail = 0 ] && echo "memory-traps: no differential finding with both traps armed"
  exit $fail
  ;;
controls)
  need_wasmtime
  TARGET="${REINJECT_TARGET_DIR:-$ROOT/target/memory-traps-reinject}"
  wt=$(mktemp -d)
  trap 'git -C "$ROOT" worktree remove --force "$wt" >/dev/null 2>&1; rm -rf "$wt"' EXIT
  git -C "$ROOT" worktree add --detach -q "$wt" HEAD || exit 2
  fail=0
  t=$(mktemp -d)
  reinject() {
    git -C "$wt" checkout -q -- .
    git -C "$wt" apply "$1" || { echo "FAIL $(basename "$1" .patch): the patch no longer applies — regenerate it" >&2; return 1; }
    (cd "$wt" && CARGO_TARGET_DIR="$TARGET" cargo build -q --release --bin almide) \
      || { echo "FAIL $(basename "$1" .patch): the re-injected compiler does not build" >&2; return 1; }
    echo "$TARGET/release/almide"
  }
  verdict() {
    if [ "$2" != "$4" ]; then echo "FAIL $1: $6 exited $2, expected $4"; sed 's/^/    /' "$3" | head -5; fail=1
    elif [ -n "$5" ] && ! grep -qF "$5" "$3"; then echo "FAIL $1: $6's stderr lacks '$5'"; sed 's/^/    /' "$3" | head -5; fail=1
    else echo "ok   $1: $6 exits $2${5:+ — $(grep -m1 -F "$5" "$3" | cut -c1-140)}"; fi
  }

  name=rc-3538-zip-let-bound-double-release
  if bin=$(reinject "$ROOT/proofs/fixtures/heap-check/reinject/3538-payload-copy-without-credit.patch"); then
    if "$bin" build "$ROOT/proofs/fixtures/memory-traps/$name.almd" --target wasm -o "$t/w.wasm" >/dev/null 2>&1; then
      (cd "$t" && wasmtime run w.wasm >w.out 2>w.err; echo $? >w.rc)
      verdict "$name (wasm)" "$(cat "$t/w.rc")" "$t/w.err" 1 "" "the shipped wasm build"
    else echo "FAIL $name: the reproduction does not build"; fail=1; fi
  else fail=1; fi

  name=region-producer-window-rewinds-before-consume
  src="$ROOT/proofs/fixtures/memory-traps/$name.almd"
  if bin=$(reinject "$ROOT/proofs/fixtures/memory-traps/$name.patch"); then
    if unarm "$bin" build "$src" --release -o "$t/off" >/dev/null 2>&1 && arm "$bin" build "$src" --release -o "$t/on" >/dev/null 2>&1; then
      (cd "$t" && ./off >off.out 2>off.err; echo $? >off.rc; ./on >on.out 2>on.err; echo $? >on.rc)
      if [ "$(cat "$t/off.rc")" != 0 ] || [ "$(cat "$t/off.out")" != 2047 ]; then
        echo "FAIL $name: the unarmed build exited $(cat "$t/off.rc") printing '$(cat "$t/off.out")' — the control expects the stale read to be SILENT there (exit 0, 2047)"; fail=1
      else
        echo "ok   $name (native, unarmed): exits 0 printing 2047 — the stale read is silent"
      fi
      verdict "$name (native, ALMIDE_REGION_TRAP_STALE=1)" "$(cat "$t/on.rc")" "$t/on.err" 101 \
        "region window trap (ALMIDE_REGION_TRAP_STALE)" "the armed build"
    else echo "FAIL $name: the reproduction does not build"; fail=1; fi
  else fail=1; fi

  git -C "$wt" checkout -q -- .
  rm -rf "$t"
  [ $fail = 0 ] && echo "memory-traps: each re-injected bug ends in its trap's abort"
  exit $fail
  ;;
*) echo "usage: $0 spec|fuzz|controls" >&2; exit 2 ;;
esac
