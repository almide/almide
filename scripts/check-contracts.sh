#!/usr/bin/env bash
set -uo pipefail

export LC_ALL=C
cd "$(dirname "$0")/.." || { echo "::error::cannot cd to repo root"; exit 2; }

LEDGER="docs/contracts/contracts.toml"
FIXTURE_DIR="spec/wasm_cross"
DOC_DIR="docs/contracts"
CLASS_FILE="scripts/lib/contract-classes.txt"

[ -f "$LEDGER" ]      || { echo "::error::$LEDGER not found (run from repo root)"; exit 2; }
[ -d "$FIXTURE_DIR" ] || { echo "::error::$FIXTURE_DIR not found"; exit 2; }
[ -f "$CLASS_FILE" ]  || { echo "::error::$CLASS_FILE not found"; exit 2; }

CLASSES="$(grep -vE '^[[:space:]]*(#|$)' "$CLASS_FILE")"
CLASS_ALT="$(printf '%s' "$CLASSES" | paste -sd'|' -)"
FIXTURE_RANK="$(printf '%s\n' "$CLASSES" | grep -nxF 'fixture' | cut -d: -f1)"
FIXTURE_RANK=$((FIXTURE_RANK - 1))
class_rank() { printf '%s\n' "$CLASSES" | grep -nxF "$1" | cut -d: -f1 | awk '{print $1-1}'; }

fail=0
err() { fail=1; echo "::error::$*"; }

if ! python3 - "$LEDGER" <<'PY'
import sys, tomllib
try:
    with open(sys.argv[1], "rb") as f:
        tomllib.load(f)
except tomllib.TOMLDecodeError as e:
    print(f"::error::{sys.argv[1]} is not valid TOML: {e}")
    sys.exit(1)
PY
then
  err "$LEDGER must load with a real TOML reader (python3 tomllib) — the line-scanner below cannot see a malformed string"
fi

has() {
  case "${3:-}" in
    -E) grep -qE -- "$1" <<<"$2" ;;
    *)  grep -qxF -- "$1" <<<"$2" ;;
  esac
}

parse_ledger() {
  awk '
    function emit_meta() {
      if (id != "") print "META\t" id "\t" status "\t" (doc == "" ? "-" : doc) "\t" title "\t" stmt "\t" (since == "" ? "-" : since) "\t" (decl == "" ? "-" : decl) "\t" (refusal == "" ? "-" : refusal) "\t" (challenge == "" ? "-" : challenge)
    }
    function reset() { id=""; status=""; doc=""; title=0; stmt=0; since=""; decl=""; refusal=""; challenge="" }
    function arr(line,   v) {
      v=line; sub(/^[a-z]+[ \t]*=[ \t]*\[/,"",v); sub(/\][ \t]*(#.*)?$/,"",v)
      gsub(/"/,"",v); gsub(/[ \t]/,"",v); sub(/,$/,"",v); return v
    }
    BEGIN { reset(); in_stmt=0 }
    /'"'"''"'"''"'"'/ { in_stmt = !in_stmt; if (in_stmt) stmt=1; next }
    in_stmt { next }
    /^\[\[contract\]\]/ { emit_meta(); reset(); next }
    /^id[ \t]*=/      { v=$0; sub(/^id[ \t]*=[ \t]*"/,"",v); sub(/".*$/,"",v); id=v; next }
    /^status[ \t]*=/  { v=$0; sub(/^status[ \t]*=[ \t]*"/,"",v); sub(/".*$/,"",v); status=v; next }
    /^doc[ \t]*=/     { v=$0; sub(/^doc[ \t]*=[ \t]*"/,"",v); sub(/".*$/,"",v); doc=v; next }
    /^title[ \t]*=/     { title=1; next }
    /^statement[ \t]*=/ { stmt=1; next }
    /^since[ \t]*=/   { v=$0; sub(/^since[ \t]*=[ \t]*"/,"",v); sub(/".*$/,"",v); since=v; next }
    /^declaration[ \t]*=/ { v=$0; sub(/^declaration[ \t]*=[ \t]*"/,"",v); sub(/"[ \t]*(#.*)?$/,"",v); decl=v; next }
    /^refusal[ \t]*=/     { refusal=arr($0); next }
    /^challenge[ \t]*=/   { challenge=arr($0); next }
    /path[ \t]*=[ \t]*"/ {
      line=$0
      p=line; sub(/^.*path[ \t]*=[ \t]*"/,"",p); sub(/".*$/,"",p)
      c="-"; if (line ~ /class[ \t]*=[ \t]*"/) { c=line; sub(/^.*class[ \t]*=[ \t]*"/,"",c); sub(/".*$/,"",c) }
      nm="-"; if (line ~ /name[ \t]*=[ \t]*"/) { nm=line; sub(/^.*name[ \t]*=[ \t]*"/,"",nm); sub(/".*$/,"",nm) }
      n="-"; if (line ~ /[, {][ \t]*n[ \t]*=[ \t]*[0-9]/) { n=line; sub(/^.*[, {][ \t]*n[ \t]*=[ \t]*/,"",n); sub(/[^0-9].*$/,"",n) }
      print "EV\t" id "\t" p "\t" c "\t" nm "\t" n
      next
    }
    END { emit_meta() }
  ' "$LEDGER"
}

LEDGER_RECORDS="$(parse_ledger)"
META="$(printf '%s\n' "$LEDGER_RECORDS" | grep '^META' || true)"
EV="$(printf '%s\n' "$LEDGER_RECORDS" | grep '^EV' || true)"

ALL_IDS="$(printf '%s\n' "$META" | cut -f2 | grep . || true)"

while IFS=$'\t' read -r _tag id status doc title stmt since _decl _refusal _challenge; do
  [ -z "$id" ] && continue
  [ "$doc" = "-" ] && doc=""
  [ "$since" = "-" ] && since=""
  has '^C-[0-9]{3}$' "$id" -E || err "bad contract id '$id' (must match ^C-[0-9]{3}\$)"
  case "$status" in
    active|flagged-for-revision) ;;
    *) err "$id: status '$status' is not one of {active, flagged-for-revision}" ;;
  esac
  [ "$title" = "1" ] || err "$id: REQUIRED key 'title' is missing"
  [ "$stmt"  = "1" ] || err "$id: REQUIRED key 'statement' is missing"
  if [ -z "$since" ]; then
    err "$id: REQUIRED key 'since' is missing (the version the contract became normative)"
  elif ! has '^[0-9]+\.[0-9]+\.[0-9]+$' "$since" -E; then
    err "$id: since='$since' is not a MAJOR.MINOR.PATCH version"
  fi
  if [ "$doc" != "" ] && [ ! -f "$DOC_DIR/$doc" ]; then
    err "$id: doc='$doc' does not exist under $DOC_DIR/"
  fi
done <<< "$META"

dupes="$(printf '%s\n' "$ALL_IDS" | sort | uniq -d)"
if [ -n "$dupes" ]; then
  while IFS= read -r d; do [ -n "$d" ] && err "duplicate contract id $d"; done <<< "$dupes"
fi

while IFS=$'\t' read -r _tag id path class name n; do
  [ -z "$id" ] && continue
  has "^(${CLASS_ALT})$" "$class" -E || err "$id: class '$class' not one of {$(printf '%s' "$CLASSES" | paste -sd, -)}"
  if [ "$class" = "fuzz" ]; then
    if ! has '^[0-9]+$' "$n" -E || [ "${n:-0}" -lt 1 ]; then
      err "$id: class='fuzz' evidence ($path) requires n=<int >= 1> (got '$n')"
    fi
  fi
  if [ ! -f "$path" ]; then
    err "$id evidence path does not exist: $path"
    continue
  fi
  needs_name=0
  case "$path" in *.rs|*.lean|*.toml) needs_name=1 ;; esac
  case "$class" in fuzz|lean|exhaustive) needs_name=1 ;; esac
  if [ "$needs_name" -eq 1 ] && [ "$name" = "-" ]; then
    err "$id evidence $path requires a name= (class=$class / non-fixture file needs the unit to grep)"
    continue
  fi
  if [ "$name" != "-" ]; then
    case "$path" in
      *.rs)   grep -qE "fn[[:space:]]+${name}[[:space:]]*\(" "$path" || err "$id evidence '$name' (fn) not found in $path" ;;
      *.lean) grep -qE "(theorem|lemma|def)[[:space:]]+${name}\b" "$path" || err "$id evidence '$name' (theorem/def) not found in $path" ;;
      *.toml) grep -qE "routine = \"${name}\"" "$path" || err "$id evidence '$name' (routine) not found in $path" ;;
      *.almd) grep -qE "test[[:space:]]+\"${name}\"" "$path" || err "$id evidence '$name' (test) not found in $path" ;;
    esac
  fi
done <<< "$EV"

while IFS=$'\t' read -r _tag id status _doc; do
  [ -z "$id" ] && continue
  [ "$status" = "flagged-for-revision" ] && continue
  maxrank=-1
  while IFS=$'\t' read -r _t eid _p eclass _n _nn; do
    [ "$eid" = "$id" ] || continue
    r="$(class_rank "$eclass" 2>/dev/null)"; [ -z "$r" ] && r=-1
    [ "$r" -gt "$maxrank" ] && maxrank="$r"
  done <<< "$EV"
  if [ "$maxrank" -lt "$FIXTURE_RANK" ]; then
    err "$id is active but has no evidence of class >= fixture (by-construction/doc-only alone cannot certify observable behaviour; add a fixture or set status=flagged-for-revision)"
  fi
done <<< "$META"

fwd_edges() {
  while IFS=$'\t' read -r _tag id path _class _name _n; do
    case "$path" in
      "$FIXTURE_DIR"/*.almd) printf '%s\t%s\n' "$id" "$(basename "$path")" ;;
    esac
  done <<< "$EV"
}
FWD="$(fwd_edges | sort -u | grep . || true)"

CONTRACT_RE='^[[:space:]]*//[[:space:]]*@contract:[[:space:]]*C-[0-9]{3}([[:space:]]*,[[:space:]]*C-[0-9]{3})*[[:space:]]*$'
REV=""
for f in "$FIXTURE_DIR"/*.almd; do
  base="$(basename "$f")"
  line="$(grep -nE "$CONTRACT_RE" "$f" | head -1 || true)"
  if [ -z "$line" ]; then
    if grep -qE '@contract' "$f"; then
      err "$base has a malformed // @contract: header (must match: // @contract: C-NNN[, C-MMM])"
    else
      err "$base has no // @contract: header (every cross-target fixture must name the contract(s) it certifies)"
    fi
    continue
  fi
  ids="$(printf '%s' "$line" | sed -E 's/^[0-9]+://; s#^[[:space:]]*//[[:space:]]*@contract:##')"
  for cid in $(printf '%s' "$ids" | tr ',' ' '); do
    cid="$(printf '%s' "$cid" | tr -d '[:space:]')"
    [ -z "$cid" ] && continue
    if ! has "$cid" "$ALL_IDS"; then
      err "$base references $cid which is not in the ledger"
      continue
    fi
    REV="${REV}${cid}	${base}
"
  done
done
REV="$(printf '%s' "$REV" | sort -u | grep . || true)"

only_fwd="$(comm -23 <(printf '%s\n' "$FWD") <(printf '%s\n' "$REV"))"
only_rev="$(comm -13 <(printf '%s\n' "$FWD") <(printf '%s\n' "$REV"))"
if [ -n "$only_fwd" ]; then
  while IFS=$'\t' read -r id base; do
    [ -z "$id" ] && continue
    err "$id lists $base as evidence but $base does not declare $id in its // @contract: header (link must be symmetric)"
  done <<< "$only_fwd"
fi
if [ -n "$only_rev" ]; then
  while IFS=$'\t' read -r id base; do
    [ -z "$id" ] && continue
    err "$base declares $id but $id does not list $base as evidence (link must be symmetric)"
  done <<< "$only_rev"
fi

DIAG_DIR="tests/diagnostics"
FAMILIES_FILE="scripts/lib/dojo-families.txt"
[ -f "$FAMILIES_FILE" ] || err "$FAMILIES_FILE not found (the pinned Dojo family table)"
FAMILIES="$(grep -vE '^[[:space:]]*(#|$)' "$FAMILIES_FILE" 2>/dev/null || true)"

FWD_RF=""; FWD_CH=""
while IFS=$'\t' read -r _tag id _status _doc _title _stmt _since decl refusal challenge; do
  [ -z "$id" ] && continue
  if [ -n "$decl" ] && [ "$decl" != "-" ]; then
    dpath="${decl%%#*}"; dhead="${decl#*#}"
    if [ "$dpath" = "$decl" ] || [ -z "$dhead" ] || [ -z "$dpath" ]; then
      err "$id: declaration='$decl' must be '<repo-relative .md path>#<heading text>'"
    elif [ ! -f "$dpath" ]; then
      err "$id: declaration file '$dpath' does not exist"
    elif ! grep -qxF -- "## $dhead" "$dpath" && ! grep -qxF -- "### $dhead" "$dpath"; then
      err "$id: declaration heading '$dhead' not found in $dpath (renamed? re-point the link in the same PR)"
    fi
  fi
  if [ -n "$refusal" ] && [ "$refusal" != "-" ]; then
    for c in $(printf '%s' "$refusal" | tr ',' ' '); do
      case "$c" in
        "$DIAG_DIR"/*) ;;
        *) err "$id: refusal '$c' must be a $DIAG_DIR/<case> directory"; continue ;;
      esac
      if [ ! -d "$c" ]; then err "$id: refusal case '$c' does not exist"; continue; fi
      [ -f "$c/broken.almd" ] || err "$id: refusal case '$c' has no broken.almd (not a diagnostics case)"
      FWD_RF="${FWD_RF}${id}	${c}
"
    done
  fi
  if [ -n "$challenge" ] && [ "$challenge" != "-" ]; then
    for c in $(printf '%s' "$challenge" | tr ',' ' '); do
      if ! has '^dojo:[a-z0-9-]+$' "$c" -E; then err "$id: challenge '$c' must match dojo:<slug>"; continue; fi
      FWD_CH="${FWD_CH}${id}	${c}
"
    done
  fi
done <<< "$META"
FWD_RF="$(printf '%s' "$FWD_RF" | sort -u | grep . || true)"
FWD_CH="$(printf '%s' "$FWD_CH" | sort -u | grep . || true)"

REV_RF=""
for m in "$DIAG_DIR"/*/meta.toml; do
  [ -f "$m" ] || continue
  d="$(dirname "$m")"
  ids="$(grep -E '^[[:space:]]*contract[[:space:]]*=' "$m" | sed -E 's/^[^=]*=[[:space:]]*//; s/"//g; s/#.*$//' || true)"
  [ -z "$ids" ] && continue
  for cid in $(printf '%s' "$ids" | tr ',' ' '); do
    if ! has "$cid" "$ALL_IDS"; then err "$m names $cid which is not in the ledger"; continue; fi
    REV_RF="${REV_RF}${cid}	${d}
"
  done
done
REV_RF="$(printf '%s' "$REV_RF" | sort -u | grep . || true)"

REV_CH=""
while IFS=$'\t' read -r fam ids; do
  [ -z "$fam" ] && continue
  has '^dojo:[a-z0-9-]+$' "$fam" -E || err "$FAMILIES_FILE: bad family id '$fam' (must match dojo:<slug>)"
  for cid in $(printf '%s' "${ids:-}" | tr ',' ' '); do
    if ! has "$cid" "$ALL_IDS"; then err "$FAMILIES_FILE: $fam names $cid which is not in the ledger"; continue; fi
    REV_CH="${REV_CH}${cid}	${fam}
"
  done
done <<< "$FAMILIES"
REV_CH="$(printf '%s' "$REV_CH" | sort -u | grep . || true)"
fam_dupes="$(printf '%s\n' "$FAMILIES" | cut -f1 | grep . | sort | uniq -d || true)"
[ -n "$fam_dupes" ] && err "$FAMILIES_FILE: duplicate family row(s): $(printf '%s' "$fam_dupes" | paste -sd, -)"

while IFS=$'\t' read -r id c; do
  [ -z "$id" ] && continue
  err "$id lists $c as refusal but $c/meta.toml does not name $id back (add: contract = \"$id\")"
done <<< "$(comm -23 <(printf '%s\n' "$FWD_RF") <(printf '%s\n' "$REV_RF"))"
while IFS=$'\t' read -r id c; do
  [ -z "$id" ] && continue
  err "$c/meta.toml names $id but $id does not list $c in its refusal array (link must be symmetric)"
done <<< "$(comm -13 <(printf '%s\n' "$FWD_RF") <(printf '%s\n' "$REV_RF"))"
while IFS=$'\t' read -r id c; do
  [ -z "$id" ] && continue
  err "$id lists $c as challenge but the $c row of $FAMILIES_FILE does not name $id back"
done <<< "$(comm -23 <(printf '%s\n' "$FWD_CH") <(printf '%s\n' "$REV_CH"))"
while IFS=$'\t' read -r id c; do
  [ -z "$id" ] && continue
  err "$FAMILIES_FILE row $c names $id but $id does not list $c in its challenge array (link must be symmetric)"
done <<< "$(comm -13 <(printf '%s\n' "$FWD_CH") <(printf '%s\n' "$REV_CH"))"

dead_paths=0
while IFS= read -r cited; do
  [ -z "$cited" ] && continue
  [ -e "$cited" ] && continue
  parent="$(dirname "$cited")"
  [ -d "$parent" ] && continue
  err "cited path '$cited' lives under '$parent', which does not exist (retired subsystem?)"
  dead_paths=$((dead_paths + 1))
done <<< "$(grep -rhoE '(crates|runtime|stdlib|spec|tests|scripts|proofs)/[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)*\.(rs|almd|lean|toml|sh)' \
              "$LEDGER" "$FIXTURE_DIR"/*.almd 2>/dev/null | sort -u)"
[ "$dead_paths" -eq 0 ] && echo "cited-paths: every source path named in a statement or fixture header resolves to a live directory."

RESERVED_CANONICAL_LO=1
RESERVED_CANONICAL_HI=0
sorted_ids="$(printf '%s\n' "$ALL_IDS" | sort -u)"
n_contracts="$(printf '%s\n' "$sorted_ids" | grep -c . || true)"
maxnum="$(printf '%s\n' "$sorted_ids" | sed -E 's/^C-//' | sort -n | tail -1)"
maxnum="$((10#${maxnum:-0}))"
i=1
while [ "$i" -le "$maxnum" ]; do
  want="$(printf 'C-%03d' "$i")"
  if [ "$i" -ge "$RESERVED_CANONICAL_LO" ] && [ "$i" -le "$RESERVED_CANONICAL_HI" ]; then
    has "$want" "$sorted_ids" && err "$want is reserved to the canonical als ledger (#1544) — the copy must not mint inside C-${RESERVED_CANONICAL_LO}..C-${RESERVED_CANONICAL_HI}"
  else
    has "$want" "$sorted_ids" || err "coverage gap: $want is missing (C-001..C-$(printf '%03d' "$maxnum") must be contiguous)"
  fi
  i=$((i + 1))
done

MAX_FLAGGED=0
n_flagged="$(printf '%s\n' "$META" | awk -F'\t' '$3=="flagged-for-revision"' | grep -c . || true)"
n_active=$((n_contracts - n_flagged))
if [ "$n_flagged" -gt "$MAX_FLAGGED" ]; then
  err "flagged-for-revision count $n_flagged exceeds the ratchet ceiling $MAX_FLAGGED — a new behaviour must ship an active contract + a fixture (see docs/contracts/README.md)"
fi

n_fixtures="$(ls "$FIXTURE_DIR"/*.almd 2>/dev/null | grep -c . || true)"
n_with_header="$(grep -lE "$CONTRACT_RE" "$FIXTURE_DIR"/*.almd 2>/dev/null | grep -c . || true)"
echo "----"
echo "evidence by class:"
printf '%s\n' "$CLASSES" | while IFS= read -r cls; do
  cnt="$(printf '%s\n' "$EV" | awk -F'\t' -v c="$cls" '$4==c' | grep -c . || true)"
  printf '  %-16s %s\n' "$cls" "$cnt"
done

ALS_DIR="docs/specs/als"
if [ -d "$ALS_DIR" ]; then
  missing_spec="$(awk '
    /'"'"''"'"''"'"'/ { in_stmt = !in_stmt; next }
    in_stmt { next }
    /^\[\[contract\]\]/ { if (id != "" && !has) print id; id=""; has=0; next }
    /^id[ \t]*=/   { v=$0; sub(/^id[ \t]*=[ \t]*"/,"",v); sub(/".*$/,"",v); id=v; next }
    /^spec[ \t]*=/ { has=1; next }
    END { if (id != "" && !has) print id }
  ' "$LEDGER")"
  if [ -n "$missing_spec" ]; then
    for cid in $missing_spec; do
      echo "::error::contract $cid has NO spec key — every contract must cite its ALS section (#565)"
    done
    fail=1
  fi

  specd="$(grep -E '^spec[ \t]*=' "$LEDGER" | sed -E 's/^spec[ \t]*=[ \t]*"([^"]+)".*/\1/' | sort -u)"
  n_specd=0
  for sec in $specd; do
    n_specd=$((n_specd + 1))
    if ! grep -qE "^## $sec( |$)" "$ALS_DIR"/*.md; then
      echo "::error::contract spec key '$sec' has NO normative section (## $sec) under docs/specs/als/"
      fail=1
    fi
  done
  echo "spec-keying: $n_specd distinct ALS section(s) referenced; all resolve."

  n_orphan=0
  for sec in $(grep -hoE '^## ALS-[A-Z0-9]+' "$ALS_DIR"/*.md | sed 's/^## //' | sort -u); do
    if ! has "$sec" "$specd"; then
      echo "::error::ALS section '$sec' is cited by NO contract — every normative section needs >=1 [[contract]] with spec = \"$sec\" (see #565)"
      n_orphan=$((n_orphan + 1))
      fail=1
    fi
  done
  [ "$n_orphan" -eq 0 ] && echo "spec-coverage: every normative ALS section is cited by >=1 contract."
fi

bash scripts/gen-claims.sh --check || fail=1

if ! bash docs/contracts/generate-conformance.sh 2>/dev/null | diff -q - docs/contracts/conformance.md >/dev/null; then
  err "docs/contracts/conformance.md is stale — run: bash docs/contracts/generate-conformance.sh > docs/contracts/conformance.md"
fi

if ! bash docs/contracts/generate-readme.sh 2>/dev/null | diff -q - docs/contracts/README.md >/dev/null; then
  err "docs/contracts/README.md is stale — run: bash docs/contracts/generate-readme.sh > docs/contracts/README.md"
fi

if [ "$fail" -ne 0 ]; then
  echo "::error::contract-ledger gate FAILED — see messages above."
  exit 1
fi
echo "contract-ledger: OK — $n_contracts contracts (active=$n_active, flagged=$n_flagged / ceiling $MAX_FLAGGED)."
echo "  fixtures: $n_with_header/$n_fixtures carry a // @contract: header; bidirectional links symmetric."
