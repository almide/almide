#!/usr/bin/env bash
set -euo pipefail

is_docs() {
  case "$1" in
    docs/diagnostics/*)                 return 1 ;;
    docs/project/CLAUDE_TEMPLATE.md)    return 1 ;;
    docs/GRAMMAR.md|docs/specs/cli.md)  return 1 ;;
    docs/stdlib/*)                      return 1 ;;
    *.md)                               return 0 ;;
    docs/assets/*|docs/figures/*)       return 0 ;;
    LICENSE|LICENSE-*|LICENSE.*|CITATION*) return 0 ;;
    .github/ISSUE_TEMPLATE/*|.github/PULL_REQUEST_TEMPLATE*) return 0 ;;
    *)                                  return 1 ;;
  esac
}

if [ "${1:-}" = "--stdin" ]; then
  files="$(cat)"
elif [ $# -eq 2 ]; then
  git rev-parse --verify -q "$1^{commit}" >/dev/null || { echo "::error::check-docs-only: unknown base '$1'"; exit 2; }
  git rev-parse --verify -q "$2^{commit}" >/dev/null || { echo "::error::check-docs-only: unknown head '$2'"; exit 2; }
  files="$(git diff --name-only "$1" "$2")"
else
  echo "usage: $0 <base> <head> | --stdin" >&2
  exit 2
fi

verdict=true
reason="every changed path is documentation"
n="$(printf '%s\n' "$files" | grep -c . || true)"
code_hit=""
while IFS= read -r f; do
  [ -n "$f" ] || continue
  if ! is_docs "$f"; then verdict=false; code_hit="$f"; break; fi
done <<< "$files"

if [ "$n" -eq 0 ]; then
  verdict=false
  reason="empty change set — nothing to classify, full run"
elif [ "$verdict" = false ]; then
  reason="code path: $code_hit"
fi

echo "docs_only=$verdict"
echo "check-docs-only: $reason ($n changed path(s))"
if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "docs_only=$verdict" >> "$GITHUB_OUTPUT"; fi
