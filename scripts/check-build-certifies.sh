#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
DIR="$ROOT/proofs/fixtures/bounds-witness/reinject"
TARGET="${REINJECT_TARGET_DIR:-$ROOT/target/build-certifies}"
if [ "$#" -gt 0 ]; then names=("$@"); else
  names=(); for p in "$DIR"/*.patch; do names+=("$(basename "$p" .patch)"); done
fi
wt=$(mktemp -d)
trap 'git -C "$ROOT" worktree remove --force "$wt" >/dev/null 2>&1; rm -rf "$wt"' EXIT
git -C "$ROOT" worktree add --detach -q "$wt" HEAD || exit 2
build() { (cd "$wt" && CARGO_TARGET_DIR="$TARGET" cargo build -q --bin almide && CARGO_TARGET_DIR="$TARGET" cargo build -q -p almide-verify); }
BIN="$TARGET/debug/almide"
try() {
  rm -f "$wt/out.wasm"
  (cd "$wt" && "$BIN" build "$DIR/$1.almd" --target wasm -o "$wt/out.wasm") > "$wt/build.log" 2>&1
  echo "$? $([ -f "$wt/out.wasm" ] && echo written || echo absent)"
}
build || { echo "FAIL: the unpatched tree does not build"; exit 2; }
fail=0
for name in "${names[@]}"; do
  v=$(try "$name")
  if [ "$v" != "0 written" ]; then echo "FAIL $name: CONTROL — unpatched, the build reads '$v': $(head -3 "$wt/build.log")"; fail=1; continue; fi
  git -C "$wt" checkout -q -- .
  git -C "$wt" apply "$DIR/$name.patch" || { echo "FAIL $name: the patch no longer applies"; fail=1; continue; }
  build || { echo "FAIL $name: the re-injected compiler does not build"; fail=1; git -C "$wt" checkout -q -- .; continue; }
  v=$(try "$name")
  (cd "$wt" && "$BIN" run "$DIR/$name.almd" --target wasm) > "$wt/run.log" 2>&1
  r=$?
  if [ "$v" != "1 absent" ] || ! grep -q "certificate-rejected" "$wt/build.log"; then
    echo "FAIL $name: with the bug re-injected the build reads '$v', not a refusal: $(head -3 "$wt/build.log")"; fail=1
  elif [ "$r" != 1 ] || ! grep -q "certificate-rejected" "$wt/run.log"; then
    echo "FAIL $name: with the bug re-injected \`run --target wasm\` exits $r, not a refusal: $(head -3 "$wt/run.log")"; fail=1
  else
    (cd "$wt" && "$BIN" verify "$DIR/$name.almd") > "$wt/verify.log" 2>&1
    w=$?
    if ! grep -q "REJECT  " "$wt/build.log"; then
      echo "FAIL $name: the build's refusal names no REJECTed witness — the refusal was not the verifier's: $(head -3 "$wt/build.log")"; fail=1
    elif [ "$w" != 1 ] || ! grep -q "^REJECT  " "$wt/verify.log"; then
      echo "FAIL $name: the standalone verifier reads the same bundle as exit $w, not a REJECT: $(head -3 "$wt/verify.log")"; fail=1
    else
      echo "ok   $name: control built (exit 0, written); re-injected, refused (exit 1, no file, certificate-rejected, a REJECTed witness) and run refused; the standalone verifier rejects the same bundle"
    fi
  fi
  git -C "$wt" checkout -q -- .
  build >/dev/null 2>&1
done
[ "$fail" -eq 0 ] && echo "build-certifies: every re-injected bug makes almide build refuse to write the artifact"
exit "$fail"
