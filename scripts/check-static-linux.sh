#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

verdict() {
  local label="$1" headers="$2"
  local needed interp
  needed="$(printf '%s\n' "$headers" | grep -oE '\(NEEDED\).*\[[^]]+\]' | grep -oE '\[[^]]+\]' | tr -d '[]' | paste -sd' ' - || true)"
  interp="$(printf '%s\n' "$headers" | grep -cE '^\s*INTERP\b' || true)"
  if [ -n "$needed" ] || [ "$interp" != "0" ]; then
    echo "error: $label is not a static binary" >&2
    [ -n "$needed" ] && echo "  it loads shared libraries: $needed" >&2
    [ "$interp" != "0" ] && echo "  it names a program interpreter (a dynamic loader)" >&2
    echo "  every Linux without those libraries refuses to start it (#5411)" >&2
    echo "  hint: build it for the -linux-musl target, which links statically" >&2
    return 1
  fi
  echo "$label is static: no shared library, no program interpreter"
}

if [ "${1:-}" = "--selftest" ]; then
  static=$'Program Headers:\n  LOAD 0x0 0x0\n  GNU_STACK 0x0 0x0\nThere is no dynamic section in this file.'
  static_pie=$'Program Headers:\n  LOAD 0x0 0x0\n  DYNAMIC 0x0 0x0\nDynamic section at offset 0x10 contains 2 entries:\n 0x000000000000001e (FLAGS) BIND_NOW\n 0x000000006ffffffb (FLAGS_1) Flags: NOW PIE'
  glibc=$'Program Headers:\n  INTERP 0x318 0x318\n  LOAD 0x0 0x0\nDynamic section at offset 0x10 contains 3 entries:\n 0x0000000000000001 (NEEDED) Shared library: [libc.so.6]\n 0x0000000000000001 (NEEDED) Shared library: [libgcc_s.so.1]'
  needed_only=$'Program Headers:\n  LOAD 0x0 0x0\n 0x0000000000000001 (NEEDED) Shared library: [libz.so.1]'
  interp_only=$'Program Headers:\n  INTERP 0x318 0x318\n  LOAD 0x0 0x0'
  verdict static "$static" >/dev/null || { echo "selftest: a static binary was refused" >&2; exit 1; }
  verdict static-pie "$static_pie" >/dev/null || { echo "selftest: a static-pie binary was refused" >&2; exit 1; }
  if verdict glibc "$glibc" >/dev/null 2>&1; then echo "selftest: a glibc binary passed" >&2; exit 1; fi
  if verdict needed "$needed_only" >/dev/null 2>&1; then echo "selftest: a binary loading libz passed" >&2; exit 1; fi
  if verdict interp "$interp_only" >/dev/null 2>&1; then echo "selftest: a binary naming a loader passed" >&2; exit 1; fi
  echo "selftest: ok"
  exit 0
fi

bin="${1:?usage: check-static-linux.sh BINARY | --selftest}"
[ -f "$bin" ] || { echo "error: $bin does not exist" >&2; exit 1; }
readelf --file-header "$bin" >/dev/null 2>&1 || { echo "error: $bin is not an ELF file" >&2; exit 1; }
verdict "$bin" "$(readelf --program-headers --dynamic --wide "$bin")"
