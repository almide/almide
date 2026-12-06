#!/usr/bin/env python3
"""Native/wasm runtime scoreboard for the perf suite (#917).

Builds every benchmark on the requested legs, verifies output equivalence
across all variants (small workload), then wall-clock times the canonical
workload with interleaved runs and writes a dated JSON results file.

Legs:
  native — `almide build --release` (cargo release profile: opt-level=3, LTO)
  wasm   — `almide build --target wasm`, executed by the wasmtime CLI
  rust   — handwritten references in rust-ref/, compiled with the same
           rustc flags the native leg uses (opt-level=3, lto, 1 CGU, and the
           release target-cpu / llvm-args `almide build
           --print-release-rustflags` reports)

Usage:
  python3 bench.py                    # full suite, all legs, 5 runs
  python3 bench.py --runs 7 --label m4pro
  python3 bench.py --legs native,rust --quick   # ratchet workloads
"""

import argparse
import datetime
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))

# (name, almd source, rust refs, timing arg, verify arg, verify mode, legs)
# verify mode: "bytes" = full stdout must match across every variant;
# "line1" = only the first line is deterministic (the rust-ref fft still
# self-times on line 2; the almide fft dropped its self-timing for #1701 —
# `almide bench` verifies full output, so a nondeterministic line refuses).
# legs: None = every requested leg; otherwise restrict this row.
# fft is split into two rows: the wasm leg currently degrades so hard on the
# hot `data[i] = x` list writes (~3,000x at 2^18) that the canonical 2^22
# workload would never finish — the wasm row runs 2^18, the native-vs-rust
# comparison runs 2^22.
SUITE = [
    ("nbody",        "nbody/nbody.almd",                 ["nbody.rs", "nbody_unrolled.rs"], "50000000", "1000", "bytes", None),
    ("spectralnorm", "spectralnorm/spectralnorm.almd",   ["spectralnorm.rs"],               "5500",     "100",  "bytes", None),
    ("fasta",        "fasta/fasta.almd",                 ["fasta.rs"],                      "25000000", "1000", "bytes", None),
    ("fft",          "fft/fft.almd",                     ["fft.rs"],                        "22",       "10",   "line1", ["native", "rust"]),
    ("fft-wasm",     "fft/fft.almd",                     ["fft.rs"],                        "18",       "10",   "line1", ["native", "wasm", "rust"]),
    # fannkuchredux / mandelbrot (#1330): the `fan` kernels against ORDINARY
    # sequential Rust (`rust-ref/fannkuchredux.rs`, `rust-ref/mandelbrot.rs`
    # — one thread, no `unsafe`, no SIMD). Since #2044 the native leg runs
    # fannkuchredux's `fan { list.map }` on a thread per core (a VICTORY row
    # in check-perf-ratio.sh, ablated with ALMIDE_FAN_SEQUENTIAL=1);
    # mandelbrot's `fan.map` returns `Bytes` (an `Rc` natively), outside the
    # Send-safe subset, so it still reads ~1.0 and stays REPORTED.
    ("fannkuchredux","fannkuchredux/fannkuchredux.almd", ["fannkuchredux.rs"],              "11",       "7",    "bytes", None),
    # onebrc writes/reads a measurements file; the wasm leg has no preopened
    # dir under `wasmtime run` so the row is native/rust only.
    ("onebrc",       "onebrc/onebrc.almd",               ["onebrc.rs"],                     "10000000", "50000", "bytes", ["native", "rust"]),
    # binarytrees (#1991) and treealloc (#2028): the references are the
    # same-shape `Box` programs a Rust programmer writes, sequential (Almide's
    # `fan.map` is sequential on the native leg). The native leg beats both —
    # `check(make(d))` runs in a region window — so the ratio sits below 1.
    # They are the VICTORY rows of check-perf-ratio.sh (#1330): gated on the
    # claim (< 1.0) and on the `ALMIDE_REGION_OFF=1` ablation, because the
    # absolute ratio is allocator-dependent across machines (0.32 on an M4
    # Pro, 0.61 on the ubuntu runner) and no one ±band holds both.
    ("binarytrees",  "binarytrees/binarytrees.almd",     ["binarytrees.rs"],                "18",       "10",   "bytes", None),
    ("treealloc",    "treealloc/treealloc.almd",         ["treealloc.rs"],                  "21",       "10",   "bytes", None),
    # btrees (rc4): treealloc's program with the depth a literal and no
    # argument read, so all of it is on the certified native render, region
    # window included. A VICTORY row too; its argument is ignored on every leg.
    ("btrees",       "btrees/btrees.almd",               ["btrees.rs"],                     "19",       "19",   "bytes", None),
    ("mandelbrot",   "mandelbrot/mandelbrot.almd",       ["mandelbrot.rs"],                 "4000",     "200",  "bytes", None),
    # listbuild (#1337): the SAME materializing workload written three ways.
    # The rows differ only in the build loop — same arithmetic, same checksum
    # consumer — so the spread between them is the cost of the SHAPE, and the
    # `combinator` row is the shape CLAUDE.md/CHEATSHEET recommend. A
    # recommended idiom slower than the loop it replaces is an MSR bug, not
    # just a perf bug, so all three are gated against one Rust reference.
    # Native/rust only: the wasm leg hits the same `data[i] = x` cliff the
    # fft row documents, at a workload that would not finish.
    # strbuild (#2310): the SAME List[String] materialized two ways, on the
    # WASM leg — where the accumulator form was quadratic (a handle element
    # refused the in-place append window, so each step copied the spine) while
    # `list.push` was linear. The relation between the two rows is the gate;
    # neither row's own almide/rust ratio is (they carry no rust ref).
    ("strbuild-append", "strbuild/strbuild_append.almd",       [],               "200000", "1000", "bytes", ["native", "wasm"]),
    ("strbuild-push",   "strbuild/strbuild_push.almd",         [],               "200000", "1000", "bytes", ["native", "wasm"]),
    ("listbuild",       "listbuild/listbuild_prealloc.almd",   ["listbuild.rs"], "23", "10", "bytes", ["native", "rust"]),
    ("listbuild-append","listbuild/listbuild_append.almd",     ["listbuild.rs"], "23", "10", "bytes", ["native", "rust"]),
    ("listbuild-comb",  "listbuild/listbuild_combinator.almd", ["listbuild.rs"], "23", "10", "bytes", ["native", "rust"]),
    # strchurn (#1004): the allocation-heavy string row —
    # to_string -> join -> split -> len -> sum. TWO references on purpose.
    # `strchurn.rs` is same-shape/same-semantics (owned `String`s out of split,
    # `chars().count()` for len) and is the comparison that isolates codegen;
    # `strchurn_idiomatic.rs` is the Rust a person writes (borrowed `&str`,
    # byte `len()`) and the spread between the two is the stdlib API contract's
    # cost, not codegen's. The row is REPORTED by check-perf-ratio.sh rather
    # than anchored — an allocation-dominated ratio does not cancel the machine
    # (see the REPORTED comment there). string-gap-1004.md has the attribution.
    ("strchurn",     "strchurn/strchurn.almd", ["strchurn.rs", "strchurn_idiomatic.rs"],
     "4000000", "1000", "bytes", ["native", "rust"]),
    # decode (#1679, #1673): N derived `User.decode`s of one fixed 8-field
    # document (nested `Address`, 3-element `List[String]`), parsed once
    # outside the loop. `decode.rs` is the ordinary hand-written decode against
    # the SAME `AlmideValue` shape — a borrowed linear field scan and owned
    # `String` record fields (the issue's 168 ns row), not the borrowed-`&str`
    # record the language cannot express. REPORTED, not anchored: the row is
    # eight short-string allocations per op, an allocator comparison first,
    # like strchurn. Native/rust only for now: the wasm leg retains the decoded
    # record on every call (#2046 — ~800 B per decode; 1M decodes peak at
    # 786 MB and the 5M timing arg is out of memory), so the row would measure
    # the leak. The wasm leg prints the same bytes at small N (checked by hand
    # at 1000 and 1M); re-add "wasm" to the legs when #2046 closes.
    ("decode",       "decode/decode.almd",               ["decode.rs"],                     "5000000",  "1000", "bytes", ["native", "rust"]),
    # wordfreq (#2150, #2157): the keyed-aggregation row — N draws from a
    # 5 000-word vocabulary counted in a `Map[String, Int]`, top 10. TWO
    # spellings of one workload against ONE reference, like listbuild:
    # `wordfreq` is the imperative `var` Map + `m[w] = (map.get(m, w) ?? 0) + 1`
    # loop (the shape #2157's probe attributed the native Map's cost to),
    # `wordfreq-group` the CHEATSHEET's `list.group_by` + `map.map`. The
    # reference (`wordfreq.rs`) is same-shape/same-semantics: `HashMap<String,
    # i64>`, an OWNED key cloned out of the vocabulary per draw, one `entry`
    # per draw. REPORTED, not anchored — a hash-map row compares allocators and
    # hashers before it compares codegen; the relation between the two rows is
    # the T5 reading. The wasm leg is on both rows since #2156: `group_by`'s
    # accumulator grows in place and takes the index lane, so the idiomatic
    # row reads ~0.8x the imperative one there (it read 110x before), and
    # check-perf-ratio.sh gates that relation on the wasm leg.
    ("wordfreq",       "wordfreq/wordfreq.almd",       ["wordfreq.rs"], "2000000", "20000", "bytes", ["native", "wasm", "rust"]),
    ("wordfreq-group", "wordfreq/wordfreq_group.almd", ["wordfreq.rs"], "2000000", "20000", "bytes", ["native", "wasm", "rust"]),
    # jsonround (#2157): the Value row — N records built as one `Value`,
    # stringified, parsed back and summed. Native and wasm only, and the
    # relation between the two legs is the gate (check-perf-ratio.sh, the
    # NATIVE <= WASM block): the native leg ran it 1.3-2.5x SLOWER than wasmtime
    # until the `value.array` / `value.object` / `value.as_array` `@reuse`
    # twins and the one-buffer stringify. No Rust reference: a hand-written
    # JSON writer and parser is not the comparison this row is for.
    ("jsonround",      "jsonround/jsonround.almd",     [],              "100000",  "1000",  "bytes", ["native", "wasm"]),
    # regexcycle (#4392): N Regex values applied in turn to every line (a
    # secret scanner's rule table), the same number of matches in all at any
    # N. No Rust reference: the relation between the 32- and the 8-pattern row
    # is the gate (check-perf-ratio.sh, REGEX CYCLE), and it is ~1.0 only while
    # every pattern stays compiled across the cycle — 0.69.0-rc1's 16-entry
    # LRU recompiled all 32 on every match.
    # fib (#4456): the call-bound recursion row, `n:reps`. The native legs
    # inline the pure scalar recursion into itself once and LLVM merges the
    # identical grandchild calls; the reference keeps one call per node. A
    # VICTORY row in check-perf-ratio.sh, ablated with ALMIDE_SELF_INLINE_OFF.
    ("fib",            "fib/fib.almd",                 ["fib.rs"],      "32:300",     "20:10",   "bytes", ["native", "rust"]),
    # framebuf (#4550): an immediate-mode renderer's per-frame instance
    # writes (20 f32 per quad into a byte buffer), `mode:frames`. `g` writes a
    # module-level `var` buffer from a helper fn, `l` a local one inline; the
    # relation between the two, per frame, is the gate (check-perf-ratio.sh,
    # FRAME BUFFER): 0.69.0 copied the whole buffer on every write through the
    # module-level var. No Rust reference: the property is the relation.
    ("framebuf-global", "framebuf/framebuf.almd",      [],              "g:4000",     "g:2",     "bytes", ["native", "wasm"]),
    ("framebuf-local",  "framebuf/framebuf.almd",      [],              "l:20000",    "l:2",     "bytes", ["native", "wasm"]),
    # framebuf-param (#4580): the local buffer written through a `mut b: Bytes`
    # helper per quad; its relation to framebuf-local is the MUT PARAM gate.
    ("framebuf-param",  "framebuf/framebuf.almd",      [],              "p:20000",    "p:2",     "bytes", ["native", "wasm"]),
    # mutmap (#4580): a Map written through a `mut m` helper per write (`p`)
    # against the same writes inline (`l`), `mode:rounds`; their per-round
    # relation is the MUT MAP gate (check-perf-ratio.sh).
    ("mutmap-param",   "mutmap/mutmap.almd",           [],              "p:6000",     "p:2",     "bytes", ["native", "wasm"]),
    ("mutmap-local",   "mutmap/mutmap.almd",           [],              "l:30000",     "l:2",     "bytes", ["native", "wasm"]),
    # mutset (#4582): a Set rebound through a `mut s` helper per insert (`p`,
    # `s = set.insert(s, x)`) against the same rebinds inline (`l`); their
    # per-round relation is the MUT SET gate (check-perf-ratio.sh).
    ("mutset-param",   "mutset/mutset.almd",           [],              "p:6000",     "p:2",     "bytes", ["native", "wasm"]),
    ("mutset-local",   "mutset/mutset.almd",           [],              "l:30000",    "l:2",     "bytes", ["native", "wasm"]),
    # mutread (#4594): a buffer bumped in place through a `mut b: Bytes` helper
    # whose value argument reads the same buffer (`setf(buf, i, getf(buf, i) +
    # 1.0)`), on a threaded `mut` param (`a`) and on a local `var` (`v`),
    # against the read hoisted into a `let` first (`h`), `mode:rounds`; their
    # per-round relation is the MUT READ gate (check-perf-ratio.sh).
    ("mutread-arg",    "mutread/mutread.almd",         [],              "a:6000",     "a:2",     "bytes", ["native", "wasm"]),
    ("mutread-var",    "mutread/mutread.almd",         [],              "v:6000",     "v:2",     "bytes", ["native", "wasm"]),
    ("mutread-let",    "mutread/mutread.almd",         [],              "h:24000",    "h:2",     "bytes", ["native", "wasm"]),
    ("regexcycle-8",   "regexcycle/regexcycle.almd",   [],              "8:2000000",  "8:2000",  "bytes", ["native", "wasm"]),
    ("regexcycle-32",  "regexcycle/regexcycle.almd",   [],              "32:2000000", "32:2000", "bytes", ["native", "wasm"]),
    # globalread (#4562): a text renderer's per-glyph cache lookups (a map
    # and a list read per glyph), `mode:frames`. `g` reads module-level `var`s
    # from a helper fn, `l` passes the same map and list as parameters; the
    # per-frame relation between the two is the gate (check-perf-ratio.sh,
    # GLOBAL READ): 0.69.1 copied the whole map natively on every lookup
    # through the module-level var. No Rust reference: the property is the
    # relation.
    ("globalread-global", "globalread/globalread.almd", [],             "g:20000",    "g:2",     "bytes", ["native", "wasm"]),
    ("globalread-local",  "globalread/globalread.almd", [],             "l:20000",    "l:2",     "bytes", ["native", "wasm"]),
]

QUICK_ARGS = {  # small workloads for the CI ratchet: seconds, not minutes.
    # Gated rows must stay above ~0.08s median or process-spawn noise
    # dominates the ratio — check-perf-ratio.sh enforces that floor.
    "nbody": "10000000",
    "spectralnorm": "2500",
    "fasta": "2500000",
    "fft": "22",
    "fft-wasm": "16",
    # Parallel native n=10 reached 79.5 ms on CI, below the 80 ms floor.
    # n=11 keeps the measured work above process-spawn noise.
    "fannkuchredux": "11",
    "onebrc": "1000000",
    # strbuild (#2310): 200,000 elements with a 40-pass consumer. Big enough
    # that the push row clears the 0.08s floor on wasm, small enough that a
    # regressed (quadratic) accumulator row finishes in ~45s instead of hanging.
    "strbuild-append": "200000",
    "strbuild-push": "200000",
    # 17, not 14: the region window (#1991) took the native row to ~18 ms at
    # 14, under the spawn-noise floor; 17 reads ~145 ms native / ~435 ms ref.
    "binarytrees": "17",
    # 20, not the #2028 default 19: with the window the native row reads
    # ~60 ms at 19, under the spawn-noise floor; 20 reads ~120 ms / ~400 ms ref.
    "treealloc": "20",
    # btrees ignores its argument: 24 x depth 19 is the fixed workload.
    "btrees": "19",
    # 2000, not 1000: 1000 reads ~45 ms, under the spawn-noise floor.
    "mandelbrot": "2000",
    "listbuild": "23",
    "listbuild-append": "23",
    "listbuild-comb": "23",
    # ~0.12s / ~210 MB RSS for the native leg — over the 0.08s spawn-noise
    # floor with room, and small enough to stay polite on a CI runner.
    "strchurn": "2000000",
    # ~0.2s native / ~0.16s reference at 1M decodes on an M4 Pro — over the
    # 0.08s spawn-noise floor on both sides; the docs quote ns/op at this N.
    "decode": "1000000",
    # 2M, the docs' number: ~0.15s native / ~0.11s wasm / ~0.10s reference on
    # an M4 Pro (2026-09-23). 1M read ~0.055s on the wasm leg, under the 0.08s
    # spawn-noise floor check-perf-ratio.sh's `wordfreq-wasm-idiom` relation
    # (#2156) refuses to judge on; a regressed idiomatic row (the linear scan)
    # takes ~12s at 2M, which is a red run and not a hang.
    # 4M since #2150 anchored `wordfreq` native/rust in check-perf-ratio.sh's
    # PAIRS: at 2M the reference read 0.0715s on one runner (develop run
    # 35868760167), under the 0.08s floor PAIRS enforces as a hard error.
    # Both spellings move together so the wasm idiom relation still compares
    # one workload.
    # 8M since #2157's NATIVE <= WASM relation gates the native rows too: once
    # the native Map path got fast, `wordfreq-group/native` read 0.0695s at 4M
    # on a CI runner (develop e4fcced11), under the floor that relation enforces.
    "wordfreq": "8000000",
    "wordfreq-group": "8000000",
    # 300k records, not 100k: with the document read and written without the
    # tree (the Value fusion) 100k read 0.0427s native on the ubuntu runner
    # (PR #4671, 2026-11-11), under the 0.08s spawn-noise floor. 300k reads
    # ~0.12s native / ~0.25s wasm on a GCE c4-standard-8.
    "jsonround": "300000",
    # 31, not 30: 30:300 read ~95 ms native on a GCE n2-standard-8 but 78.5 ms
    # on the ubuntu runner (2026-11-04, PR #4468), under the 0.08s floor; 31
    # is ~1.47x the native work (~1.6x on the reference and ablated legs).
    # 33 since #4498: 31:300 read 0.0732 / 0.0739 s native on AMD EPYC 9V45
    # runners (jobs 127072557687, 127176184373), the fastest class, under the
    # floor again. 33 is ~2.15x the native work, ~0.157 s there; the slowest
    # class (Xeon 8370C) read 0.066 against the 0.120 anchor at 31, and the
    # ratio only falls with n (1.466^n calls against 1.618^n), ~0.054 at 33.
    "fib": "33:300",
    # regexcycle (#4392): sized after the GCE reading below; both rows the
    # same number of matches.
    # framebuf (#4550): frames per row, unequal on purpose — the relation is
    # per frame. The local row is the fast one natively (~0.015 ms a frame:
    # 4000 frames read 0.057 s on one runner, under the floor), so it runs
    # 15x the frames to clear the spawn-noise floor; a regressed
    # global row (a buffer copy per write) then reads seconds, not a hang.
    # Raised to 18000 when the native local row read 0.067 s at 12000 on a
    # runner (under the 0.08 s floor) after the native render got faster.
    "framebuf-global": "g:2400",
    "framebuf-local": "l:18000",
    # framebuf-param (#4580): half the local row's frames; a regressed helper
    # (an 80 KB copy per quad on wasm, ~10 ms a frame) then reads about a
    # minute, not a hang.
    "framebuf-param": "p:6000",
    # mutmap (#4580): rounds per row, unequal on purpose — the relation is per
    # round. A regressed helper copies the 4,000-entry map on every write
    # (tens of ms a round on wasm), so its row runs a quarter of the rounds.
    "mutmap-param": "p:1500",
    "mutmap-local": "l:6000",
    # mutset (#4582): the same shape as mutmap — a regressed helper copies the
    # 4,000-member set on every insert, so its row runs a quarter of the rounds.
    "mutset-param": "p:1500",
    "mutset-local": "l:6000",
    # mutread (#4594): rounds per row, unequal on purpose — the relation is per
    # round. A regressed call copies the 32 KB buffer on every element (8,192
    # copies a round), so the reading rows run a sixteenth of the `let` row's
    # rounds and then read tens of seconds, not a hang. The `let` row ran
    # 0.056 s native at 12,000 rounds on a fast runner, under the 0.08 s floor.
    "mutread-arg": "a:1500",
    "mutread-var": "v:1500",
    "mutread-let": "h:24000",
    "regexcycle-8": "8:400000",
    "regexcycle-32": "32:400000",
    # globalread (#4562): frames per row, unequal on purpose — the relation is
    # per frame. The local row is the fast one natively (~0.009 ms a frame:
    # 8000 frames read 0.072 s on one runner, under the floor), so it runs
    # 16000. With the copy (develop before #4562) the global row read 4.03 s
    # for 1500 frames natively, ~190x the local row per frame.
    "globalread-global": "g:6000",
    "globalread-local": "l:16000",
}

RUSTC_FLAGS = ["-C", "opt-level=3", "-C", "lto=yes", "-C", "codegen-units=1",
               "-C", "overflow-checks=no", "--edition", "2021"]


def release_rustflags(almide):
    """The codegen flags a native `--release` build adds to the release
    profile — the `-C target-cpu` (x86-64-v3 on an x86_64 host since #3604)
    and the `-C llvm-args` — as the compiler itself reports them
    (`almide build --print-release-rustflags`). The references get the same
    ones, or an Almide/Rust ratio reads the CPU baseline as codegen (#3883).

    ALMIDE_FLAGS_BIN names the compiler to ask when the one being measured
    predates the flag (a release binary): it must be a build whose release
    flags are the measured one's (src/cli/native_target.rs unchanged between
    the two), and the JSON records what was asked and what was used."""
    asker = os.environ.get("ALMIDE_FLAGS_BIN") or almide
    r = subprocess.run([asker, "build", "--print-release-rustflags"], capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"{asker} cannot print its release rustflags (`almide build --print-release-rustflags`):\n"
                 f"{r.stderr.strip()[:500]}\nset ALMIDE_FLAGS_BIN to a compiler that can, built with the "
                 f"same release flags as {almide} — never guess them")
    return asker, r.stdout.split()


def ref_rustc_flags(almide):
    """RUSTC_FLAGS plus the release codegen flags the Almide side was built with."""
    asker, extra = release_rustflags(almide)
    return asker, RUSTC_FLAGS + extra


def find_tool(name, extra_dirs=("/opt/homebrew/bin", "/usr/local/bin")):
    path = shutil.which(name)
    if path:
        return path
    for d in extra_dirs:
        cand = os.path.join(d, name)
        if os.path.exists(cand):
            return cand
    return None


def run(cmd, **kw):
    r = subprocess.run(cmd, capture_output=True, **kw)
    if r.returncode != 0:
        sys.exit(f"FAILED ({r.returncode}): {' '.join(map(str, cmd))}\n{r.stderr.decode()[:2000]}")
    return r


def incomplete_flag(almd):
    """C-462: a program whose wasm certificate is still INCOMPLETE carries
    --allow-incomplete-verification when proofs/incomplete-verification.toml
    lists its build (the ledger is shrink-only; every other build refuses)."""
    ledger = os.path.join(HERE, "..", "..", "..", "proofs", "incomplete-verification.toml")
    entry = f'entry = "build research/benchmark/perf/{almd}"'
    try:
        with open(ledger, encoding="utf-8") as f:
            listed = any(line.strip() == entry for line in f)
    except OSError:
        listed = False
    return ["--allow-incomplete-verification"] if listed else []

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--legs", default="native,wasm,rust")
    ap.add_argument("--label", default=platform.machine())
    ap.add_argument("--quick", action="store_true", help="small workloads (CI ratchet)")
    ap.add_argument("--bench", default=None, help="comma-separated subset of bench names")
    ap.add_argument("--out", default=None, help="results JSON path (default: results/<date>-<label>.json)")
    ap.add_argument("--ablate", default=None, metavar="KNOB",
                    help="also build each native row with KNOB=1 in the compiler's environment and time it "
                         "INTERLEAVED with the optimized binary as `<bench>/native:ablated` — the ablated/optimized "
                         "delta then comes from one run, not from two invocations minutes apart")
    ap.add_argument("--ablate-bench", default=None, help="comma-separated subset of benches to ablate (default: all)")
    args = ap.parse_args()
    legs = args.legs.split(",")

    # WHICH BINARY, said out loud. A harness that resolves `almide` from PATH
    # when ALMIDE_BIN is unset measures whatever is installed — typically a
    # release behind this tree — and then reports THAT binary's behaviour as
    # this tree's. It cost a "RUN FAILED: strbuild-append/wasm 200000" that read
    # exactly like a regression and was the 0.62.0 binary hitting C-197 on a
    # program the current tree runs in 0.089 s. The version is in the JSON
    # metadata either way; what was missing was seeing it before believing a
    # number.
    almide = os.environ.get("ALMIDE_BIN") or find_tool("almide") or sys.exit("almide not on PATH")
    almide_version = subprocess.run([almide, "--version"], capture_output=True, text=True).stdout.strip()
    if os.environ.get("ALMIDE_BIN"):
        print(f"almide: {almide} ({almide_version}) [ALMIDE_BIN]")
    else:
        print(f"almide: {almide} ({almide_version}) [PATH — NOT this tree's build; "
              f"set ALMIDE_BIN=<tree>/target/release/almide to measure your changes]")
    rustc = find_tool("rustc") or sys.exit("rustc not on PATH")
    flags_from, ref_flags = ref_rustc_flags(almide)
    print(f"rust refs: {' '.join(ref_flags)} (release flags from {flags_from})")
    wasmtime = find_tool("wasmtime")
    if "wasm" in legs and not wasmtime:
        sys.exit("wasmtime not found (needed for the wasm leg); install it or drop --legs wasm")

    suite = SUITE
    if args.bench:
        keep = set(args.bench.split(","))
        suite = [b for b in SUITE if b[0] in keep]

    ablate_benches = set(args.ablate_bench.split(",")) if args.ablate_bench else None
    ablated_identical = {}  # bench -> the ablated native binary is byte-identical to the optimized one
    work = tempfile.mkdtemp(prefix="almide-perf-")
    variants = {}  # bench -> [(variant_name, argv_prefix)]

    print(f"== build ({work})")
    for name, almd, refs, _, _, _, row_legs in suite:
        src = os.path.join(HERE, almd)
        row = [l for l in legs if row_legs is None or l in row_legs]
        vs = []
        if "native" in row:
            out = os.path.join(work, f"{name}_native")
            run([almide, "build", src, "--release", "-o", out])
            vs.append((f"{name}/native", [out]))
            if args.ablate and (ablate_benches is None or name in ablate_benches):
                abl = os.path.join(work, f"{name}_native_ablated")
                run([almide, "build", src, "--release", "-o", abl], env={**os.environ, args.ablate: "1"})
                vs.append((f"{name}/native:ablated", [abl]))
                # A knob that changes nothing in the emitted program yields the
                # SAME binary (rustc is deterministic): record that, so the
                # consumer can report the delta as 1.0 by construction instead
                # of timing two copies of one file against each other.
                with open(out, "rb") as f1, open(abl, "rb") as f2:
                    ablated_identical[name] = f1.read() == f2.read()
        if "wasm" in row:
            out = os.path.join(work, f"{name}.wasm")
            flag = incomplete_flag(almd)
            r = run([almide, "build", src, "--target", "wasm", "-o", out] + flag)
            if flag and b"warning[verification-incomplete]" not in r.stderr:
                sys.exit(f"STALE: {almd} is listed in proofs/incomplete-verification.toml but its wasm build is no longer INCOMPLETE — delete the row and lower the ceiling")
            vs.append((f"{name}/wasm", [wasmtime, "run", out]))
        if "rust" in row:
            for ref in refs:
                stem = ref[:-3]
                out = os.path.join(work, f"{name}_{stem}_ref")
                run([rustc, *ref_flags, os.path.join(HERE, "rust-ref", ref), "-o", out])
                vs.append((f"{name}/rust:{stem}", [out]))
        variants[name] = vs
        note = " (ablated binary identical to optimized)" if ablated_identical.get(name) else ""
        print(f"  {name}: {len(vs)} variant(s){note}")

    print("== verify (small workload, output equivalence across variants)")
    for name, _, _, _, verify_arg, mode, _ in suite:
        outs = {}
        for vname, argv in variants[name]:
            r = run(argv + [verify_arg])
            out = r.stdout
            if mode == "line1":
                out = out.split(b"\n", 1)[0]
            outs[vname] = out
        ref = None
        for vname, out in outs.items():
            if ref is None:
                ref = out
            elif out != ref:
                sys.exit(f"OUTPUT MISMATCH: {vname} differs on {name} (arg {verify_arg})")
        print(f"  {name}: {len(outs)} variant(s) agree ({mode})")

    print(f"== time (interleaved, warmup + {args.runs} runs)")
    results = {}
    for name, _, _, timing_arg, _, _, _ in suite:
        arg = QUICK_ARGS[name] if args.quick else timing_arg
        times = {vname: [] for vname, _ in variants[name]}
        for vname, argv in variants[name]:  # warmup
            subprocess.run(argv + [arg], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(args.runs):
            for vname, argv in variants[name]:
                t0 = time.perf_counter()
                r = subprocess.run(argv + [arg], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                dt = time.perf_counter() - t0
                if r.returncode != 0:
                    # Name the binary: a failure here is as likely to be the
                    # wrong `almide` as a real one (see the resolution note).
                    sys.exit(f"RUN FAILED: {vname} {arg} (exit {r.returncode}; "
                             f"built with {almide} — {almide_version})")
                times[vname].append(dt)
        results[name] = {
            "arg": arg,
            **({"ablated_identical": ablated_identical[name]} if name in ablated_identical else {}),
            "variants": {
                vname: {
                    "min": round(min(ts), 4),
                    "median": round(sorted(ts)[len(ts) // 2], 4),
                    "mean": round(sum(ts) / len(ts), 4),
                    "runs": [round(t, 4) for t in ts],
                }
                for vname, ts in times.items()
            },
        }
        line = "  ".join(f"{v}={st['median']}s" for v, st in results[name]["variants"].items())
        print(f"  {name}({arg}): {line}")

    meta = {
        "date": datetime.date.today().isoformat(),
        "label": args.label,
        "host": platform.platform(),
        "cpu": subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"],
                              capture_output=True, text=True).stdout.strip()
               if sys.platform == "darwin" else platform.processor(),
        "rustc": subprocess.run([rustc, "--version"], capture_output=True, text=True).stdout.strip(),
        "almide": subprocess.run([almide, "--version"], capture_output=True, text=True).stdout.strip(),
        "wasmtime": subprocess.run([wasmtime, "--version"], capture_output=True, text=True).stdout.strip()
                    if wasmtime else None,
        "ref_rustc_flags": ref_flags,
        "ref_flags_from": subprocess.run([flags_from, "--version"], capture_output=True, text=True).stdout.strip(),
        "runs": args.runs,
        "quick": args.quick,
    }
    out_path = args.out or os.path.join(
        HERE, "results", f"{meta['date']}-{args.label}{'-quick' if args.quick else ''}.json")
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    with open(out_path, "w") as f:
        json.dump({"meta": meta, "results": results}, f, indent=2)
    print(f"\nwritten: {out_path}")

    # Markdown table (median seconds) for pasting into docs
    cols = sorted({v.split("/", 1)[1] for r in results.values() for v in r["variants"]})
    print("\n| Benchmark (arg) | " + " | ".join(cols) + " |")
    print("|---|" + "---:|" * len(cols))
    for name, r in results.items():
        by_col = {v.split("/", 1)[1]: st["median"] for v, st in r["variants"].items()}
        cells = [f"{by_col[c]}s" if c in by_col else "—" for c in cols]
        print(f"| {name} ({r['arg']}) | " + " | ".join(cells) + " |")
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
