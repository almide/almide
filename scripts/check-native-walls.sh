#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

BIN="${ALMIDE_BIN:-target/release/almide}"
case "$BIN" in /*) ;; *) BIN="$PWD/$BIN" ;; esac
EXPECTED=proofs/native-walls.txt
LIMIT="${NATIVE_WALLS_LIMIT:-600}"
JOBS="${JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)}"
WRITE=0; [ "${1:-}" = "--write" ] && WRITE=1

cli_walls() {
  [ -f "$1" ] || return 0
  awk -F'\t' '$1 == "wall" { t = $5; sub(/-[0-9a-f]+$/, "", t); if (t == "") t = "(no caller)"; if (!seen[t, $3]++) n[t]++ } END { for (t in n) print "cli-walls\t" n[t] "\t" t }' "$1" | sort -t "$(printf '\t')" -k3,3
}

if [ "${1:-}" = "--cli-rows" ]; then
  cli_walls "${2:?--cli-rows needs the log file}"
  exit 0
fi

if [ "${1:-}" = "--cli-log" ]; then
  LOG="${2:?--cli-log needs the log file}"
  grep -q '^cli-walls	' "$EXPECTED" || { echo "::error::native-walls: $EXPECTED has no cli-walls rows"; exit 2; }
  rows="$(cli_walls "$LOG")"
  over="$(printf '%s\n' "$rows" | awk -F'\t' 'NR == FNR { if ($1 == "cli-walls") max[$3] = $2; next } $1 == "cli-walls" && $2 > max[$3] + 0 { print $3 "\t" $2 "\t" max[$3] + 0 }' "$EXPECTED" -)"
  echo "native-walls (CLI test programs): $(printf '%s\n' "$rows" | awk -F'\t' '{ n += $2 } END { print n + 0 }') walled program(s) in $(printf '%s\n' "$rows" | grep -c .) test target(s), each held to its own row"
  if [ -n "$over" ]; then
    while IFS=$'\t' read -r t n max; do
      echo "FAIL $t: $n walled program(s), its row allows $max"
      awk -F'\t' -v t="$t" '$1 == "wall" { c = $5; sub(/-[0-9a-f]+$/, "", c); if (c == "") c = "(no caller)"; if (c == t) print "  " $4 " (" $3 ")" }' "$LOG" | sort | uniq -c
    done <<< "$over"
    echo "::error::native-walls: a CLI test program walls on the verified native render (a new wall is a regression, never a raised row)"
    exit 1
  fi
  exit 0
fi

command -v timeout >/dev/null || { echo "::error::native-walls: no \`timeout\` command on PATH (macOS: brew install coreutils), so no program can be judged"; exit 2; }
"$BIN" --version >/dev/null || { echo "::error::native-walls: $BIN does not run"; exit 2; }
WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT

probe="$WORK/probe.almd"; printf 'fn main() -> Unit = println("ok")\n' > "$probe"
"$BIN" verify "$probe" --mir > "$WORK/probe.out" 2>&1
case $? in
  0|3) ;;
  *) echo "::error::native-walls: \`almide verify --mir\` cannot judge a one-line program (is almide-verify next to $BIN?)"; sed 's/^/    /' "$WORK/probe.out"; exit 2 ;;
esac

find spec research/benchmark/perf research/benchmark/exercises -name '*.almd' -type f | sort > "$WORK/all.txt"
: > "$WORK/main.txt"
while IFS= read -r f; do
  grep -qE '^(effect )?fn main\b' "$f" && printf '%s\n' "$f" >> "$WORK/main.txt"
done < "$WORK/all.txt"

judge_one() {
  f="$1"; b="$(mktemp "$WORK/bundle.XXXXXX")"; : > "$b"
  err=$(timeout "$LIMIT" "$BIN" verify "$f" --mir --emit "$b" 2>&1 >/dev/null); rc=$?
  if [ $rc -eq 124 ]; then printf 'hang\t%s\t%ss\n' "$f" "$LIMIT"
  elif [ $rc -eq 0 ] || [ $rc -eq 3 ]; then printf 'ok\t%s\t\n' "$f"
  elif grep -q 'the native route walls it' <<<"$err"; then
    printf 'wall\t%s\t%s\n' "$f" "$(grep -m1 'the native route walls it' <<<"$err" | sed 's/.*the native route walls it: //')"
  elif [ -s "$b" ] && grep -q '^witness ' "$b"; then printf 'reject\t%s\t\n' "$f"
  else printf 'front\t%s\t\n' "$f"
  fi
  rm -f "$b"
}
export -f judge_one; export BIN WORK LIMIT
xargs -P "$JOBS" -I{} bash -c 'judge_one "$@"' _ {} < "$WORK/main.txt" | sort -t "$(printf '\t')" -k2,2 > "$WORK/rows.tsv"

total=$(wc -l < "$WORK/main.txt" | tr -d ' ')
count() { awk -F'\t' -v c="$1" '$1 == c' "$WORK/rows.tsv" | wc -l | tr -d ' '; }
echo "native-walls: $total programs — ok $(count ok), wall $(count wall), reject $(count reject), front $(count front), hang $(count hang)"

# A sweep that judged nothing is not a pass: every program lands in `front`
# when the tool itself fails to start.
if [ "$(count ok)" -eq 0 ]; then
  echo "::error::native-walls: none of the $total programs was accepted, so this run judged nothing"
  exit 2
fi

if [ "$WRITE" -eq 1 ]; then
  awk -F'\t' '$1 == "wall" || $1 == "reject" { print $1 "\t" $2 }' "$WORK/rows.tsv"
  exit 0
fi

fail=0
if [ "$(count hang)" -ne 0 ]; then
  awk -F'\t' '$1 == "hang" { print "FAIL hang (no verdict in " $3 "): " $2 }' "$WORK/rows.tsv"; fail=1
fi
grep -vE '^(#|$|cli-walls	)' "$EXPECTED" | cut -f1,2 | sort -t "$(printf '\t')" -k2,2 > "$WORK/expected.tsv"
awk -F'\t' '$1 == "wall" || $1 == "reject" { print $1 "\t" $2 }' "$WORK/rows.tsv" > "$WORK/measured.tsv"
while IFS=$'\t' read -r cls f; do
  reason="$(awk -F'\t' -v p="$f" '$2 == p { print $3 }' "$WORK/rows.tsv")"
  echo "FAIL new $cls: $f${reason:+ — $reason}"; fail=1
done < <(comm -13 "$WORK/expected.tsv" "$WORK/measured.tsv")
while IFS=$'\t' read -r cls f; do
  now="$(awk -F'\t' -v p="$f" '$2 == p { print $1 }' "$WORK/rows.tsv")"
  echo "FAIL stale row: $cls $f is now '${now:-absent}' — delete its row from $EXPECTED"; fail=1
done < <(comm -23 "$WORK/expected.tsv" "$WORK/measured.tsv")

if [ "$fail" -ne 0 ]; then echo "native-walls: FAILED"; exit 1; fi
echo "native-walls OK: $(count wall) wall(s) and $(count reject) rejected certificate(s), exactly the rows of $EXPECTED"
