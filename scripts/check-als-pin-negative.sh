#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

GATE="bash ${ALS_PIN_GATE:-scripts/check-als-pin.sh}"
LEDGER="docs/contracts/contracts.toml"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
pristine="$tmp/pristine.toml"
cp "$LEDGER" "$pristine"
: >"$tmp/no-allowance.txt"

id=$(grep -oE '^\s*id\s*=\s*"C-[0-9]+"' "$pristine" | grep -oE 'C-[0-9]+' | sed -n '1p')
[ -n "$id" ] || { echo "FAIL: no contract id in $LEDGER — the controls have no subject" >&2; exit 1; }
line_of() {
  awk -v id="$id" -v key="$1" '
    $0 ~ "^[[:space:]]*id[[:space:]]*=[[:space:]]*\"" id "\"" { on = 1; next }
    on && $0 ~ "^[[:space:]]*" key "[[:space:]]*=" { print NR; exit }' "$pristine"
}
stmt_line=$(line_of statement); title_line=$(line_of title)
[ -n "$stmt_line" ] && [ -n "$title_line" ] \
  || { echo "FAIL: $id has no statement/title line to forge" >&2; exit 1; }

append_at() {
  awk -v n="$1" -v add="$2" 'NR == n { sub(/"$/, ""); $0 = $0 add "\"" } { print }' "$pristine" >"$3"
}
divergent_at() {
  awk -v n="$1" 'NR == n { $0 = substr($0, 1, length($0) - 12) "DIVERGED-HERE" substr($0, length($0) - 4) } { print }' "$pristine" >"$2"
}
append_at "$stmt_line"  " FORGED EXTRA SENTENCE."  "$tmp/stmt-longer.toml"
append_at "$title_line" " (forged)"                "$tmp/title-longer.toml"
divergent_at "$stmt_line" "$tmp/stmt-diverged.toml"
awk -v id="$id" '
  /^[[:space:]]*\[\[contract\]\]/ { if (buf != "" && !drop) printf "%s", buf; buf = ""; drop = 0 }
  { buf = buf $0 "\n" }
  $0 ~ "^[[:space:]]*id[[:space:]]*=[[:space:]]*\"" id "\"" { drop = 1 }
  END { if (buf != "" && !drop) printf "%s", buf }' "$pristine" >"$tmp/judge-without-id.toml"
grep -qE "^\s*id\s*=\s*\"$id\"" "$tmp/judge-without-id.toml" \
  && { echo "FAIL: the id-removal forge did not remove $id" >&2; exit 1; }
printf '%s  forged in-flight allowance (negative control)\n' "$id" >"$tmp/allow-subject.txt"
other=$(grep -oE '^\s*id\s*=\s*"C-[0-9]+"' "$pristine" | grep -oE 'C-[0-9]+' | grep -vxF "$id" | sed -n '1p')
printf '%s  forged stale allowance (negative control)\n' "$other" >"$tmp/allow-other.txt"

run() {
  rc=0
  out=$(ALS_LEDGER="$1" OUR_LEDGER="$2" ALS_AHEAD="$3" $GATE 2>&1) || rc=$?
}
expect() {
  local desc="$1" want_rc="$2"; shift 2
  if [ "$rc" != "$want_rc" ]; then
    echo "FAIL: $desc — exit $rc, expected $want_rc" >&2; printf '%s\n' "$out" >&2; exit 1
  fi
  local needle
  for needle in "$@"; do
    case "$out" in *"$needle"*) ;; *) echo "FAIL: $desc — output does not name '$needle'" >&2; printf '%s\n' "$out" >&2; exit 1;; esac
  done
}
refute() {
  local desc="$1"; shift
  local needle
  for needle in "$@"; do
    case "$out" in *"$needle"*) echo "FAIL: $desc — output names '$needle' but must not" >&2; printf '%s\n' "$out" >&2; exit 1;; esac
  done
}

run "$pristine" "$pristine" "$tmp/no-allowance.txt"
expect "identical positive control" 0 "als-pin OK" "shared statement/title field(s) byte-identical"
case "$out" in *" 0 shared statement"*) echo "FAIL: positive control compared 0 fields" >&2; exit 1;; esac

run "$tmp/stmt-longer.toml" "$pristine" "$tmp/no-allowance.txt"
expect "judge statement longer (als ahead)" 1 "::error::$id.statement differs" "als ahead" "list $id in" "als-pin FAILED: 1 drifted"

run "$pristine" "$tmp/stmt-longer.toml" "$tmp/no-allowance.txt"
expect "our statement longer (almide ahead)" 1 "::error::$id.statement differs" "almide ahead" "land the wording in almide/als first"

run "$tmp/title-longer.toml" "$pristine" "$tmp/no-allowance.txt"
expect "judge title differs" 1 "::error::$id.title differs" "als ahead"
refute "judge title differs" "$id.statement"

run "$tmp/stmt-diverged.toml" "$pristine" "$tmp/no-allowance.txt"
expect "diverged statement" 1 "::error::$id.statement differs" "diverged (neither side is a prefix"

run "$tmp/stmt-longer.toml" "$pristine" "$tmp/allow-subject.txt"
expect "als-ahead drift listed in the allowance" 0 "als-pin OK" "$id.statement differs" "tolerated" "1 tolerated as als-ahead"

run "$pristine" "$tmp/stmt-longer.toml" "$tmp/allow-subject.txt"
expect "almide-ahead drift listed in the allowance" 1 "::error::$id.statement differs" "almide ahead" "covers only text the JUDGE is ahead with"
refute "almide-ahead drift listed in the allowance" "tolerated"

run "$tmp/stmt-longer.toml" "$pristine" "$tmp/allow-other.txt"
expect "stale allowance" 1 "lists $other as als-ahead but its statement and title match" "1 stale als-ahead"

run "$tmp/judge-without-id.toml" "$pristine" "$tmp/no-allowance.txt"
expect "id unknown to the judge" 1 "::error::$id is in" "not in the judge ledger" "id(s) unknown to the judge"

grep -q 'RFC-7386' "$pristine" \
  || { echo "FAIL: the committed ledger no longer cites RFC-7386 — the boundary-guard control has no false positive to hold" >&2; exit 1; }
awk -v n="$stmt_line" 'NR == n { sub(/"$/, ""); $0 = $0 " (see C-1063)\"" } { print }' "$pristine" >"$tmp/phantom.toml"
run "$tmp/phantom.toml" "$pristine" "$tmp/no-allowance.txt"
expect "phantom C-1063 in the judge" 1 "::error::judge@" ":$stmt_line: four-digit contract id C-1063" "phantom C-NNNN reference(s)"
refute "phantom C-1063 in the judge" "RFC-7386" "$id.statement differs"
run "$pristine" "$tmp/phantom.toml" "$tmp/no-allowance.txt"
expect "phantom C-1063 in our ledger" 1 "::error::$tmp/phantom.toml:$stmt_line: four-digit contract id C-1063" "1 phantom"

printf 'not-an-id  garbage\n' >"$tmp/allow-bad.txt"
run "$pristine" "$pristine" "$tmp/allow-bad.txt"
expect "malformed allowance entry" 2 "entry that is not a contract id"

echo "als-pin negative controls: 1 positive + 11 forged inputs all behaved (subject $id, stale-control $other)"
