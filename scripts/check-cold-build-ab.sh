#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2
BIN="${ALMIDE_BIN:-target/release/almide}"
BASE="${COLD_BUILD_BASELINE_BIN:-}"
TARGETS="${COLD_BUILD_TARGETS:-examples/lisp.almd:1 scripts/lib/cold-build-matrix.almd:0}"
ROUNDS="${COLD_BUILD_ROUNDS:-3}"
BAND="${COLD_BUILD_BAND_PCT:-30}"
[ -x "$BIN" ] || { echo "::error::cold-build: ALMIDE_BIN not executable: $BIN"; exit 2; }
[ -n "$BASE" ] && [ -x "$BASE" ] || { echo "::error::cold-build: COLD_BUILD_BASELINE_BIN not executable: '${BASE}' (the latest release binary)"; exit 2; }
SCRATCH="$(mktemp -d)"
trap 'rm -rf "$SCRATCH"' EXIT

cold_build() {
  local bin="$1" target="$2" tmp
  tmp="$(mktemp -d "$SCRATCH/run.XXXXXX")"
  TMPDIR="$tmp" python3 - "$bin" "$target" "$tmp/out" "$tmp" <<'PY'
import glob, os, subprocess, sys, time
bin_, target, out, tmp = sys.argv[1:5]
t = time.perf_counter()
r = subprocess.run([bin_, "build", target, "-o", out], capture_output=True)
ms = (time.perf_counter() - t) * 1000
if r.returncode != 0:
    sys.stderr.write(r.stderr.decode(errors="replace")[-2000:])
    print("FAIL")
else:
    print(f"{ms:.0f} {len(glob.glob(os.path.join(tmp, 'almide-rtlib-*')) + glob.glob(os.path.join(tmp, 'almide-*', 'almide-rtlib-*')))}")
PY
  rm -rf "$tmp"
}

echo "cold-build: tree $("$BIN" --version) vs baseline $("$BASE" --version), $ROUNDS interleaved rounds, band ${BAND}%"

base_tag="v$("$BASE" --version | awk '{print $2}')"
baseline_target() {
  local target="$1" copy="$SCRATCH/baseline-src/$1"
  [ "$(cold_build "$BASE" "$target")" != "FAIL" ] && { echo "$target"; return; }
  git rev-parse -q --verify "refs/tags/$base_tag" >/dev/null \
    || git fetch -q --depth=1 origin "refs/tags/$base_tag:refs/tags/$base_tag" 2>/dev/null || true
  mkdir -p "$(dirname "$copy")"
  if git show "$base_tag:$target" > "$copy" 2>/dev/null; then
    echo "  $target: the baseline builds its own copy from $base_tag (this tree's copy uses spellings $base_tag does not know)" >&2
    echo "$copy"
  else
    echo "$target"
  fi
}

fail=0
for spec in $TARGETS; do
  target="${spec%:*}"; want_rlibs="${spec##*:}"
  [ -f "$target" ] || { echo "::error::cold-build: target not found: $target"; exit 2; }
  base_target=$(baseline_target "$target")
  t_min=""; b_min=""
  for round in $(seq "$ROUNDS"); do
    b=$(cold_build "$BASE" "$base_target"); t=$(cold_build "$BIN" "$target")
    echo "  $target round $round: baseline ${b% *} ms, tree ${t% *} ms"
    if [ "$b" = "FAIL" ]; then
      echo "::error::cold-build: the baseline cannot build $base_target — neither this tree's copy nor $base_tag's own copy builds on the latest release"
      exit 1
    fi
    if [ "$t" = "FAIL" ]; then echo "::error::cold-build: this tree cannot build $target"; exit 1; fi
    if [ "${t#* }" != "$want_rlibs" ]; then
      echo "::error::cold-build: one cold build of $target left ${t#* } runtime rlib dir(s), expected $want_rlibs"
      fail=1
    fi
    b_min=$(( ${b_min:-${b% *}} < ${b% *} ? ${b_min:-${b% *}} : ${b% *} ))
    t_min=$(( ${t_min:-${t% *}} < ${t% *} ? ${t_min:-${t% *}} : ${t% *} ))
  done
  verdict=$(python3 -c "r = $t_min / $b_min; print('HIGH' if r > 1 + $BAND / 100 else 'OK', f'{r:.2f}')")
  if [ "${verdict%% *}" = "HIGH" ]; then
    echo "::error::cold-build REGRESSION: $target ${t_min} ms against the latest release's ${b_min} ms (${verdict##* }x, band ${BAND}%) — time the runtime rlib build (rustc -Z time-passes on <temp>/almide-rtlib-*/almide_rt.rs), the cargo build and the slim main separately (#3829)"
    fail=1
  else
    echo "cold-build: $target ${t_min} ms vs ${b_min} ms (${verdict##* }x, band ${BAND}%) OK"
  fi
done
exit "$fail"
