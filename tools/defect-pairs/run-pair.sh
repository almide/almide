#!/usr/bin/env bash
# usage: run-pair.sh <before-sha> <after-sha> <json list of fixture paths> <out dir>
#
# Builds the compiler at two commits (each with the Rust toolchain its own CI named), compiles each listed fixture (its source as of <after>)
# to wasm with both, runs every module on wasmtime, and runs the fixture natively with the
# <after> compiler. A step that fails is recorded with its exit code and its log, and the
# script goes on to the next one: no fixture and no side is dropped silently.
set -uo pipefail
before="$1"; after="$2"; fixtures="$3"; out="$4"
root="${RUNNER_TEMP:-/tmp}/defect-pairs-work"
mkdir -p "$out" "$root"
printf '{"before":"%s","after":"%s","wasmtime":"%s","rustc":"%s"}\n' \
  "$before" "$after" "$(wasmtime --version)" "$(rustc --version)" > "$out/meta.json"

for side in before after; do
  sha="${!side}"
  wt="$root/wt-$side"
  git worktree add --detach "$wt" "$sha" > "$out/worktree-$side.log" 2>&1
  # Each compiler is built with the toolchain its own CI named at that commit.
  tc="$(sed -n 's/^  RUST_TOOLCHAIN: *"\{0,1\}\([0-9][0-9.]*\)"\{0,1\}.*/\1/p' "$wt/.github/workflows/ci.yml" 2>/dev/null | head -n 1)"
  if [ -n "$tc" ] && rustup toolchain install "$tc" --profile minimal > "$out/toolchain-$side.log" 2>&1; then
    echo "$tc" > "$out/toolchain-$side.txt"
  else
    tc="$(rustup show active-toolchain | cut -d' ' -f1)"; echo "$tc (the default: the commit names none, or its install failed)" > "$out/toolchain-$side.txt"
  fi
  eval "tc_$side=\$tc"
  t0=$(date +%s)
  ( cd "$wt" && cargo "+$tc" build --release ) > "$out/build-$side.log" 2>&1
  echo $? > "$out/build-$side.code"
  rustc "+$tc" --version > "$out/rustc-$side.txt" 2>&1
  echo $(( $(date +%s) - t0 )) > "$out/build-$side.seconds"
  tail -n 40 "$out/build-$side.log" > "$out/build-$side.tail.log"
  rm -f "$out/build-$side.log"
  df -h / | tail -1 > "$out/disk-after-$side.txt"
done

echo "$fixtures" | jq -r '.[]' | while read -r f; do
  name="$(basename "$f" .almd)"; d="$out/$name"; mkdir -p "$d"
  if ! git show "$after:$f" > "$d/source.almd" 2> "$d/source.err"; then
    echo "the fixture does not exist at the after commit" > "$d/SKIPPED"; continue
  fi
  sha256sum "$d/source.almd" > "$d/source.sha256"
  for side in before after; do
    wt="$root/wt-$side"; bin="$wt/target/release/almide"
    if [ ! -x "$bin" ]; then echo "no compiler binary" > "$d/$side.SKIPPED"; continue; fi
    ( cd "$d" && timeout 600 "$bin" build source.almd --target wasm -o "$side.wasm" ) > "$d/$side.compile.log" 2>&1
    echo $? > "$d/$side.compile.code"
    if [ -f "$d/$side.wasm" ]; then
      sha256sum "$d/$side.wasm" > "$d/$side.wasm.sha256"
      timeout 120 wasmtime run "$d/$side.wasm" > "$d/$side.wasm.out" 2> "$d/$side.wasm.err"; echo $? > "$d/$side.wasm.code"
    fi
    ( cd "$d" && timeout 600 "$bin" run source.almd --target wasm ) > "$d/$side.embedded.out" 2> "$d/$side.embedded.err"
    echo $? > "$d/$side.embedded.code"
  done
  bin="$root/wt-after/target/release/almide"
  if [ -x "$bin" ]; then
    ( cd "$d" && RUSTUP_TOOLCHAIN="$tc_after" timeout 900 "$bin" run source.almd ) > "$d/after.native.out" 2> "$d/after.native.err"; echo $? > "$d/after.native.code"
  fi
done
exit 0
