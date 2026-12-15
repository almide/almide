#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
ROOT="${RUNTIME_UNSAFE_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
LEDGER="$ROOT/proofs/runtime-unsafe-allowlist.toml"
TREES=(runtime/rs/src crates/almide-rt-core/src)
PRELUDE_DIR=crates/almide-codegen/src
preludes() { (cd "$ROOT" && ls "$PRELUDE_DIR"/prelude_*.rs 2>/dev/null); }
# path, count and owner_ruling ("-" when absent, "BAD" when not a quoted YYYY-MM-DD) per row
rows_of() { [ -s "${1:-}" ] || return 0; awk -F'"' '
  function out() { if (p != "") print p "\t" c "\t" (r == "" ? "-" : r) }
  /^\[\[file\]\]/ { out(); p = ""; c = ""; r = "" }
  /^path = / { p = $2 }
  /^count = / { c = $0; sub(/^count = /, "", c) }
  /^owner_ruling = / { r = ($0 ~ /^owner_ruling = "[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]"[[:space:]]*$/) ? $2 : "BAD" }
  END { out() }' "$1"; }
emitted() {
  (cd "$ROOT" && {
    find "$PRELUDE_DIR" -name '*.rs' ! -name 'prelude_*.rs' ! -path "$PRELUDE_DIR/generated/*" 2>/dev/null
    [ -f crates/almide-base/src/native_stack_guard.rs ] && echo crates/almide-base/src/native_stack_guard.rs
    [ -f crates/almide-kernel/src/lib.rs ] && sed -n 's/^pub mod \([a-z0-9_]*\);$/\1/p' crates/almide-kernel/src/lib.rs \
      | grep -vx bridge | sed 's|^|crates/almide-kernel/src/|; s|$|.rs|'
  } | sort)
}

if [ "${1:-}" = "--self-test" ]; then
  tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
  for t in "${TREES[@]}"; do [ -d "$ROOT/$t" ] && mkdir -p "$tmp/$(dirname "$t")" && cp -R "$ROOT/$t" "$tmp/$t"; done
  mkdir -p "$tmp/$PRELUDE_DIR"; for f in $(preludes); do cp "$ROOT/$f" "$tmp/$f"; done
  for f in $(emitted) crates/almide-kernel/src/lib.rs; do [ -f "$ROOT/$f" ] && mkdir -p "$tmp/$(dirname "$f")" && cp "$ROOT/$f" "$tmp/$f"; done
  mkdir -p "$tmp/proofs" "$tmp/scripts"; cp "$LEDGER" "$tmp/proofs/"; cp "$0" "$tmp/scripts/"
  RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" >/dev/null || { echo "self-test: the unforged copy failed"; exit 1; }
  printf '\nfn forged() { unsafe { std::hint::unreachable_unchecked() } }\n' >> "$tmp/runtime/rs/src/int.rs"
  if RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" >/dev/null; then echo "self-test: an unlisted unsafe in int.rs was accepted"; exit 1; fi
  printf '// a comment that says unsafe\n' >> "$tmp/runtime/rs/src/matrix.rs"
  sed -i.bak '$d' "$tmp/runtime/rs/src/int.rs"; sed -i.bak '$d' "$tmp/runtime/rs/src/int.rs"
  RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" >/dev/null || { echo "self-test: a comment mentioning unsafe was counted"; exit 1; }
  printf '    s.push_str("fn forged(p: *const u8) -> u8 { unsafe { *p } }\\n");\n' >> "$tmp/$PRELUDE_DIR/prelude_region.rs"
  if RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" >/dev/null; then echo "self-test: an extra emitted unsafe in prelude_region.rs was accepted"; exit 1; fi
  sed -i.bak '$d' "$tmp/$PRELUDE_DIR/prelude_region.rs"
  printf 'const FORGED: &str = "    // forged\\n    unsafe { *(0 as *const u8) };\\n";\n' >> "$tmp/$PRELUDE_DIR/walker/mod.rs"
  if RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" >/dev/null; then echo "self-test: an extra emitted unsafe in walker/mod.rs was accepted"; exit 1; fi
  sed -i.bak '$d' "$tmp/$PRELUDE_DIR/walker/mod.rs"
  base_total=$(RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" --total-only)
  printf '\nfn forged() { unsafe { std::hint::unreachable_unchecked() } }\n' >> "$tmp/runtime/rs/src/ffi.rs"
  awk '/^path = "runtime\/rs\/src\/ffi.rs"/{f=1} f&&/^count = /{split($0,a," = "); $0="count = " a[2]+1; f=0} {print}' "$LEDGER" > "$tmp/proofs/runtime-unsafe-allowlist.toml"
  if RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" >/dev/null; then echo "self-test: a listed unsafe with no SAFETY: invariant was accepted"; exit 1; fi
  sed -i.bak '$d' "$tmp/runtime/rs/src/ffi.rs"
  printf '// SAFETY: forged — never reached.\nfn forged() { unsafe { std::hint::unreachable_unchecked() } }\n' >> "$tmp/runtime/rs/src/ffi.rs"
  RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" >/dev/null || { echo "self-test: a listed unsafe under a SAFETY: comment was refused"; exit 1; }
  cp "$tmp/proofs/runtime-unsafe-allowlist.toml" "$tmp/same-ledger.toml"
  if RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" --base-total "$base_total" "$tmp/same-ledger.toml" >/dev/null; then echo "self-test: a total above the base ledger's was accepted"; exit 1; fi
  # Owner-ruled rises (2026-12-10): a rise passes only when the rows that gained a dated
  # owner_ruling field over the base ledger cover it, each row matching its file.
  cp "$ROOT/runtime/rs/src/ffi.rs" "$tmp/runtime/rs/src/ffi.rs"; cp "$LEDGER" "$tmp/proofs/runtime-unsafe-allowlist.toml"
  bl="$tmp/base-ledger.toml"; cp "$LEDGER" "$bl"
  base_total=$(RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" --total-only)
  rf=crates/almide-rt-core/src/forged_ruled.rs
  printf '// SAFETY: forged — never reached.\nfn a() { unsafe { std::hint::unreachable_unchecked() } }\n// SAFETY: forged — never reached.\nfn b() { unsafe { std::hint::unreachable_unchecked() } }\n' > "$tmp/$rf"
  row() { cat "$bl"; printf '\n[[file]]\npath = "%s"\ncount = %s\nclass = "c-call"\nreason = "forged"\n' "$rf" "$1"; [ -n "$2" ] && printf 'owner_ruling = %s\n' "$2"; true; }
  gate() { RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" --base-total "$1" "$2" >/dev/null; }
  row 2 "" > "$tmp/proofs/runtime-unsafe-allowlist.toml"
  if gate "$base_total" "$bl"; then echo "self-test: a rise with no owner ruling was accepted"; exit 1; fi
  row 2 '"2026-12-10"' > "$tmp/proofs/runtime-unsafe-allowlist.toml"
  gate "$base_total" "$bl" || { echo "self-test: a rise of exactly the newly ruled row was refused"; exit 1; }
  if gate "$((base_total - 1))" "$bl"; then echo "self-test: a rise larger than the ruled rows was accepted"; exit 1; fi
  gate "$((base_total + 1))" "$bl" || { echo "self-test: a rise smaller than the ruled rows, a line removed elsewhere, was refused"; exit 1; }
  cp "$tmp/proofs/runtime-unsafe-allowlist.toml" "$tmp/ruled-ledger.toml"
  if gate "$base_total" "$tmp/ruled-ledger.toml"; then echo "self-test: a ruling the base already carried excused a new rise"; exit 1; fi
  row 3 '"2026-12-10"' > "$tmp/proofs/runtime-unsafe-allowlist.toml"
  if gate "$((base_total - 1))" "$bl"; then echo "self-test: a ruled row counting more lines than its file holds was accepted"; exit 1; fi
  row 2 '"soon"' > "$tmp/proofs/runtime-unsafe-allowlist.toml"
  if gate "$base_total" "$bl"; then echo "self-test: an undated owner_ruling was accepted"; exit 1; fi
  # The live ledger: its ruled rows, taken out of a base, are exactly the rise.
  if grep -q '^owner_ruling = ' "$LEDGER"; then
    awk 'function out() { if (blk != "" && !ruled) printf "%s", blk } /^\[\[file\]\]/ { out(); blk = ""; ruled = 0; inrow = 1 } !inrow { print; next } { blk = blk $0 "\n" } /^owner_ruling = / { ruled = 1 } END { out() }' "$LEDGER" > "$tmp/live-base.toml"
    live_total=$(bash "$0" --total-only); ruled_sum=$(rows_of "$LEDGER" | awk -F'\t' '$3 != "-" { s += $2 } END { print s + 0 }')
    bash "$0" --base-total "$((live_total - ruled_sum))" "$tmp/live-base.toml" >/dev/null || { echo "self-test: the live ledger's ruled rows ($ruled_sum lines) do not account for its rise"; exit 1; }
    live="the live ledger's ruled rows ($ruled_sum lines) pass as a rise of exactly them"
  else live="no live ruled rows"; fi
  echo "self-test: unforged copy passes, an unlisted unsafe fails, a comment is not counted, an extra emitted unsafe fails (prelude_region.rs, walker/mod.rs), a line with no SAFETY: invariant fails, a total above the base fails; a rise with no owner ruling, larger than the ruled rows, under a ruling the base already had, under a row counting more lines than its file, or under an undated ruling fails, and a rise of exactly the newly ruled row, or of less with a line removed elsewhere, passes; $live"
  exit 0
fi

BASE_TOTAL=""; BASE_LEDGER=""
case "${1:-}" in
  --base) [ -n "${2:-}" ] || { echo "usage: $0 --base <ref>"; exit 2; }
    btmp=$(mktemp -d); trap 'rm -rf "$btmp"' EXIT
    (cd "$ROOT" && git archive "$2" -- runtime/rs/src crates/almide-rt-core/src crates/almide-codegen/src \
      crates/almide-base/src/native_stack_guard.rs crates/almide-kernel/src 2>/dev/null) | tar -x -C "$btmp" 2>/dev/null
    BASE_TOTAL=$(RUNTIME_UNSAFE_ROOT="$btmp" bash "$0" --total-only)
    case "$BASE_TOTAL" in ""|*[!0-9]*) echo "::error::could not scan $2"; exit 2;; esac
    BASE_LEDGER="$btmp/base-ledger.toml"; (cd "$ROOT" && git show "$2:proofs/runtime-unsafe-allowlist.toml") > "$BASE_LEDGER" 2>/dev/null || : > "$BASE_LEDGER" ;;
  --base-total) BASE_TOTAL="${2:?}"; BASE_LEDGER="${3:-}" ;;
  --total-only|"") ;;
  *) echo "usage: $0 [--self-test | --base <ref> | --base-total <n> [<base-ledger>]]"; exit 2 ;;
esac
[ "${1:-}" = --total-only ] || [ -f "$LEDGER" ] || { echo "::error::$LEDGER missing"; exit 1; }
sites=$(cd "$ROOT" && { for t in "${TREES[@]}"; do [ -d "$t" ] && /usr/bin/grep -rnw unsafe "$t" --include='*.rs'; done
  for f in $(preludes) $(emitted); do /usr/bin/grep -Hnw unsafe "$f"; done; } \
  | /usr/bin/grep -vE '^[^:]+:[0-9]+:[[:space:]]*(//|\*)' \
  | /usr/bin/grep -E '\bunsafe[[:space:]]*(\{|fn\b|impl\b|extern\b|trait\b)' | cut -d: -f1,2)
actual=$(echo "$sites" | cut -d: -f1 | /usr/bin/grep -v '^$' | sort | uniq -c | awk '{print $2" "$1}')
[ "${1:-}" = --total-only ] && { echo "$actual" | awk '{s+=$2} END{print s+0}'; exit 0; }
listed=$(awk -F'"' '/^path = /{p=$2} /^count = /{split($0,a," = "); print p" "a[2]}' "$LEDGER" | sort)
fail=0
for b in $(rows_of "$LEDGER" | awk -F'\t' '$3 == "BAD" { print $1 }'); do echo "::error::$b: owner_ruling must be a quoted date, owner_ruling = \"YYYY-MM-DD\""; fail=1; done
while read -r f n; do [ -z "$f" ] && continue
  want=$(echo "$listed" | awk -v f="$f" '$1==f{print $2}')
  if [ -z "$want" ]; then echo "::error::$f has $n unsafe line(s) and no row in proofs/runtime-unsafe-allowlist.toml"; fail=1
  elif [ "$want" != "$n" ]; then echo "::error::$f has $n unsafe line(s); its row says $want — update the row (and its reason)"; fail=1; fi
done <<< "$(echo "$actual" | sort)"
while read -r f n; do [ -z "$f" ] && continue
  echo "$actual" | awk -v f="$f" '$1==f{found=1} END{exit !found}' || { echo "::error::$f is listed with $n but has no unsafe left — delete its row"; fail=1; }
done <<< "$listed"
for f in $(echo "$sites" | cut -d: -f1 | sort -u); do [ -z "$f" ] && continue
  want=$(echo "$sites" | awk -F: -v f="$f" '$1==f{print $2}' | paste -sd, -)
  bare=$(awk -v want="$want" '
    BEGIN { n = split(want, w, ","); for (i = 1; i <= n; i++) need[w[i] + 0] = 1 }
    { line[NR] = $0 }
    END {
      for (l in need) {
        ok = (line[l] ~ /SAFETY:/); j = l - 1
        while (!ok && j > 0 && (line[j] ~ /^[[:space:]]*(\/\/|#\[)/ || (j in need))) { if (line[j] ~ /SAFETY:|# Safety/) ok = 1; j-- }
        if (!ok) print l
      }
    }' "$ROOT/$f" | sort -n | paste -sd, -)
  [ -n "$bare" ] && { echo "::error::$f: unsafe on line(s) $bare without a stated invariant — put a SAFETY: comment on or directly above each"; fail=1; }
done
total=$(echo "$actual" | awk '{s+=$2} END{print s+0}')
if [ -n "$BASE_TOTAL" ]; then
  if [ "$total" -gt "$BASE_TOTAL" ]; then
    # A rise passes only when the rows that gained a dated owner_ruling over the base
    # ledger (owner ruling 2026-12-10) cover it, each counting what its file holds; a row's
    # ruled lines are its count less the base row's. Lines removed elsewhere only lower the
    # rise. Any other rise fails.
    rise=$((total - BASE_TOTAL)); base_rows=$(rows_of "$BASE_LEDGER"); ruled_sum=0; ruled_ok=1; named=""
    while IFS=$'\t' read -r p c r; do [ -z "$p" ] && continue; [ "$r" = - ] && continue
      echo "$base_rows" | awk -F'\t' -v p="$p" -v r="$r" '$1 == p && $3 == r { found = 1 } END { exit !found }' && continue
      have=$(echo "$actual" | awk -v f="$p" '$1 == f { print $2 }'); have=${have:-0}
      [ "$have" = "$c" ] || { echo "::error::$p: its owner-ruled row ($r) counts $c line(s), the file holds $have"; ruled_ok=0; }
      was=$(echo "$base_rows" | awk -F'\t' -v p="$p" '$1 == p { print $2 }'); was=${was:-0}
      ruled_sum=$((ruled_sum + c - was)); named="$named $p ($r, +$((c - was)))"
    done <<< "$(rows_of "$LEDGER")"
    if [ $ruled_ok = 1 ] && [ "$ruled_sum" -ge "$rise" ]; then
      echo "runtime unsafe: total $total = base $BASE_TOTAL + $rise, within $ruled_sum owner-ruled:$named"
    else
      echo "::error::runtime unsafe total rose to $total from the base's $BASE_TOTAL (+$rise) but the newly owner-ruled rows account for $ruled_sum — the count only goes down unless rows carrying a dated owner_ruling cover the rise: remove as many lines elsewhere, or do without the new one"; fail=1
    fi
  else echo "runtime unsafe: total $total <= base $BASE_TOTAL"; fi
fi
[ "$total" -gt 0 ] || { echo "::error::read no unsafe at all — the scan is broken, not the runtime clean"; exit 2; }
[ $fail = 0 ] && echo "runtime unsafe: $total line(s) in $(echo "$actual" | wc -l | tr -d ' ') file(s), every one listed with a reason"
exit $fail
