#!/usr/bin/env bash
native_v1_perf_programs() {
  {
    if [ "${1:-}" != "--shapes-only" ]; then
      grep -E '^spec/' proofs/native-verified-floor.txt
      grep -E '^spec/' proofs/native-v1-perf-candidates.txt
    fi
    ls research/benchmark/perf/v1-shapes/*.almd
    ls research/benchmark/perf/v1-shapes-scoped/*/src/main.almd
  } | LC_ALL=C sort -u
}
