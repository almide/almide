#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

GATE="bash ${INTERFACE_DIFF_GATE:-scripts/check-interface-diff.sh}"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
scratch="$tmp/repo"
pristine="$tmp/pristine"
mkdir -p "$scratch/docs/stdlib" "$scratch/stdlib" "$pristine/stdlib"
cp docs/stdlib/*.md "$pristine/"
cp stdlib/*.almd "$pristine/stdlib/"
cp "$pristine"/*.md "$scratch/docs/stdlib/"
cp "$pristine"/stdlib/*.almd "$scratch/stdlib/"
export INTERFACE_DIFF_ROOT="$scratch"

g() { git -C "$scratch" -c user.name=negative -c user.email=negative@localhost -c commit.gpgsign=false "$@"; }

snapshot() {
  g add -A >/dev/null
  g commit -qm "$1" >/dev/null || { echo "FAIL: snapshot '$1' did not commit (empty tree?)" >&2; exit 1; }
  g tag "$1"
  cp "$pristine"/*.md "$scratch/docs/stdlib/"
  cp "$pristine"/stdlib/*.almd "$scratch/stdlib/"
}

in_block() {
  awk '/BEGIN GENERATED SIGNATURE INDEX/{on=1} /END GENERATED SIGNATURE INDEX/{on=0} on' "$1"
}
pick() {
  local f
  for f in "$pristine"/*.md; do
    local l
    l=$(in_block "$f" | grep -E -m1 "$1" || true)
    if [ -n "$l" ]; then printf '%s\t%s\n' "$(basename "$f")" "$l"; return 0; fi
  done
  return 1
}
drop_line() {
  grep -vFx -- "$2" "$scratch/docs/stdlib/$1" >"$tmp/edit" && mv "$tmp/edit" "$scratch/docs/stdlib/$1"
}
add_line() {
  awk -v ins="$2" '
    /BEGIN GENERATED SIGNATURE INDEX/ { on=1 }
    on && /^```$/ && !done { print; print ins; done=1; next }
    { print }' "$scratch/docs/stdlib/$1" >"$tmp/edit" && mv "$tmp/edit" "$scratch/docs/stdlib/$1"
}

effect_pick=$(pick '^effect [a-z_0-9]+\.[a-z_0-9]+\(') \
  || { echo "FAIL: no effect fn line in the committed index — this control has nothing to delete" >&2; exit 1; }
pure_pick=$(pick '^[a-z_0-9]+\.[a-z_0-9]+\(') \
  || { echo "FAIL: no pure fn line in the committed index — this control has nothing to delete" >&2; exit 1; }
effect_file=${effect_pick%%	*}; effect_line=${effect_pick#*	}
pure_file=${pure_pick%%	*};     pure_line=${pure_pick#*	}
forged_effect='effect negative_control.forged(x: Int) -> Result[Int, String]'
forged_pure='negative_control.forged_pure(x: Int) -> Int'

tuple_pick=$(pick '^[a-z_0-9]+\.[a-z_0-9]+\(.*-> List\[\(') \
  || { echo "FAIL: no tuple-returning fn line in the committed index — the placeholder control has no subject" >&2; exit 1; }
tuple_file=${tuple_pick%%	*}; tuple_line=${tuple_pick#*	}
legacy_line="${tuple_line%% -> *} -> List[()]"
legacy_orphan="${tuple_line%%(*}_orphan(${tuple_line#*(}"; legacy_orphan="${legacy_orphan%% -> *} -> List[()]"
mut_pick=$(pick '^(effect )?[a-z_0-9]+\.[a-z_0-9]+\(mut [a-z_0-9]+: ') \
  || { echo "FAIL: no fn with a leading mut parameter in the committed index — the mut control has no subject" >&2; exit 1; }
mut_line=${mut_pick#*	}
mut_fn=$(printf '%s' "$mut_line" | sed -E 's/^(effect )?[a-z_0-9]+\.([a-z_0-9]+)\(.*/\2/')
mut_param=$(printf '%s' "$mut_line" | sed -E 's/^[^(]*\(mut ([a-z_0-9]+):.*/\1/')
mut_total=$(cat "$pristine"/*.md | awk '/BEGIN GENERATED SIGNATURE INDEX/{on=1} /END GENERATED SIGNATURE INDEX/{on=0} on' \
  | grep -E '^(effect )?[a-z_0-9]+\.[a-z_0-9]+\(' | grep -oE '(\(|, )mut [a-z_0-9]+: ' | wc -l | tr -d ' ')
strip_mut() {
  local f
  for f in "$scratch"/docs/stdlib/*.md; do
    sed -E 's/(\(|, )mut ([a-z_0-9]+): /\1\2: /g' "$f" >"$tmp/edit" && mv "$tmp/edit" "$f"
  done
}
g init -q
snapshot base
strip_mut; snapshot legacy-mut
strip_mut
for f in "$scratch"/stdlib/*.almd; do
  sed -E "s/^((effect )?fn ${mut_fn}(\[[^]]*\])?\()mut ${mut_param}:/\1${mut_param}:/" "$f" >"$tmp/edit" && mv "$tmp/edit" "$f"
done
snapshot legacy-mut-gained
drop_line "$tuple_file" "$tuple_line"; add_line "$tuple_file" "$legacy_line"; snapshot legacy-tuple
drop_line "$tuple_file" "$tuple_line"; add_line "$tuple_file" "$legacy_orphan"; snapshot legacy-orphan

drop_line "$effect_file" "$effect_line"; snapshot rm-effect
drop_line "$pure_file"   "$pure_line";   snapshot rm-pure
add_line  "$effect_file" "$forged_effect"; snapshot add-effect
add_line  "$pure_file"   "$forged_pure";   snapshot add-pure
drop_line "$effect_file" "$effect_line"
add_line  "$effect_file" "${effect_line%% -> *} -> Never"; snapshot chg-effect
for f in "$scratch"/docs/stdlib/*.md; do
  grep -vE '^(effect )?[a-z_0-9]+\.[a-z_0-9]+\(' "$f" >"$tmp/edit" && mv "$tmp/edit" "$f"
done
snapshot blank

run() {
  rc=0; out=$($GATE "$@" 2>&1) || rc=$?
}
expect() {
  local desc="$1" want_rc="$2" want="$3"; shift 3
  if [ "$rc" != "$want_rc" ]; then
    echo "FAIL: $desc — exit $rc, expected $want_rc" >&2; printf '%s\n' "$out" >&2; exit 1
  fi
  case "$out" in *"$want"*) ;; *) echo "FAIL: $desc — verdict line missing '$want'" >&2; printf '%s\n' "$out" >&2; exit 1;; esac
  local needle
  for needle in "$@"; do
    case "$out" in *"$needle"*) ;; *) echo "FAIL: $desc — output does not name '$needle'" >&2; printf '%s\n' "$out" >&2; exit 1;; esac
  done
}

run base base
expect "identical positive control" 0 "= identical (added=0 removed=0)"

run base rm-effect
expect "removed effect fn" 1 "= breaking (added=0 removed=1)" "  - $effect_line" "BREAKING surface change without --allow-breaking"

run base rm-pure
expect "removed pure fn" 1 "= breaking (added=0 removed=1)" "  - $pure_line"

run base chg-effect
expect "changed effect fn return type" 1 "= breaking (added=1 removed=1)" "  - $effect_line"

run base rm-effect --allow-breaking
expect "removed effect fn, declared" 0 "= breaking (added=0 removed=1)"

run base add-effect
expect "added effect fn" 0 "= additive (added=1 removed=0)" "  + $forged_effect"
run base add-pure
expect "added pure fn" 0 "= additive (added=1 removed=0)" "  + $forged_pure"

run rm-effect base
expect "reversed effect removal" 0 "= additive (added=1 removed=0)" "  + $effect_line"

run legacy-tuple base
expect "legacy placeholder re-rendered as a named tuple" 0 "= identical (added=0 removed=0)" "re-rendered (legacy placeholder -> named type, same name and arity): 1"
run legacy-orphan base
expect "legacy placeholder with no current twin is a removal" 1 "= breaking (added=1 removed=1)" "  - $legacy_orphan"
run legacy-mut base
expect "mut column re-rendered over a source that declared it" 0 "= identical (added=0 removed=0)" "re-rendered (\`mut\` shown on a parameter PREV's source already declared mut): $mut_total"
run legacy-mut-gained base
expect "mut gained since a legacy index is a changed signature" 1 "= breaking (added=1 removed=1)" "  + $mut_line"
run base blank
expect "blank index goes loud" 2 "no generated signature index"

echo "interface-diff negative controls: 1 positive + 12 forged inputs all behaved" \
  "(effect: $effect_line | pure: $pure_line)"
