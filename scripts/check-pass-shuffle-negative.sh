#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

GATE="bash scripts/check-pass-shuffle.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

find spec/wasm_cross -name '*.almd' | sort > "$tmp/all"
head -5 "$tmp/all" > "$tmp/corpus"

expect_pass() { ALMIDE_BIN="$1" SEEDS=1 CORPUS="$tmp/corpus" $GATE >/dev/null 2>&1 || { echo "FAIL: $2" >&2; exit 1; }; }
expect_fail() { ALMIDE_BIN="$1" SEEDS=1 CORPUS="$tmp/corpus" $GATE >/dev/null 2>&1 && { echo "FAIL: $2" >&2; exit 1; }; return 0; }

: > "$tmp/empty"
ALMIDE_BIN=/bin/true SEEDS=1 CORPUS="$tmp/empty" $GATE >/dev/null 2>&1 && { echo "FAIL: gate passed an empty corpus" >&2; exit 1; }

cat >"$tmp/steady" <<'SH'
#!/usr/bin/env bash
echo "[almide] ALMIDE_SHUFFLE_PASSES=${ALMIDE_SHUFFLE_PASSES:-} order: A B C" >&2
echo "fn main() {} // $1"
SH
chmod +x "$tmp/steady"
expect_pass "$tmp/steady" \
  "gate failed a compiler whose emit is order-independent — harness broken, the negatives below would be meaningless"

cat >"$tmp/drifts" <<'SH'
#!/usr/bin/env bash
echo "[almide] ALMIDE_SHUFFLE_PASSES=${ALMIDE_SHUFFLE_PASSES:-} order: B A C" >&2
echo "fn main() {} // $1 ${ALMIDE_SHUFFLE_PASSES:-}"
SH
chmod +x "$tmp/drifts"
expect_fail "$tmp/drifts" \
  "gate passed a compiler that emits different Rust under a shuffled order — the byte-diff is not being judged"

cat >"$tmp/panics" <<'SH'
#!/usr/bin/env bash
if [ -n "${ALMIDE_SHUFFLE_PASSES:-}" ]; then
  echo "thread 'main' panicked at pass.rs: Pass 'X' depends on 'Y', but 'Y' has not been executed" >&2
fi
echo "fn main() {} // $1"
SH
chmod +x "$tmp/panics"
expect_fail "$tmp/panics" \
  "gate passed a compiler that panics under the shuffle — a dependency violation went unreported"

echo "pass-shuffle negative controls: 1 positive + 3 negatives all behaved"
