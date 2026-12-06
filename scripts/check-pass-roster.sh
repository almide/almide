#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DOC="$ROOT/docs/ARCHITECTURE.md"
CODEGEN="$ROOT/crates/almide-codegen/src"
OPTIMIZE="$ROOT/crates/almide-optimize/src"
HEADING="## Optimization pass roster per target"

[ -f "$DOC" ] || { echo "PASS ROSTER FAIL — $DOC missing" >&2; exit 1; }
[ -d "$CODEGEN" ] || { echo "PASS ROSTER FAIL — $CODEGEN missing" >&2; exit 1; }
[ -d "$OPTIMIZE" ] || { echo "PASS ROSTER FAIL — $OPTIMIZE missing" >&2; exit 1; }

section="$(awk -v h="$HEADING" '
  $0 == h { on = 1; next }
  on && /^## / { exit }
  on { print }
' "$DOC")"
if [ -z "$section" ]; then
  echo "PASS ROSTER FAIL — section \"$HEADING\" not found in docs/ARCHITECTURE.md" >&2
  exit 1
fi

fail=0
checked=0
has() { grep -qF -- "$1" <<<"$section"; }
require() {
  checked=$((checked + 1))
  if ! has "$2"; then
    echo "  $1 $2 is missing from the roster section" >&2
    fail=1
  fi
}

files=0
while IFS= read -r f; do
  files=$((files + 1))
  require "codegen pass file" "$(basename "$f")"
done < <(find "$CODEGEN" -maxdepth 1 -name 'pass_*.rs' | sort)
if [ "$files" -eq 0 ]; then
  echo "PASS ROSTER FAIL — no pass_*.rs files found under crates/almide-codegen/src (moved?)" >&2
  exit 1
fi

names=0
while IFS= read -r n; do
  names=$((names + 1))
  require "codegen NanoPass name" "\`$n\`"
done < <(grep -rhoE 'fn name\(&self\) -> &str \{ *"[^"]+"' "$CODEGEN" | sed -E 's/.*"([^"]+)"/\1/' | sort -u)
if [ "$names" -eq 0 ]; then
  echo "PASS ROSTER FAIL — no NanoPass::name() strings found under crates/almide-codegen/src (signature changed?)" >&2
  exit 1
fi

mods=0
while IFS= read -r f; do
  mods=$((mods + 1))
  require "optimize pass module" "$(basename "$f")"
done < <(find "$OPTIMIZE/optimize" -maxdepth 1 -name '*.rs' ! -name 'mod.rs' | sort)
for extra in "$OPTIMIZE/mono" "$OPTIMIZE/mutual_tco.rs"; do
  if [ -e "$extra" ]; then
    mods=$((mods + 1))
    require "optimize pass module" "$(basename "$extra")"
  fi
done
if [ "$mods" -eq 0 ]; then
  echo "PASS ROSTER FAIL — no pass modules found under crates/almide-optimize/src (moved?)" >&2
  exit 1
fi

axis=0
while IFS= read -r a; do
  axis=$((axis + 1))
  require "ALMIDE_ONLY_PASS axis name" "\`$a\`"
done < <(grep -hoE 'matches!\(name, *"[^)]*\)' "$OPTIMIZE/optimize/mod.rs" | grep -oE '"[a-z_]+"' | tr -d '"' | sort -u)
if [ "$axis" -eq 0 ]; then
  echo "PASS ROSTER FAIL — no ALMIDE_ONLY_PASS axis names parsed from optimize/mod.rs (the matches! line moved?)" >&2
  exit 1
fi

if [ "$fail" -ne 0 ]; then
  echo "PASS ROSTER FAIL — a pass exists in the code that docs/ARCHITECTURE.md's roster does not name (#929). Add its row to the section \"$HEADING\"." >&2
  exit 1
fi
echo "pass-roster OK: $checked name(s) all rowed ($files codegen pass files, $names NanoPass names, $mods optimize modules, $axis axis names)"
