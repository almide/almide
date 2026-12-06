# shellcheck shell=bash
wasm_skip_reason() {
  local line
  line=$(head -3 "$1" | grep -m1 -F '// wasm:skip') || return 1
  line=${line#*// wasm:skip}
  printf '%s\n' "$line" | sed -E 's/^[[:space:]]*(—|:|-)?[[:space:]]*//'
}
