#!/usr/bin/env python3
"""EDIT-LOOP SCALE LADDER — `almide check` latency as a function of project size (#1334).

The README publishes `almide check` at 22.7ms on a 268-line file. That number is
real, but it does not establish the property the roadmap's axis A promises ("the
edit loop is scale-independent"): a fast check on a small file is also exactly what
a QUADRATIC compiler produces. The distinguishing measurement is the same command
run over a ladder of sizes, and the distinguishing statistic is the SLOPE.

THE CORPUS is this repository's own stdlib: 300 hand-written `.almd` modules,
~30k lines, byte-sorted, copied into a scratch project whose `main.almd` imports
them all. Nothing is synthesized — a generated 10k-line file has uniform shape and
would exercise one code path deeply instead of the spread real code produces. The
stdlib is the largest coherent Almide codebase that exists, it is written by hand
for real use, and (unlike `spec/`, whose independent test files declare colliding
top-level type and constructor names when composed into one program) it composes
into a single project that type-checks clean.

RUNGS are nested prefixes of that byte-sorted list at cumulative-line targets, so
rung k's sources are a subset of rung k+1's and the only variable is size. Rung 0
is the entry alone: the constant floor (process spawn and the front end's fixed
cost; since #4071 an auto-imported bundled module is loaded only when a source
reaches it, so the floor no longer checks the stdlib and every corpus rung
does — the ratio anchor moved for it). Marginal time is measured
against that floor, which is what makes the slope a statement about the project's
lines rather than about the compiler's startup.

WHICH STATISTIC. Every rung is timed with the runs INTERLEAVED (round robin, not
rung-at-a-time) so a burst of machine load lands on every rung instead of on one.
Beyond that:

  * `min` is the least-contaminated observation and the one the ratchet uses.
  * `p50`/`p95` are what a human or an agent actually waits on, so they are what
    gets reported and published — but they are NOT gateable on a shared runner.
    Measured here on 2026-08-13 on one M4 Pro, same commit, same corpus: at load
    average 42 the top rung read p50 752ms / p95 1231ms against min 292ms, and
    the slope computed from p50 read 1.53 against 1.13 from min. The tail tracks
    the machine, the slope from `min` does not. See scripts/check-edit-loop-scale.sh.

PER-PHASE RESOLUTION (#1311). Each rung is checked with `--timings`, so the same
interleaved samples that give the wall clock above also give the front end split
into lex / parse / check (plus a named `other` residual: file I/O, import
resolution, canonicalization, the lowering behind the unused-var warnings). One
aggregate number cannot see a checker regression hidden behind a fast lexer; the
split can. It buys three more slopes — one per phase, so superlinearity is
LOCALIZED rather than merely detected — and the phase SHARES, which are what
catches a phase that got uniformly more expensive while the ladder's shape held.

  Cost of asking: the instrumentation is off unless `--timings` is passed, and
  when passed it is 2 clock reads plus a newline scan per source. That matters
  because the SAME run feeds the wall-clock anchors, which were baselined without
  it. Measured A/B, 2026-08-14, M4 Pro, four 40-run ladders each way, alternated
  (timings, plain, timings, plain, ...) so drift lands on both arms, load 1.6-2.1:

      top rung min   124.37ms with --timings   124.89ms without   (-0.4%)
      top rung p50   126.41ms                  127.00ms           (-0.5%)
      slope           1.150                     1.151
      ratio           4.313                     4.311

  The instrumented arm read marginally FASTER, i.e. the overhead is below this
  ladder's own run-to-run spread and the two anchors are unmoved in the third
  decimal. So the ladder is run ONCE, with `--timings`, and the wall-clock
  anchors keep reading the same quantity they were baselined on.

Usage:
  python3 scale.py                       # default ladder, 40 interleaved runs
  python3 scale.py --runs 60 --out r.json
  python3 scale.py --targets 0,2000,10000  # custom cumulative-line rungs
  python3 scale.py --no-timings          # wall clock only (the A/B control)
"""

import argparse
import datetime
import glob
import json
import math
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))

# Stdlib sources that do not stand alone as a user module: they are re-exported
# or intrinsic-only shims whose names the compiler resolves specially, so a
# renamed copy of them fails to check on its own. Excluded by name (not by
# "whatever fails today") so that a NEW failure is a gate failure rather than a
# silently shrinking corpus.
#
# http.almd and json.almd joined the set in #2373, and they belong to the same
# class rather than being new breakage: they name `HttpRequest`, `HttpResponse`
# and `JsonPath`, which resolve only for the bundled `http`/`json` module, so a
# copy renamed to `m086` cannot see them. Checked as an ENTRY they are rejected
# with the identical E029s by the release before that change too — the module
# path was simply running 6 of the entry path's 12 post-solve validations, and
# the ladder was relying on the laxer half. Same corpus, one rule.
SKIP = {"args.almd", "html.almd", "json.almd", "http.almd", "path.almd"}

# A source that binds a runtime symbol (`@intrinsic` / `@wasm_intrinsic`) is not a
# user module either: E085 (#2152) makes that attribute legal only when the
# source's ORIGIN is the stdlib or runtime tree, and a copy placed in the scratch
# project is, correctly, a user file. Excluded by RULE rather than by name, for the
# same reason as SKIP — a new intrinsic-binding module leaves the corpus visibly,
# and any other new failure is still a gate failure. Measured 2026-09-22: 28 of
# 309 sources / 3,551 of 34,203 lines, leaving 30,652 — above the top rung.
INTRINSIC_RE = re.compile(r"^\s*@(?:wasm_)?intrinsic\b", re.M)

# A source that names `prim.*` (most of the stdlib: `prim` is the floor it is
# written over) is not a user module either, since `prim` is stdlib-only (E085,
# #3025). Excluding those would leave ~3.9k of ~31.5k lines, below the 10k rung,
# so the ladder keeps them and points them at a STAND-IN: `mprim`, a user module
# with every prim fn's signature and a self-call body (well-typed at any return
# type and never run; the ladder only checks). A copy's `prim.` becomes `mprim.`
# and its `import prim` (or none) becomes `import mprim`. The checker does the
# same work on the same bodies, and the stand-in's lines count toward the rung
# like any module's.
PRIM_REF_RE = re.compile(r"\bprim\.")
PRIM_IMPORT_RE = re.compile(r"^import prim$", re.M)
RAWPTR_RE = re.compile(r"\bHandle\b")
FFI_IMPORT_RE = re.compile(r"^import ffi$", re.M)
# The stdlib's own declarations that E085 refuses in a user file: `@sized_by`,
# and every attribute only the stdlib's sources are read for (STDLIB_ONLY_ATTRS
# in crates/almide-frontend/src/check/intrinsic_authority.rs, ADR-0046 D1).
# Each is one line in the stdlib, and nothing reads it in a copy.
STDLIB_ONLY_ATTRS = (
    "sized_by", "place_judge", "placed_by", "fs_path", "fs_glob", "fs_temp",
    "fs_root", "fs_shm_dir", "fs_reads", "fs_rooted", "env_name", "net_host",
    "net_url", "spawns_process", "signals_process", "ordered", "memory_unsafe",
    "category", "halts", "header_write", "literal_media", "media_table",
    "script_capable", "store_name", "key_read", "key_overwrite",
    "instance_closed", "value_op", "writes_within", "reads_only", "specializes",
    "scalar_text", "implements", "reuse", "appends", "consume", "borrow_ref",
    "rewrite",
)
STDLIB_ATTR_RE = re.compile(r"^[ \t]*@(?:%s)\b[^\n]*\n" % "|".join(STDLIB_ONLY_ATTRS), re.M)
PRIM_DECL_RE = re.compile(r"^((?:effect )?fn (\w+)(?:\[[^\]]*\])?\(([^)]*)\).*?) = _$")


def prim_stand_in():
    """`stdlib/prim.almd` as a checkable user module: attributes dropped, each
    `= _` body replaced by a call to itself with its own parameters."""
    out = []
    with open(os.path.join(ROOT, "stdlib", "prim.almd"), encoding="utf-8") as f:
        for line in f.read().split("\n"):
            if line.lstrip().startswith("@"):
                continue
            m = PRIM_DECL_RE.match(line)
            if m:
                params = [p.split(":")[0].strip() for p in m.group(3).split(",") if p.strip()]
                line = "%s = %s(%s)" % (m.group(1), m.group(2), ", ".join(params))
            out.append(line)
    return "\n".join(out)


def to_stand_in(text):
    """Point a copied stdlib source's `prim.*` at the `mprim` stand-in, and give a
    copy that handles a `Handle` (ADR-0031, was `RawPtr`) the `import ffi` a user file needs to call the
    raw-memory functions (E100, #4043); the stdlib's own sources are exempt.
    A `@sized_by` line, and a line of any attribute only the stdlib's sources are
    read for, is dropped: each is the stdlib's own declaration, refused in a user
    file (E085), and nothing reads it in a copy (no copied source is `@bounded`)."""
    text = STDLIB_ATTR_RE.sub("", text)
    if RAWPTR_RE.search(text) and not FFI_IMPORT_RE.search(text):
        text = "import ffi\n" + text
    had_import = PRIM_IMPORT_RE.search(text) is not None
    text = PRIM_IMPORT_RE.sub("import mprim", text)
    if not PRIM_REF_RE.search(text):
        return text
    text = PRIM_REF_RE.sub("mprim.", text)
    return text if had_import else "import mprim\n" + text


# Cumulative source-line targets for the rungs. 0 is the floor (entry only);
# 10000 is the roadmap's headline size; the last rung is the whole corpus.
DEFAULT_TARGETS = [0, 2000, 5000, 10000, 20000, 10 ** 9]


def corpus_files():
    """The byte-sorted stdlib sources that make up the ladder, with line counts."""
    paths = sorted(glob.glob(os.path.join(ROOT, "stdlib", "*.almd")))
    out = []
    for p in paths:
        if os.path.basename(p) in SKIP:
            continue
        with open(p, encoding="utf-8") as f:
            text = f.read()
        if INTRINSIC_RE.search(text):
            continue
        out.append((os.path.relpath(p, ROOT), text.count("\n")))
    return out


def build_rung(files, out_dir):
    """Materialize a project of `files` as modules m000..mNNN plus an entry."""
    src = os.path.join(out_dir, "src")
    shutil.rmtree(out_dir, ignore_errors=True)
    os.makedirs(src)
    total, names = 0, []
    if files:
        stand_in = prim_stand_in()
        with open(os.path.join(src, "mprim.almd"), "w", encoding="utf-8") as f:
            f.write(stand_in)
        total += stand_in.count("\n")
    for i, (rel, _) in enumerate(files):
        name = "m%03d" % i
        with open(os.path.join(ROOT, rel), encoding="utf-8") as f:
            text = to_stand_in(f.read())
        total += text.count("\n")
        with open(os.path.join(src, name + ".almd"), "w", encoding="utf-8") as f:
            f.write(text)
        names.append(name)
    entry_text = "".join("import %s\n" % n for n in names)
    entry_text += '\nfn main() -> Unit = {\n  println("editloop-scale corpus")\n}\n'
    entry = os.path.join(src, "main.almd")
    with open(entry, "w", encoding="utf-8") as f:
        f.write(entry_text)
    return entry, total + entry_text.count("\n")


def pct(values, p):
    v = sorted(values)
    k = (len(v) - 1) * p / 100.0
    lo = int(k)
    hi = min(lo + 1, len(v) - 1)
    return v[lo] + (v[hi] - v[lo]) * (k - lo)


# The phases `almide check --timings` accounts, in the order the CLI emits them.
# `other` is the named residual (total minus the three) — an accounting whose
# remainder is anonymous can absorb an arbitrary regression unnoticed.
PHASES = ["lex", "parse", "check"]


def parse_timings(stderr_bytes):
    """Pull the `almide-timings {...}` line out of a check's stderr.

    Returns None when the flag was not passed (or the line is absent), so the
    caller can tell "not measured" from "measured zero" — those must never be
    conflated: a zero would silently satisfy a share band.
    """
    for line in stderr_bytes.decode("utf-8", "replace").splitlines():
        if line.startswith("almide-timings "):
            return json.loads(line[len("almide-timings "):])
    return None


def loglog_slope(points):
    """Least-squares slope of log(marginal ms) against log(lines).

    1.0 is linear: doubling the project doubles the marginal check time. 2.0 is
    quadratic. Below 1.0 means the per-line cost falls with size (fixed work
    amortizing). This is a RATCHET INDEX, not a proof of complexity class — the
    rungs are real code, so later rungs also differ in what they contain, and
    that confound is held constant only because the corpus and its order are.
    """
    n = len(points)
    sx = sum(math.log(x) for x, _ in points)
    sy = sum(math.log(y) for _, y in points)
    sxx = sum(math.log(x) ** 2 for x, _ in points)
    sxy = sum(math.log(x) * math.log(y) for x, y in points)
    return (n * sxy - sx * sy) / (n * sxx - sx * sx)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=40,
                    help="interleaved repetitions per rung (p95 of N=40 is the 38th sample)")
    ap.add_argument("--targets", default=None, help="comma-separated cumulative-line rung targets")
    ap.add_argument("--almide", default=os.path.join(ROOT, "target/release/almide"))
    ap.add_argument("--out", default=None, help="write JSON results here")
    ap.add_argument("--keep", action="store_true", help="keep the scratch corpus")
    ap.add_argument("--no-timings", dest="timings", action="store_false",
                    help="skip --timings (the A/B control for the instrumentation's own cost)")
    args = ap.parse_args()

    if not os.path.exists(args.almide):
        sys.exit("no almide binary at %s — run `cargo build --release` first" % args.almide)

    targets = DEFAULT_TARGETS
    if args.targets:
        targets = [int(t) for t in args.targets.split(",")]

    cmd_flags = ["--timings"] if args.timings else []

    files = corpus_files()
    workdir = tempfile.mkdtemp(prefix="almide-editloop-")
    rungs = []
    try:
        acc, idx = 0, 0
        for t in targets:
            while idx < len(files) and acc < t:
                acc += files[idx][1]
                idx += 1
            entry, lines = build_rung(files[:idx], os.path.join(workdir, "r%03d" % idx))
            probe = subprocess.run([args.almide, "check"] + cmd_flags + [entry],
                                   capture_output=True)
            if probe.returncode != 0:
                sys.stderr.write(probe.stdout[-4000:].decode("utf-8", "replace")
                                 + probe.stderr[-2000:].decode("utf-8", "replace"))
                sys.exit("::error::editloop-scale: rung of %d modules / %d lines does NOT check "
                         "clean. The ladder measures a clean check; a corpus that errors measures "
                         "the diagnostic renderer. Fix the corpus (see SKIP in scale.py) rather "
                         "than timing a red build." % (idx, lines))
            probed = parse_timings(probe.stderr) if args.timings else None
            if args.timings and probed is None:
                sys.exit("::error::editloop-scale: `almide check --timings` printed no "
                         "`almide-timings` line. The per-phase ratchet would then be reading "
                         "nothing at all — fix the binary or drop --timings deliberately.")
            rungs.append({"modules": idx, "lines": lines, "entry": entry, "samples": [],
                          "phase_samples": [],
                          # Lines/sources the FRONT END actually handled: the rung's
                          # own modules plus the auto-imported bundled stdlib every
                          # check pays. That is the honest denominator of a lines/sec
                          # number, and it is a property of the input, so the gate can
                          # floor it without asking the compiler anything.
                          "fe_lines": (probed or {}).get("lines"),
                          "fe_sources": (probed or {}).get("sources")})

        started = time.time()
        for _ in range(args.runs):
            for r in rungs:
                t0 = time.perf_counter()
                proc = subprocess.run([args.almide, "check"] + cmd_flags + [r["entry"]],
                                      capture_output=True)
                # Stop the external clock BEFORE any parsing work.
                r["samples"].append((time.perf_counter() - t0) * 1000.0)
                if args.timings:
                    t = parse_timings(proc.stderr)
                    if t is not None:
                        r["phase_samples"].append(t)
        wall = time.time() - started
    finally:
        if not args.keep:
            shutil.rmtree(workdir, ignore_errors=True)

    floor = rungs[0]
    for r in rungs:
        s = r["samples"]
        r.update(min=min(s), p50=pct(s, 50), p95=pct(s, 95), max=max(s))
    for r in rungs:
        r["marginal_min"] = r["min"] - floor["min"]
        r["marginal_p50"] = r["p50"] - floor["p50"]
        r["us_per_line"] = (r["marginal_min"] * 1000.0 / r["lines"]) if r["lines"] else 0.0

    # ── per-phase statistics (#1311) ────────────────────────────────────────
    # Same samples, finer resolution. Each phase gets its own `min` across the
    # interleaved runs (least-contaminated, matching the wall-clock treatment),
    # its own marginal-against-the-floor series, and therefore its own slope.
    phase_slopes, shares = {}, {}
    if args.timings and all(r["phase_samples"] for r in rungs):
        for r in rungs:
            ps = r["phase_samples"]
            r["phase"] = {}
            for name in PHASES + ["other"]:
                if name == "other":
                    vals = [(t["total_ns"] - t["lex_ns"] - t["parse_ns"] - t["check_ns"]) / 1e6
                            for t in ps]
                else:
                    vals = [t[name + "_ns"] / 1e6 for t in ps]
                r["phase"][name] = {"min": min(vals), "p50": pct(vals, 50), "p95": pct(vals, 95)}
            r.pop("phase_samples", None)
        floor = rungs[0]
        for r in rungs:
            for name in PHASES + ["other"]:
                r["phase"][name]["marginal_min"] = (
                    r["phase"][name]["min"] - floor["phase"][name]["min"])
            # Reported, never anchored: lines/sec is a machine speed, and #1334
            # measured a 6x swing in this ladder's wall clock across one box's
            # load range with the compiler untouched.
            r["k_lines_per_sec"] = {
                name: (r["fe_lines"] / (r["phase"][name]["min"] / 1000.0) / 1000.0
                       if r["phase"][name]["min"] > 0 else 0.0)
                for name in PHASES}
        for name in PHASES:
            pts = [(r["lines"], r["phase"][name]["marginal_min"])
                   for r in rungs[1:] if r["phase"][name]["marginal_min"] > 0]
            phase_slopes[name] = loglog_slope(pts) if len(pts) >= 2 else None
        # Shares are taken at the TOP rung — the one where the constant floor
        # (bundled stdlib) is the smallest fraction of the work, so the split
        # describes the PROJECT rather than the compiler's startup. Denominator
        # is the three accounted phases, not the process total: `other` includes
        # file I/O, whose cost is the filesystem's and not the front end's.
        top = rungs[-1]
        denom = sum(top["phase"][n]["min"] for n in PHASES)
        shares = {n: top["phase"][n]["min"] / denom for n in PHASES} if denom > 0 else {}

    scaling = [(r["lines"], r["marginal_min"]) for r in rungs[1:] if r["marginal_min"] > 0]
    result = {
        "date": datetime.date.today().isoformat(),
        "machine": "%s %s" % (platform.machine(), platform.system()),
        "loadavg": list(os.getloadavg()),
        "runs": args.runs,
        "wall_seconds": round(wall, 1),
        "corpus": {"source": "stdlib/*.almd", "files": len(files),
                   "lines": sum(n for _, n in files), "skipped": sorted(SKIP)},
        "rungs": [{k: v for k, v in r.items() if k not in ("entry", "samples", "phase_samples")}
                  for r in rungs],
        "slope_min": loglog_slope(scaling) if len(scaling) >= 2 else None,
        "slope_p95": loglog_slope([(r["lines"], r["p95"] - floor["p95"])
                                   for r in rungs[1:] if r["p95"] - floor["p95"] > 0])
        if len(rungs) > 2 else None,
        "timings": args.timings,
        "phase_slopes": phase_slopes,
        "phase_shares": shares,
    }

    print("editloop-scale: corpus %s — %d files, %d lines (%d used, %s skipped)"
          % (result["corpus"]["source"], len(files) + len(SKIP), result["corpus"]["lines"],
             len(files), ",".join(sorted(SKIP))))
    print("editloop-scale: %s, load %.1f, %d interleaved runs per rung, %.1fs wall"
          % (result["machine"], result["loadavg"][0], args.runs, wall))
    print("%9s %8s %9s %9s %9s %9s %10s" % ("modules", "lines", "min", "p50", "p95", "max", "us/line"))
    for r in rungs:
        print("%9d %8d %9.1f %9.1f %9.1f %9.1f %10.2f"
              % (r["modules"], r["lines"], r["min"], r["p50"], r["p95"], r["max"], r["us_per_line"]))
    print("editloop-scale: log-log slope over the ladder — min %.3f, p95 %.3f (1.0 = linear)"
          % (result["slope_min"], result["slope_p95"]))

    if shares:
        top = rungs[-1]
        print("editloop-phase: per-phase min ms by rung (front-end lines include the "
              "auto-imported bundled stdlib)")
        print("%9s %8s %9s %9s %9s %9s %9s"
              % ("lines", "fe_lines", "lex", "parse", "check", "other", "sum"))
        for r in rungs:
            p = r["phase"]
            print("%9d %8d %9.2f %9.2f %9.2f %9.2f %9.2f"
                  % (r["lines"], r["fe_lines"], p["lex"]["min"], p["parse"]["min"],
                     p["check"]["min"], p["other"]["min"],
                     sum(p[n]["min"] for n in PHASES)))
        print("editloop-phase: top-rung share of accounted front-end time — "
              + "  ".join("%s %.4f" % (n, shares[n]) for n in PHASES))
        print("editloop-phase: per-phase log-log slope — "
              + "  ".join("%s %s" % (n, "n/a" if phase_slopes[n] is None
                                     else "%.3f" % phase_slopes[n]) for n in PHASES))
        print("editloop-phase: top-rung throughput (REPORTED, not anchored — this is a "
              "machine speed) — "
              + "  ".join("%s %.0fk lines/s" % (n, top["k_lines_per_sec"][n]) for n in PHASES))

    if args.out:
        with open(args.out, "w", encoding="utf-8") as f:
            json.dump(result, f, indent=2)
        print("editloop-scale: wrote %s" % args.out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
