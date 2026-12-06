. "$(dirname "${BASH_SOURCE[0]}")/ci-slice.sh"
determinism_select() {
  local dir="$1" out="$2"
  ls "$dir"/*.almd 2>/dev/null | LC_ALL=C sort | ci_slice_filter "determinism($dir)" > "$out"
}
