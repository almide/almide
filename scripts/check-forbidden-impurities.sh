#!/usr/bin/env bash
set -uo pipefail
cd "$(dirname "$0")/.."

SCOPE="crates/almide-syntax/src crates/almide-frontend/src crates/almide-types/src crates/almide-lang/src crates/almide-ir/src crates/almide-optimize/src crates/almide-codegen/src crates/almide-mir/src"

for d in $SCOPE; do
  [ -d "$d" ] || { echo "::error::forbidden-impurities: scope dir $d does not exist — the compile path moved; update SCOPE (#986)"; exit 1; }
done
scanned=$(find $SCOPE -name '*.rs' | wc -l | tr -d ' ')
[ "$scanned" -ge 100 ] || { echo "::error::forbidden-impurities: only $scanned .rs files in scope — the scan went blind (#986)"; exit 1; }
PATTERN='std::time|Instant::now|SystemTime|thread::spawn|::spawn_blocking|thread_rng|fastrand|rand::random|AtomicU64|AtomicUsize|fetch_add'

hits=$(grep -rnE "$PATTERN" $SCOPE \
  | grep -vE '/generated/|/runtime/|rust_runtime\.rs|rt_datetime' \
  | grep -vE '^\s*[^:]+:[0-9]+:\s*//' \
  | grep -vE '//.*(forbidden|sanctioned|shim|ProfileTimer|wasm-safe|playground)' )

if [ -n "$hits" ]; then
  echo "::error::forbidden impurity in the compile path — std::time/threads panic on wasm32-unknown-unknown (the playground) and break determinism. Route timing through almide_base::profile::ProfileTimer."
  echo "$hits"
  exit 1
fi
echo "forbidden-impurities: clean (no raw clock/thread sources in the compile-path crates)"
