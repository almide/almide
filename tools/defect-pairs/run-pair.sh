#!/usr/bin/env bash
set -uo pipefail
before="$1"; after="$2"; fixtures="$3"; out="$4"
root="${RUNNER_TEMP:-/tmp}/defect-pairs-work"
mkdir -p "$out" "$root"
exec < /dev/null
printf '{"before":"%s","after":"%s","wasmtime":"%s","rustc":"%s"}\n' \
  "$before" "$after" "$(wasmtime --version)" "$(rustc --version)" > "$out/meta.json"

for side in before after; do
  sha="${!side}"
  wt="$root/wt-$side"
  git worktree add --detach "$wt" "$sha" > "$out/worktree-$side.log" 2>&1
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
  t0=$(date +%s)
  if [ -f "$wt/crates/almide-wasm/examples/emit_structural_bundle.rs" ]; then
    ( cd "$wt" && cargo "+$tc" build --release -p almide-wasm --example emit_structural_bundle ) > "$out/build-producer-$side.log" 2>&1
    echo $? > "$out/build-producer-$side.code"
    tail -n 20 "$out/build-producer-$side.log" > "$out/build-producer-$side.tail.log"; rm -f "$out/build-producer-$side.log"
  else
    echo "this commit has no crates/almide-wasm/examples/emit_structural_bundle.rs" > "$out/build-producer-$side.ABSENT"
  fi
  for tool in almide-verify almide-anchor-check; do
    if [ -f "$wt/crates/$tool/Cargo.toml" ]; then
      ( cd "$wt" && cargo "+$tc" build --release -p "$tool" ) > "$out/build-$tool-$side.log" 2>&1
      echo $? > "$out/build-$tool-$side.code"
      tail -n 20 "$out/build-$tool-$side.log" > "$out/build-$tool-$side.tail.log"; rm -f "$out/build-$tool-$side.log"
    else
      echo "this commit has no crates/$tool" > "$out/build-$tool-$side.ABSENT"
    fi
  done
  echo $(( $(date +%s) - t0 )) > "$out/build-tools-$side.seconds"
  df -h / | tail -1 > "$out/disk-after-$side.txt"
done

while read -r f <&3; do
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
    ( cd "$d" && RUSTUP_TOOLCHAIN="$tc_after" timeout 900 "$bin" build source.almd -o "$d/after.nativebin" ) > "$d/after.nativebin.build.log" 2>&1
    echo $? > "$d/after.nativebin.build.code"
    if [ -x "$d/after.nativebin" ]; then
      ( cd "$d" && timeout 120 "$d/after.nativebin" ) > "$d/after.nativebin.out" 2> "$d/after.nativebin.err"; echo $? > "$d/after.nativebin.code"
      rm -f "$d/after.nativebin"
    fi
  fi
  binb="$root/wt-before/target/release/almide"
  if [ -x "$binb" ]; then
    ( cd "$d" && RUSTUP_TOOLCHAIN="$tc_before" timeout 900 "$binb" build source.almd -o "$d/before.nativebin" ) > "$d/before.nativebin.build.log" 2>&1
    echo $? > "$d/before.nativebin.build.code"
    if [ -x "$d/before.nativebin" ]; then
      ( cd "$d" && timeout 120 "$d/before.nativebin" ) > "$d/before.nativebin.out" 2> "$d/before.nativebin.err"; echo $? > "$d/before.nativebin.code"
      rm -f "$d/before.nativebin"
    fi
  fi
  for side in before after; do
    wt="$root/wt-$side"
    prod="$wt/target/release/examples/emit_structural_bundle"
    [ -x "$prod" ] || continue
    if [ ! -f "$d/$side.wasm" ]; then echo "no module to certify" > "$d/$side.cert.SKIPPED"; continue; fi
    cp "$d/source.almd" "$wt/source.almd"
    ( cd "$wt" && timeout 600 "$prod" source.almd --artifact "$d/$side.wasm" ) > "$d/$side.bundle" 2> "$d/$side.producer.err"
    echo $? > "$d/$side.producer.code"
    rm -f "$wt/source.almd"
    placed=no
    if [ ! -e "$wt/$f" ]; then mkdir -p "$(dirname "$wt/$f")"; cp "$d/source.almd" "$wt/$f"; placed=yes; fi
    cmp -s "$d/source.almd" "$wt/$f"; echo "placed=$placed same_source=$?" > "$d/$side.inrepo.txt"
    ( cd "$wt" && timeout 600 "$wt/target/release/almide" build "$f" --target wasm -o "$d/$side.inrepo.wasm" ) > "$d/$side.inrepo.compile.log" 2>&1
    echo $? > "$d/$side.inrepo.compile.code"
    if [ -f "$d/$side.inrepo.wasm" ]; then
      sha256sum "$d/$side.inrepo.wasm" > "$d/$side.inrepo.wasm.sha256"
      ( cd "$wt" && timeout 600 "$prod" "$f" --artifact "$d/$side.inrepo.wasm" ) > "$d/$side.inrepo.bundle" 2> "$d/$side.inrepo.producer.err"
      echo $? > "$d/$side.inrepo.producer.code"
      if [ -x "$wt/target/release/almide-anchor-check" ]; then
        ( cd "$wt" && timeout 600 "$prod" "$f" --artifact "$d/$side.inrepo.wasm" --anchors "$d/$side.inrepo.anchors" ) > "$d/$side.inrepo.anchored.bundle" 2> "$d/$side.inrepo.anchored.producer.err"
        echo $? > "$d/$side.inrepo.anchored.producer.code"
      fi
    fi
    [ "$placed" = yes ] && rm -f "$wt/$f"
    ver="$wt/target/release/almide-verify"
    if [ -x "$ver" ]; then
      for b in "$side.bundle" "$side.inrepo.bundle"; do
        [ -s "$d/$b" ] || continue
        timeout 600 "$ver" bundle "$d/$b" > "$d/$b.verify.out" 2>&1; echo $? > "$d/$b.verify.code"
      done
    fi
    anc="$wt/target/release/almide-anchor-check"
    if [ -x "$anc" ] && [ -s "$d/$side.inrepo.anchored.bundle" ] && [ -f "$d/$side.inrepo.anchors" ]; then
      timeout 600 "$anc" "$d/$side.inrepo.wasm" "$d/$side.inrepo.anchored.bundle" "$d/$side.inrepo.anchors" > "$d/$side.inrepo.anchor.out" 2>&1
      echo $? > "$d/$side.inrepo.anchor.code"
    fi
  done
done 3< <(echo "$fixtures" | jq -r '.[]')
exit 0
