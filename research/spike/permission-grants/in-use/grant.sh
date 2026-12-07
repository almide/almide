#!/usr/bin/env bash
set -u
A="${1:?usage: grant.sh <almide> <almide-of-develop> <projects-dir> [out-dir]}"
D="${2:?the binary of the base to compare with}"
ROOT="${3:?a directory holding one copy per project}"
OUT="${4:-$ROOT/../grant-out}"
mkdir -p "$OUT"
for P in "$ROOT"/*/; do
  name=$(basename "$P")
  cd "$P" || continue
  if [ -f src/main.almd ] || [ -f src/mod.almd ]; then
    ents=$(ls src/main.almd src/mod.almd 2>/dev/null | tr '\n' ' ')
    grant_args=""
  else
    ents=$(grep -rlE '^(effect )?fn main\(' --include='*.almd' . 2>/dev/null | grep -v '/\.' | sed 's|^\./||' | sort | head -6 | tr '\n' ' ')
    grant_args="$ents"
  fi
  echo "=== $name  entries: $ents"
  [ -f almide.toml.orig ] && cp almide.toml.orig almide.toml
  cp almide.toml almide.toml.orig
  base=""; before=""; after=""
  for e in $ents; do
    timeout 600 "$D" check "$e" > "$OUT/$name.base.$(echo "$e" | tr '/' '_').log" 2>&1; base="$base $e=$?"
    timeout 600 "$A" check "$e" > "$OUT/$name.before.$(echo "$e" | tr '/' '_').log" 2>&1; before="$before $e=$?"
  done
  echo "  check with the base:$base"
  echo "  check before the command:$before"
  timeout 900 "$A" grant $grant_args > "$OUT/$name.grant.log" 2>&1
  echo "  grant exit=$?"
  grep -E 'gained|written:|yours to finish|as stated by' "$OUT/$name.grant.log" | sed "s|$P||g" | cut -c1-240
  echo "  lines added: $(diff almide.toml.orig almide.toml | grep -c '^>')  removed: $(diff almide.toml.orig almide.toml | grep -c '^<')"
  cp almide.toml almide.toml.granted
  for e in $ents; do
    timeout 600 "$A" check "$e" > "$OUT/$name.after.$(echo "$e" | tr '/' '_').log" 2>&1; after="$after $e=$?"
  done
  echo "  check after the command:$after"
  cat "$OUT/$name".after.*.log | grep -E 'writes no|is not in|yours to write' | sort | uniq -c | cut -c1-220
done
