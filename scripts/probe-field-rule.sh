#!/usr/bin/env bash
# Probe only, not a gate: for how many of the instructions the FIELDS witness
# locates, over the structural wall's certified fixtures, does the kernel
# accept the field rule (proofs/GuardField.v: the instruction is a load or a
# store of its field's width at its field's offset, inside the payload its
# layout declares)? The cutter only reads and proposes
# (scripts/probe-path-rule/cut_fields.py, untrusted); every statement is a
# Rocq file the kernel compiles or does not.
#
#   scripts/probe-field-rule.sh cut   <dir>
#       Build every fixture of crates/almide-wasm/tests/golden/witness-fixtures.txt
#       as the wall does (`almide build --target wasm`, then the bundle
#       producer for its witness bundle and anchor file), cut each module and
#       write one statement per frame: <dir>/field, <dir>/modules.tsv (label,
#       fixture, status), and <dir>/field-goals.tgz holding both.
#   scripts/probe-field-rule.sh judge <dir> <shard> <of>
#       Compile the proofs, then ask the kernel every statement whose number
#       is <shard> modulo <of>, FIELD_GOAL_SECONDS (120) each. Writes
#       <dir>/rc-<shard>.tgz (the `.rc` files: `<exit code> <seconds>`).
#   scripts/probe-field-rule.sh sum   <dir>
#       With every shard's `.rc` files in place: the totals over the corpus.
#       A statement with no `.rc` (its shard was lost) is counted as not asked.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ROOT="$PWD"
CMD="${1:?usage: scripts/probe-field-rule.sh cut|judge|sum <dir> ...}"
OUT="${2:?usage: scripts/probe-field-rule.sh cut|judge|sum <dir> ...}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
TOOLS="$ROOT/scripts/probe-path-rule"
PROOFS="$ROOT/proofs"
export OUT TOOLS PROOFS

case "$CMD" in
cut)
  TD="${CARGO_TARGET_DIR:-$ROOT/target}/debug"
  ALMIDE="$TD/almide"
  PRODUCER="$TD/examples/emit_structural_bundle"
  t0=$(date +%s)
  cargo build -q --bin almide && cargo build -q -p almide-wasm --example emit_structural_bundle \
    || { echo "the tree does not build"; exit 1; }
  echo "== the compiler and the bundle producer built in $(( $(date +%s) - t0 )) s"
  mkdir -p "$OUT/mods" "$OUT/cut" "$OUT/field"
  grep -v -E '^(#|$)' crates/almide-wasm/tests/golden/witness-fixtures.txt \
    | awk '{ printf "m%04d\t%s\n", NR, $0 }' > "$OUT/listed.tsv"
  echo "== $(wc -l < "$OUT/listed.tsv") fixture(s) listed"
  t0=$(date +%s)
  while IFS=$'\t' read -r m f; do
    d="$OUT/mods/$m"
    mkdir -p "$d"
    if ! "$ALMIDE" build "$f" --target wasm -o "$d/a.wasm" > "$d/build.err" 2>&1; then
      echo "build-refused" > "$d/status"; continue
    fi
    if ! "$PRODUCER" "$f" --artifact "$d/a.wasm" --anchors "$d/a.anchors" > "$d/a.bundle" 2> "$d/producer.err"; then
      echo "producer-refused" > "$d/status"; continue
    fi
    if ! python3 -I "$TOOLS/cut_fields.py" "$d/a.wasm" "$d/a.bundle" "$d/a.anchors" > "$OUT/cut/$m.cut" 2> "$d/cut.err"; then
      echo "field-cutter-failed" > "$d/status"; continue
    fi
    echo "ok" > "$d/status"
  done < "$OUT/listed.tsv"
  echo "== built, anchored and cut in $(( $(date +%s) - t0 )) s"
  : > "$OUT/modules.tsv"
  CUTS=()
  while IFS=$'\t' read -r m f; do
    st="$(cat "$OUT/mods/$m/status" 2>/dev/null || echo missing)"
    printf '%s\t%s\t%s\n' "$m" "$f" "$st" >> "$OUT/modules.tsv"
    [ "$st" = ok ] && CUTS+=("$m=$OUT/cut/$m.cut")
  done < "$OUT/listed.tsv"
  echo "== modules by status: $(cut -f3 "$OUT/modules.tsv" | sort | uniq -c | tr '\n' ' ')"
  awk -F'\t' '$3 != "ok" { print "   not cut: " $1 " " $2 " (" $3 ")" }' "$OUT/modules.tsv" | head -n 40
  [ "${#CUTS[@]}" -gt 0 ] || { echo "no module was cut"; exit 1; }
  echo "== field rule statements"
  python3 -I "$TOOLS/field_goals.py" "$OUT/field" "${CUTS[@]}" | sed 's/^/   /' || exit 1
  echo "   $(find "$OUT/field" -maxdepth 1 -name 'F_*.v' | wc -l | tr -d ' ') statement file(s), $(du -sm "$OUT/field" | cut -f1) MB"
  head -n 20 "$OUT/field/miss.tsv" | sed 's/^/   could not be stated: /'
  tar -C "$OUT" -czf "$OUT/field-goals.tgz" field modules.tsv || exit 1
  echo "   field-goals.tgz: $(du -m "$OUT/field-goals.tgz" | cut -f1) MB"
  ;;

judge)
  SHARD="${3:?judge <dir> <shard> <of>}"
  OF="${4:?judge <dir> <shard> <of>}"
  export LIMIT="${FIELD_GOAL_SECONDS:-120}"
  t0=$(date +%s)
  if ! (cd proofs && coqc -Q . AlmideTrust GuardWindow.v && coqc -Q . AlmideTrust GuardFresh.v \
        && coqc -Q . AlmideTrust GuardPath.v && coqc -Q . AlmideTrust GuardAcquire.v \
        && coqc -Q . AlmideTrust GuardField.v) > "$OUT/coqc.log" 2>&1; then
    echo "the proofs do not compile:"; tail -n 60 "$OUT/coqc.log"; exit 1
  fi
  echo "== proofs/GuardField.v and what it requires compile in $(( $(date +%s) - t0 )) s; $(coqc --version | head -1)"
  grep -n -B1 -A2 'Closed under the global context\|Axioms:' "$OUT/coqc.log" | tail -n 15
  one() {
    local v="$1" c t1 rc
    c="${v%.v}"
    t1=$(date +%s)
    timeout "$LIMIT" coqc -Q "$PROOFS" AlmideTrust "$v" > "$c.log" 2>&1
    rc=$?
    echo "$rc $(( $(date +%s) - t1 ))" > "$c.rc"
  }
  export -f one
  find "$OUT/field" -maxdepth 1 -name 'F_*.v' | sort \
    | awk -v s="$SHARD" -v of="$OF" '{ n = $0; sub(/.*_/, "", n); sub(/\.v$/, "", n); if ((n + 0) % of == s) print }' > "$OUT/mine-$SHARD.txt"
  echo "== shard $SHARD of $OF: $(wc -l < "$OUT/mine-$SHARD.txt" | tr -d ' ') statement(s), $LIMIT s each"
  t0=$(date +%s)
  xargs -P "${JOBS:-4}" -I{} bash -c 'one "$1"' _ {} < "$OUT/mine-$SHARD.txt"
  echo "== the kernel answered in $(( $(date +%s) - t0 )) s"
  sed 's/\.v$/.rc/' "$OUT/mine-$SHARD.txt" | while IFS= read -r r; do [ -f "$r" ] && cat "$r"; done \
    | awk '{ c[$1]++; t += $2 } END { printf "   by exit code:"; for (k in c) printf " %s: %d;", k, c[k]; printf " %d s of kernel time (0 compiled, 124 out of time, other: did not compile)\n", t }'
  # The first refusal's own words, if there is one.
  first="$(sed 's/\.v$/.rc/' "$OUT/mine-$SHARD.txt" | while IFS= read -r r; do [ -f "$r" ] && [ "$(cut -d' ' -f1 "$r")" != 0 ] && { echo "${r%.rc}.log"; break; }; done)"
  [ -z "$first" ] || { echo "   a statement that did not compile: $first"; tail -n 6 "$first" | sed 's/^/      /'; }
  ( cd "$OUT" && sed "s|^$OUT/||; s/\.v$/.rc/" "mine-$SHARD.txt" | tar -czf "rc-$SHARD.tgz" -T - ) || exit 1
  echo "   rc-$SHARD.tgz: $(du -k "$OUT/rc-$SHARD.tgz" | cut -f1) KB"
  ;;

sum)
  echo "== modules: $(wc -l < "$OUT/modules.tsv" | tr -d ' ') listed; by status: $(cut -f3 "$OUT/modules.tsv" | sort | uniq -c | tr '\n' ' ')"
  python3 -I "$TOOLS/field_verdicts.py" "$OUT/field" "$OUT/frames.tsv" || exit 1
  ;;

*)
  echo "usage: scripts/probe-field-rule.sh cut|judge|sum <dir> ..."; exit 2 ;;
esac
