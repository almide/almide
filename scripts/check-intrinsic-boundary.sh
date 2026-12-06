#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

grep -rhoE '@intrinsic\("[a-z0-9_]+"\)' stdlib/*.almd \
  | sed -E 's/@intrinsic\("([a-z0-9_]+)"\)/\1/' | sort -u > "$TMP/targets"

grep -rhoE 'almide_[a-z0-9_]+' runtime/rs/src/*.rs | sort -u > "$TMP/provided"

grep -rhoE 'pub fn (almide_[a-z0-9_]+)' runtime/rs/src/*.rs \
  | sed 's/^pub fn //' | sort -u > "$TMP/pubfns"

PRIM_CONSUMERS="crates/almide-wasm/src crates/almide-interp/src crates/almide-mir/src"
UNLOWERED_PRIM_OPS="alloc_map_kv fd_write read_n_bytes"
missing=""
while IFS= read -r tgt; do
  [ -n "$tgt" ] || continue
  case "$tgt" in
    almide_rt_prim_*)
      op="${tgt#almide_rt_prim_}"
      if grep -rqF "\"$op\"" $PRIM_CONSUMERS; then
        case " $UNLOWERED_PRIM_OPS " in
          *" $op "*) missing="$missing$tgt (prim op \"$op\" is lowered now — remove it from UNLOWERED_PRIM_OPS)\n" ;;
        esac
      else
        case " $UNLOWERED_PRIM_OPS " in
          *" $op "*) ;;
          *) missing="$missing$tgt (prim op \"$op\" has no lowering in $PRIM_CONSUMERS)\n" ;;
        esac
      fi
      ;;
    *) missing="$missing$tgt\n" ;;
  esac
done < <(comm -23 "$TMP/targets" "$TMP/provided")

if [ -n "$missing" ]; then
  echo "::error::intrinsic-boundary: @intrinsic target(s) with NO provider — these can never link:"
  printf "$missing" | sed 's/^/  - /'
  exit 1
fi

untargeted=$(comm -23 "$TMP/pubfns" "$TMP/targets")
orphans=""
template_refd=0
while IFS= read -r symfn; do
  [ -n "$symfn" ] || continue
  if grep -rqF "$symfn" crates/ src/ --include='*.rs' 2>/dev/null; then
    template_refd=$((template_refd + 1))
  else
    orphans="$orphans$symfn\n"
  fi
done <<< "$untargeted"

t=$(wc -l < "$TMP/targets" | tr -d ' ')
pv=$(wc -l < "$TMP/provided" | tr -d ' ')
pf=$(wc -l < "$TMP/pubfns" | tr -d ' ')
echo "intrinsic-boundary: targets=$t provided-tokens=$pv pub-fns=$pf dangling=0 template-referenced=$template_refd"
if [ -n "$orphans" ]; then
  ocount=$(printf "$orphans" | grep -c . || true)
  echo "orphaned runtime symbols (no @intrinsic, no crates/src reference) — $ocount:"
  printf "$orphans" | sed 's/^/  - /'
fi
