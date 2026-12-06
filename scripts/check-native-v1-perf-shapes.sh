#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

BASELINE="proofs/native-v1-perf-shapes-baseline.txt"
UPDATE=0
[ "${1:-}" = "--update" ] && UPDATE=1
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

SYSROOT="$(rustc --print sysroot)"
LLVM_BIN="$(echo "$SYSROOT"/lib/rustlib/*/bin | awk '{print $1}')"
if [ ! -x "$LLVM_BIN/llvm-cov" ]; then
  rustup component add llvm-tools >/dev/null 2>&1 || rustup component add llvm-tools-preview >/dev/null 2>&1
  LLVM_BIN="$(echo "$SYSROOT"/lib/rustlib/*/bin | awk '{print $1}')"
fi
[ -x "$LLVM_BIN/llvm-cov" ] || { echo "native-v1-perf-shapes: llvm-cov not found under $SYSROOT"; exit 2; }

TARGET="${NATIVE_V1_SHAPES_TARGET_DIR:-target/shapes-cov}"
if ! RUSTFLAGS="-C instrument-coverage" LLVM_PROFILE_FILE="$WORK/build-%m-%p.profraw" \
  cargo build -q --release -p almide-mir --example render_corpus --target-dir "$TARGET" >"$WORK/build.log" 2>&1; then
  echo "native-v1-perf-shapes: the instrumented build failed"; tail -20 "$WORK/build.log"; exit 2
fi
BIN="$TARGET/release/examples/render_corpus"

source scripts/lib/native-v1-perf-corpus.sh
native_v1_perf_programs \
  | grep -vE "${NATIVE_V1_SHAPES_DROP:-^\$}" > "$WORK/corpus.txt"
LLVM_PROFILE_FILE="$WORK/run-%m.profraw" "$BIN" < "$WORK/corpus.txt" > "$WORK/verdicts.txt"
fail=0
if grep -v $'\tOK$' "$WORK/verdicts.txt" | grep -q '^spec/'; then
  echo "native-v1-perf-shapes: floor programs that do not render:"
  grep -v $'\tOK$' "$WORK/verdicts.txt" | grep '^spec/' | head -20
  fail=1
fi
grep -v $'\tOK$' "$WORK/verdicts.txt" | grep -v '^spec/' | sed 's/^/UNCERTIFIED /'

"$LLVM_BIN/llvm-profdata" merge -sparse "$WORK"/run-*.profraw -o "$WORK/run.profdata" || { echo "native-v1-perf-shapes: profdata merge failed"; exit 2; }
"$LLVM_BIN/llvm-cov" export "$BIN" -instr-profile="$WORK/run.profdata" -skip-expansions > "$WORK/cov.json" \
  || { echo "native-v1-perf-shapes: llvm-cov export failed"; exit 2; }

DEMANGLE="$(command -v c++filt || true)"
[ -n "$DEMANGLE" ] || { echo "native-v1-perf-shapes: c++filt (binutils) is not installed"; exit 2; }
python3 - "$WORK/cov.json" "$BASELINE" "$UPDATE" "$fail" "$DEMANGLE" <<'PY'
import json, re, sys, os, subprocess
cov, baseline, update, fail, cxxfilt = sys.argv[1], sys.argv[2], sys.argv[3] == "1", int(sys.argv[4]), sys.argv[5]
root = os.getcwd() + "/"
data = json.load(open(cov))["data"][0]
texts = {}

def text_of(path, l0, c0, l1, c1):
    if path not in texts:
        texts[path] = open(path).read().split("\n")
    ls = texts[path][l0 - 1:l1]
    if not ls:
        return ""
    if len(ls) == 1:
        return ls[0][c0 - 1:c1 - 1]
    return "\n".join([ls[0][c0 - 1:]] + ls[1:-1] + [ls[-1][:c1 - 1]])

names = sorted({f["name"] for f in data["functions"]})
plain = subprocess.run([cxxfilt], input="\n".join(names), capture_output=True, text=True).stdout.split("\n")
demangled = {n: re.sub(r"::h[0-9a-f]{16}$", "", re.sub(r"\[[0-9a-f]+\]", "", d)) for n, d in zip(names, plain)}

def demangle(name):
    return demangled.get(name, name)

regions = []
for f in data["functions"]:
    files = f["filenames"]
    for r in f["regions"]:
        l0, c0, l1, c1, n, fid, _exp, kind = r[:8]
        path = files[fid]
        rel = path[len(root):] if path.startswith(root) else path
        if kind != 0 or not re.match(r"crates/almide-mir/src/render_native[a-z_]*\.rs$", rel):
            continue
        regions.append((path, rel, (l0, c0), (l1, c1), n, demangle(f["name"])))

by_path = {}
for reg in regions:
    by_path.setdefault(reg[0], []).append(reg)

def own_text(reg):
    path, _, a, b, _, _ = reg
    lines = [list(l) for l in text_of(path, a[0], a[1], b[0], b[1]).split("\n")]
    for o in by_path[path]:
        if o is reg or not (a <= o[2] and o[3] <= b) or (o[2], o[3]) == (a, b):
            continue
        for ln in range(o[2][0], o[3][0] + 1):
            row = lines[ln - a[0]]
            lo = (o[2][1] - (a[1] if ln == a[0] else 1)) if ln == o[2][0] else 0
            hi = (o[3][1] - (a[1] if ln == a[0] else 1)) if ln == o[3][0] else len(row)
            for k in range(max(lo, 0), min(hi, len(row))):
                row[k] = " "
    return "\n".join("".join(l) for l in lines)

counts = {}
seen_fns = set()
for reg in regions:
    key = (reg[1], reg[5])
    seen_fns.add(key)
    if reg[4] != 0:
        continue
    own = own_text(reg)
    if "wall(" not in own and re.search(r"[A-Za-z_]", own):
        counts[key] = counts.get(key, 0) + 1

rows = {}
if os.path.exists(baseline):
    for line in open(baseline):
        if not line.strip() or line.startswith("#"):
            continue
        rel, fn, n = line.rstrip("\n").split("\t")
        rows[(rel, fn)] = int(n)

if update:
    hdr = [l for l in open(baseline)] if os.path.exists(baseline) else []
    hdr = [l for l in hdr if l.startswith("#")]
    with open(baseline, "w") as out:
        out.writelines(hdr)
        for k in sorted(counts):
            out.write(f"{k[0]}\t{k[1]}\t{counts[k]}\n")
    print(f"native-v1-perf-shapes: baseline rewritten ({sum(counts.values())} unexercised render paths in {len(counts)} functions)")
    sys.exit(fail)

errs = []
for k, n in sorted(counts.items()):
    b = rows.get(k, 0)
    if n > b:
        errs.append(f"UNEXERCISED {k[0]} {k[1]}: {n} render path(s) no perf program takes (baseline {b}) — add a shape bench to research/benchmark/perf/v1-shapes/")
for k, b in sorted(rows.items()):
    n = counts.get(k, 0)
    if n < b:
        errs.append(f"SHRINK {k[0]} {k[1]}: {n} unexercised (baseline {b}) — lower its row in {baseline} (--update)")
if not seen_fns:
    errs.append("no renderer function in the coverage map — the instrumentation went blind")
for e in errs:
    print(e)
total = sum(counts.values())
if errs or fail:
    print(f"native-v1-perf-shapes: FAILED ({total} unexercised render paths, baseline {sum(rows.values())})")
    sys.exit(1)
print(f"native-v1-perf-shapes: ok ({total} unexercised render paths across {len(counts)} functions, all recorded; {len(seen_fns)} renderer functions mapped)")
PY
