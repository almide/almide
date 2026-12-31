#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
export PATH="/opt/homebrew/bin:$PATH"
cd "$(dirname "$0")/.." || exit 2

OUT="proofs/corpus-weights.txt"
MANIFEST="crates/almide-spine/tests/golden/spec-run-manifest.txt"
COLUMNS="run_parity interp build"
ARTIFACT_PATTERN="corpus-shard-*"

gh_escape_flag() {
  # shellcheck disable=SC2086
  if [[ "$(gh $1 --help 2>&1)" == *--allow-escape-sequences* ]]; then
    echo "--allow-escape-sequences"
  fi
}

# shellcheck source=lib/latest-built-develop-run.sh
. "$(dirname "$0")/lib/latest-built-develop-run.sh"
latest_green_develop() {
  latest_built_develop 'Test Rust \\(solo ' '^Cargo test \\(solo '
}

render() {
  local dir="$1" measured="${2:-local — $(uname -s)/$(uname -m), $(nproc 2>/dev/null || sysctl -n hw.ncpu) cpus}"
  local col stems tmp
  tmp="$(mktemp -d)"
  for col in $COLUMNS; do
    find "$dir" -path '*/weights/*' -name "$col.*.txt" | sort | xargs cat > "$tmp/$col.txt" 2>/dev/null
    if [ ! -s "$tmp/$col.txt" ]; then
      echo "::error::no weights/$col.*.txt under $dir — the gate that records that column did not run, or the recordings predate #2502's weights/ layout" >&2
      return 1
    fi
  done
  dir="$tmp"
  stems="$(
    { for f in spec/wasm_cross/*.almd; do basename "$f" .almd; done
      grep -v '^[[:space:]]*#' "$MANIFEST" | grep -v '^[[:space:]]*$' | cut -f3 | xargs -n1 basename | sed 's/\.almd$//'
      for col in $COLUMNS; do cut -f1 "$dir/$col.txt"; done
    } | sort -u
  )"
  {
    echo "# corpus-weights — measured wall (ms) of every spec/wasm_cross fixture per"
    echo "# corpus gate (#2457). ALMIDE_CORPUS_SHARD=k/N reads ONE column (which one,"
    echo "# per gate: crates/almide-corpus/src/lib.rs, weight_column) and slices the"
    echo "# sorted corpus by LPT over it, so the N shards' walls are balanced instead"
    echo "# of the heavy tail landing on one residue class. A stem with an empty cell"
    echo "# takes the column's MEDIAN — a stale table cannot exclude a fixture, and"
    echo "# scripts/ci-corpus-shards.sh --coverage proves the union regardless."
    echo "#"
    echo "# The absolute values are one machine's and only the ratios are used — but"
    echo "# the RATIOS are one machine's too (#2502): a Mac-measured table predicted"
    echo "# run_parity 93 / 93 s per half and split the runner 479 / 1096 s. This"
    echo "# table must therefore be a CI measurement; \`# measured-on:\` says which run"
    echo "# it came from, and the weekly ratchet only judges a table that says \`ci\`."
    echo "# Refresh: bash scripts/gen-corpus-weights.sh --from-ci [run-id]"
    echo "# measured-on: $measured"
    printf '# columns:\tstem'
    for col in $COLUMNS; do printf '\t%s' "$col"; done
    echo
    while IFS= read -r stem; do
      printf '%s' "$stem"
      for col in $COLUMNS; do
        printf '\t%s' "$(awk -F'\t' -v s="$stem" '$1 == s { print $2; exit }' "$dir/$col.txt")"
      done
      echo
    done <<<"$stems"
  } > "$OUT"
  echo "wrote $OUT: $(grep -vc '^#' "$OUT") row(s), measured-on: $measured"
  local i=1
  for col in $COLUMNS; do
    i=$((i + 1))
    printf '  %-10s %5s measured, %8s ms summed, top: %s\n' "$col" \
      "$(awk -F'\t' -v c="$i" '!/^#/ && $c != "" { n++ } END { print n + 0 }' "$OUT")" \
      "$(awk -F'\t' -v c="$i" '!/^#/ && $c != "" { s += $c } END { print s + 0 }' "$OUT")" \
      "$(awk -F'\t' -v c="$i" '!/^#/ && $c != "" { print $1 "\t" $c }' "$OUT" | sort -t$'\t' -k2,2nr | head -3 | awk -F'\t' '{ printf "%s=%s ", $1, $2 }')"
  done
}

case "${1:-}" in
  --render)
    [ $# -ge 2 ] || { echo "usage: $0 --render <dir> [measured-on]" >&2; exit 2; }
    render "$2" "${3:-}"
    ;;
  --from-ci)
    VIEW_ESC=$(gh_escape_flag "run view")
    RUN_ID="${2:-}"
    if [ -z "$RUN_ID" ]; then
      RUN_ID="$(latest_green_develop)" || exit 2
      echo "using the latest green develop ci.yml run with solo jobs: $RUN_ID"
    fi
    # shellcheck disable=SC2086
    meta="$(gh run view $VIEW_ESC "$RUN_ID" --json headSha,headBranch,createdAt --jq '[.headSha[0:9], .headBranch, (.createdAt|split("T")[0])] | @tsv')" || exit 2
    IFS=$'\t' read -r sha branch created <<<"$meta"
    dir="$(mktemp -d)"
    if ! gh run download "$RUN_ID" -p "$ARTIFACT_PATTERN" -D "$dir"; then
      echo "::error::no $ARTIFACT_PATTERN artifacts on run $RUN_ID — they expire (retention-days in .github/workflows/ci.yml); pick a newer run, or re-run the solo jobs" >&2
      exit 1
    fi
    n_legs="$(find "$dir" -path '*/weights/*' -name '*.txt' | wc -l | tr -d ' ')"
    echo "downloaded $n_legs weight file(s) from run $RUN_ID ($sha on $branch, $created)"
    render "$dir" "ci — run $RUN_ID ($sha on $branch, $created), ubuntu-latest 4 cpus" || exit 1
    echo "commit $OUT; the next develop run's solo jobs are sliced by it"
    ;;
  --check)
    API_ESC=$(gh_escape_flag api)
    VIEW_ESC=$(gh_escape_flag "run view")
    RUN_ID="${2:-}"
    if [ -z "$RUN_ID" ]; then
      RUN_ID="$(latest_green_develop)" || exit 2
      echo "using the latest green develop ci.yml run with solo jobs: $RUN_ID"
    fi
    TMP="$(mktemp -d)"
    trap 'rm -rf "$TMP"' EXIT
    # shellcheck disable=SC2086
    gh run view $VIEW_ESC "$RUN_ID" --json jobs \
      --jq '.jobs[] | select(.name | test("Test Rust \\(solo ")) | [.databaseId, .name, .conclusion, .startedAt, .completedAt] | @tsv' > "$TMP/jobs.tsv" || exit 2
    if [ ! -s "$TMP/jobs.tsv" ]; then
      echo "::error::run $RUN_ID has no 'Test Rust (solo <leg> k/2)' jobs" >&2
      exit 1
    fi
    while IFS=$'\t' read -r job name conclusion started completed; do
      # shellcheck disable=SC2086
      gh api $API_ESC "repos/{owner}/{repo}/actions/jobs/$job/logs" > "$TMP/$job.log" 2>/dev/null || : > "$TMP/$job.log"
      printf '%s\t%s\t%s\t%s\t%s\n' "$job" "$name" "$conclusion" "$started" "$completed" >> "$TMP/index.tsv"
    done < "$TMP/jobs.tsv"
    python3 - "$TMP" "$OUT" "$RUN_ID" "${CORPUS_SKEW_RATIO:-1.4}" "${CORPUS_POOL_FLOOR_RATIO:-1.6}" <<'EOF'
import datetime, os, re, sys

tmp, table_path, run_id = sys.argv[1], sys.argv[2], sys.argv[3]
skew_limit, floor_limit = float(sys.argv[4]), float(sys.argv[5])

SERIAL = {"run_parity", "wasm_runtime_cross_target", "wasm_runtime_opt_parity"}
POOL = {"interp_ledger", "wasm_runtime_interp_oracle"}
N = 2

ansi = re.compile(r"\x1b\[[0-9;]*m")
nextest = re.compile(r"^\s*(?:PASS|FAIL|LEAK|TIMEOUT)\s+\[\s*([0-9.]+)s\]\s+\(")
job_name = re.compile(r"Test Rust \(solo (\S+) (\d+)/(\d+)\)")

def seconds(a, b):
    p = lambda t: datetime.datetime.fromisoformat(t.replace("Z", "+00:00"))
    try:
        return (p(b) - p(a)).total_seconds()
    except ValueError:
        return 0.0

legs, bad, seen_jobs = {}, [], 0
for line in open(os.path.join(tmp, "index.tsv")):
    job, name, conclusion, started, completed = line.rstrip("\n").split("\t")
    m = job_name.search(name)
    if not m:
        continue
    seen_jobs += 1
    leg, k, n = m.group(1), int(m.group(2)), int(m.group(3))
    if conclusion != "success":
        bad.append(f"{name} concluded {conclusion!r}")
    walls = []
    with open(os.path.join(tmp, f"{job}.log"), errors="replace") as fh:
        for l in fh:
            l = ansi.sub("", l)
            l = re.sub(r"^\S+Z ", "", l)
            m2 = nextest.search(l)
            if m2:
                walls.append(float(m2.group(1)))
    if not walls:
        bad.append(f"{name}: no nextest PASS/FAIL line in its log")
        continue
    legs.setdefault(leg, {})[k] = (max(walls), seconds(started, completed), n)

if seen_jobs and not legs:
    print(f"::warning::run {run_id}'s solo legs ran no tests (a docs-only run skips them) — "
          f"no balance to judge; pass a run id that built: bash scripts/gen-corpus-weights.sh --check <run-id>")
    sys.exit(0)

if bad:
    print("::error::cannot judge corpus-leg balance from run %s:" % run_id, file=sys.stderr)
    for b in bad:
        print(f"  {b}", file=sys.stderr)
    sys.exit(1)

missing = [f"{leg} {k}/{N}" for leg in sorted(SERIAL | POOL) for k in range(1, N + 1)
           if k not in legs.get(leg, {})]
if missing:
    print(f"::error::run {run_id} is missing solo leg(s): {', '.join(missing)} — "
          "a balance verdict over a partial run is not a verdict", file=sys.stderr)
    sys.exit(1)

measured_on, header, rows = "", [], {}
for l in open(table_path):
    if l.startswith("# measured-on:"):
        measured_on = l.split(":", 1)[1].strip()
    elif l.startswith("# columns:"):
        header = [c.strip() for c in l.split("\t")[1:] if c.strip()]
    elif not l.startswith("#") and l.strip():
        cells = l.rstrip("\n").split("\t")
        rows[cells[0]] = cells[1:]
is_ci = measured_on.startswith("ci")
interp_i = header.index("interp") - 1 if "interp" in header else None
floor_stem, floor_s = "?", 0.0
if interp_i is not None:
    for stem, cells in rows.items():
        v = cells[interp_i].strip() if len(cells) > interp_i else ""
        if v and float(v) / 1000 > floor_s:
            floor_stem, floor_s = stem, float(v) / 1000

print(f"corpus-weights measured-on: {measured_on or '(no header line)'}")
print(f"corpus legs of run {run_id} — the wall of each leg's own test (the part the table")
print("slices; the job wall is that plus a constant setup, so a test-wall verdict implies")
print("the same verdict on the job wall):")
failures = []
for leg in sorted(legs):
    walls = {k: v[0] for k, v in legs[leg].items()}
    jobs = {k: v[1] for k, v in legs[leg].items()}
    hi, lo = max(walls.values()), min(walls.values())
    ratio = hi / lo if lo > 0 else float("inf")
    halves = " · ".join(f"{walls[k]:.0f}s" for k in sorted(walls))
    job_halves = " · ".join(f"{jobs[k]:.0f}s" for k in sorted(jobs))
    print(f"  {leg:28s} test {halves:>16s}   job {job_halves:>16s}")
    if leg in SERIAL:
        verdict = "OK" if ratio <= skew_limit else "SKEW"
        print(f"  {'':28s} max/min {ratio:.2f} (limit {skew_limit}, serial walk) {verdict}")
        if verdict == "SKEW":
            failures.append(f"{leg}: halves {halves}, max/min {ratio:.2f} > {skew_limit}")
    else:
        rel = hi / floor_s if floor_s > 0 else float("inf")
        verdict = "OK" if rel <= floor_limit else "DRIFT"
        print(f"  {'':28s} max/min {ratio:.2f} (not a target: thread-pool leg); "
              f"max/floor {rel:.2f} (limit {floor_limit}, floor {floor_s:.0f}s = {floor_stem}) {verdict}")
        if verdict == "DRIFT":
            failures.append(f"{leg}: max half {hi:.0f}s is {rel:.2f}x the {floor_s:.0f}s makespan floor ({floor_stem}), limit {floor_limit}")

if not failures:
    print("corpus shard balance OK")
    sys.exit(0)

sys.stdout.flush()
for f in failures:
    print(f"::error::{f}", file=sys.stderr)
if not is_ci:
    print(f"::warning::the committed table is not a CI measurement (measured-on: {measured_on!r}), "
          "so this skew is expected and nobody can act on a red here. Refresh it first: "
          "bash scripts/gen-corpus-weights.sh --from-ci", file=sys.stderr)
    print("not judging a table that was not measured on CI — refresh it and this ratchet arms itself")
    sys.exit(0)
print("::error::the corpus weights went stale: run "
      "`bash scripts/gen-corpus-weights.sh --from-ci <a recent green develop run>` "
      "and commit proofs/corpus-weights.txt. A pool leg's drift instead means its heaviest "
      "fixture grew — make that fixture cheaper; re-slicing cannot move a makespan floor.",
      file=sys.stderr)
sys.exit(1)
EOF
    ;;
  "")
    BIN="${ALMIDE_BIN:-target/release/almide}"
    case "$BIN" in /*) ;; *) BIN="$PWD/$BIN" ;; esac
    [ -x "$BIN" ] || { echo "::error::ALMIDE_BIN not executable: $BIN (cargo build --release)" >&2; exit 2; }
    command -v wasmtime >/dev/null || { echo "::error::wasmtime not on PATH — the build column needs it" >&2; exit 2; }
    dir="$(mktemp -d)"
    export ALMIDE_BIN="$BIN" ALMIDE_EXPECT_TOOLS=1 ALMIDE_CORPUS_WEIGHTS_DIR="$dir"
    unset ALMIDE_CORPUS_SHARD ALMIDE_CORPUS_FILTER
    echo "== run_parity (serial walk) =="
    cargo test --release -p almide-spine --test run_parity || exit 1
    echo "== interp sweep (ledger binary) =="
    cargo test --release --test wasm_runtime_interp_ledger || exit 1
    echo "== builds (cross_target binary) =="
    cargo test --release --test wasm_runtime_cross_target || exit 1
    render "$dir"
    echo "NOTE: this table is a LOCAL measurement — its ratios are this machine's, not the"
    echo "runner's, and the weekly ratchet will not judge it. Commit one from --from-ci."
    ;;
  *)
    echo "usage: $0 [--from-ci [run-id] | --check [run-id] | --render <dir> [measured-on]]" >&2
    exit 2
    ;;
esac
