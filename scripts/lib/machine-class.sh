#!/usr/bin/env bash
set -uo pipefail

squash() { tr -s '[:space:]' ' ' | sed -E 's/^ //; s/ $//'; }

cpu_model() {
  case "$(uname -s)" in
    Darwin) sysctl -n machdep.cpu.brand_string 2>/dev/null ;;
    Linux)
      local m
      m=$(grep -m1 -E '^model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2-)
      [ -n "$m" ] || m=$(LC_ALL=C lscpu 2>/dev/null | grep -m1 -E '^Model name' | cut -d: -f2-)
      printf '%s' "$m"
      ;;
  esac | squash
}

host_label() {
  local p=/sys/class/dmi/id/product_name t
  [ -r "$p" ] && grep -q 'Google Compute Engine' "$p" || return 0
  t=$(curl -fsS -m 2 -H 'Metadata-Flavor: Google' \
    http://metadata.google.internal/computeMetadata/v1/instance/machine-type 2>/dev/null) || return 0
  [ -n "$t" ] && printf 'GCE %s' "${t##*/}"
}

here_key() { printf '%s %s, %s' "$(uname -m)" "$(uname -s)" "$(cpu_model)" | squash; }

key_of() {
  printf '%s' "$1" | squash | sed -E 's/ \[[^]]*\]$//'
}

same() { [ -n "$2" ] && [ "$(key_of "$1")" = "$(key_of "$2")" ]; }

self_test() {
  local fail=0
  t() {
    if same "$2" "$3"; then got=same; else got=differ; fi
    [ "$got" = "$1" ] || { echo "::error::machine-class self-test: '$2' vs '$3' -> $got, expected $1"; fail=1; }
  }
  t same   'x86_64 Linux, Intel Xeon 8581C [GCE c4-standard-8]' 'x86_64 Linux, Intel Xeon 8581C'
  t same   'x86_64 Linux,  Intel  Xeon 8581C' 'x86_64 Linux, Intel Xeon 8581C [GCE c4-standard-4]'
  t differ 'x86_64 Linux, Intel Xeon 8581C' 'x86_64 Linux, AMD EPYC 7763 64-Core Processor'
  t differ 'x86_64 Linux, Intel Xeon 8581C' 'arm64 Linux, Intel Xeon 8581C'
  t differ 'arm64 Darwin, Apple M4 Pro' 'arm64 Linux, Apple M4 Pro'
  t differ 'arm64 Darwin' 'arm64 Darwin, Apple M4 Pro'
  t differ 'arm64 Darwin (local stamp; ratios are the gated quantity)' 'arm64 Darwin, Apple M4 Pro'
  t differ '' ''
  [ -n "$(cpu_model)" ] || { echo "::error::machine-class self-test: no CPU model read on this machine"; fail=1; }
  [ "$fail" = 0 ] && echo "machine-class: self-test OK (here: $(here_key))"
  return "$fail"
}

case "${1:-}" in
  '')          label=$(host_label); printf '%s%s\n' "$(here_key)" "${label:+ [$label]}" ;;
  --key)       here_key; echo ;;
  --same)      same "${2:-}" "$(here_key)" ;;
  --self-test) self_test ;;
  *) echo "usage: machine-class.sh [--key | --same RECORDED | --self-test]" >&2; exit 2 ;;
esac
