#!/usr/bin/env bash
set -u
A="$1"; ROOT="$2"; OUT="$ROOT/../out"; mkdir -p "$OUT"
for P in "$ROOT"/*/; do
  name=$(basename "$P"); cd "$P" || continue
  if [ -f src/main.almd ]; then ents="src/main.almd"; gargs="";
  elif [ -f src/mod.almd ]; then ents="src/mod.almd"; gargs="";
  else ents=$(grep -rlE '^(effect )?fn main\(' --include='*.almd' . | grep -v '/\.' | sed 's|^\./||' | sort | head -6 | tr '\n' ' '); gargs="$ents"; fi
  python3 -I "$ROOT/../strip.py" almide.toml
  cp almide.toml almide.toml.bare
  timeout 1200 "$A" grant $gargs > "$OUT/$name.grant.log" 2>&1; g=$?
  cp almide.toml almide.toml.cmd
  python3 -I "$ROOT/../hand.py" almide.toml "$OUT/$name.grant.log" > "$OUT/$name.hand.txt"
  hand=$(grep -c . "$OUT/$name.hand.txt")
  timeout 1200 "$A" grant --dry-run $gargs > "$OUT/$name.regrant.log" 2>&1; rg=$?
  for e in $ents; do
    timeout 1800 "$A" build "$e" -o "/tmp/c6-$name.bin" > "$OUT/$name.probe.log" 2>&1 || true
    grep -oE "dependency \`[A-Za-z0-9_]+\` brings native code" "$OUT/$name.probe.log" | sed -E 's/.*`([^`]+)`.*/\1/' >> "$OUT/$name.native.txt"
  done
  if [ -s "$OUT/$name.native.txt" ]; then
    python3 -I "$ROOT/../native.py" almide.toml $(sort -u "$OUT/$name.native.txt") >> "$OUT/$name.hand.txt"
    hand=$(grep -c . "$OUT/$name.hand.txt")
  fi
  res=""
  for e in $ents; do
    timeout 900 "$A" check "$e" > "$OUT/$name.check.log" 2>&1; c=$?
    timeout 1800 "$A" build "$e" -o "/tmp/c6-$name.bin" > "$OUT/$name.build.log" 2>&1; b=$?
    res="$res $e:check=$c,build=$b"
  done
  echo "=== $name grant=$g cmd_added=$(diff almide.toml.bare almide.toml.cmd | grep -c '^>') hand=$hand regrant=$rg$res"
  sed 's/^/   hand: /' "$OUT/$name.hand.txt"
  [ "$c" != 0 ] && grep -m3 -E 'error' "$OUT/$name.check.log" | cut -c1-200 | sed 's/^/   check: /'
  [ "$b" != 0 ] && grep -m3 -E 'error' "$OUT/$name.build.log" | cut -c1-200 | sed 's/^/   build: /'
  tail -2 "$OUT/$name.regrant.log" | cut -c1-200 | sed 's/^/   regrant: /'
done
echo C6_DONE
