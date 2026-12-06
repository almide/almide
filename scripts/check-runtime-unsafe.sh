#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
ROOT="${RUNTIME_UNSAFE_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
LEDGER="$ROOT/proofs/runtime-unsafe-allowlist.toml"
TREES=(runtime/rs/src crates/almide-rt-core/src)
PRELUDE_DIR=crates/almide-codegen/src
preludes() { (cd "$ROOT" && ls "$PRELUDE_DIR"/prelude_*.rs 2>/dev/null); }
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
  if RUNTIME_UNSAFE_ROOT="$tmp" bash "$tmp/scripts/check-runtime-unsafe.sh" --base-total "$base_total" >/dev/null; then echo "self-test: a total above the base ledger's was accepted"; exit 1; fi
  echo "self-test: unforged copy passes, an unlisted unsafe fails, a comment is not counted, an extra emitted unsafe fails (prelude_region.rs, walker/mod.rs), a line with no SAFETY: invariant fails, a total above the base fails"
  exit 0
fi

BASE_TOTAL=""
case "${1:-}" in
  --base) [ -n "${2:-}" ] || { echo "usage: $0 --base <ref>"; exit 2; }
    btmp=$(mktemp -d); trap 'rm -rf "$btmp"' EXIT
    (cd "$ROOT" && git archive "$2" -- runtime/rs/src crates/almide-rt-core/src crates/almide-codegen/src \
      crates/almide-base/src/native_stack_guard.rs crates/almide-kernel/src 2>/dev/null) | tar -x -C "$btmp" 2>/dev/null
    BASE_TOTAL=$(RUNTIME_UNSAFE_ROOT="$btmp" bash "$0" --total-only)
    case "$BASE_TOTAL" in ""|*[!0-9]*) echo "::error::could not scan $2"; exit 2;; esac ;;
  --base-total) BASE_TOTAL="${2:?}" ;;
  --total-only|"") ;;
  *) echo "usage: $0 [--self-test | --base <ref> | --base-total <n>]"; exit 2 ;;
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
    echo "::error::runtime unsafe total rose to $total from the base's $BASE_TOTAL — the count only goes down: remove as many lines elsewhere, or do without the new one"; fail=1
  else echo "runtime unsafe: total $total <= base $BASE_TOTAL"; fi
fi
[ "$total" -gt 0 ] || { echo "::error::read no unsafe at all — the scan is broken, not the runtime clean"; exit 2; }
[ $fail = 0 ] && echo "runtime unsafe: $total line(s) in $(echo "$actual" | wc -l | tr -d ' ') file(s), every one listed with a reason"
exit $fail
