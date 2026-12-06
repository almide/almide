#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

ROOT="${INTERFACE_DIFF_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
PREV="${1:?usage: check-interface-diff.sh <prev-ref> <ref> [--allow-breaking]}"
CUR="${2:?usage: check-interface-diff.sh <prev-ref> <ref> [--allow-breaking]}"
ALLOW="${3:-}"

SIG_HEAD='^(effect )?[a-z_0-9]+\.'

surface() {
  local ref="$1"
  git -C "$ROOT" ls-tree -r --name-only "$ref" -- docs/stdlib/ 2>/dev/null \
    | grep -E '\.md$' \
    | while read -r f; do
        git -C "$ROOT" show "$ref:$f" 2>/dev/null \
          | awk '/BEGIN GENERATED SIGNATURE INDEX/{on=1} /END GENERATED SIGNATURE INDEX/{on=0} on'
      done \
    | grep -E "${SIG_HEAD}[a-z_0-9]+\(" \
    | grep -vE "${SIG_HEAD}__" \
    | sed -E 's/[[:space:]]+\(deprecated[^)]*\)[[:space:]]*$//' \
    | sort -u
}

prev_s=$(surface "$PREV" || true)
cur_s=$(surface "$CUR" || true)

mut_rerendered=0
if [ -n "$prev_s" ] && ! grep -qE '(\(|, )mut [a-z_0-9]+: ' <<<"$prev_s"; then
  prev_mut=$(git -C "$ROOT" ls-tree -r --name-only "$PREV" -- stdlib/ 2>/dev/null | grep -E '\.almd$' \
    | while read -r f; do git -C "$ROOT" show "$PREV:$f" 2>/dev/null; done \
    | python3 -c '
import re, sys
for l in sys.stdin:
    m = re.match(r"(?:effect )?fn ([a-z_0-9]+)(?:\[[^\]]*\])?\((.*)", l)
    if m:
        for p in re.findall(r"\bmut ([a-z_0-9]+):", m.group(2)):
            print(f"{m.group(1)} {p}")
' | sort -u)
  cur_norm=$(printf '%s\n' "$cur_s" | PREV_MUT="$prev_mut" python3 -c '
import os, re, sys
known = set(os.environ["PREV_MUT"].split("\n"))
n = 0
for l in sys.stdin.read().split("\n"):
    if not l: continue
    m = re.match(r"(?:effect )?[a-z_0-9]+\.([a-z_0-9]+)\(", l)
    def strip(p):
        global n
        if m and f"{m.group(1)} {p.group(2)}" in known:
            n += 1
            return p.group(1) + p.group(2) + ":"
        return p.group(0)
    print(re.sub(r"(\(|, )mut ([a-z_0-9]+):", strip, l))
print(f"#{n}")
')
  mut_rerendered=$(printf '%s\n' "$cur_norm" | sed -n 's/^#//p' | tail -1)
  cur_s=$(printf '%s\n' "$cur_norm" | grep -v '^#' | sort -u)
fi

[ -n "$prev_s" ] || { echo "check-interface-diff: no generated signature index at $PREV" >&2; exit 2; }
[ -n "$cur_s" ]  || { echo "check-interface-diff: no generated signature index at $CUR" >&2; exit 2; }

removed=$(comm -23 <(printf '%s\n' "$prev_s") <(printf '%s\n' "$cur_s"))
added=$(comm -13 <(printf '%s\n' "$prev_s") <(printf '%s\n' "$cur_s"))

rerendered=0
if [ -n "$removed" ] && [ -n "$added" ]; then
  norm=$(python3 - "$removed" "$added" <<'PY'
import re, sys
removed = [l for l in sys.argv[1].split("\n") if l]
added = [l for l in sys.argv[2].split("\n") if l]
PLACEHOLDER = re.compile(r"\(\)(?!\s*->)|\?")
def wildcard(line):
    out, pos = "", 0
    for m in PLACEHOLDER.finditer(line):
        out += re.escape(line[pos:m.start()])
        out += r"\((?:[^()]|\([^()]*\))*\)" if m.group() == "()" else r"[A-Za-z0-9_\[\], ]+"
        pos = m.end()
    return re.compile("^" + out + re.escape(line[pos:]) + "$")
keep_removed, matched_added, n = [], set(), 0
for r in removed:
    if not PLACEHOLDER.search(r):
        keep_removed.append(r); continue
    rx = wildcard(r)
    hits = [a for a in added if a not in matched_added and rx.match(a)]
    if len(hits) == 1:
        matched_added.add(hits[0]); n += 1
    else:
        keep_removed.append(r)
print(n)
print("\n".join(keep_removed))
print("--")
print("\n".join(a for a in added if a not in matched_added))
PY
)
  rerendered=$(printf '%s\n' "$norm" | sed -n 1p)
  removed=$(printf '%s\n' "$norm" | sed -n '2,/^--$/p' | sed '$d' | grep . || true)
  added=$(printf '%s\n' "$norm" | sed '1,/^--$/d' | grep . || true)
fi

if [ -z "$removed" ] && [ -z "$added" ]; then
  verdict="identical"
elif [ -z "$removed" ]; then
  verdict="additive"
else
  verdict="breaking"
fi

echo "interface-diff: $PREV -> $CUR = $verdict (added=$(printf '%s' "$added" | grep -c . || true) removed=$(printf '%s' "$removed" | grep -c . || true))"
if [ "$mut_rerendered" != "0" ]; then
  echo "re-rendered (\`mut\` shown on a parameter PREV's source already declared mut): $mut_rerendered — not counted"
fi
if [ "$rerendered" != "0" ]; then
  echo "re-rendered (legacy placeholder -> named type, same name and arity): $rerendered — not counted"
fi
if [ -n "$removed" ]; then
  echo "removed/changed signatures:"
  printf '%s\n' "$removed" | sed 's/^/  - /'
fi
if [ -n "$added" ]; then
  echo "added signatures:"
  printf '%s\n' "$added" | head -40 | sed 's/^/  + /'
fi

if [ "$verdict" = "breaking" ] && [ "$ALLOW" != "--allow-breaking" ]; then
  echo "interface-diff: BREAKING surface change without --allow-breaking —" >&2
  echo "a removal/rename needs its @deprecated window (E052), a dialect-epoch" >&2
  echo "entry when it can break written code (proofs/dialect-epochs.toml)," >&2
  echo "and an explicit declaration here." >&2
  exit 1
fi
