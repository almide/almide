#!/usr/bin/env bash

set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LEDGER="$REPO/proofs/domain-edges.toml"
ALMIDE="${ALMIDE_BIN:-$REPO/target/release/almide}"
MEASURED=""
OWN_MEASURED=""

UPDATE=0
ONLY=""
SKIPS_ONLY=""
while [ $# -gt 0 ]; do
  case "$1" in
    --update)     UPDATE=1; shift ;;
    --only)       ONLY="$2"; shift 2 ;;
    --skips-only) SKIPS_ONLY=1; shift ;;
    --measured)   MEASURED="$2"; shift 2 ;;
    --selftest)   exec python3 "$REPO/tools/domain_edge_ledger.py" --selftest ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$MEASURED" ]; then
  if [ ! -x "$ALMIDE" ]; then
    echo "::error::$ALMIDE not built — run 'cargo build --release' first"
    exit 1
  fi
  OWN_MEASURED="$(mktemp -t domain-edges-XXXXXX.json)"
  MEASURED="$OWN_MEASURED"
  trap 'rm -f "$OWN_MEASURED"' EXIT
  echo "domain-edges: measuring${ONLY:+ (module $ONLY)}${SKIPS_ONLY:+ (skips only)} …"
  set +e
  python3 "$REPO/tools/domain_edge_matrix.py" \
    --json "$MEASURED" --almide "$ALMIDE" ${ONLY:+--only "$ONLY"} ${SKIPS_ONLY:+--skips-only} \
    | grep -E "^  (coverage|outside the public surface):|^domain-edges: wasm leg pinned"
  tool_rc=${PIPESTATUS[0]}
  set -e
  if [ "$tool_rc" -eq 2 ]; then
    echo "::error::domain-edges: could not pin the wasm leg (see above) — not measuring"
    exit 1
  fi
fi

LEDGER_ARGS=("$MEASURED" "$LEDGER")
[ "$UPDATE" -eq 1 ] && LEDGER_ARGS+=(--update)
[ -n "$ONLY" ] && LEDGER_ARGS+=(--only "$ONLY")
python3 "$REPO/tools/domain_edge_ledger.py" "${LEDGER_ARGS[@]}"
