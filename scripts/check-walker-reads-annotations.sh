#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

WALKER="${1:-crates/almide-codegen/src/walker}"
fail=0

hit() {
  local pattern="$1" why="$2"; shift 2
  local found
  found=$(grep -nE "$pattern" "$@" 2>/dev/null || true)
  if [ -n "$found" ]; then
    echo "::error::walker-reads-annotations: $why"
    echo "$found" | sed 's/^/    /'
    fail=1
  fi
}

all=("$WALKER"/*.rs)
[ -e "${all[0]}" ] || { echo "walker-reads-annotations FAIL — no Rust sources under $WALKER" >&2; exit 1; }

hit '\b(IrVisitor|IrMutVisitor)\b|free_vars::|free_vars\(' \
  "the walker runs an analysis walk of its own — publish the fact from a pass instead" "${all[@]}"
hit '\b(ref_params|ref_mut_params|param_vars)\b' \
  "a per-function ownership set recomputed in the walker — read the IR's param mode or an annotation" "${all[@]}"
hit 'starts_with\("(match |if )"\)|ends_with\("\.clone\(\)"\)|starts_with\(.\{.\)' \
  "an ownership decision taken by sniffing rendered text — spell it in the IR" "${all[@]}"

others=()
for f in "${all[@]}"; do
  case "$(basename "$f")" in
    mod.rs|statements.rs) ;;
    *) others+=("$f") ;;
  esac
done
if [ ${#others[@]} -gt 0 ]; then
  hit '\bParamBorrow\b|\.borrow\b[^_(]' \
    "a param's borrow mode read outside the signature and the &mut-store spellings" "${others[@]}"
fi

if [ "$fail" = 0 ]; then
  echo "walker-reads-annotations OK ($(ls "${all[@]}" | wc -l | tr -d ' ') files: no analysis walk, no fn-local ownership set, no rendered-text sniffing)"
fi
exit $fail
