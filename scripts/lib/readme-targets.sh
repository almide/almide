README_TARGETS=(docs/benchmarks/README.md)

README_NUMBER_PAGES=(
  README.md README.ja.md README.zh-CN.md
  docs/benchmarks/README.md docs/status.md docs/how-it-works.md docs/written-in-almide.md
)

README_MEASURED_PAGE="docs/benchmarks/README.md"

readme_fanout() {
  [ -n "${README_GEN_TARGET:-}" ] && return 0
  local self="$1"; shift
  local f
  for f in "${README_TARGETS[@]}"; do
    [ -f "$f" ] || { echo "::error::generated-block page $f is missing (scripts/lib/readme-targets.sh)"; exit 2; }
    README_GEN_TARGET="$f" bash "$self" "$@" || exit $?
  done
  exit 0
}

readme_root_prefix() {
  local d
  d="$(dirname "$1")"
  if [ "$d" = "." ]; then printf '.'; else printf '%s' "$d" | sed -E 's#[^/]+#..#g'; fi
}
