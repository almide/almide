#!/usr/bin/env bash

set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

start=$SECONDS
PLAN_ONLY=0
if [ "${1:-}" = "--plan" ]; then PLAN_ONLY=1; fi

if ! git diff --quiet; then
  echo "FAIL: working tree must be clean before the mutation gate" >&2
  exit 2
fi

SCOPE="${ALMIDE_MUTATION_SCOPE:-full}"
CHANGED=""
RANGE=""
INFRA='^(crates/almide-wasm/tests/(backend_parity|fuzz_differential|alias_semantics|tail_calls|literal_globals)\.rs$|crates/almide-wasm/tests/(harness|gen)/|crates/almide-wasm/Cargo\.toml$|scripts/check-mutation-gate\.sh$)'
if [ "$SCOPE" = "incremental" ]; then
  if [ -n "${ALMIDE_MUTATION_BASE:-}" ]; then
    RANGE="${ALMIDE_MUTATION_BASE}...HEAD"
    CHANGED=$(git diff --name-only "$RANGE" | sort -u)
  else
    RANGE="@{upstream}...HEAD"
    CHANGED=$( (git diff --name-only "$RANGE" 2>/dev/null; git diff --name-only --cached) | sort -u)
  fi
  echo "incremental scope; changed files:"
  echo "$CHANGED" | sed 's/^/  /'
  if echo "$CHANGED" | grep -qE "$INFRA"; then
    echo "shared killer infrastructure changed — every mutant is in scope:"
    echo "$CHANGED" | grep -E "$INFRA" | sed 's/^/  /'
    SCOPE=full
  fi
fi

SHARDS="${ALMIDE_MUTATION_SHARDS:-1}"
SHARD="${ALMIDE_MUTATION_SHARD:-0}"

BUDGET="${ALMIDE_MUTATION_BUDGET_SECS:-0}"

SUITES_ALL="lib backend_parity fuzz_differential alias_semantics tail_calls literal_globals"
recorded=""
if [ -f proofs/mutation-score.toml ]; then
  recorded=$(sed -n 's/^killers *= *"\(.*\)"$/\1/p' proofs/mutation-score.toml \
    | tr ',' '\n' | awk 'NF >= 2 { print $2, $1 }' | sort -rn -k1,1 | awk '{ print $2 }')
fi
SUITES=""
for s in $recorded $SUITES_ALL; do
  case " $SUITES_ALL " in *" $s "*) ;; *) continue ;; esac
  case " $SUITES " in *" $s "*) continue ;; esac
  SUITES="${SUITES:+$SUITES }$s"
done
echo "net suite order (recorded killer first): $SUITES"

fail=0

net_catches() {
  local s
  for s in $SUITES; do
    local args
    if [ "$s" = "lib" ]; then args=(--lib); else args=(--test "$s"); fi
    if ! env -u ALMIDE_CI_SLICE cargo test --release -p almide-wasm --locked "${args[@]}" >/dev/null 2>&1; then
      echo "$s"
      return 0
    fi
  done
  return 1
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
: > "$tmp/pr_ranges"
if [ -n "$RANGE" ]; then
  printf '*.rs diff=rust\n' > "$tmp/attrs"
  git -c core.attributesFile="$tmp/attrs" diff -W --no-color --no-ext-diff "$RANGE" -- '*.rs' 2>/dev/null \
    | awk '
        /^\+\+\+ /     { f = ($2 == "/dev/null") ? "" : substr($2, 3); next }
        /^@@ / && f != "" {
          s = substr($3, 2); n = split(s, p, ",")
          c = p[1] + 0; d = (n > 1) ? p[2] + 0 : 1
          e = (d == 0) ? c : c + d - 1
          print f, c, e
        }' > "$tmp/pr_ranges" || true
fi

mutant_overlaps() {
  local patch=$1
  if [ ! -s "$tmp/pr_ranges" ]; then return 1; fi
  if ! git apply "$patch" 2>/dev/null; then return 0; fi
  git diff -U0 --no-color --no-ext-diff \
    | awk '
        /^--- a\// { f = substr($0, 7); next }
        /^@@ / {
          s = substr($2, 2); n = split(s, p, ",")
          a = p[1] + 0; b = (n > 1) ? p[2] + 0 : 1
          e = (b == 0) ? a : a + b - 1
          print f, a, e
        }' > "$tmp/mut_ranges"
  git apply -R "$patch"
  awk 'NR == FNR { f[NR] = $1; lo[NR] = $2; hi[NR] = $3; n = NR; next }
       { for (i = 1; i <= n; i++) if (f[i] == $1 && lo[i] <= $3 && $2 <= hi[i]) hit = 1 }
       END { exit hit ? 0 : 1 }' "$tmp/pr_ranges" "$tmp/mut_ranges"
}

tier1=""
tier2=""
idx=-1
for patch in ci/mutations/*.patch; do
  name=$(basename "$patch")
  idx=$((idx + 1))
  if [ $((idx % SHARDS)) -ne "$SHARD" ]; then
    continue
  fi
  patch_changed=0
  if echo "$CHANGED" | grep -qx "ci/mutations/$name"; then patch_changed=1; fi
  if [ "$SCOPE" = "incremental" ]; then
    patch_files=$(grep '^+++ b/' "$patch" | sed 's|+++ b/||' | sort -u)
    in_scope=0
    if [ "$patch_changed" = 1 ]; then in_scope=1; fi
    for f in $patch_files; do
      if echo "$CHANGED" | grep -qx "$f"; then in_scope=1; fi
    done
    if [ "$in_scope" = 0 ]; then
      echo "skip: $name (out of scope; CI full sweep covers it)"
      continue
    fi
  fi
  if [ -z "$RANGE" ]; then
    tier2="$tier2 $patch"
  elif [ "$patch_changed" = 1 ] || mutant_overlaps "$patch"; then
    tier1="$tier1 $patch"
  else
    tier2="$tier2 $patch"
  fi
done
if ! git diff --quiet; then
  echo "FAIL: tree dirty after scope selection — a revert failed" >&2
  exit 2
fi

. scripts/lib/ci-slice.sh
if ci_slice_active && [ -n "$tier2" ]; then
  t2_all=0; for _ in $tier2; do t2_all=$((t2_all + 1)); done
  tier2=$(for p in $tier2; do echo "$p"; done | ci_slice_filter mutation-gate-tier2 | tr '\n' ' ')
  t2_kept=0; for _ in $tier2; do t2_kept=$((t2_kept + 1)); done
  echo "CI slice 1/$(ci_slice_k): tier 2 keeps $t2_kept of $t2_all mutant(s); every tier-1 mutant runs; the rest are judged by a PR into main and mutation-sweep on develop"
fi
ORDER="$tier1 $tier2"
M=0; for _ in $ORDER; do M=$((M + 1)); done
T1=0; for _ in $tier1; do T1=$((T1 + 1)); done
echo "in scope: $M mutant(s) — $T1 in a function the diff changed (run first), $((M - T1)) elsewhere in the scope"
for p in $tier1; do echo "  tier 1: $(basename "$p")"; done
for p in $tier2; do echo "  tier 2: $(basename "$p")"; done
if [ "$PLAN_ONLY" = 1 ]; then
  echo "mutation-gate: plan only (scope=$SCOPE, budget=${BUDGET}s), nothing built"
  exit 0
fi

if [ "$M" -gt 0 ]; then
  build_args=(--lib)
  for s in $SUITES; do [ "$s" = "lib" ] || build_args+=(--test "$s"); done
  if ! env -u ALMIDE_CI_SLICE cargo test --release -p almide-wasm --locked "${build_args[@]}" --no-run >/dev/null 2>&1; then
    echo "FAIL: the unmutated net does not build — no mutant verdict is meaningful" >&2
    exit 2
  fi
  echo "unmutated net built in $((SECONDS - start)) s"
fi

ran=0
caught=0
slowest=90
deferred=""
for patch in $ORDER; do
  name=$(basename "$patch")
  if [ "$BUDGET" -gt 0 ] && [ $((SECONDS - start + slowest)) -gt "$BUDGET" ]; then
    deferred="$deferred $name"
    continue
  fi
  t0=$SECONDS
  if ! git apply "$patch" 2>/dev/null; then
    echo "FAIL: $name no longer applies — refresh the mutant, do not retire it"
    fail=1
    ran=$((ran + 1))
    continue
  fi
  if killer=$(net_catches); then
    echo "ok:   $name caught (by $killer) [$((SECONDS - t0)) s]"
    caught=$((caught + 1))
  else
    echo "FAIL: $name SURVIVED — the net did not catch this mutant"
    fail=1
  fi
  git apply -R "$patch"
  ran=$((ran + 1))
  took=$((SECONDS - t0))
  if [ "$took" -gt "$slowest" ] || [ "$ran" = 1 ]; then slowest=$took; fi
done

if ! git diff --quiet; then
  echo "FAIL: tree dirty after gate — a revert failed" >&2
  exit 2
fi
if [ -n "$deferred" ]; then
  for d in $deferred; do echo "deferred: $d (not run — budget; judged by mutation-sweep on develop)"; done
  verdict="PARTIAL: ran $ran of $M in-scope mutants ($caught caught) in $((SECONDS - start)) s against a ${BUDGET} s budget; the rest are judged by mutation-sweep on develop"
  if [ "${GITHUB_ACTIONS:-}" = "true" ]; then echo "::warning title=Mutation gate PARTIAL::$verdict"; fi
else
  verdict="ran all $M in-scope mutants ($caught caught) in $((SECONDS - start)) s"
fi
echo "mutation-gate: $verdict"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    echo "### Commissioned mutation gate — scope=$SCOPE shard $SHARD/$SHARDS"
    echo
    echo "$verdict."
    [ -z "$deferred" ] || echo "Deferred to mutation-sweep on develop:$(for d in $deferred; do printf ' `%s`' "$d"; done)"
  } >> "$GITHUB_STEP_SUMMARY"
fi
echo "mutation-gate: shard $SHARD/$SHARDS scope=$SCOPE done, exit $fail"
exit $fail
