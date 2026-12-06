#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORKFLOW="$ROOT/.github/workflows/history-replay-nightly.yml"
RULES="path acquire view release"

table() {
  cat <<'EOF'
1786-closure-call-borrowed-arg.record-kept	acquire
2133-variant-case-payload-without-share	acquire
2397-fused-fold-borrowed-result	acquire
2398-list-update-borrowed-result	acquire
2613-cell-occupant-stored-without-share.record-kept	acquire
1909-from-bytes-additive-fit-test	path
2474-copy-within-additive-fit-test	path
2475-slice-rows-without-start-floor	path
2685-list-take-drop-insert-byte-product	path
4476-call-rebinds-global-read-earlier	view
2395-value-keys-without-tag-test	none
3538-payload-copy-without-credit	none
EOF
}

expected() { table | awk -F'\t' -v n="$1" '$1 == n { print $2 }'; }

judge() {
  local name="$1" log="$2" want ran differ r told nottold bad=0 any=0
  want="$(expected "$name")"
  [ -n "$want" ] || { echo "FAIL $name: not a replay of the table"; return 1; }
  [ -f "$log" ] || { echo "FAIL $name: no log at $log"; return 1; }
  ran="$(grep -cF -- "== $name (" "$log" || true)"
  ran=$(( ran - $(grep -F -- "== $name (" "$log" | grep -cF 'the patch no longer applies' || true) ))
  if [ "$ran" -le 0 ]; then
    echo "FAIL $name: no replay ran to its verdicts ($(grep -F -- "== $name" "$log" | head -n 2 | cut -c1-200 | tr '\n' ' '))"
    return 1
  fi
  differ="$(grep -cF 'module: bytes DIFFER from unpatched' "$log" || true)"
  if [ "$differ" -ne "$ran" ]; then
    echo "FAIL $name: $ran replay(s) ran, the bug changed the module in $differ"
    bad=1
  fi
  base="$(grep -cF -- "UNPATCHED $name: sha256 " "$log" || true)"
  if [ "$base" -ne "$ran" ]; then
    echo "FAIL $name: $ran replay(s) ran, $base said which unpatched module it compared with"
    bad=1
  fi
  bases="$(grep -F -- "UNPATCHED $name: sha256 " "$log" | awk '{ print $4 }' | sort -u | wc -l | tr -d ' ')"
  if [ "$bases" -gt 1 ]; then
    echo "FAIL $name: its replays compared with $bases different unpatched modules (one was not emitted by the unpatched compiler)"
    bad=1
  fi
  for r in $RULES; do
    told="$(grep -cF -- "VERDICT $name: the $r rule tells them apart" "$log" || true)"
    nottold="$(grep -cF -- "VERDICT $name: the $r rule does not tell them apart" "$log" || true)"
    if [ $(( told + nottold )) -ne "$ran" ]; then
      echo "FAIL $name: the $r rule gave a verdict for $(( told + nottold )) of $ran replay(s)"
      bad=1
    fi
    [ "$told" -gt 0 ] && any=1
    if [ "$r" = "$want" ] && [ "$told" -ne "$ran" ]; then
      echo "FAIL $name: the $r rule no longer tells the module with the bug from the unpatched one ($told of $ran)"
      bad=1
    fi
    if [ "$want" = none ] && [ "$told" -gt 0 ]; then
      echo "FAIL $name: the $r rule now tells them apart; say so in the table of scripts/check-history-replay-path-rule.sh"
      bad=1
    fi
  done
  [ "$bad" -eq 0 ] || return 1
  if [ "$want" = none ]; then
    echo "ok   $name: ran to its verdicts; no rule tells it apart (as the table says)"
  else
    echo "ok   $name: the $want rule tells the module with the bug from the unpatched one"
  fi
}

case "${1:-}" in
applies)
  fail=0
  cd "$ROOT" || exit 2
  while IFS=$'\t' read -r name want; do
    issue="${name%%-*}"
    repro="$(ls proofs/fixtures/heap-check/reinject/"$issue"-*.almd 2>/dev/null | head -n 1)"
    [ -f "$repro" ] || { echo "FAIL $name: no reproduction (proofs/fixtures/heap-check/reinject/$issue-*.almd)"; fail=1; }
    ok=0; found=0
    for p in "proofs/fixtures/heap-check/reinject/$name.patch" "proofs/fixtures/history-replay/$name.patch"; do
      [ -f "$p" ] || continue
      found=1
      git apply --check "$p" 2>/dev/null && ok=1
    done
    if [ "$found" -eq 0 ]; then echo "FAIL $name: no patch"; fail=1
    elif [ "$ok" -eq 0 ]; then echo "FAIL $name: its patch no longer applies — regenerate it from the fix's current code"; fail=1
    else echo "ok   $name: applies ($want)"; fi
  done < <(table)
  if [ -f "$WORKFLOW" ]; then
    want_names="$(table | cut -f1 | sort)"
    have_names="$(sed -n 's/^ *- \([0-9][0-9]*-[A-Za-z0-9.-]*\) *$/\1/p' "$WORKFLOW" | sort)"
    if [ "$want_names" != "$have_names" ]; then
      echo "FAIL the matrix of ${WORKFLOW#"$ROOT"/} does not list the table's replays, each once:"
      diff <(echo "$want_names") <(echo "$have_names") | sed 's/^/    /'
      fail=1
    else
      echo "ok   the workflow's matrix lists the table's $(table | wc -l | tr -d ' ') replays"
    fi
  else
    echo "FAIL no workflow at ${WORKFLOW#"$ROOT"/}"; fail=1
  fi
  [ "$fail" -eq 0 ] && echo "history-replay: every replay's patch applies; $(table | awk -F'\t' '$2 != "none"' | wc -l | tr -d ' ') of $(table | wc -l | tr -d ' ') are to be told apart"
  exit "$fail"
  ;;

replay)
  name="${2:?replay <name> <out-dir>}"
  out="${3:?replay <name> <out-dir>}"
  [ -n "$(expected "$name")" ] || { echo "FAIL $name: not a replay of the table"; exit 1; }
  mkdir -p "$out" || exit 2
  ONLY="$name" bash "$ROOT/scripts/probe-replay-path-rule.sh" "$out" 2>&1 | tee "$out/replay.log"
  rc="${PIPESTATUS[0]}"
  [ "$rc" -eq 0 ] || { echo "FAIL $name: the replay itself failed (exit $rc)"; exit 1; }
  judge "$name" "$out/replay.log"
  ;;

judge)
  judge "${2:?judge <name> <log>}" "${3:?judge <name> <log>}"
  ;;

selftest)
  if [ -n "${2:-}" ]; then d="$2"; mkdir -p "$d" || exit 2
  else d="$(mktemp -d)"; trap 'rm -rf "$d"' EXIT; fi
  A=1786-closure-call-borrowed-arg.record-kept
  N=2395-value-keys-without-tag-test
  log() {
    echo "== $1 (proofs/fixtures/history-replay/$1.patch) on proofs/fixtures/heap-check/reinject/x.almd"
    echo "   UNPATCHED $1: sha256 ${4:-0123456789ab}, emitted by the producer kept from before any patch"
    if [ "$3" = DIFFER ]; then echo "   module: bytes DIFFER from unpatched"; else echo "   module: same bytes as unpatched"; fi
    for r in $RULES; do
      if [ "$r" = "$2" ]; then echo "   VERDICT $1: the $r rule tells them apart: 4 frame(s) accepted in the unpatched module, 0 in the defect module"
      else echo "   VERDICT $1: the $r rule does not tell them apart (frames accepted: unpatched 7 of 7, defect 7 of 7)"; fi
    done
  }
  fail=0
  must() {
    if judge "$3" "$4" > "$d/out" 2>&1; then got=pass; else got=fail; fi
    if [ "$got" = "$1" ]; then echo "ok   selftest: $2 -> $got"
    else echo "FAIL selftest: $2 -> $got, expected $1"; sed 's/^/    /' "$d/out"; fail=1; fi
  }
  log "$A" acquire DIFFER > "$d/good";                 must pass "an honest log of a replay told apart" "$A" "$d/good"
  log "$N" - DIFFER > "$d/good-none";                  must pass "an honest log of a replay no rule tells apart" "$N" "$d/good-none"
  log "$A" - DIFFER > "$d/lost";                       must fail "the named rule no longer tells them apart" "$A" "$d/lost"
  log "$A" path DIFFER > "$d/other";                   must fail "another rule tells them apart, the named one does not" "$A" "$d/other"
  log "$A" acquire same > "$d/same";                   must fail "the bug did not change the module" "$A" "$d/same"
  echo "== $A (proofs/fixtures/history-replay/$A.patch): the patch no longer applies" > "$d/stale"
                                                       must fail "the patch no longer applies" "$A" "$d/stale"
  : > "$d/empty";                                      must fail "an empty log" "$A" "$d/empty"
  log "$A" acquire DIFFER | grep -v 'the view rule' > "$d/short"
                                                       must fail "a rule gave no verdict" "$A" "$d/short"
  log "$N" path DIFFER > "$d/promote";                 must fail "a replay marked none is told apart" "$N" "$d/promote"
  log "${A%.record-kept}.record-dropped" acquire DIFFER > "$d/sibling"
                                                       must fail "the log is of another replay of the same bug" "$A" "$d/sibling"
  { echo "== $A (proofs/fixtures/heap-check/reinject/$A.patch): the patch no longer applies"; log "$A" acquire DIFFER; } > "$d/second"
                                                       must pass "one of two patches of the name no longer applies, the other replays" "$A" "$d/second"
  { log "$A" acquire DIFFER; log "$A" acquire DIFFER; } > "$d/twice"
                                                       must pass "two patches of the name, both replayed against the same unpatched module" "$A" "$d/twice"
  { log "$A" acquire DIFFER; log "$A" acquire DIFFER ba3df48fd5ba; } > "$d/stale-binary"
                                                       must fail "the second replay compared with another unpatched module" "$A" "$d/stale-binary"
  log "$A" acquire DIFFER | grep -v 'UNPATCHED' > "$d/unnamed"
                                                       must fail "a replay does not say which unpatched module it compared with" "$A" "$d/unnamed"
  [ "$fail" -eq 0 ] && echo "history-replay selftest: the judge refuses every forged log"
  exit "$fail"
  ;;

*)
  echo "usage: scripts/check-history-replay-path-rule.sh applies | replay <name> <out-dir> | judge <name> <log> | selftest [<dir>]" >&2
  exit 2
  ;;
esac
