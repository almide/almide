#!/usr/bin/env bash
set -uo pipefail

repo=${1:?usage: downstream-canary.sh <owner/repo> <out-dir>}
out=${2:?usage: downstream-canary.sh <owner/repo> <out-dir>}
: "${BASELINE_BIN:?}" "${CANDIDATE_BIN:?}" "${CANARY_COMMANDS:?}"
timeout_s=${CANARY_TIMEOUT:-900}
ref=${CANARY_REF:-}

mkdir -p "$out"
out=$(cd "$out" && pwd)
result="$out/result.tsv"
work=$(mktemp -d -t canary-XXXXXX)
: > "$result"

emit() { printf '%s\n' "$(IFS=$'\t'; echo "$*")" >> "$result"; }

fetched=""
for i in 1 2 3; do
  rm -rf "$work/src"
  # supply: head-tracked — the project is the subject under test at its default-branch HEAD (#2839); dispatch-only, read-only token, no secrets in the leg
  if git clone -q --filter=blob:none "https://github.com/$repo" "$work/src" 2>"$out/clone.log"; then
    if [ -z "$ref" ] || git -C "$work/src" checkout -q "$ref" 2>>"$out/clone.log"; then
      fetched=yes; break
    fi
  fi
  sleep $((i * 10))
done
if [ -z "$fetched" ]; then
  emit project "$repo" "-" "infra" "clone failed: $(tail -1 "$out/clone.log")"
  exit 0
fi
sha=$(git -C "$work/src" rev-parse HEAD)
emit project "$repo" "$sha" "fetched" ""
[ -n "${CANARY_BASELINE_TAG:-}" ] && emit meta baseline "$CANARY_BASELINE_TAG" "-" ""

cp -a "$work/src" "$work/baseline"
cp -a "$work/src" "$work/candidate"
mkdir -p "$work/tmp-baseline" "$work/tmp-candidate"

if (cd "$work/src" && python3 -c 'import sys,tomllib; sys.exit(0 if tomllib.load(open("almide.toml","rb")).get("dependencies") else 1)'); then
  probe=__downstream_canary_probe__
  if "$BASELINE_BIN" deps --help 2>/dev/null | grep -q -- '--path'; then
    probe_cmd=(deps --path)
  else
    probe_cmd=(dep-path)
  fi
  deps_ok=""
  for i in 1 2 3; do
    (cd "$work/baseline" && TMPDIR="$work/tmp-baseline" "$BASELINE_BIN" "${probe_cmd[@]}" "$probe") >"$out/deps.log" 2>&1
    if grep -q "Dependency '$probe' not found" "$out/deps.log"; then
      deps_ok=yes; break
    fi
    sleep $((i * 10))
  done
  if [ -z "$deps_ok" ]; then
    emit deps "-" "-" "infra" "dependency fetch failed: $(grep -v '^[[:space:]]*$' "$out/deps.log" | tail -1 | cut -c1-200)"
    exit 0
  fi
fi

run_side() {
  local side=$1 bin=$2 log=$3; shift 3
  (cd "$work/$side" && TMPDIR="$work/tmp-$side" timeout -k 30 "$timeout_s" "$bin" "$@") >"$log" 2>&1
  echo $?
}

test_counts() {
  local s
  s=$(grep -E 'via WASM.*via native fallback.*failed' "$1" | tail -1)
  [ -z "$s" ] && { echo "- -"; return; }
  echo "$(sed -E 's/.*\(of ([0-9]+) files?\).*/\1/' <<<"$s") $(sed -E 's/.*, ([0-9]+) via native fallback.*/\1/' <<<"$s")"
}

is_fetch_failure() { grep -qE 'Failed to (fetch|checkout) |Failed to move fetched dependency' "$1"; }

n=0
while IFS= read -r cmd; do
  [ -z "$cmd" ] && continue
  n=$((n + 1))
  read -r -a args <<<"$cmd"
  blog="$out/cmd$n.baseline.log"; clog="$out/cmd$n.candidate.log"
  b=$(run_side baseline "$BASELINE_BIN" "$blog" "${args[@]}")
  c=$(run_side candidate "$CANDIDATE_BIN" "$clog" "${args[@]}")
  detail="exit $b/$c"
  if is_fetch_failure "$blog" || is_fetch_failure "$clog"; then
    cls=infra; detail="$detail; dependency fetch failed mid-run"
  elif [ "$b" = 0 ] && [ "$c" = 0 ]; then
    cls=ok/ok
    if [ "${args[0]}" = test ]; then
      read -r bt bf <<<"$(test_counts "$blog")"
      read -r ct cf <<<"$(test_counts "$clog")"
      detail="$detail; test files $bt/$ct, native fallback $bf/$cf"
      if [ "$bt" != - ] && { [ "$ct" = - ] || [ "$ct" -lt "$bt" ]; }; then
        cls=ok/FAIL; detail="$detail; the candidate ran fewer test files (a shrunken run is not a green run)"
      elif [ "$bf" != - ] && [ "$cf" != - ] && [ "$cf" -gt "$bf" ]; then
        cls=ok/FAIL; detail="$detail; more files fell back to native (the wasm leg retreated)"
      fi
    fi
  elif [ "$b" != 0 ] && [ "$c" != 0 ]; then
    cls=fail/fail
  elif [ "$b" != 0 ]; then
    cls=FAIL/ok
    [ "$b" = 124 ] && detail="$detail; baseline timed out after ${timeout_s}s"
  else
    c2=$(run_side candidate "$CANDIDATE_BIN" "$clog.rerun" "${args[@]}")
    if [ "$c2" = 0 ]; then
      cls=ok/flaky; detail="$detail; candidate passed on re-run"
    else
      cls=ok/FAIL; detail="exit $b/$c (re-run $c2)"
      [ "$c" = 124 ] && detail="$detail; candidate timed out after ${timeout_s}s (hang?)"
    fi
  fi
  emit cmd "$cmd" "$n" "$cls" "$detail"
  echo "[$repo] almide $cmd: $cls ($detail)"
done <<<"$CANARY_COMMANDS"

rm -rf "$work"
exit 0
