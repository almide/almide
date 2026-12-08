#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || exit 2
BIN="${ALMIDE_BIN:-target/release/almide}"
[ -x "$BIN" ] || { echo "::error::ALMIDE_BIN not executable: $BIN (cargo build --release)"; exit 2; }

registered="$("$BIN" switches | awk '{sub(/=value$/, "", $1); print $1}' | sort -u)"
[ -n "$registered" ] || { echo "::error::\`$BIN switches\` listed nothing"; exit 2; }

fail=0

rs_names="$(git ls-files '*.rs' | grep -v '^crates/almide-base/src/env\.rs$' \
  | xargs grep -hoE '"ALMIDE_[A-Z0-9_]*[A-Z0-9]"' 2>/dev/null | tr -d '"' | sort -u)"
sh_names="$(git ls-files '*.sh' '*.yml' '*.yaml' \
  | xargs grep -hoE '(^|[^A-Za-z0-9_$])(ALMIDE_[A-Z0-9_]+)=|\$\{?ALMIDE_[A-Z0-9_]+|^[[:space:]]*ALMIDE_[A-Z0-9_]+:' 2>/dev/null \
  | grep -oE 'ALMIDE_[A-Z0-9_]+' | sort -u)"
almd_names="$(git ls-files 'stdlib/*.almd' \
  | xargs grep -hoE 'env\.get\("ALMIDE_[A-Z0-9_]+"\)' 2>/dev/null | grep -oE 'ALMIDE_[A-Z0-9_]+' | sort -u)"
py_names="$(git ls-files '*.py' \
  | xargs grep -hoE 'environ[^"]*"ALMIDE_[A-Z0-9_]+"' 2>/dev/null | grep -oE 'ALMIDE_[A-Z0-9_]+' | sort -u)"

spelled="$(printf '%s\n%s\n%s\n%s\n' "$rs_names" "$sh_names" "$almd_names" "$py_names" | sed '/^$/d' | sort -u)"
unregistered="$(comm -23 <(echo "$spelled") <(echo "$registered"))"
if [ -n "$unregistered" ]; then
  echo "::error::ALMIDE_* name(s) spelled in the tree but not in almide_base::env::SWITCHES (crates/almide-base/src/env.rs):"
  for n in $unregistered; do
    echo "  + $n"
    git grep -n --max-count=1 -e "$n" -- '*.rs' '*.sh' '*.yml' '*.yaml' 'stdlib/*.almd' '*.py' | head -3 | sed 's/^/      /'
  done
  fail=1
fi
unspelled="$(comm -13 <(echo "$spelled") <(echo "$registered"))"
if [ -n "$unspelled" ]; then
  echo "::error::registered switch(es) nothing in the tree spells — retire the row or spell the read:"
  echo "$unspelled" | sed 's/^/  - /'
  fail=1
fi

direct="$(git ls-files 'crates/*/src/*.rs' 'src/*.rs' \
  | grep -vE '^(crates/almide-rt-core/|crates/almide-base/src/env\.rs$)' \
  | xargs grep -nE '(std::env|(^|[^A-Za-z0-9_:])env)::(var|var_os)\("ALMIDE_' 2>/dev/null || true)"
if [ -n "$direct" ]; then
  echo "::error::direct std::env read(s) of an ALMIDE_* switch in the compiler proper — read through almide_base::env::flag / var:"
  echo "$direct" | sed 's/^/  /'
  fail=1
fi

if [ "$fail" = 0 ]; then
  echo "env-switches OK: $(echo "$registered" | wc -l | tr -d ' ') registered switch(es), every spelled name registered, no direct reads in the compiler proper"
fi
exit "$fail"
