#!/usr/bin/env bash
set -euo pipefail

export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

BASELINE_FILE="scripts/edit-loop-scale-baseline.txt"
RUNS="${EDIT_LOOP_RUNS:-40}"
SLOPE_BUDGET_PCT="${EDIT_LOOP_SLOPE_BUDGET_PCT:-15}"
RATIO_BUDGET_PCT="${EDIT_LOOP_RATIO_BUDGET_PCT:-25}"
SHARE_BUDGET_PCT="${EDIT_LOOP_SHARE_BUDGET_PCT:-20}"

CORPUS_FILE_FLOOR=250
CORPUS_LINE_FLOOR=25000
TEN_K_LINE_FLOOR=9000
TOP_MIN_MS_FLOOR=40
FE_LINES_FLOOR=28000
FE_SOURCES_FLOOR=300
PHASE_MIN_MS_FLOOR=1.0

ALMIDE_BIN="${ALMIDE_BIN:-$PWD/target/release/almide}"

OUT=$(mktemp -t editloop-scale.XXXXXX.json)
trap 'rm -f "$OUT"' EXIT

runner_class() {
  local m=""
  if [ -n "${EDIT_LOOP_RUNNER_CLASS:-}" ]; then
    m="$EDIT_LOOP_RUNNER_CLASS"
  elif command -v lscpu >/dev/null 2>&1; then
    m=$(lscpu | sed -n 's/^Model name:[[:space:]]*//p' | head -1)
  fi
  if [ -z "$m" ] && [ -r /proc/cpuinfo ]; then
    m=$(sed -n 's/^model name[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -1)
  fi
  if [ -z "$m" ]; then
    m=$(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)
  fi
  echo "$m" | tr -s '[:space:]' ' ' | sed 's/^ //; s/ $//'
}
RUNNER_CLASS="$(runner_class)"
[ -n "$RUNNER_CLASS" ] || RUNNER_CLASS="unknown"

python3 research/benchmark/editloop/scale.py --runs "$RUNS" --almide "$ALMIDE_BIN" --out "$OUT"

python3 - "$OUT" "$BASELINE_FILE" "$SLOPE_BUDGET_PCT" "$RATIO_BUDGET_PCT" \
    "$CORPUS_FILE_FLOOR" "$CORPUS_LINE_FLOOR" "$TEN_K_LINE_FLOOR" "$TOP_MIN_MS_FLOOR" \
    "$SHARE_BUDGET_PCT" "$FE_LINES_FLOOR" "$FE_SOURCES_FLOOR" "$PHASE_MIN_MS_FLOOR" \
    "$RUNNER_CLASS" <<'PY'
import json, sys

out_path, baseline_path = sys.argv[1:3]
slope_budget, ratio_budget = float(sys.argv[3]), float(sys.argv[4])
file_floor, line_floor = int(sys.argv[5]), int(sys.argv[6])
ten_k_floor, top_min_floor = int(sys.argv[7]), float(sys.argv[8])
share_budget = float(sys.argv[9])
fe_lines_floor, fe_sources_floor = int(sys.argv[10]), int(sys.argv[11])
phase_min_floor = float(sys.argv[12])
runner_class = sys.argv[13]

PHASES = ["lex", "parse", "check"]
# Rows anchored per runner class (see `ratio` in the header). Every other row
# has ONE anchor and gates on every runner.
#   ratio      per class only — one value for every CPU is meaningless for it.
#   share_lex  a class anchor per measured class (owner ruling 2026-11-06),
#              plus a shared anchor that gates any class without its own, so no
#              runner loses this row.
CLASS_ROWS = {"ratio", "share_lex"}
CLASS_ONLY_ROWS = {"ratio"}
# A class anchor needs this many CI runs on that class behind it.
CLASS_MIN_RUNS = 3

d = json.load(open(out_path))
rungs = d["rungs"]
floor, top = rungs[0], rungs[-1]
ten = next((r for r in rungs if ten_k_floor <= r["lines"] <= 12000), None)

fatal = []
if d["corpus"]["files"] < file_floor:
    fatal.append(f"corpus shrank to {d['corpus']['files']} modules (floor {file_floor}) — the "
                 "ladder is measuring a smaller project than the baseline was anchored on")
if top["lines"] < line_floor:
    fatal.append(f"top rung is {top['lines']} lines (floor {line_floor}) — same")
if ten is None:
    fatal.append(f"no rung landed in the 9k-12k headline band; rungs were "
                 f"{[r['lines'] for r in rungs]}")
if top["min"] < top_min_floor:
    fatal.append(f"top rung min {top['min']:.1f}ms is under the {top_min_floor:.0f}ms floor — "
                 "at that scale wall-clock is process-spawn noise, so either the corpus "
                 "collapsed or `check` stopped doing the work. A real 3x win re-anchors "
                 "this floor on purpose.")

# ── per-phase blindness floors (#1311) ──────────────────────────────────────
# These run BEFORE the shares are read. A share computed from a phase that
# reported nothing is not a lenient measurement, it is a fabricated one.
if not d.get("timings"):
    fatal.append("the ladder ran WITHOUT --timings, so there are no phase numbers at all. "
                 "The per-phase anchors cannot be evaluated and this gate must not report "
                 "green on the wall-clock half alone.")
elif not d.get("phase_shares") or not d.get("phase_slopes"):
    fatal.append("--timings was requested but no phase split came back — every rung must "
                 "carry an `almide-timings` line. Either the flag stopped working or the "
                 "phase accounting was removed from the compiler.")
else:
    if top.get("fe_lines", 0) < fe_lines_floor:
        fatal.append(f"the front end reported lexing {top.get('fe_lines')} lines at the top "
                     f"rung (floor {fe_lines_floor}) — the corpus shrank, or the compiler "
                     "stopped reading the modules it was handed")
    if top.get("fe_sources", 0) < fe_sources_floor:
        fatal.append(f"the front end reported {top.get('fe_sources')} source texts at the top "
                     f"rung (floor {fe_sources_floor}) — same")
    for name in PHASES:
        got = top["phase"][name]["min"]
        if got < phase_min_floor:
            fatal.append(f"top-rung `{name}` phase measured {got:.3f}ms, under the "
                         f"{phase_min_floor:.1f}ms floor — a phase that reports ~0 is an "
                         "instrumentation hole (a deleted phase_scope), and it would poison "
                         "every share it appears in rather than fail one band")
    if d["phase_slopes"].get("check") is None:
        fatal.append("slope_check could not be computed — fewer than two rungs showed the "
                     "check phase growing with project size at all. That is a broken ladder, "
                     "not a linear compiler, and it must not skip the anchor silently")
    if top["phase"]["other"]["min"] < 0:
        fatal.append(f"the residual `other` phase measured {top['phase']['other']['min']:.3f}ms "
                     "— negative means the accounted phases outran the process total, so the "
                     "phase spans are nesting and double-counting")

if fatal:
    for f in fatal:
        print(f"::error::editloop-scale: {f}")
    sys.exit(1)

slope = d["slope_min"]
ratio = ten["min"] / floor["min"]
shares = d["phase_shares"]
phase_slopes = d["phase_slopes"]

print(f"editloop-scale: headline rung {ten['lines']} lines — "
      f"p50 {ten['p50']:.1f}ms / p95 {ten['p95']:.1f}ms "
      f"(min {ten['min']:.1f}ms, {d['runs']} interleaved runs, load {d['loadavg'][0]:.1f}) "
      "— REPORTED, not anchored: this statistic tracks the machine, not the compiler")
print("editloop-phase: top rung %d project lines / %d lines lexed — "
      % (top["lines"], top["fe_lines"])
      + "  ".join("%s %.1fms (%.0fk lines/s)"
                  % (n, top["phase"][n]["min"], top["k_lines_per_sec"][n]) for n in PHASES)
      + "  other %.1fms" % top["phase"]["other"]["min"]
      + " — throughput REPORTED, not anchored (it is a machine speed)")
print("editloop-phase: per-phase slope — "
      + "  ".join("%s %s" % (n, "n/a" if phase_slopes[n] is None else "%.3f" % phase_slopes[n])
                  for n in PHASES)
      + "   (only slope_check is anchored; lex/parse are small differences of small "
        "numbers — see the header)")

print(f"editloop-scale: runner class `{runner_class}` (the CPU model; `ratio` is anchored per class)")

# Two line shapes. `name value` — one anchor for every runner. And
# `name | <CPU model> | value | runs` — a per-class anchor (CLASS_ROWS only),
# `runs` being how many CI runs on that class the value is the median of.
try:
    baseline, class_anchors = {}, {}
    for lineno, line in enumerate(open(baseline_path), 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if "|" in line:
            parts = [p.strip() for p in line.split("|")]
            if len(parts) != 4:
                sys.exit(f"::error::editloop-scale: {baseline_path}:{lineno}: a class anchor is "
                         "`name | <CPU model> | value | runs`")
            name, model, value, runs = parts
            if name not in CLASS_ROWS:
                sys.exit(f"::error::editloop-scale: {baseline_path}:{lineno}: `{name}` is not a "
                         f"per-class row ({sorted(CLASS_ROWS)}); it has one anchor for every runner")
            if int(runs) < CLASS_MIN_RUNS:
                sys.exit(f"::error::editloop-scale: {baseline_path}:{lineno}: the `{name}` anchor "
                         f"for `{model}` rests on {runs} run(s); a class anchor needs at least "
                         f"{CLASS_MIN_RUNS} CI runs on that class")
            class_anchors.setdefault(name, {})[" ".join(model.split())] = float(value)
        else:
            k, v = line.split()
            if k in CLASS_ONLY_ROWS:
                sys.exit(f"::error::editloop-scale: {baseline_path}:{lineno}: `{k}` is anchored per "
                         "runner class — one value for every CPU is what made it pass or fail by "
                         "the runner draw. Write `"
                         f"{k} | <CPU model> | value | runs`.")
            baseline[k] = float(v)
except FileNotFoundError:
    with open(baseline_path, "w") as f:
        f.write("# edit-loop scale-invariance anchors (see scripts/check-edit-loop-scale.sh)\n")
        f.write(f"slope {slope:.3f}\n")
        f.write(f"# ratio on {runner_class}, ONE run: replace with the median of "
                f"{CLASS_MIN_RUNS}+ runs on the class\n# ratio | {runner_class} | {ratio:.2f} | 1\n")
        for n in PHASES:
            f.write(f"share_{n} {shares[n]:.4f}\n")
        f.write(f"slope_check {phase_slopes['check']:.3f}\n")
    print(f"editloop-scale: no baseline; wrote {baseline_path}")
    sys.exit(0)

missing = {"slope", "slope_check"} | {f"share_{n}" for n in PHASES}
missing -= CLASS_ROWS - CLASS_ONLY_ROWS
missing -= set(baseline)
missing |= CLASS_ONLY_ROWS - set(class_anchors)
missing |= {n for n in CLASS_ROWS - CLASS_ONLY_ROWS if n not in baseline}
if missing:
    sys.exit(f"::error::editloop-scale: baseline has no entry for {sorted(missing)} — "
             "an anchored quantity was added without anchoring it (a per-class row needs at least "
             "one class); add the line on purpose.")

# Resolve the per-class rows for this runner. An unanchored class reports and
# does not gate those rows; the class-independent rows below still gate.
unanchored, class_scoped = [], set()
for name in sorted(CLASS_ROWS):
    if runner_class in class_anchors.get(name, {}):
        baseline[name] = class_anchors[name][runner_class]
        class_scoped.add(name)
    elif name in CLASS_ONLY_ROWS:
        unanchored.append(name)
    # else: no class anchor for this runner — the shared anchor in `baseline` gates

# (name, measured, budget %, floor as a fraction of baseline).
# The share floors are SYMMETRIC with their ceilings, unlike slope/ratio: a share
# FALLING is not "the ladder went blind", it is another phase having grown, and
# that is precisely the regression per-phase resolution was added to see. The
# asymmetric 0.75/0.85 treatment would blind that direction.
checks = [("slope", slope, slope_budget, 0.85),
          ("ratio", ratio, ratio_budget, 0.75),
          ("slope_check", phase_slopes["check"], slope_budget, 0.85)]
checks += [(f"share_{n}", shares[n], share_budget, 1 - share_budget / 100) for n in PHASES]

failed = False
drifted = []
for name, value, budget, floor_frac in checks:
    if name in unanchored:
        known = ", ".join(sorted(class_anchors[name]))
        print(f"editloop-scale: {name:12s} {value:.4f} (unanchored runner class `{runner_class}`) "
              "REPORTED, not gated")
        print(f"::warning::editloop-scale: unanchored runner class `{runner_class}` for `{name}` "
              f"(read {value:.4f}); add an anchor from >= {CLASS_MIN_RUNS} runs on this class: "
              f"`{name} | {runner_class} | <median> | <runs>` in {baseline_path}. "
              f"Anchored classes: {known}.")
        continue
    base = baseline[name]
    ceiling = base * (1 + budget / 100)
    band_floor = base * floor_frac
    verdict = "ok"
    if value > ceiling:
        verdict = f"OVER ceiling {ceiling:.4f}"
        failed = True
    elif value < band_floor:
        verdict = f"UNDER floor {band_floor:.4f} (ladder broke, or a durable win — re-anchor on purpose)"
        failed = True
    else:
        # Half the band used: in budget, but past anything run-to-run spread
        # explains (see DRIFT in the header). Only the directions the band
        # guards — a share both ways, slope/ratio upward.
        half_up = base * (1 + budget / 200)
        half_down = base * (1 - (1 - floor_frac) / 2)
        if value > half_up or (name.startswith("share_") and value < half_down):
            verdict = f"ok, but past half its band ({100 * (value / base - 1):+.1f}%)"
            drifted.append(name)
    scope = (f", class `{runner_class}`" if name in class_scoped
             else ", shared anchor" if name in CLASS_ROWS else "")
    print(f"editloop-scale: {name:12s} {value:.4f} (baseline {base:.4f}, +/-{budget:.0f}% budget{scope}) {verdict}")

if drifted and not failed:
    print(f"::warning::editloop-scale: {', '.join(drifted)} used more than half the band. One run "
          "can read this far out; if the next runs on develop agree, the anchor has drifted "
          "(accepted cost accumulating) — re-anchor on purpose before it fails unrelated PRs (#3328).")

if failed:
    print("::error::editloop-scale: the edit loop left its scale band. `slope` over 1.3 means")
    print("`almide check` is going superlinear in project size — the usual cause is a pass that")
    print("rescans an accumulating table per module (import resolution, UFCS dispatch, the")
    print("checker's module env) instead of indexing it. `ratio` over its ceiling with `slope`")
    print("flat means the per-line work got uniformly more expensive. `slope_check` over its")
    print("ceiling with `slope` still inside it means the checker went superlinear and a")
    print("cheaper lexer is hiding it in the aggregate. A `share_*` out of band names the")
    print("phase directly: the share that ROSE is the phase that got slower, and the shares")
    print("that fell are the ones that merely paid for it.")
    print("Reproduce locally:")
    print("  python3 research/benchmark/editloop/scale.py --runs 40")
    print("  almide check --timings <entry>      # the same split for one project")
    print("If the change is intentional, move scripts/edit-loop-scale-baseline.txt in the SAME")
    print("change with the reasoning in the commit message.")
    sys.exit(1)
PY
