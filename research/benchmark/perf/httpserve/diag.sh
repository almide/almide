#!/usr/bin/env bash
# TEMPORARY (#5139): where a kept-connection round's time goes on this
# machine. For each server and connection count, three rounds: the rate the
# client saw, and the server's CPU time and context switches over the round.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
B=research/benchmark/perf/httpserve
W=$(mktemp -d)
ALMIDE="${ALMIDE_BIN:-target/release/almide}"
"$ALMIDE" build $B/httpserve.almd --release -o "$W/almide" >/dev/null
CARGO_TARGET_DIR="$W/t" cargo build --release --locked --quiet --manifest-path $B/hyper-ref/Cargo.toml
cp "$W/t/release/httpserve-hyper-ref" "$W/hyper"
rustc --edition 2021 -C opt-level=3 -o "$W/load" $B/load/load.rs
uname -r; nproc; lscpu | grep -E '^(Model name|Thread|Core)'
cat /sys/kernel/mm/transparent_hugepage/enabled 2>/dev/null || true
ticks=$(getconf CLK_TCK)
cpu() { awk -v t="$ticks" '{print ($14+$15)/t}' /proc/$1/stat; }
sw() { cat /proc/$1/task/*/status 2>/dev/null | awk '/^(non)?voluntary_ctxt_switches/{s+=$2} END{print s+0}'; }
for c in 8 32; do for r in 1 2 3; do for n in almide hyper; do
  port=$((20000 + RANDOM % 20000)); "$W/$n" $port 10000 & pid=$!
  for _ in $(seq 100); do (echo >/dev/tcp/127.0.0.1/$port) 2>/dev/null && break; sleep 0.02; done
  c0=$(cpu $pid); s0=$(sw $pid)
  out=$("$W/load" $port $c 2 300 keep 400000)
  c1=$(cpu $pid); s1=$(sw $pid); th=$(ls /proc/$pid/task | wc -l)
  echo "c=$c $n threads=$th cpu_s=$(echo "$c1 - $c0" | bc) switches=$((s1 - s0)) $out"
  kill -TERM $pid; wait $pid 2>/dev/null || true
done; done; done
