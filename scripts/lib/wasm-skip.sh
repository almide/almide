# shellcheck shell=bash
wasm_skip_reason() {
  local line
  line=$(head -3 "$1" | grep -m1 -F '// wasm:skip') || return 1
  line=${line#*// wasm:skip}
  printf '%s\n' "$line" | sed -E 's/^[[:space:]]*(—|:|-)?[[:space:]]*//'
}

# Whether a one-file `almide test FILE --target wasm` ran nothing only because
# the compiler found the file calls a fn declared off wasm (`@targets`, E081).
# Both halves are required: exit 5 (nothing ran) and the compiler's own SKIP
# line for this very file. What may be declared off wasm is held by
# proofs/target-availability.toml, so this reads a verdict and grants nothing.
#   wasm_targets_skip FILE EXIT_CODE OUTPUT
wasm_targets_skip() {
  [ "$2" -eq 5 ] || return 1
  printf '%s\n' "$3" | grep -qxF "SKIP $1 (what it calls is declared off wasm: \`@targets\`, E081)"
}
