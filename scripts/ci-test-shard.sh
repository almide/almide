#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

DEFAULT_WEIGHT=5
if [ "${ALMIDE_CI_SLICE:-1}" -gt 1 ] && [ -f scripts/ci-test-weights-slice.txt ]; then
  WEIGHTS="scripts/ci-test-weights-slice.txt"
else
  WEIGHTS="scripts/ci-test-weights.txt"
fi

SOLO_TARGETS="almide	wasm_runtime_cross_target
almide	wasm_runtime_interp_oracle
almide	wasm_runtime_opt_parity
almide	wasm_runtime_interp_ledger
almide-spine	run_parity"

solo_filter() {
  case "$1" in
    wasm_runtime_cross_target) echo 'binary_id(=almide::wasm_runtime_cross_target)' ;;
    wasm_runtime_interp_oracle) echo 'binary_id(=almide::wasm_runtime_interp_oracle)' ;;
    wasm_runtime_opt_parity)   echo 'binary_id(=almide::wasm_runtime_opt_parity)' ;;
    run_parity)                echo 'binary_id(=almide-spine::run_parity)' ;;
    interp_ledger)             echo 'binary_id(=almide::wasm_runtime_interp_ledger)' ;;
    *) echo "unknown solo leg: $1" >&2; return 2 ;;
  esac
}
SOLO_LEGS="wasm_runtime_cross_target wasm_runtime_interp_oracle wasm_runtime_opt_parity run_parity interp_ledger"
export SOLO_TARGETS

enumerate() {
  cargo test --workspace --no-run --message-format=json 2>/dev/null | python3 -c '
import sys, json
out = []
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") != "compiler-artifact":
        continue
    if not m.get("profile", {}).get("test"):
        continue
    t = m["target"]
    pkg = m["package_id"].split("#")[-1].split("@")[0]
    if pkg[0].isdigit():
        pkg = m["package_id"].split("#")[0].rstrip("/").split("/")[-1].split("@")[0]
    kind = t["kind"][0]
    out.append("%s\t%s\t%s" % (pkg, kind, t["name"]))
for line in sorted(set(out)):
    print(line)
'
}

partition() {
  local shard="${1:-}" total="${2:-}"
  { case "${ENUM:-}" in
      archive) enumerate_archive ;;
      built)   enumerate_built ;;
      file)    cat "$ROWS_FILE" ;;
      *)       enumerate ;;
    esac; } | python3 -c '
import sys, os
shard = os.environ.get("SHARD", "")
total = os.environ.get("TOTAL", "")
default = int(os.environ["DEFAULT_WEIGHT"])
weights = {}
path = os.environ["WEIGHTS"]
if os.path.exists(path):
    for line in open(path):
        line = line.split("#")[0].strip()
        if not line:
            continue
        name, w = line.rsplit(None, 1)
        weights[name.strip()] = int(w)
rows = [l.rstrip("\n").split("\t") for l in sys.stdin if l.strip()]
solo = set(tuple(l.split("\t")) for l in os.environ.get("SOLO_TARGETS", "").splitlines() if l.strip())
if os.environ.get("LIST_SOLO"):
    for pkg, kind, name in rows:
        if (pkg, name) in solo:
            print("%s\t%s\t%s" % (pkg, kind, name))
    sys.exit(0)
if not shard:
    for pkg, kind, name in rows:
        print("%s\t%s\t%s" % (pkg, kind, name))
    sys.exit(0)
shard, total = int(shard), int(total)
rows = [r for r in rows if (r[0], r[2]) not in solo]
rows.sort(key=lambda r: (-weights.get(r[2], default), r[2]))
load = [0] * total
bins = [[] for _ in range(total)]
def serial_family(name):
    return name.startswith("wasm_runtime_") and name != "wasm_runtime_interp_ledger"
family_count = [0] * total
for r in [r for r in rows if serial_family(r[2])]:
    i = min(range(total), key=lambda j: (family_count[j], load[j], j))
    bins[i].append(r)
    load[i] += weights.get(r[2], default)
    family_count[i] += 1
for r in [r for r in rows if not serial_family(r[2])]:
    i = load.index(min(load))
    bins[i].append(r)
    load[i] += weights.get(r[2], default)
for pkg, kind, name in bins[shard]:
    print("%s\t%s\t%s" % (pkg, kind, name))
'
}

suite_rows() {
  python3 -c '
import json, sys
d = json.load(sys.stdin)
rows = []
for v in d["rust-suites"].values():
    rows.append("%s\t%s\t%s" % (v["package-name"], v["kind"], v["binary-name"]))
for line in sorted(set(rows)):
    print(line)
'
}
enumerate_archive() {
  cargo nextest list --archive-file "$ARCHIVE" --message-format json | suite_rows
}
enumerate_built() {
  cargo nextest list --cargo-profile ci-test --workspace --message-format json | suite_rows
}

row_bid() {
  case "$2" in
    lib) echo "$1" ;;
    bin) echo "$1::bin/$3" ;;
    *)   echo "$1::$3" ;;
  esac
}
rows_expr() {
  local expr="" pkg kind name bid
  while IFS=$'\t' read -r pkg kind name; do
    [ -n "$pkg" ] || continue
    bid="$(row_bid "$pkg" "$kind" "$name")"
    if [ -z "$expr" ]; then expr="binary_id(=$bid)"; else expr="$expr | binary_id(=$bid)"; fi
  done < "$1"
  echo "$expr"
}
solo_expr() {
  echo "($(solo_filter "$1")) | binary_id(=almide::tool_arming_tripwire_test)"
}

run_rows() {
  local rows="$1" archive="$2" label="$3" expr config
  if [ ! -s "$rows" ]; then
    echo "$label: no targets — a partition that runs nothing is a bug, not a fast build" >&2
    exit 1
  fi
  echo "== $label: $(grep -c . "$rows") target(s) (archive) =="
  expr="$(rows_expr "$rows")"
  local member
  member="$(tar --zstd -tf "$archive" | awk '/binaries-metadata\.json$/ && !f { print; f = 1 }')"
  [ -n "$member" ] || { echo "SHARD FAIL: $archive has no binaries-metadata.json" >&2; exit 1; }
  tar --zstd -xOf "$archive" "$member" | python3 -c '
import json, sys
meta = json.load(sys.stdin)
have = set(meta["rust-binaries"])
want = [l.split("\t") for l in open(sys.argv[1]).read().splitlines() if l.strip()]
def bid(p, k, n):
    return p if k == "lib" else (p + "::bin/" + n if k == "bin" else p + "::" + n)
missing = [bid(*r) for r in want if bid(*r) not in have]
if missing:
    print("SHARD FAIL: the archive lacks %d binary(ies) this shard must run: %s" % (len(missing), ", ".join(missing)), file=sys.stderr)
    sys.exit(1)
print("archive carries all %d binaries of the shard (%d in the archive)" % (len(want), len(have)))
' "$rows"
  config="$(mktemp)"
  cat .config/nextest.toml > "$config"
  WEIGHTS=$WEIGHTS python3 -c '
import os, sys
weights = {}
for line in open(os.environ["WEIGHTS"]):
    line = line.strip()
    if line and not line.startswith("#"):
        name, w = line.rsplit(None, 1)
        weights[name.strip()] = int(w)
heavy = []
for row in open(sys.argv[1]):
    if not row.strip():
        continue
    pkg, kind, name = row.rstrip("\n").split("\t")
    bid = pkg if kind == "lib" else (pkg + "::bin/" + name if kind == "bin" else pkg + "::" + name)
    w = weights.get(name, 0)
    if w >= 60:
        heavy.append((-w, bid))
for rank, (_, bid) in enumerate(sorted(heavy)[:100]):
    print("\n[[profile.default.overrides]]\nfilter = %r\npriority = %d" % ("binary_id(=%s)" % bid, 100 - rank))
' "$rows" >> "$config"
  echo "== start order: $(grep -c '^priority' "$config") heavy target(s) prioritised by weight ($WEIGHTS) =="
  exec cargo nextest run --config-file "$config" --archive-file "$archive" --extract-to . --workspace-remap . --no-fail-fast -E "$expr"
}

case "${1:-}" in
  --list-all) SHARD="" TOTAL="" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS partition ;;
  --list-all-archive)
    ARCHIVE="$2"
    SHARD="" TOTAL="" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS ENUM=archive partition ;;
  --list-archive)
    ARCHIVE="$4"
    SHARD="$2" TOTAL="$3" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS ENUM=archive partition ;;
  --list-solo-archive)
    ARCHIVE="$2"
    SHARD="" TOTAL="" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS ENUM=archive LIST_SOLO=1 partition ;;
  --solo-legs) echo "$SOLO_LEGS" ;;
  --list-solo-tests-archive)
    leg="$2"; ARCHIVE="$3"
    expr="$(solo_filter "$leg")" || exit 2
    cargo nextest list --archive-file "$ARCHIVE" --workspace-remap . --message-format json -E "$expr" | python3 -c '
import json, sys
d = json.load(sys.stdin)
for bid, v in sorted(d["rust-suites"].items()):
    for t, tc in sorted(v["testcases"].items()):
        if tc.get("filter-match", {}).get("status") == "matches":
            print("%s\t%s" % (bid, t))
'
    ;;
  --run-solo-archive)
    leg="$2"; ARCHIVE="$3"
    solo_filter "$leg" >/dev/null || exit 2
    expr="$(solo_expr "$leg")"
    echo "== solo $leg: $expr =="
    exec cargo nextest run --archive-file "$ARCHIVE" --extract-to . --workspace-remap . --no-fail-fast -E "$expr"
    ;;
  --run-archive)
    shard="$2"; total="$3"; ARCHIVE="$4"
    rows="$(mktemp)"
    SHARD="$shard" TOTAL="$total" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS ENUM=archive partition > "$rows"
    run_rows "$rows" "$ARCHIVE" "shard $shard/$total"
    ;;
  --run-rows)
    run_rows "$2" "$3" "${SHARD_LABEL:-shard rows $2}"
    ;;
  --pack-archives)
    out="$2"; total="$3"
    mkdir -p "$out"
    ENUM=built SHARD="" TOTAL="" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS partition > "$out/all-rows.tsv"
    [ -s "$out/all-rows.tsv" ] || { echo "pack: the built tree enumerated no targets" >&2; exit 1; }
    mkdir -p "$out/rows"
    for k in $(seq 1 "$total"); do
      d="$out/shard-$k"; mkdir -p "$d"
      ENUM=file ROWS_FILE="$out/all-rows.tsv" SHARD=$((k - 1)) TOTAL="$total" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS partition > "$d/rows.tsv"
      cp "$d/rows.tsv" "$out/rows/shard-$k.tsv"
      echo "== pack shard $k/$total: $(grep -c . "$d/rows.tsv") target(s) =="
      expr="$(rows_expr "$d/rows.tsv")"
      if grep -Eq $'^almide\t(lib|bin)\talmide$' "$d/rows.tsv"; then
        expr="$expr | binary_id(=almide-verify::bin/almide-verify)"
      fi
      cargo nextest archive --workspace --cargo-profile ci-test -E "$expr" --archive-file "$d/almide-tests.tar.zst"
    done
    for leg in $SOLO_LEGS; do
      d="$out/solo-$leg"; mkdir -p "$d"
      echo "== pack solo $leg =="
      cargo nextest archive --workspace --cargo-profile ci-test -E "$(solo_expr "$leg")" --archive-file "$d/almide-tests.tar.zst"
    done
    d="$out/merge"; mkdir -p "$d"
    echo "== pack merge =="
    cargo nextest archive --workspace --cargo-profile ci-test -E "$(bash scripts/ci-corpus-shards.sh --merge-binaries)" --archive-file "$d/almide-tests.tar.zst"
    ls -la "$out"/*/almide-tests.tar.zst
    ;;
  --list-solo-rows)
    ENUM=file ROWS_FILE="$2" SHARD="" TOTAL="" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS LIST_SOLO=1 partition ;;
  --list)     SHARD="$2" TOTAL="$3" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS partition ;;
  --run)
    shard="$2"; total="$3"
    mapfile -t rows < <(SHARD="$shard" TOTAL="$total" DEFAULT_WEIGHT=$DEFAULT_WEIGHT WEIGHTS=$WEIGHTS partition)
    if [ "${#rows[@]}" -eq 0 ]; then
      echo "shard $shard/$total: no targets — a partition that runs nothing is a bug, not a fast build" >&2
      exit 1
    fi
    echo "== shard $shard/$total: ${#rows[@]} target(s) =="
    declare -A pkg_args=()
    for row in "${rows[@]}"; do
      IFS=$'\t' read -r pkg kind name <<<"$row"
      case "$kind" in
        lib)  pkg_args["$pkg"]+=" --lib" ;;
        bin)  pkg_args["$pkg"]+=" --bin $name" ;;
        *)    pkg_args["$pkg"]+=" --test $name" ;;
      esac
    done
    rc=0
    for pkg in "${!pkg_args[@]}"; do
      echo "-- $pkg:${pkg_args[$pkg]}"
      # shellcheck disable=SC2086
      cargo test -p "$pkg" ${pkg_args[$pkg]} || rc=1
    done
    exit $rc
    ;;
  *)
    echo "usage: $0 --run <shard> <total> | --list <shard> <total> | --list-all" >&2
    echo "       $0 --run-archive <shard> <total> <archive> | --list-archive <shard> <total> <archive> | --list-all-archive <archive>" >&2
    echo "       $0 --run-solo-archive <leg> <archive> | --list-solo-archive <archive> | --list-solo-tests-archive <leg> <archive> | --solo-legs" >&2
    echo "       $0 --pack-archives <outdir> <total> | --run-rows <rows.tsv> <archive> | --list-solo-rows <rows.tsv>" >&2
    exit 2
    ;;
esac
