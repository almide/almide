#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

BIN="${ALMIDE_BIN:-target/release/almide}"
case "$BIN" in /*) ;; */*) BIN="$PWD/$BIN" ;; *) BIN="$(command -v "$BIN" || echo "$PWD/$BIN")" ;; esac
TARGET="${NATIVE_MUSL_TARGET:-x86_64-unknown-linux-musl}"

selftest=0
if [ "${1:-}" = "--selftest" ]; then selftest=1; shift; fi
FIXTURE="${1:?usage: check-native-musl.sh [--selftest] <fixture-dir>}"
FIXTURE="${FIXTURE%/}"
for f in almide.toml src/main.almd expected.txt; do
  [ -f "$FIXTURE/$f" ] || { echo "::error::native-musl: $FIXTURE/$f missing"; exit 2; }
done

if [ "$selftest" = 1 ]; then
  self="$PWD/scripts/check-native-musl.sh"
  fails=0
  expect() {
    local want="$1" label="$2" reason="$3"; shift 3
    local proj; proj="$(mktemp -d)"
    if env "$@" ALMIDE_RUN_PROJECT_DIR="$proj" bash "$self" "$FIXTURE" >"$proj.log" 2>&1; then got=pass; else got=fail; fi
    if [ "$got" = "$want" ] && grep -Eq -- "$reason" "$proj.log"; then
      echo "ok   $label: $got ($(grep -m1 -E '^(PASS|FAIL)' "$proj.log" || tail -1 "$proj.log")) [reason: $(grep -m1 -Eo -- "$reason" "$proj.log")]"
    else
      echo "::error::native-musl selftest: $label expected $want matching /$reason/, got $got"; sed 's/^/    /' "$proj.log" | tail -30
      fails=$((fails + 1))
    fi
    rm -rf "$proj" "$proj.log"
  }
  cc_var="CC_$(echo "$TARGET" | tr '-' '_')"
  gnu_target="${TARGET%-musl}-gnu"
  forged="$(mktemp -d)"; cp -R "$FIXTURE/." "$forged/"; echo "forged line" > "$forged/expected.txt"
  expect pass "genuine $TARGET build" '^PASS native-musl'
  expect fail "no C compiler for $TARGET ($cc_var=musl-gcc-absent)" 'musl-gcc-absent' "$cc_var=musl-gcc-absent"
  expect fail "glibc target $gnu_target (dynamic binary)" 'not a static binary: .*dynamically linked' "NATIVE_MUSL_TARGET=$gnu_target"
  FIXTURE_SAVE="$FIXTURE"; FIXTURE="$forged"
  expect fail "forged expected.txt" 'expected \[forged line\]'
  FIXTURE="$FIXTURE_SAVE"; rm -rf "$forged"
  [ "$fails" = 0 ] && { echo "PASS native-musl selftest: the gate refused 3/3 forged runs and accepted the genuine one"; exit 0; }
  echo "FAIL native-musl selftest: $fails case(s) gave the wrong verdict"; exit 1
fi

outdir="$(mktemp -d)"; out="$outdir/bin"
proj="${ALMIDE_RUN_PROJECT_DIR:-}"
if [ -n "$proj" ]; then trap 'rm -rf "$outdir"' EXIT
else proj="$(mktemp -d)"; trap 'rm -rf "$outdir" "$proj"' EXIT; fi
name="$(basename "$FIXTURE")"

start=$(date +%s)
if ! (cd "$FIXTURE" && ALMIDE_RUN_PROJECT_DIR="$proj" "$BIN" build src/main.almd --target "$TARGET" -o "$out"); then
  echo "FAIL native-musl $name: almide build --target $TARGET failed"
  echo "::error::native-musl: $FIXTURE did not build for $TARGET (a [native-deps] crate that compiles C needs the target's C compiler — musl-tools)"
  exit 1
fi
secs=$(( $(date +%s) - start ))

desc="$(file -b "$out")"
if ! printf '%s' "$desc" | grep -Eq 'statically linked|static-pie linked'; then
  echo "FAIL native-musl $name: not a static binary: $desc"
  echo "::error::native-musl: --target $TARGET produced a non-static binary: $desc"
  exit 1
fi

actual="$("$out" 2>&1)"; rc=$?
expected="$(cat "$FIXTURE/expected.txt")"
if [ "$rc" != 0 ] || [ "$actual" != "$expected" ]; then
  echo "FAIL native-musl $name: exit $rc, printed [$actual], expected [$expected]"
  echo "::error::native-musl: the static $TARGET binary of $FIXTURE printed [$actual] (exit $rc), expected [$expected]"
  exit 1
fi
echo "PASS native-musl $name: $TARGET static binary built in ${secs}s ($(wc -c <"$out" | tr -d ' ') bytes) and printed the expected line"
