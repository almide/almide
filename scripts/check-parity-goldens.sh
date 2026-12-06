#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2

ORACLE="${ORACLE:-target/release/almide}"
case "$ORACLE" in /*) ;; *) ORACLE="$PWD/$ORACLE" ;; esac
[ -x "$ORACLE" ] || { echo "::error::ORACLE not executable: $ORACLE (cargo build --release)"; exit 2; }
export ORACLE

GOLDENS="crates/almide-syntax/tests/golden crates/almide-spine/tests/golden"
if ! git diff --quiet -- $GOLDENS; then
  echo "::error::parity goldens have uncommitted changes — commit or revert them before running this gate"
  git --no-pager diff --stat -- $GOLDENS
  exit 2
fi

. scripts/lib/oracle-header.sh
for m in crates/almide-syntax/tests/golden/spec-ast-manifest.txt \
         crates/almide-spine/tests/golden/spec-check-manifest.txt \
         crates/almide-spine/tests/golden/spec-run-manifest.txt; do
  verify_committed_header "$m" || exit 1
done

export ALMIDE_MANIFEST_TREE_CHECK="${ALMIDE_MANIFEST_TREE_CHECK:-gate}"

. scripts/lib/ci-slice.sh
if ci_slice_active; then
  scratch="$(mktemp -d)"; trap 'rm -rf "$scratch"' EXIT
  fail=0; judged=0
  while read -r gen dir stem col; do
    out="$scratch/$gen"; mkdir -p "$out"
    if ! GEN_MANIFEST_OUT_DIR="$out" bash "scripts/$gen.sh"; then
      echo "::error::scripts/$gen.sh failed"; fail=1; continue
    fi
    for kind in manifest:$col exclusions:1; do
      k="${kind%%:*}"; c="${kind##*:}"
      gen_f="$out/spec-$stem-$k.txt"; com_f="$dir/spec-$stem-$k.txt"
      grep -v '^#' "$gen_f" | sed '/^$/d' | LC_ALL=C sort > "$scratch/got"
      cut -f"$c" "$scratch/got" | LC_ALL=C sort -u > "$scratch/paths"
      grep -v '^#' "$com_f" | sed '/^$/d' \
        | awk -F'\t' -v c="$c" 'NR==FNR { want[$0] = 1; next } ($c in want)' "$scratch/paths" - \
        | LC_ALL=C sort > "$scratch/want"
      if ! diff -u "$scratch/want" "$scratch/got"; then
        echo "::error::$com_f: the regenerated rows of the sliced fixtures differ from the committed ones (diff above: '-' committed, '+' the CLI's output)"
        fail=1
      fi
      judged=$((judged + $(wc -l < "$scratch/got" | tr -d ' ')))
    done
  done <<'ROWS'
gen-ast-manifest crates/almide-syntax/tests/golden ast 2
gen-check-manifest crates/almide-spine/tests/golden check 3
gen-run-manifest crates/almide-spine/tests/golden run 3
ROWS
  [ "$judged" -gt 0 ] || { echo "::error::parity-goldens: the slice judged 0 rows — a vacuous run is not a pass"; exit 1; }
  [ "$fail" -eq 0 ] || exit 1
  git diff --quiet -- $GOLDENS || { echo "::error::a sliced run wrote a committed golden"; exit 1; }
  echo "parity-goldens OK (CI slice 1/$(ci_slice_k)): $judged regenerated row(s) equal the committed rows; the full run (develop, main, PRs into main) regenerates every row and checks no row is stale or missing"
  exit 0
fi

rc=0
logs="$(mktemp -d)"
pids=()
for gen in gen-ast-manifest gen-check-manifest gen-run-manifest; do
  bash "scripts/$gen.sh" > "$logs/$gen.log" 2>&1 &
  pids+=("$!")
done
i=0
for gen in gen-ast-manifest gen-check-manifest gen-run-manifest; do
  if ! wait "${pids[$i]}"; then
    cat "$logs/$gen.log"
    echo "::error::scripts/$gen.sh failed"
    rc=1
  else
    cat "$logs/$gen.log"
  fi
  i=$((i + 1))
done
rm -rf "$logs"

if ! git diff --exit-code -I '^# oracle: ' -- $GOLDENS; then
  echo "::error::parity goldens differ from what the CLI built from this tree produces (diff above; the regenerated files are left in place)."
  echo "  The greenfield legs are judged against these rows, so they must be the CLI's own output."
  echo "  If the CLI's behaviour changed on purpose: commit the regenerated rows in their own commit."
  echo "  If it did not: a golden was edited by hand, or recorded from a stale build — this regeneration is the fix."
  exit 1
fi
[ "$rc" -eq 0 ] || exit "$rc"

git checkout -q -- $GOLDENS
echo "parity-goldens OK: ast, check and run manifests equal the CLI's output at $(git rev-parse --short=9 HEAD)"
