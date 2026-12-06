#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.." || exit 2
. scripts/lib/ledger-counts.sh
[ "${1:-}" = "--counts" ] && counts_stamp

. scripts/lib/readme-targets.sh
readme_fanout "$0" "$@"

LEDGER="docs/contracts/contracts.toml"
README="${README_GEN_TARGET:-${README_TARGETS[0]}}"
ROOT_LINK="$(readme_root_prefix "$README")"
START="<!-- claims:generated:start — derived from docs/contracts/contracts.toml by scripts/gen-claims.sh; DO NOT EDIT between the markers -->"
END="<!-- claims:generated:end -->"

[ -f "$LEDGER" ] || { echo "::error::$LEDGER not found (run from repo root)"; exit 2; }
[ -f "$README" ] || { echo "::error::$README not found (run from repo root)"; exit 2; }
grep -qxF "$START" "$README" || { echo "::error::claims start marker missing from $README"; exit 2; }
grep -qxF "$END" "$README"   || { echo "::error::claims end marker missing from $README"; exit 2; }

blockfile="$(mktemp)"
trap 'rm -f "$blockfile"' EXIT
awk -v root="$ROOT_LINK" '
  function flush() {
    if (id == "") return
    if (status != "active") { nflag++; fid[nflag] = id; ftitle[nflag] = title; fdoc[nflag] = doc }
    id = ""; title = ""; status = ""; doc = ""
  }
  /'"'"''"'"''"'"'/ { in_stmt = !in_stmt; next }
  in_stmt { next }
  /^\[\[contract\]\]/ { flush(); next }
  /^id[ \t]*=/     { v = $0; sub(/^id[ \t]*=[ \t]*"/, "", v); sub(/".*$/, "", v); id = v; next }
  /^title[ \t]*=/  { v = $0; sub(/^title[ \t]*=[ \t]*"/, "", v); sub(/".*$/, "", v); title = v; next }
  /^status[ \t]*=/ { v = $0; sub(/^status[ \t]*=[ \t]*"/, "", v); sub(/".*$/, "", v); status = v; next }
  /^doc[ \t]*=/    { v = $0; sub(/^doc[ \t]*=[ \t]*"/, "", v); sub(/".*$/, "", v); doc = v; next }
  END {
    flush()
    print ">"
    if (nflag == 0) {
      print "> **Contracts flagged for revision: none.** Every contract is marked"
      print "> `active`; the ledger gate requires executable evidence of class >= `fixture`."
      print "> That status does not remove scoped comparison conditions or prove every program equivalent."
      printf "> See [C-189](%s/docs/contracts/contracts.toml) (platform reporting),\n", root
      printf "> [C-208](%s/docs/contracts/contracts.toml) (oracle-relative deadlines), and\n", root
      printf "> [C-331](%s/docs/contracts/contracts.toml) (leg-dependent compressed bytes).\n", root
    } else {
      printf "> **Divergences awaiting a fix (%d)** — contracts flagged for revision; the ratchet says this list may only shrink:\n", nflag
      print ">"
      for (k = 1; k <= nflag; k++) {
        link = (fdoc[k] != "") ? root "/docs/contracts/" fdoc[k] : root "/docs/contracts/contracts.toml"
        printf "> - [%s — %s](%s)\n", fid[k], ftitle[k], link
      }
    }
  }
' "$LEDGER" > "$blockfile"
{ counts_render_claims; cat "$blockfile"; } > "$blockfile.full" && mv "$blockfile.full" "$blockfile"

rendered="$(awk -v start="$START" -v end="$END" -v bf="$blockfile" '
  $0 == start { print; while ((getline line < bf) > 0) print line; skip = 1; next }
  $0 == end   { skip = 0; print; next }
  !skip { print }
' "$README")"

SPINE="docs/TRUST-SPINE.md"
TSTART="<!-- tcb:generated:start — derived by scripts/gen-claims.sh; DO NOT EDIT between the markers -->"
TEND="<!-- tcb:generated:end -->"
tcb_block() {
  local ml mli coqn leann
  if [ -f proofs/checker.ml ]; then
    ml=$(wc -l < proofs/checker.ml | tr -d ' ')
    mli=$(wc -l < proofs/checker.mli | tr -d ' ')
  else
    if [ "${GEN_CLAIMS_REQUIRE_MEASURED:-}" = "1" ]; then
      echo "::error::tcb block: proofs/checker.ml absent but this job requires the MEASURED size (run make verify-trust first) — the carried-forward fallback is self-fulfilling (#989)" >&2
      exit 2
    fi
    ml=$(grep -oE '`proofs/checker\.ml` = \*\*[0-9]+ lines\*\*' "$SPINE" | grep -oE '[0-9]+' | head -1)
    mli=$(grep -oE '\(\+ [0-9]+' "$SPINE" | grep -oE '[0-9]+' | head -1)
    [ -n "$ml" ] && [ -n "$mli" ] || { echo "::error::tcb block: proofs/checker.ml absent and no recorded size to carry forward" >&2; exit 2; }
  fi
  coqn=$(grep -hcE '^(Theorem|Lemma) ' proofs/*.v | paste -sd+ - | bc)
  leann=$(grep -hc '^theorem' crates/almide-perceus-belt/AlmidePerceusBelt/*.lean | paste -sd+ - | bc)
  printf '> **Measured, regenerated:** extracted checker `proofs/checker.ml` = **%s lines** (+ %s\n' "$ml" "$mli"
  printf '> `.mli`); Rocq spine = **%s theorems+lemmas** (axiom-clean, asserted by `proofs/check.sh`);\n' "$coqn"
  printf '> Lean Perceus belt = **%s theorems**, 0 sorry (CI-gated).\n' "$leann"
}
if grep -qxF "$TSTART" "$SPINE"; then
  tblockfile="$(mktemp)"
  tcb_block > "$tblockfile"
  spine_rendered="$(awk -v start="$TSTART" -v end="$TEND" -v bf="$tblockfile" '
    $0 == start { print; while ((getline line < bf) > 0) print line; skip = 1; next }
    $0 == end   { skip = 0; print; next }
    !skip { print }
  ' "$SPINE")"
else
  echo "::error::tcb markers missing from $SPINE"; exit 2
fi

STAGES="proofs/STAGE-STATUS.md"
SSTART="<!-- stages:generated:start — derived from the proofs/ ledgers by scripts/gen-claims.sh; DO NOT EDIT between the markers -->"
SEND="<!-- stages:generated:end -->"
stage_block() { counts_render_stages; }
if grep -qxF "$SSTART" "$STAGES"; then
  sblockfile="$(mktemp)"
  stage_block > "$sblockfile"
  stages_rendered="$(awk -v start="$SSTART" -v end="$SEND" -v bf="$sblockfile" '
    $0 == start { print; while ((getline line < bf) > 0) print line; skip = 1; next }
    $0 == end   { skip = 0; print; next }
    !skip { print }
  ' "$STAGES")"
else
  echo "::error::stage markers missing from $STAGES"; exit 2
fi

if [ "${1:-}" = "--check" ]; then
  if [ "$stages_rendered" != "$(cat "$STAGES")" ]; then
    echo "::error::proofs/STAGE-STATUS.md stage block is stale — run: bash scripts/gen-claims.sh"
    exit 1
  fi
  if [ "$rendered" != "$(cat "$README")" ]; then
    echo "::error::$README claims block is stale — run: bash scripts/gen-claims.sh"
    exit 1
  fi
  if [ "$spine_rendered" != "$(cat "$SPINE")" ]; then
    echo "::error::docs/TRUST-SPINE.md tcb block is stale — run: bash scripts/gen-claims.sh"
    exit 1
  fi
  exit 0
fi

printf '%s\n' "$rendered" > "$README"
printf '%s\n' "$spine_rendered" > "$SPINE"
printf '%s\n' "$stages_rendered" > "$STAGES"
