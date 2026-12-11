#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

BASELINE_FILE="scripts/perf-ratio-baseline.txt"
BUDGET_PCT="${PERF_RATIO_BUDGET_PCT:-40}"
RUNS="${PERF_RATIO_RUNS:-9}"
PAIRS="nbody=rust:nbody_unrolled spectralnorm=rust:spectralnorm fasta=rust:fasta fft=rust:fft wordfreq=rust:wordfreq"
REPORTED="listbuild=rust:listbuild listbuild-append=rust:listbuild listbuild-comb=rust:listbuild strchurn=rust:strchurn mandelbrot=rust:mandelbrot decode=rust:decode wordfreq-group=rust:wordfreq"
VICTORY="binarytrees=rust:binarytrees:ALMIDE_REGION_OFF treealloc=rust:treealloc:ALMIDE_REGION_OFF btrees=rust:btrees:ALMIDE_REGION_OFF fannkuchredux=rust:fannkuchredux:ALMIDE_FAN_SEQUENTIAL fib=rust:fib:ALMIDE_SELF_INLINE_OFF"
VICTORY_ABLATION_FLOOR=1.30
IDIOM_CEILING=1.15
MIN_SECONDS=0.08

out=$(mktemp -t perf-ratio.XXXXXX.json)
idiom_dir=""
trap 'rm -f "$out"' EXIT

python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,rust \
  --bench nbody,spectralnorm,fasta,fft,binarytrees,treealloc,btrees,listbuild,listbuild-append,listbuild-comb,strchurn,fannkuchredux,mandelbrot,decode,wordfreq,wordfreq-group,fib \
  --ablate ALMIDE_DISABLE_OPT --ablate-bench nbody,spectralnorm,fasta,fft,wordfreq \
  --label ratchet --out "$out"

vic_dir=$(mktemp -d -t perf-ratio-vic.XXXXXX)
trap 'rm -f "$out"; rm -rf "$vic_dir"' EXIT
for knob in $(for v in $VICTORY; do echo "${v##*:}"; done | sort -u); do
  benches=$(for v in $VICTORY; do [ "${v##*:}" = "$knob" ] && echo "${v%%=*}" || true; done | paste -sd, -)
  env "$knob=1" python3 research/benchmark/perf/bench.py \
    --quick --runs "$RUNS" --legs native \
    --bench "$benches" \
    --label "ratchet-$knob" --out "$vic_dir/$knob.json"
done

python3 - "$out" "$BASELINE_FILE" "$BUDGET_PCT" "$PAIRS" "$MIN_SECONDS" "$IDIOM_CEILING" "$REPORTED" "$VICTORY" "$VICTORY_ABLATION_FLOOR" "$vic_dir" <<'PY'
import json, os, sys

(out_path, baseline_path, budget_pct, pairs_arg, min_s, idiom_ceiling, reported_arg,
 victory_arg, victory_floor, vic_dir) = sys.argv[1:11]
budget = float(budget_pct)
min_s = float(min_s)
idiom_ceiling = float(idiom_ceiling)
victory_floor = float(victory_floor)
pairs = dict(p.split("=", 1) for p in pairs_arg.split())
reported = dict(p.split("=", 1) for p in reported_arg.split())
victory = {}
for v in victory_arg.split():
    bench, rest = v.split("=", 1)
    ref, knob = rest.rsplit(":", 1)
    victory[bench] = (ref, knob)

data = json.load(open(out_path))["results"]
ratios = {}
for bench, ref in pairs.items():
    variants = data[bench]["variants"]
    native = variants[f"{bench}/native"]["median"]
    rust = variants[f"{bench}/{ref}"]["median"]
    for name, sec in ((f"{bench}/native", native), (f"{bench}/{ref}", rust)):
        if sec < min_s:
            sys.exit(f"::error::perf-ratio: {name} median {sec}s is under the {min_s}s floor — "
                     "the workload shrank below what wall-clock can measure; grow the "
                     "QUICK_ARGS entry instead of gating on spawn noise.")
    ratios[bench] = native / rust

try:
    baseline = {}
    for line in open(baseline_path):
        line = line.strip()
        if line and not line.startswith("#"):
            k, v = line.split()
            baseline[k] = float(v)
except FileNotFoundError:
    with open(baseline_path, "w") as f:
        f.write("# almide-native / handwritten-rust runtime ratio per benchmark\n")
        f.write("# (bench.py --quick medians; see scripts/check-perf-ratio.sh)\n")
        for k, v in sorted(ratios.items()):
            f.write(f"{k} {v:.3f}\n")
    print(f"perf-ratio: no baseline; wrote {baseline_path}")
    sys.exit(0)

missing = (set(pairs) | set(victory)) - set(baseline)
if missing:
    sys.exit(f"::error::perf-ratio: baseline has no entry for {sorted(missing)} — "
             "a gated benchmark was added without anchoring it; add the line on purpose.")

failed = False
for bench, ratio in sorted(ratios.items()):
    base = baseline[bench]
    ceiling = base * (1 + budget / 100)
    floor = base * 0.5
    verdict = "ok"
    if ratio > ceiling:
        verdict = f"OVER ceiling {ceiling:.3f}"
        failed = True
    elif ratio < floor:
        verdict = f"UNDER floor {floor:.3f} (broken bench or durable win — re-anchor on purpose)"
        failed = True
    print(f"perf-ratio: {bench:16s} {ratio:.3f} (baseline {base:.3f}, +{budget:.0f}% budget) {verdict}")

for bench, ref_name in sorted(reported.items()):
    v = data[bench]["variants"]
    nat = v[f"{bench}/native"]["median"]
    ref = v[f"{bench}/{ref_name}"]["median"]
    print(f"perf-ratio: {bench:16s} {nat / ref:.3f} (reported, not anchored — machine-dependent)")

for bench, (ref_name, knob) in sorted(victory.items()):
    v = data[bench]["variants"]
    nat = v[f"{bench}/native"]["median"]
    ref = v[f"{bench}/{ref_name}"]["median"]
    for name, sec in ((f"{bench}/native", nat), (f"{bench}/{ref_name}", ref)):
        if sec < min_s:
            sys.exit(f"::error::perf-ratio: {name} median {sec}s is under the {min_s}s floor — "
                     "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    ratio = nat / ref
    base = baseline[bench]
    ceiling = min(1.0, base * (1 + budget / 100))
    verdict = "ok"
    if ratio >= 1.0:
        verdict = "NOT FASTER — the #1330 claim for this row is gone; fix the optimization or retire the row from VICTORY"
        failed = True
    elif ratio > ceiling:
        verdict = f"OVER ceiling {ceiling:.3f} — still faster than Rust, but the win shrank past budget"
        failed = True
    elif ratio < base * 0.5:
        verdict = "(under half the runner-class baseline — expected off the runner; re-anchor only from a runner measurement)"
    print(f"perf-ratio: {bench:16s} {ratio:.3f} (victory: baseline {base:.3f}, ceiling {ceiling:.3f}) {verdict}")
    abl = json.load(open(os.path.join(vic_dir, f"{knob}.json")))["results"][bench]["variants"][f"{bench}/native"]["median"]
    delta = abl / nat
    key = f"ablation/{bench}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the victory row was added "
                 "without its ablation; add the line on purpose.")
    verdict = "ok"
    if delta < victory_floor:
        verdict = (f"UNDER floor {victory_floor:.2f} — {knob}=1 no longer costs the row much, so the "
                   "optimization the declaration names is not what wins; re-attribute or retire the row")
        failed = True
    print(f"perf-ratio: {key:16s} {delta:.3f} ({knob}=1 / optimized; ablated ratio vs Rust {abl / ref:.3f}, "
          f"baseline {baseline[key]:.3f}, floor {victory_floor:.2f}) {verdict}")

def own_ratio(bench):
    v = data[bench]["variants"]
    return v[f"{bench}/native"]["min"] / v[f"{bench}/rust:listbuild"]["min"]

penalty = own_ratio("listbuild-comb") / own_ratio("listbuild-append")
print(f"perf-ratio: {'listbuild-idiom':16s} {penalty:.3f}x the append loop "
      f"(wall time, reported — Ir gates the relation)")

for bench in sorted(pairs):
    identical = data[bench].get("ablated_identical")
    key = f"ablation/{bench}"
    base = baseline.get(key)
    o = data[bench]["variants"][f"{bench}/native"]["median"]
    a = data[bench]["variants"][f"{bench}/native:ablated"]["median"]
    delta = a / o
    if identical and base is None:
        print(f"perf-ratio: {key:16s} optimizer no-op — the ablated native binary is byte-identical to the optimized one (timed {delta:.3f}, not gated)")
        continue
    if identical and base is not None:
        sys.exit(f"::error::perf-ratio: `{key}` has a baseline row but the ablated binary is byte-identical "
                 "to the optimized one — the row gates nothing; remove it (#2234).")
    if base is None:
        sys.exit(f"::error::perf-ratio: the optimizer now REACHES {bench}'s native binary (ablated != optimized, "
                 f"delta {delta:.3f}) and `{key}` has no baseline row — anchor it on purpose in this change (#2234).")
    ceiling = base * (1 + budget / 100)
    floor = 0.90
    verdict = "ok"
    if delta < floor:
        verdict = f"UNDER floor {floor:.2f} — the optimizer is COSTING runtime; find the pass and fix or retire it"
        failed = True
    elif delta > ceiling:
        verdict = f"OVER ceiling {ceiling:.3f} — a new real earning; re-anchor the row in the same change"
        failed = True
    print(f"perf-ratio: {key:16s} {delta:.3f} (ablated/optimized, baseline {base:.3f}) {verdict}")

if failed:
    print("::error::perf-ratio: a gated almide/rust runtime ratio left its band. A real")
    print("regression is usually a lost optimization in the generated Rust (clone in a")
    print("hot loop, in-place list write turned into a copy). Reproduce locally:")
    print("  python3 research/benchmark/perf/bench.py --quick --legs native,rust")
    print("If the change is intentional, move scripts/perf-ratio-baseline.txt in the")
    print("SAME change with the reasoning in the commit message.")
    sys.exit(1)
PY

if command -v valgrind >/dev/null 2>&1; then
  ALMIDE="${ALMIDE_BIN:-almide}"
  idiom_dir=$(mktemp -d -t perf-idiom.XXXXXX)
  trap 'rm -f "$out"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
  "$ALMIDE" build research/benchmark/perf/listbuild/listbuild_combinator.almd -o "$idiom_dir/comb" >/dev/null
  "$ALMIDE" build research/benchmark/perf/listbuild/listbuild_append.almd -o "$idiom_dir/append" >/dev/null
  ir_of() {
    valgrind --tool=callgrind --callgrind-out-file="$idiom_dir/$1.cg" "$idiom_dir/$1" 20 >/dev/null 2>&1
    grep -a '^summary:' "$idiom_dir/$1.cg" | awk '{print $2}'
  }
  ir_comb=$(ir_of comb)
  ir_append=$(ir_of append)
  python3 - "$ir_comb" "$ir_append" "$IDIOM_CEILING" <<'PY'
import sys
ir_comb, ir_append, ceiling = int(sys.argv[1]), int(sys.argv[2]), float(sys.argv[3])
penalty = ir_comb / ir_append
if penalty > ceiling:
    print(f"::error::perf-ratio: the RECOMMENDED list idiom costs {penalty:.4f}x the append "
          f"loop's instructions (ceiling {ceiling:.2f}x, callgrind Ir {ir_comb} vs {ir_append}). "
          "CLAUDE.md and docs/CHEATSHEET.md tell authors to write `list.range |> list.flat_map` "
          "instead of `var` + `for`; that guidance is only honest while this holds. The usual "
          "cause is the flat_map lambda losing its array return "
          "(StreamFusionPass's fused `flat_map` step, or RustLoweringPass::lower_flat_map_arrays "
          "under ALMIDE_STREAM_FUSION_OFF) and going back to a heap Vec per element. "
          "Either restore the lowering or change the guidance — not the ceiling.")
    sys.exit(1)
print(f"perf-ratio: {'listbuild-idiom':16s} {penalty:.4f}x the append loop "
      f"(callgrind Ir, ceiling {ceiling:.2f}x) ok")
PY
else
  echo "perf-ratio: listbuild-idiom SKIPPED — valgrind unavailable on this box; CI enforces the Ir relation"
fi

STRBUILD_CEILING=3.0
sb_out=$(mktemp -t perf-ratio-strbuild.XXXXXX.json)
trap 'rm -f "$out" "$sb_out"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench strbuild-append,strbuild-push \
  --label ratchet-strbuild --out "$sb_out"
python3 - "$sb_out" "$BASELINE_FILE" "$STRBUILD_CEILING" "$MIN_SECONDS" <<'PYSB'
import json, sys

out_path, baseline_path, ceiling, min_s = sys.argv[1:5]
ceiling, min_s = float(ceiling), float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

key = "strbuild-wasm-idiom"
if key not in baseline:
    sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the wasm idiom relation was "
             "added without its recorded value; add the line on purpose.")


def wasm_min(bench):
    return data[bench]["variants"][f"{bench}/wasm"]["min"]


append, push = wasm_min("strbuild-append"), wasm_min("strbuild-push")
penalty = append / push
if push < min_s:
    print(f"perf-ratio: {key:16s} SKIPPED — the push row measured {push:.3f}s, under the "
          f"{min_s:.2f}s noise floor; raise strbuild's size rather than trusting the ratio")
    sys.exit(0)
if penalty > ceiling:
    print(f"::error::perf-ratio: the accumulator idiom costs {penalty:.3f}x the `list.push` loop "
          f"on the WASM leg (ceiling {ceiling:.2f}x, {append:.3f}s vs {push:.3f}s, recorded "
          f"{baseline[key]:.3f}x). `acc + [x]` is what every accumulator in the stdlib writes and "
          "what the combinator guidance compiles into; when it goes quadratic the cost lands on "
          "String-element programs only, which is how #2310 shipped unnoticed. The usual cause is "
          "the in-place append window declining the element: stmts_append.rs's "
          "try_list_append_assign or tail_append.rs's tail_list_append_arg falling back to the "
          "concat path. Restore the window, do not raise the ceiling.")
    sys.exit(1)
print(f"perf-ratio: {key:16s} {penalty:.3f}x the push loop on wasm "
      f"(ceiling {ceiling:.2f}x, recorded {baseline[key]:.3f}x) ok")
PYSB

wf_out=$(mktemp -t perf-ratio-wordfreq.XXXXXX.json)
trap 'rm -f "$out" "$sb_out" "$wf_out"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench wordfreq,wordfreq-group,jsonround \
  --label ratchet-wordfreq-wasm --out "$wf_out"
python3 - "$wf_out" "$BASELINE_FILE" "$IDIOM_CEILING" "$MIN_SECONDS" <<'PYWF'
import json, sys

out_path, baseline_path, ceiling, min_s = sys.argv[1:5]
ceiling, min_s = float(ceiling), float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

key = "wordfreq-wasm-idiom"
if key not in baseline:
    sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the wasm group_by relation was "
             "added without its recorded value; add the line on purpose.")


def wasm_min(bench):
    return data[bench]["variants"][f"{bench}/wasm"]["min"]


group, loop = wasm_min("wordfreq-group"), wasm_min("wordfreq")
penalty = group / loop
if loop < min_s:
    print(f"perf-ratio: {key:16s} SKIPPED — the imperative row measured {loop:.3f}s, under the "
          f"{min_s:.2f}s noise floor; raise wordfreq's quick size rather than trusting the ratio")
    sys.exit(0)
if penalty > ceiling:
    print(f"::error::perf-ratio: the RECOMMENDED `list.group_by` idiom costs {penalty:.3f}x the "
          f"imperative Map loop on the WASM leg (ceiling {ceiling:.2f}x, {group:.3f}s vs {loop:.3f}s, "
          f"recorded {baseline[key]:.3f}x). The cheatsheet tells authors to write `group_by |> map.map` "
          "for keyed aggregation; when its lowering leaves the index lane the cost is linear in the "
          "KEY COUNT per element, which is how #2156 shipped as 110x. The usual cause is "
          "collections_hof.rs's lower_list_group_by giving up the stable accumulator (the "
          "`$map_reserve` growth + `keyed_find`/`keyed_append` pair) for a per-key copy. Restore "
          "the lane, do not raise the ceiling.")
    sys.exit(1)
print(f"perf-ratio: {key:16s} {penalty:.3f}x the imperative loop on wasm "
      f"(ceiling {ceiling:.2f}x, recorded {baseline[key]:.3f}x) ok")
PYWF

python3 - "$wf_out" "$BASELINE_FILE" "$MIN_SECONDS" <<'PYNW'
import json, sys

out_path, baseline_path, min_s = sys.argv[1:4]
min_s = float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

failed = False
for bench in ("wordfreq", "wordfreq-group", "jsonround"):
    key = f"{bench}-native-wasm"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the native <= wasm relation was "
                 "added without its recorded value; add the line on purpose.")
    v = data[bench]["variants"]
    nat, wasm = v[f"{bench}/native"]["min"], v[f"{bench}/wasm"]["min"]
    for name, sec in ((f"{bench}/native", nat), (f"{bench}/wasm", wasm)):
        if sec < min_s:
            sys.exit(f"::error::perf-ratio: {name} min {sec}s is under the {min_s}s floor — "
                     "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    ratio = nat / wasm
    if ratio > 1.0:
        print(f"::error::perf-ratio: {bench} runs {ratio:.3f}x SLOWER as a native binary than under "
              f"wasmtime ({nat:.3f}s vs {wasm:.3f}s, recorded {baseline[key]:.3f}x). The native leg "
              "has no sandbox and no bounds-checked linear memory to pay for, so this is a native "
              "runtime defect (#2157): look for a runtime fn copying what the wasm leg shares — a "
              "borrowing `almide_rt_*` call where the stdlib declares `@reuse` and the `_owned` twin "
              "should have been chosen, a deep `clone()` of a Value, a per-node `String`. Fix the "
              "native leg, do not raise the ceiling.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x the wasm leg (ceiling 1.00, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYNW

REGEX_CYCLE_CEILING=1.5
rx_out=$(mktemp -t perf-ratio-regex.XXXXXX.json)
trap 'rm -f "$out" "$sb_out" "$wf_out" "$rx_out"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench regexcycle-8,regexcycle-32 \
  --label ratchet-regexcycle --out "$rx_out"
python3 - "$rx_out" "$BASELINE_FILE" "$REGEX_CYCLE_CEILING" "$MIN_SECONDS" <<'PYRX'
import json, sys

out_path, baseline_path, ceiling, min_s = sys.argv[1:5]
ceiling, min_s = float(ceiling), float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

failed = False
for leg in ("native", "wasm"):
    key = f"regexcycle-{leg}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the regex cycle relation was "
                 "added without its recorded value; add the line on purpose.")
    few = data["regexcycle-8"]["variants"][f"regexcycle-8/{leg}"]["min"]
    many = data["regexcycle-32"]["variants"][f"regexcycle-32/{leg}"]["min"]
    if few < min_s:
        sys.exit(f"::error::perf-ratio: regexcycle-8/{leg} min {few}s is under the {min_s}s floor — "
                 "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    ratio = many / few
    if ratio > ceiling:
        print(f"::error::perf-ratio: 32 Regex values applied in turn cost {ratio:.3f}x what 8 cost "
              f"for the same number of matches on the {leg} leg (ceiling {ceiling:.2f}x, {many:.3f}s vs "
              f"{few:.3f}s, recorded {baseline[key]:.3f}x). A pattern is being recompiled on every match "
              "once the cycle outgrows what the runtime keeps compiled, which is how #4392 shipped in "
              "0.69.0-rc1 (a 16-entry LRU list). Look at rx_cached in runtime/rs/src/regex.rs (native) "
              "and at how stdlib/regex_engine.almd reaches its program (wasm). Keep the patterns "
              "compiled; do not raise the ceiling.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x the 8-pattern row "
          f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYRX

FRAMEBUF_CEILING_NATIVE=10
FRAMEBUF_CEILING_WASM=3
FRAMEBUF_CEILING_LOCAL_WASM=15
MUTPARAM_CEILING_NATIVE=10
MUTPARAM_CEILING_WASM=3
fb_out=$(mktemp -t perf-ratio-framebuf.XXXXXX.json)
trap 'rm -f "$out" "$sb_out" "$wf_out" "$rx_out" "$fb_out" "${mm_out:-}"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench framebuf-global,framebuf-local,framebuf-param \
  --label ratchet-framebuf --out "$fb_out"
python3 - "$fb_out" "$BASELINE_FILE" "$FRAMEBUF_CEILING_NATIVE" "$FRAMEBUF_CEILING_WASM" "$MIN_SECONDS" "$FRAMEBUF_CEILING_LOCAL_WASM" \
  "$MUTPARAM_CEILING_NATIVE" "$MUTPARAM_CEILING_WASM" <<'PYFB'
import json, sys
sys.path.insert(0, "research/benchmark/perf")
from bench import QUICK_ARGS

out_path, baseline_path, ceiling_native, ceiling_wasm, min_s, ceiling_local_wasm, mp_native, mp_wasm = sys.argv[1:9]
ceilings = {"native": float(ceiling_native), "wasm": float(ceiling_wasm)}
mp_ceilings = {"native": float(mp_native), "wasm": float(mp_wasm)}
min_s = float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

def frames(bench):
    return int(QUICK_ARGS[bench].split(":")[1])

failed = False
for leg in ("native", "wasm"):
    key = f"framebuf-{leg}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the frame buffer relation was "
                 "added without its recorded value; add the line on purpose.")
    g = data["framebuf-global"]["variants"][f"framebuf-global/{leg}"]["min"]
    l = data["framebuf-local"]["variants"][f"framebuf-local/{leg}"]["min"]
    if l < min_s:
        sys.exit(f"::error::perf-ratio: framebuf-local/{leg} min {l}s is under the {min_s}s floor — "
                 "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    ratio = (g / frames("framebuf-global")) / (l / frames("framebuf-local"))
    ceiling = ceilings.get(leg)
    if ceiling is None:
        print(f"perf-ratio: {key:20s} {ratio:.3f}x the local buffer per frame "
              f"(reported, recorded {baseline[key]:.3f}x)")
        continue
    if ratio > ceiling:
        print(f"::error::perf-ratio: a frame written into a module-level buffer costs {ratio:.3f}x the "
              f"same frame written into a local one on the {leg} leg (ceiling {ceiling:.2f}x, {g:.3f}s for "
              f"{frames('framebuf-global')} frames vs {l:.3f}s for {frames('framebuf-local')}, recorded "
              f"{baseline[key]:.3f}x). A `mut` argument that is a module-level `var` is being copied on "
              "every call, which is how #4550 shipped in 0.69.0. Look at how a stdlib `mut`-param call "
              "on a global place renders (render_call_with_taken_global_places in "
              "crates/almide-codegen/src/walker/expressions_calls_binops.rs, native) and whether the "
              "call site moves the global in (try_move_in_global in "
              "crates/almide-wasm/src/writeback_move.rs, wasm). Do not raise the ceiling.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x the local buffer per frame "
          f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}x) ok")
# The same local frame, wasm over native: what one `bytes.put_f32_le` costs
# on the wasm leg against the native one, where LLVM inlines the wrapper.
# 0.69.0 read 14.8-18.9x (the wrapper called `bytes.fits` with an RC inc/dec
# around it on every write); the wasm leg inlining that predicate (#4550)
# read 11.0-12.6x, by runner class. The ceiling catches the call coming back.
key = "framebuf-local-wasm-native"
if key not in baseline:
    sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — add the line on purpose.")
lw = data["framebuf-local"]["variants"]["framebuf-local/wasm"]["min"]
ln = data["framebuf-local"]["variants"]["framebuf-local/native"]["min"]
ratio = lw / ln
if ratio > float(ceiling_local_wasm):
    print(f"::error::perf-ratio: a local frame costs {ratio:.3f}x on wasm what it costs natively (ceiling "
          f"{float(ceiling_local_wasm):.2f}x, {lw:.3f}s vs {ln:.3f}s, recorded {baseline[key]:.3f}x). Look at "
          "whether the typed byte IO wrappers still inline their bounds predicate on the wasm leg "
          "(crates/almide-wasm/src/inline_calls.rs, the byte-view param). Do not raise the ceiling.")
    failed = True
else:
    print(f"perf-ratio: {key:20s} {ratio:.3f}x native per local frame "
          f"(ceiling {float(ceiling_local_wasm):.2f}, recorded {baseline[key]:.3f}x) ok")
for leg in ("native", "wasm"):
    key = f"framebuf-param-{leg}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the mut param relation was "
                 "added without its recorded value; add the line on purpose.")
    p = data["framebuf-param"]["variants"][f"framebuf-param/{leg}"]["min"]
    l = data["framebuf-local"]["variants"][f"framebuf-local/{leg}"]["min"]
    ratio = (p / frames("framebuf-param")) / (l / frames("framebuf-local"))
    ceiling = mp_ceilings[leg]
    if ratio > ceiling:
        print(f"::error::perf-ratio: a frame written through a `mut b: Bytes` helper costs {ratio:.3f}x the "
              f"same frame written inline on the {leg} leg (ceiling {ceiling:.2f}x, {p:.3f}s for "
              f"{frames('framebuf-param')} frames vs {l:.3f}s for {frames('framebuf-local')}, recorded "
              f"{baseline[key]:.3f}x). A `mut` param handed on to a stdlib `mut` call is being copied on "
              "every call, which is #4580. Look at whether the helper's tail call keeps its tail position "
              "(lower_bytes_call's linked fallback in crates/almide-wasm/src/bytes.rs) and moves the dying "
              "param in (take_move_in / try_move_in_arg in crates/almide-wasm/src/writeback_move.rs). "
              "Do not raise the ceiling.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x the inline writes per frame "
          f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYFB

MUTMAP_CEILING_NATIVE=3
MUTMAP_CEILING_WASM=5
mm_out=$(mktemp -t perf-ratio-mutmap.XXXXXX.json)
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench mutmap-param,mutmap-local \
  --label ratchet-mutmap --out "$mm_out"
python3 - "$mm_out" "$BASELINE_FILE" "$MUTMAP_CEILING_NATIVE" "$MUTMAP_CEILING_WASM" "$MIN_SECONDS" <<'PYMM'
import json, sys
sys.path.insert(0, "research/benchmark/perf")
from bench import QUICK_ARGS

out_path, baseline_path, ceiling_native, ceiling_wasm, min_s = sys.argv[1:6]
ceilings = {leg: float(c) for leg, c in (("native", ceiling_native), ("wasm", ceiling_wasm)) if c}
min_s = float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

def rounds(bench):
    return int(QUICK_ARGS[bench].split(":")[1])

failed = False
for leg in ("native", "wasm"):
    key = f"mutmap-{leg}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the mut map relation was "
                 "added without its recorded value; add the line on purpose.")
    p = data["mutmap-param"]["variants"][f"mutmap-param/{leg}"]["min"]
    l = data["mutmap-local"]["variants"][f"mutmap-local/{leg}"]["min"]
    if l < min_s:
        sys.exit(f"::error::perf-ratio: mutmap-local/{leg} min {l}s is under the {min_s}s floor — "
                 "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    ratio = (p / rounds("mutmap-param")) / (l / rounds("mutmap-local"))
    ceiling = ceilings.get(leg)
    if ceiling is None:
        print(f"perf-ratio: {key:20s} {ratio:.3f}x the inline writes per round "
              f"(reported, recorded {baseline[key]:.3f}x)")
        continue
    if ratio > ceiling:
        print(f"::error::perf-ratio: a Map written through a `mut m` helper costs {ratio:.3f}x the same "
              f"writes inline on the {leg} leg (ceiling {ceiling:.2f}x, {p:.3f}s for {rounds('mutmap-param')} "
              f"rounds vs {l:.3f}s for {rounds('mutmap-local')}, recorded {baseline[key]:.3f}x). A `mut` Map "
              "param is being copied on every write, which is #4580. Look at whether an owned param reaches "
              "the in-place set (try_map_set_in_place in crates/almide-wasm/src/map_inplace.rs). "
              "Do not raise the ceiling.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x the inline writes per round "
          f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYMM

MUTSET_CEILING_NATIVE=4
MUTSET_CEILING_WASM=5
ms_out=$(mktemp -t perf-ratio-mutset.XXXXXX.json)
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench mutset-param,mutset-local \
  --label ratchet-mutset --out "$ms_out"
python3 - "$ms_out" "$BASELINE_FILE" "$MUTSET_CEILING_NATIVE" "$MUTSET_CEILING_WASM" "$MIN_SECONDS" <<'PYMS'
import json, sys
sys.path.insert(0, "research/benchmark/perf")
from bench import QUICK_ARGS

out_path, baseline_path, ceiling_native, ceiling_wasm, min_s = sys.argv[1:6]
ceilings = {"native": float(ceiling_native), "wasm": float(ceiling_wasm)}
min_s = float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

def rounds(bench):
    return int(QUICK_ARGS[bench].split(":")[1])

failed = False
for leg in ("native", "wasm"):
    key = f"mutset-{leg}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the mut set relation was "
                 "added without its recorded value; add the line on purpose.")
    p = data["mutset-param"]["variants"][f"mutset-param/{leg}"]["min"]
    l = data["mutset-local"]["variants"][f"mutset-local/{leg}"]["min"]
    if l < min_s:
        sys.exit(f"::error::perf-ratio: mutset-local/{leg} min {l}s is under the {min_s}s floor — "
                 "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    ratio = (p / rounds("mutset-param")) / (l / rounds("mutset-local"))
    ceiling = ceilings[leg]
    if ratio > ceiling:
        print(f"::error::perf-ratio: a Set rebound through a `mut s` helper costs {ratio:.3f}x the same "
              f"inserts inline on the {leg} leg (ceiling {ceiling:.2f}x, {p:.3f}s for {rounds('mutset-param')} "
              f"rounds vs {l:.3f}s for {rounds('mutset-local')}, recorded {baseline[key]:.3f}x). A `mut` Set "
              "param is being copied on every insert, which is #4582. Look at whether the rebound param "
              "moves into the op's owned twin (`almide_rt_set_insert_owned`). Do not raise the ceiling.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x the inline inserts per round "
          f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYMS

MUTREAD_CEILING_NATIVE=3
MUTREAD_CEILING_WASM=3
mr_out=$(mktemp -t perf-ratio-mutread.XXXXXX.json)
trap 'rm -f "$out" "$sb_out" "$wf_out" "$rx_out" "$fb_out" "$mr_out" "${mm_out:-}" "${ms_out:-}"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench mutread-arg,mutread-var,mutread-let \
  --label ratchet-mutread --out "$mr_out"
python3 - "$mr_out" "$BASELINE_FILE" "$MUTREAD_CEILING_NATIVE" "$MUTREAD_CEILING_WASM" "$MIN_SECONDS" <<'PYMR'
import json, sys
sys.path.insert(0, "research/benchmark/perf")
from bench import QUICK_ARGS

out_path, baseline_path, ceiling_native, ceiling_wasm, min_s = sys.argv[1:6]
ceilings = {"native": float(ceiling_native), "wasm": float(ceiling_wasm)}
min_s = float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

def rounds(bench):
    return int(QUICK_ARGS[bench].split(":")[1])

failed = False
for leg in ("native", "wasm"):
    h = data["mutread-let"]["variants"][f"mutread-let/{leg}"]["min"]
    if h < min_s:
        sys.exit(f"::error::perf-ratio: mutread-let/{leg} min {h}s is under the {min_s}s floor — "
                 "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    for row in ("arg", "var"):
        key = f"mutread-{row}-{leg}"
        if key not in baseline:
            sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the mut read relation was "
                     "added without its recorded value; add the line on purpose.")
        bench = f"mutread-{row}"
        r = data[bench]["variants"][f"{bench}/{leg}"]["min"]
        ratio = (r / rounds(bench)) / (h / rounds("mutread-let"))
        ceiling = ceilings[leg]
        if ratio > ceiling:
            print(f"::error::perf-ratio: a `mut` call whose argument reads the buffer it lends costs {ratio:.3f}x "
                  f"the same call with the read in a `let` first on the {leg} leg ({bench}, ceiling {ceiling:.2f}x, "
                  f"{r:.3f}s for {rounds(bench)} rounds vs {h:.3f}s for {rounds('mutread-let')}, recorded "
                  f"{baseline[key]:.3f}x). The buffer is being copied on every call, which is #4594. Look at "
                  "whether the call site still moves the buffer in while a borrowed call in another argument "
                  "reads it (other_arg_holds / mentions_beyond_scalar in crates/almide-wasm/src/writeback_move.rs). "
                  "Do not raise the ceiling.")
            failed = True
            continue
        print(f"perf-ratio: {key:20s} {ratio:.3f}x the hoisted read per round "
              f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYMR

BTREES_RELATION_CEILING=1.15
python3 - "$out" "$BASELINE_FILE" "$BTREES_RELATION_CEILING" <<'PYBT'
import json, sys

out_path, baseline_path, ceiling = sys.argv[1:4]
ceiling = float(ceiling)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)
key = "btrees-treealloc"
if key not in baseline:
    sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the btrees relation was added "
             "without its recorded value; add the line on purpose.")
bt = data["btrees"]["variants"]["btrees/native"]["median"]
ta = data["treealloc"]["variants"]["treealloc/native"]["median"]
ratio = bt / ta
if ratio > ceiling:
    sys.exit(f"::error::perf-ratio: btrees runs {ratio:.3f}x treealloc's native time for the same "
             f"trees (ceiling {ceiling:.2f}, {bt:.3f}s vs {ta:.3f}s, recorded {baseline[key]:.3f}). The "
             "program that renders whole on the certified native leg lost the region window there "
             "(rc4: every node a Box). Restore the window on that leg; do not raise the ceiling.")
print(f"perf-ratio: {key:20s} {ratio:.3f}x treealloc's native time "
      f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}) ok")
PYBT

GLOBALREAD_CEILING_NATIVE=4
GLOBALREAD_CEILING_WASM=3
gr_out=$(mktemp -t perf-ratio-globalread.XXXXXX.json)
trap 'rm -f "$out" "$sb_out" "$wf_out" "$rx_out" "$fb_out" "$gr_out" "${mm_out:-}" "${mr_out:-}"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
python3 research/benchmark/perf/bench.py \
  --quick --runs "$RUNS" --legs native,wasm \
  --bench globalread-global,globalread-local \
  --label ratchet-globalread --out "$gr_out"
python3 - "$gr_out" "$BASELINE_FILE" "$GLOBALREAD_CEILING_NATIVE" "$GLOBALREAD_CEILING_WASM" "$MIN_SECONDS" <<'PYGR'
import json, sys
sys.path.insert(0, "research/benchmark/perf")
from bench import QUICK_ARGS

out_path, baseline_path, ceiling_native, ceiling_wasm, min_s = sys.argv[1:6]
ceilings = {"native": float(ceiling_native), "wasm": float(ceiling_wasm)}
min_s = float(min_s)
data = json.load(open(out_path))["results"]
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

def frames(bench):
    return int(QUICK_ARGS[bench].split(":")[1])

failed = False
for leg in ("native", "wasm"):
    key = f"globalread-{leg}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the global read relation was "
                 "added without its recorded value; add the line on purpose.")
    g = data["globalread-global"]["variants"][f"globalread-global/{leg}"]["min"]
    l = data["globalread-local"]["variants"][f"globalread-local/{leg}"]["min"]
    if l < min_s:
        sys.exit(f"::error::perf-ratio: globalread-local/{leg} min {l}s is under the {min_s}s floor — "
                 "grow the QUICK_ARGS entry instead of gating on spawn noise.")
    ratio = (g / frames("globalread-global")) / (l / frames("globalread-local"))
    ceiling = ceilings[leg]
    if ratio > ceiling:
        print(f"::error::perf-ratio: a frame of lookups in module-level maps costs {ratio:.3f}x the "
              f"same lookups in a map passed as a parameter on the {leg} leg (ceiling {ceiling:.2f}x, "
              f"{g:.3f}s for {frames('globalread-global')} frames vs {l:.3f}s for "
              f"{frames('globalread-local')}, recorded {baseline[key]:.3f}x). A read of a module-level `var` "
              "(a borrowed argument, a field read, a `for` head) is copying the whole var, which is how "
              "#4562 shipped in 0.69.1. Look at how a global place renders natively (global_snapshot_place "
              "in crates/almide-codegen/src/walker/expressions_calls_binops.rs on the standard codegen, and "
              "the heap-slot reads on the certified render if the program renders there). Do not raise "
              "the ceiling.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x the parameter per frame "
          f"(ceiling {ceiling:.2f}, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYGR

# #5139: http.serve_with_limits against hyper's HTTP/1.1 server on one echo,
# a new connection for each request (what the server's `Connection: close`
# asks of a client). The floor is on requests a second, Almide / hyper. A round
# is 2000 requests: unbounded rounds opened some 600,000 connections in all,
# and on the CI runner whole rounds then got no connection through.
HTTPSERVE_FLOOR=0.80
hs_out=$(mktemp -t perf-ratio-httpserve.XXXXXX.json)
trap 'rm -f "$out" "$sb_out" "$wf_out" "$rx_out" "$fb_out" "$gr_out" "${mm_out:-}" "${mr_out:-}" "$hs_out"; rm -rf "$idiom_dir" "$vic_dir"' EXIT
python3 research/benchmark/perf/httpserve/bench.py --runs "$RUNS" --seconds 1 --requests 2000 --conns 1,8 --modes close --out "$hs_out"
python3 - "$hs_out" "$BASELINE_FILE" "$HTTPSERVE_FLOOR" <<'PYHS'
import json, sys

out_path, baseline_path, floor = sys.argv[1:4]
floor = float(floor)
baseline = {}
for line in open(baseline_path):
    line = line.split("#", 1)[0].strip()
    if line:
        k, v = line.split()
        baseline[k] = float(v)

rows = {(r["server"], r["conns"]): r for r in json.load(open(out_path))["results"]}
failed = False
for conns in (1, 8):
    key = f"httpserve-close-{conns}"
    if key not in baseline:
        sys.exit(f"::error::perf-ratio: baseline has no `{key}` row — the http.serve relation was "
                 "added without its recorded value; add the line on purpose.")
    almide, hyper = rows["almide", conns], rows["hyper", conns]
    if almide["errors"] or hyper["errors"]:
        sys.exit(f"::error::perf-ratio: {key}: {almide['errors']} requests to Almide and {hyper['errors']} to hyper "
                 "failed, so the row measured something other than the two servers.")
    ratio = almide["rps"]["median"] / hyper["rps"]["median"]
    if ratio < floor:
        print(f"::error::perf-ratio: http.serve_with_limits answers {ratio:.3f}x the requests a second hyper does "
              f"at {conns} connection(s) (floor {floor:.2f}, {almide['rps']['median']:.0f} vs "
              f"{hyper['rps']['median']:.0f}, recorded {baseline[key]:.3f}x). Before #5139 it read 0.4-0.6x: each "
              "connection was passed through a new thread, the serving thread and a handler thread. Look at "
              "whether HttpServerDesk (crates/almide-rt-core/src/http_server_core.rs) still does one connection "
              "on one thread, and at the system calls of one request under strace. Do not lower the floor.")
        failed = True
        continue
    print(f"perf-ratio: {key:20s} {ratio:.3f}x hyper's requests a second "
          f"(floor {floor:.2f}, recorded {baseline[key]:.3f}x) ok")
sys.exit(1 if failed else 0)
PYHS
