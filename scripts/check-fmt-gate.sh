#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

BIN="${ALMIDE_BIN:-}"
if [ -z "$BIN" ]; then
  if [ -x "target/release/almide" ]; then BIN="target/release/almide"; else BIN="almide"; fi
fi

MANIFEST="crates/almide-wasm/tests/golden/gauntlet-manifest.txt"
rejects=$(grep $'^reject\t' "$MANIFEST" | awk -F'\t' '{print $3}')

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
list="$work/files"
find spec examples tools/almide-gates -name '*.almd' > "$work/all"
sort "$work/all" -o "$work/all"
: > "$list"
while IFS= read -r f; do
  skip=0
  for r in $rejects; do
    case "$f" in
      "spec/gauntlet/$r"|"spec/gauntlet/$r"/*) skip=1; break ;;
    esac
  done
  [ "$skip" = 0 ] && echo "$f" >> "$list"
done < "$work/all"

xargs "$BIN" fmt --check < "$list"

"$BIN" fmt --check --no-import-edit stdlib/
