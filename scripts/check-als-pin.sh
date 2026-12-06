#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2

PIN_FILE="proofs/als-pin.txt"
LEDGER="${OUR_LEDGER:-docs/contracts/contracts.toml}"
AHEAD_FILE="${ALS_AHEAD:-proofs/als-ahead.txt}"

pin="$(grep -vE '^\s*(#|$)' "$PIN_FILE" | head -1 | tr -d '[:space:]')"
if ! [[ "$pin" =~ ^[0-9a-f]{40}$ ]]; then
  echo "::error::$PIN_FILE does not name a full 40-hex als commit (got '$pin')"
  exit 2
fi

tmp="$(mktemp)"
work="$(mktemp -d)"
trap 'rm -rf "$tmp" "$work"' EXIT
if [ -n "${ALS_LEDGER:-}" ]; then
  cp "$ALS_LEDGER" "$tmp" || exit 2
else
  url="https://raw.githubusercontent.com/almide/als/$pin/docs/contracts/contracts.toml"
  if ! curl -fsSL --retry 3 --retry-delay 2 -o "$tmp" "$url"; then
    echo "::error::could not fetch the judge ledger at the pin ($url)"
    exit 2
  fi
fi

ids() { grep -oE '^\s*id\s*=\s*"C-[0-9]+"' "$1" | grep -oE 'C-[0-9]+' | sort -u; }
ours="$(ids "$LEDGER")"
judge="$(ids "$tmp")"
missing="$(comm -23 <(echo "$ours") <(echo "$judge"))"
n_ours="$(echo "$ours" | grep -c .)"
n_judge="$(echo "$judge" | grep -c .)"

if [ -n "$missing" ]; then
  for id in $missing; do
    echo "::error::$id is in $LEDGER but not in the judge ledger at pin ${pin:0:7} — land it in almide/als first, then advance $PIN_FILE"
  done
  echo "als-pin FAILED: $(echo "$missing" | grep -c .) id(s) unknown to the judge (ours $n_ours, judge $n_judge at ${pin:0:7})"
  exit 1
fi

phantoms() {
  grep -nE '(^|[^A-Za-z0-9_-])C-[0-9]{4,}' "$2" | sed -E "s|^([0-9]+):|$1:\1	|" || true
}
phantom_hits="$(phantoms "$LEDGER" "$LEDGER"; phantoms "judge@${pin:0:7}" "$tmp")"
if [ -n "$phantom_hits" ]; then
  while IFS= read -r hit; do
    loc="${hit%%	*}"; text="${hit#*	}"
    echo "::error::$loc: four-digit contract id $(echo "$text" | grep -oE 'C-[0-9]{4,}' | head -1) — a line number cited as a contract (real ids are C-001..C-999): ${text:0:160}"
  done <<<"$phantom_hits"
  echo "als-pin FAILED: $(echo "$phantom_hits" | grep -c .) phantom C-NNNN reference(s) (ids ours $n_ours, judge $n_judge at ${pin:0:7})"
  exit 1
fi

fields() {
  awk '
    /^[[:space:]]*\[\[contract\]\]/ { id = "" ; next }
    /^[[:space:]]*id[[:space:]]*=[[:space:]]*"C-[0-9]+"/ { match($0, /C-[0-9]+/); id = substr($0, RSTART, RLENGTH); next }
    /^[[:space:]]*(statement|title)[[:space:]]*=/ {
      if (id == "") next
      key = $0; sub(/^[[:space:]]*/, "", key); sub(/[[:space:]]*=.*$/, "", key)
      val = $0; sub(/^[[:space:]]*(statement|title)[[:space:]]*=[[:space:]]*/, "", val)
      print id "|" key "\t" val
    }' "$1" | sort
}
fields "$LEDGER" >"$work/ours.tsv"
fields "$tmp"    >"$work/judge.tsv"
join -t "$(printf '\t')" -j1 "$work/ours.tsv" "$work/judge.tsv" \
  | awk -F'\t' '$2 != $3 { print $1 }' >"$work/drift.txt"
n_shared="$(join -t "$(printf '\t')" -j1 "$work/ours.tsv" "$work/judge.tsv" | wc -l | tr -d ' ')"

allowed=""
if [ -f "$AHEAD_FILE" ]; then
  allowed="$(grep -vE '^\s*(#|$)' "$AHEAD_FILE" | awk '{print $1}' | sort -u)"
  bad="$(echo "$allowed" | grep -vE '^C-[0-9]+$' || true)"
  if [ -n "$bad" ]; then
    echo "::error::$AHEAD_FILE has an entry that is not a contract id: $(echo "$bad" | tr '\n' ' ')"
    exit 2
  fi
fi

window() {
  local v="$1" at="$2" from
  from=$(( at > 24 ? at - 24 : 0 ))
  printf '%s' "${v:$from:80}"
}
first_diff() {
  local a="$1" b="$2" i=0 n
  n=${#a}
  [ ${#b} -lt "$n" ] && n=${#b}
  while [ "$i" -lt "$n" ] && [ "${a:$i:1}" = "${b:$i:1}" ]; do i=$((i + 1)); done
  echo "$i"
}
extends() {
  local l="${1%\"}" s="${2%\"}"
  [ ${#l} -gt ${#s} ] && [ "${l:0:${#s}}" = "$s" ]
}

violations=0
n_ahead_ok=0
seen_ids=""
while IFS= read -r key; do
  [ -z "$key" ] && continue
  id="${key%%|*}"; field="${key#*|}"
  o="$(grep -F "$key	" "$work/ours.tsv"  | head -1 | cut -f2-)"
  j="$(grep -F "$key	" "$work/judge.tsv" | head -1 | cut -f2-)"
  at="$(first_diff "$o" "$j")"
  if extends "$o" "$j"; then
    direction="almide ahead (this tree has ${#o} bytes, the judge ${#j}; the extra text is here)"
    remedy="land the wording in almide/als first (the judge is normative), then advance $PIN_FILE"
  elif extends "$j" "$o"; then
    direction="als ahead (the judge has ${#j} bytes, this tree ${#o}; the extra text is the judge's)"
    remedy="bring the wording here with the implementation PR, or list $id in $AHEAD_FILE while that PR is in flight"
  else
    direction="diverged (neither side is a prefix of the other; ours ${#o} bytes, judge ${#j})"
    remedy="reconcile in almide/als first (the judge is normative), then advance $PIN_FILE"
  fi
  case "$seen_ids" in *"$id "*) ;; *) seen_ids="$seen_ids$id ";; esac
  if grep -qxF "$id" <<<"$allowed"; then
    if extends "$j" "$o"; then
      echo "als-pin: $id.$field differs at byte $at — $direction — listed in $AHEAD_FILE, tolerated"
      n_ahead_ok=$((n_ahead_ok + 1))
      continue
    fi
    remedy="$remedy (the $AHEAD_FILE entry covers only text the JUDGE is ahead with)"
  fi
  echo "::error::$id.$field differs from the judge at pin ${pin:0:7} — $direction — $remedy"
  echo "  first difference at byte $at"
  echo "  ours : ...$(window "$o" "$at")..."
  echo "  judge: ...$(window "$j" "$at")..."
  violations=$((violations + 1))
done <"$work/drift.txt"

stale=0
for id in $allowed; do
  if ! grep -qE "^$id\|" "$work/drift.txt"; then
    echo "::error::$AHEAD_FILE lists $id as als-ahead but its statement and title match the judge at ${pin:0:7} — remove the stale entry (the list is shrink-only)"
    stale=$((stale + 1))
  fi
done

if [ "$violations" -gt 0 ] || [ "$stale" -gt 0 ]; then
  echo "als-pin FAILED: $violations drifted statement/title field(s) across $(echo "$seen_ids" | wc -w | tr -d ' ') id(s), $stale stale als-ahead entr(y/ies) (ids ours $n_ours, judge $n_judge at ${pin:0:7}; $n_shared shared fields compared)"
  exit 1
fi
echo "als-pin OK: $n_ours contract id(s) all present in the judge ledger at ${pin:0:7} (judge holds $n_judge); $n_shared shared statement/title field(s) byte-identical, $n_ahead_ok tolerated as als-ahead"
