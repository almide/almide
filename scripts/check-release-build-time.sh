#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

ALMIDE="${ALMIDE_BIN:-almide}"
ROUNDS="${RELEASE_BUILD_ROUNDS:-5}"
declare -A CEILING=([fib]=0.60 [jsonround]=0.75)

if [ "$(uname -s)-$(uname -m)" != "Linux-x86_64" ]; then
  echo "release-build-time: the split is Linux x86_64 only; skipped on $(uname -s)-$(uname -m)"
  exit 0
fi
sysroot=$(rustc --print sysroot)
host=$(rustc -vV | sed -n 's/^host: //p')
for t in opt llc llvm-dis llvm-as llvm-objcopy llvm-ar; do
  if [ ! -x "$sysroot/lib/rustlib/$host/bin/$t" ]; then
    echo "::error::release-build-time: $t missing — rustup component add llvm-tools"
    exit 1
  fi
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/tmp"
export TMPDIR="$work/tmp"

cat > "$work/fib.src" <<'EOF'
fn fib(n: Int) -> Int = if n < 2 then n else fib(n - 1) + fib(n - 2)
fn main() -> Unit = { let v = fib(25) + NONCE; println("${v}") }
EOF
sed 's/50000/NONCE/g' research/benchmark/perf/jsonround/jsonround.almd > "$work/jsonround.src"
grep -q NONCE "$work/jsonround.src" || { echo "::error::release-build-time: jsonround.almd lost its 50000 default"; exit 1; }

nonce=$(( $(date +%s) % 100000 + 100 ))
build() {
  local p=$1 leg=$2
  if [ -n "${3:-}" ]; then local n=$3; else nonce=$((nonce + 1)); local n=$nonce; fi
  local src="$work/$p-$n.almd"
  sed "s/NONCE/$n/g" "$work/$p.src" > "$src"
  local -a env=()
  [ "$leg" = plain ] && env=(ALMIDE_RELEASE_STD_UNSPLIT=1)
  local t0 t1
  t0=$(date +%s.%N)
  if ! env "${env[@]}" "$ALMIDE" build --release "$src" -o "$work/$p-$leg" > "$work/build.log" 2>&1; then
    cat "$work/build.log"
    echo "::error::release-build-time: almide build --release $p ($leg) failed"
    exit 1
  fi
  t1=$(date +%s.%N)
  echo "$t1 - $t0" | bc
}

median() { sort -g | awk '{ a[NR] = $1 } END { print (NR % 2) ? a[(NR + 1) / 2] : (a[NR / 2] + a[NR / 2 + 1]) / 2 }'; }

fail=0
for p in fib jsonround; do
  build "$p" split > /dev/null
  build "$p" plain > /dev/null
  : > "$work/$p.split"; : > "$work/$p.plain"
  for r in $(seq 1 "$ROUNDS"); do
    if [ $((r % 2)) = 1 ]; then order="split plain"; else order="plain split"; fi
    for leg in $order; do build "$p" "$leg" >> "$work/$p.$leg"; done
  done
  nonce=$((nonce + 1))
  build "$p" split "$nonce" > /dev/null
  build "$p" plain "$nonce" > /dev/null
  if ! cmp -s <("$work/$p-split" 2>&1) <("$work/$p-plain" 2>&1); then
    echo "::error::release-build-time: $p prints differently built with and without the split"
    fail=1
  fi
  s=$(median < "$work/$p.split"); b=$(median < "$work/$p.plain")
  ratio=$(echo "scale=3; $s / $b" | bc)
  printf 'release-build-time: %-10s split %6.3f s  plain %6.3f s  ratio %s (ceiling %s)\n' "$p" "$s" "$b" "$ratio" "${CEILING[$p]}"
  if [ "$(echo "$ratio > ${CEILING[$p]}" | bc)" = 1 ]; then
    echo "::error::release-build-time: $p builds at $ratio of the plain fat-LTO time, over the ${CEILING[$p]} ceiling."
    echo "Run with ALMIDE_DEBUG_STD_SPLIT=1 to see why the backtrace split was not used (src/cli/std_split.rs)."
    fail=1
  fi
done
exit "$fail"
