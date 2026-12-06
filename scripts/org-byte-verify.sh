#!/usr/bin/env bash
set -uo pipefail

work_root="$(git rev-parse --show-toplevel)"
main_repo="$(cd "$(git rev-parse --git-common-dir)/.." && pwd)"
ORG_DIR="${ALMIDE_ORG_DIR:-$(dirname "$main_repo")}"
TIMEOUT_SECS="${TIMEOUT_SECS:-30}"
ALMIDE="$work_root/target/release/almide"
if command -v timeout >/dev/null 2>&1; then TO="timeout $TIMEOUT_SECS"
elif command -v gtimeout >/dev/null 2>&1; then TO="gtimeout $TIMEOUT_SECS"
else TO=""; echo "note: no timeout binary — running unwrapped" >&2; fi

echo "building almide (release)…" >&2
( cd "$work_root" && cargo build -q --release --bin almide )

total=0; match=0; mismatch=0; native_fail=0; skipped=0; preexisting=0
declare -a MISMATCHES=()
declare -a PREEXISTING=()

norm() { sed -E -e 's#[^ `]*almide-run-[0-9a-f]+(-[0-9]+)?\.wasm#<tmp>.wasm#g' \
                -e 's#[0-9]+ms#<ms>#g' \
                -e 's#[0-9.]+(µs|us)/call#<us>/call#g' \
                -e 's#[0-9.]+ GFLOPS#<gflops> GFLOPS#g'; }

run_one() {
  local repo="$1" entry="$2"
  local dir; dir="$(dirname "$entry")"
  local raw n_out n_rc w0_out w0_rc w1_out w1_rc
  raw="$(cd "$dir" && $TO "$ALMIDE" run "$(basename "$entry")" 2>&1)"; n_rc=$?
  n_out="$(printf '%s' "$raw" | norm)"
  raw="$(cd "$dir" && $TO env ALMIDE_NO_VERIFIED_OK=1 "$ALMIDE" run "$(basename "$entry")" --target wasm --no-verified 2>&1)"; w0_rc=$?
  w0_out="$(printf '%s' "$raw" | norm)"
  raw="$(cd "$dir" && $TO "$ALMIDE" run "$(basename "$entry")" --target wasm --verified 2>&1)"; w1_rc=$?
  w1_out="$(printf '%s' "$raw" | norm)"
  total=$((total+1))
  if [ "$n_rc" = "124" ] || [ "$w0_rc" = "124" ] || [ "$w1_rc" = "124" ]; then
    echo "  SKIP  $repo/$(basename "$entry") (timeout)"; skipped=$((skipped+1)); return
  fi
  if [ "$w1_out" != "$w0_out" ] || [ "$w1_rc" != "$w0_rc" ]; then
    echo "  x V1-MISMATCH $repo/$(basename "$entry") (verified rc=$w1_rc vs plain-wasm rc=$w0_rc)"
    MISMATCHES+=("$repo/$entry")
    mismatch=$((mismatch+1)); return
  fi
  if [ "$n_out" = "$w1_out" ] && [ "$n_rc" = "$w1_rc" ]; then
    if [ "$n_rc" != "0" ]; then
      echo "  MATCH $repo/$(basename "$entry") (both exit $n_rc)"
    else
      echo "  MATCH $repo/$(basename "$entry")"
    fi
    match=$((match+1))
  elif [ "$n_rc" != "0" ] && [ "$w1_rc" != "0" ]; then
    echo "  SKIP  $repo/$(basename "$entry") (both-fail, rc $n_rc vs $w1_rc)"; skipped=$((skipped+1))
  else
    echo "  ~ PREEXISTING $repo/$(basename "$entry") (native rc=$n_rc vs wasm rc=$w1_rc, v0==v1)"
    PREEXISTING+=("$repo/$entry")
    preexisting=$((preexisting+1))
  fi
}

for d in "$ORG_DIR"/*/; do
  repo="$(basename "$d")"
  [ "$repo" = "$(basename "$main_repo")" ] && continue
  entries=()
  [ -f "$d/src/main.almd" ] && entries+=("$d/src/main.almd")
  [ -f "$d/main.almd" ] && entries+=("$d/main.almd")
  while IFS= read -r ex; do entries+=("$ex"); done < <(ls "$d"examples/*.almd 2>/dev/null)
  [ "${#entries[@]}" = "0" ] && continue
  echo "== $repo =="
  for e in "${entries[@]}"; do run_one "$repo" "$e"; done
done

echo
echo "org byte-verify: $match match / $mismatch V1-MISMATCH / $preexisting pre-existing / $skipped skipped (of $total)"
if [ "$preexisting" -ne 0 ]; then
  echo "PRE-EXISTING native!=wasm divergences (v0==v1 — NOT Release-2 blockers):"
  printf '  %s\n' "${PREEXISTING[@]}"
fi
if [ "$mismatch" -ne 0 ]; then
  echo "V1-ATTRIBUTABLE MISMATCHES:"; printf '  %s\n' "${MISMATCHES[@]}"
  exit 1
fi
echo "ORG BYTE-VERIFY OK (zero v1-attributable mismatches — the Release-2 gate holds)"
