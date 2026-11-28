#!/usr/bin/env bash
# Probe only, not a gate and not the kernel: a PREVIEW of two readings of the
# ownership record against the shipped calls, taken before either is written
# as a rule for the kernel, to see which re-injected defects they would tell
# apart (scripts/probe-path-rule/release_preview.py says what the readings are).
#
# For each re-injection drill (proofs/fixtures/<witness>/reinject/) and each
# replayed bug, the program is emitted by the unpatched compiler and by the
# compiler with the patch applied, and the readings are taken on both modules.
#
#   scripts/probe-drills-release-preview.sh <out-dir> [<shard> <of>]
#
# Writes <out-dir>/preview.tsv (name, module, frames, release calls, release
# calls left, share events, share events left). Needs no Rocq.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
OUT="${1:?usage: scripts/probe-drills-release-preview.sh <out-dir> [<shard> <of>]}"
SHARD="${2:-0}"; OF="${3:-1}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
T="${CARGO_TARGET_DIR:-$PWD/target}/debug"
TOOLS="$ROOT/scripts/probe-path-rule"

build() { cargo build -q -p almide-wasm --example emit_structural_bundle; }
emit() {
  mkdir -p "$2"
  "$T/examples/emit_structural_bundle" "$1" --anchors "$2/a.anchors" > "$2/a.bundle" 2> "$2/producer.err"
}
read_one() {
  # <name> <module label> <dir>
  local line
  line="$(python3 -I "$TOOLS/release_preview.py" "$3/a.anchors.wasm" "$3/a.anchors" --frames 2> "$3/preview.err")" \
    || { echo "   $2: the reading failed: $(head -n 2 "$3/preview.err" | tr '\n' ' ' | cut -c1-200)"; return 1; }
  printf '%s\n' "$line" | grep '^FRAME' | head -n 6 | sed "s/^/   $2 /"
  printf '%s\t%s\t%s\n' "$1" "$2" "$(printf '%s\n' "$line" | awk '$1 == "TOTAL" { print $2 "\t" $3 "\t" $4 "\t" $5 "\t" $6 }')" >> "$OUT/preview.tsv"
}

: > "$OUT/preview.tsv"
build || { echo "the unpatched tree does not build"; exit 1; }
PATCHES=()
for d in rc-witness anchors-witness bounds-witness fields-witness init-witness; do
  for p in proofs/fixtures/"$d"/reinject/*.patch; do [ -f "$p" ] && PATCHES+=("$p"); done
done
for p in proofs/fixtures/heap-check/reinject/*.patch proofs/fixtures/history-replay/*.patch; do
  [ -f "$p" ] && PATCHES+=("$p")
done
i=-1
for p in "${PATCHES[@]}"; do
  i=$((i + 1))
  [ $((i % OF)) -eq "$SHARD" ] || continue
  case "$p" in
    proofs/fixtures/heap-check/*|proofs/fixtures/history-replay/*)
      name="replay.$(basename "$p" .patch)"
      issue="$(basename "$p" .patch)"; issue="${issue%%-*}"
      repro="$(ls proofs/fixtures/heap-check/reinject/"$issue"-*.almd 2>/dev/null | head -1)" ;;
    *)
      name="$(basename "$(dirname "$(dirname "$p")")").$(basename "$p" .patch)"
      repro="${p%.patch}.almd" ;;
  esac
  [ -f "$repro" ] || { echo "== $name: no reproduction"; continue; }
  if ! git apply --check "$p" 2>/dev/null; then echo "== $name ($p): the patch no longer applies"; continue; fi
  echo "== $name ($p) on $repro"
  if ! emit "$repro" "$OUT/$name.base"; then
    echo "   unpatched: the producer refused: $(head -2 "$OUT/$name.base/producer.err" | cut -c1-300 | tr '\n' ' ')"
    continue
  fi
  git apply "$p"
  if build 2> "$OUT/$name.build.err"; then
    if emit "$repro" "$OUT/$name.bug"; then ok=1; else
      ok=0
      echo "   defect put back: the producer refused: $(head -2 "$OUT/$name.bug/producer.err" | cut -c1-300 | tr '\n' ' ')"
    fi
  else
    ok=0
    echo "   defect put back: does not build ; $(grep -m3 -E '^error' "$OUT/$name.build.err" | cut -c1-300 | tr '\n' ' ')"
  fi
  git apply -R "$p"
  build || { echo "the tree does not build after the patch was taken out"; exit 1; }
  [ "$ok" = 1 ] || continue
  read_one "$name" unpatched "$OUT/$name.base" || continue
  read_one "$name" defect "$OUT/$name.bug" || continue
  awk -F'\t' -v n="$name" '$1 == n { r[$2] = $5; s[$2] = $7; rc[$2] = $4; sc[$2] = $6 }
    END {
      rel = (r["defect"] > r["unpatched"]); sh = (s["defect"] > s["unpatched"]);
      printf "   PREVIEW %s: release calls with no event: unpatched %d of %d, defect %d of %d; share events with no call: unpatched %d of %d, defect %d of %d => %s\n",
        n, r["unpatched"], rc["unpatched"], r["defect"], rc["defect"], s["unpatched"], sc["unpatched"], s["defect"], sc["defect"],
        (rel && sh) ? "BOTH readings would tell them apart" : rel ? "the RELEASE reading would tell them apart" : sh ? "the SHARE reading would tell them apart" : "neither reading tells them apart"
    }' "$OUT/preview.tsv"
done
echo "== shard $SHARD of $OF done"
