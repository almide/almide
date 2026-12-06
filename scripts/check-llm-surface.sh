#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${ALMIDE_BIN:-}"
if [ -z "$BIN" ]; then
  if [ -x "$ROOT/target/release/almide" ]; then BIN="$ROOT/target/release/almide"; else BIN="almide"; fi
fi

FILES=("$ROOT/llms.txt" "$ROOT/docs/CHEATSHEET.md")

ALLOW=""

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

fail=0
total=0
for f in "${FILES[@]}"; do
  base=$(basename "$f")
  awk -v out="$TMP/$base" '
    /^```almide check[ \t]*$/ { on=1; n++; next }
    /^```/              { on=0; next }
    on                  { print > (out "." n ".almd") }
  ' "$f"
  labeled=$(grep -cE '^```almide check[ \t]*$' "$f" || true)
  plain=$(grep -cE '^```almide[ \t]*$' "$f" || true)
  all=$((labeled + plain))
  pct=0; [ "$all" -gt 0 ] && pct=$((labeled * 100 / all))
  echo "llm-surface: $base checked $labeled/$all fence(s) (${pct}%), $plain plain"
  for snip in "$TMP/$base".*.almd; do
    [ -e "$snip" ] || continue
    total=$((total + 1))
    idx="${snip##*.almd}"; idx="${snip%.almd}"; idx="${idx##*.}"
    key="$base:$idx"
    if ! "$BIN" check "$snip" > "$TMP/out.txt" 2>&1; then
      if printf '%s\n' "$ALLOW" | grep -q "^$key "; then
        echo "allowlisted (day-one): $key"
        continue
      fi
      echo "::error::llm-surface: $key — a \`\`\`almide fence no longer compiles:"
      sed 's/^/    /' "$TMP/out.txt" | head -8
      echo "    (fence source: $snip)"
      fail=1
    fi
  done
done

echo "llm-surface: $total labeled fence(s) checked across ${#FILES[@]} file(s)"
[ "$total" -gt 0 ] || { echo "::error::llm-surface: zero labeled fences found — the extractor or the labels moved (#976 class)"; exit 1; }
exit $fail
