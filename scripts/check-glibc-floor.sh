#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

if [ "${1:-}" = "--selftest" ]; then
  here="$(cd "$(dirname "$0")" && pwd)"
  floor_of() { printf '%s\n' "$1" | "$here/check-glibc-floor.sh" --from-stdin "$2"; }
  floor_of $'GLIBC_2.2.5\nGLIBC_2.17\nGLIBC_2.28' 2.28 >/dev/null || { echo "selftest: 2.28 under a 2.28 floor was refused" >&2; exit 1; }
  if floor_of $'GLIBC_2.17\nGLIBC_2.39' 2.28 >/dev/null 2>&1; then echo "selftest: 2.39 under a 2.28 floor passed" >&2; exit 1; fi
  if floor_of $'GLIBC_2.3\nGLIBC_2.29' 2.28 >/dev/null 2>&1; then echo "selftest: 2.29 under a 2.28 floor passed" >&2; exit 1; fi
  floor_of '' 2.28 >/dev/null || { echo "selftest: a binary with no glibc symbol was refused" >&2; exit 1; }
  echo "selftest: ok"
  exit 0
fi

if [ "${1:-}" = "--from-stdin" ]; then
  floor="${2:?floor}"
  versions="$(cat)"
  label="stdin"
else
  bin="${1:?usage: check-glibc-floor.sh BINARY [FLOOR] | --selftest}"
  floor="${2:-2.28}"
  [ -f "$bin" ] || { echo "error: $bin does not exist" >&2; exit 1; }
  versions="$(readelf --version-info --wide "$bin" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' || true)"
  label="$bin"
fi

newest="$(printf '%s\n' "$versions" | sed -n 's/^GLIBC_//p' | sort -t. -k1,1n -k2,2n -k3,3n -u | tail -1)"

if [ -z "$newest" ]; then
  echo "$label refers to no glibc version: nothing to check"
  exit 0
fi

newer="$(printf '%s\n%s\n' "$floor" "$newest" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)"
if [ "$newer" != "$floor" ]; then
  echo "error: $label needs glibc $newest, newer than the floor $floor" >&2
  echo "  every distribution older than glibc $newest refuses to start it (#5411)" >&2
  echo "  hint: build it with cargo-zigbuild for the target suffixed .$floor" >&2
  exit 1
fi
echo "$label needs glibc $newest, within the floor $floor"
