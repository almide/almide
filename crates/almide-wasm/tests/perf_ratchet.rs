//! Perf RATCHET (#1585) — the probe's measure-only era ends here. The
//! gate holds machine-stable RELATIONS, never absolute milliseconds
//! (the koka/B2 doctrine: the same commit reads 1.58 on an M4 Pro and
//! 0.91 on a CI runner — only dimensionless quantities survive a
//! machine change):
//!
//!   R1 asymptotic class, measured directly: t(4n) / t(n) for the two
//!      sort surfaces. Merge sort predicts ~4.6; O(n^2) predicts ~16.
//!      The gate line is 8 — the survey's C2 defect (an O(n^2) sort
//!      hiding under stdout-equality for years) is unrepresentable
//!      while this holds.
//!   R2 lockstep overhead: t(sort_by) / t(sort) at the same n stays
//!      bounded (the keys+values merge moves twice the bytes, not an
//!      algorithm class more).
//!   R3 key-count independence of `list.group_by`: t(K=4000) / t(K=40)
//!      at the same n stays a small constant. An indexed lookup predicts
//!      ~1-2 (more distinct keys = more entries, once each); the linear
//!      scan #2156 shipped with predicts ~K2/K1 = 100 (every element
//!      walked every group key — 11 µs per element over 5,000 keys). The
//!      gate line is 8.
//!   R4 per-node cost of a region window's producer (#2318), a COUNT
//!      relation so it needs no clock: one allocation, no free and no
//!      free-list reuse per `Node`, allocated through the inlined bump.
//!      It lives beside the window's other gates in region_window.rs
//!      (`a_window_local_node_costs_one_inlined_allocation_and_no_free`).
//!   R5 asymptotic class of an element store (#2150): t(4n, r/4) / t(n, r)
//!      at a fixed number of stores. O(1) per store predicts ~1; the #1729
//!      copy-per-write shape (fft's ~3,500x at 2^18) predicts ~4. Line 2.5.
//!   R6 store/read parity (#2150): t(store loop) / t(read loop) at the same
//!      n. An element-only loop judges copy-on-write once per loop entry
//!      (cow_hoist.rs); judging per store read 2.92 against 1.13. Line 2.0.
//!   R7 the timing runner's harness tax (#2150): t(run_wasm_unbounded) /
//!      t(run_wasm) on mandelbrot's escape-time loop. The 30 s epoch
//!      watchdog of the test runner checks at every loop header (1.9x on
//!      mandelbrot); `almide bench --target wasm` must not pay it. Line 0.85.
//!   R8 accumulator recursion elimination (#2577), a COUNT relation: fib(n)
//!      enters `fib` exactly fib(n + 1) times on the structural leg — the
//!      hand-written accumulator form's count, LLVM's — not 2 fib(n + 1) - 1.
//!   R9 a short `bytes.copy_from` does not pay for `memory.copy` (#5014):
//!      t(16-byte copies) / t(17-byte copies) at the same count. Sixteen
//!      bytes move inline as two 8-byte moves (bytes_copy.rs); seventeen is
//!      the first length that leaves the site — for a call to the module's
//!      window move since #5022, for `memory.copy` before it, a call into
//!      the engine's runtime that costs the same for 4 bytes as for 64.
//!      One arm for both lengths predicts ~1.
//!  R10 byte-buffer store/read parity (#3345 on `Bytes`): R6 for a `Bytes`
//!      written through a typed writer. Judged once per loop entry a store
//!      costs what a read costs; judged per store it does not.
//!
//! Anti-vacuous floor: the small-size measurement must be slow enough
//! to mean something — if an optimizer ever elides the loop, the gate
//! demands re-sizing instead of silently passing on noise.

mod harness;
use harness::run_wasm;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn kernel(sort_call: &str, n: usize, rounds: usize) -> String {
    format!(
        r#"fn mk(n: Int) -> List[Int] = {{
  var out: List[Int] = []
  var i = 0
  while i < n {{
    list.push(out, (i * 7919) % 10007)
    i = i + 1
  }}
  out
}}

fn main() -> Unit = {{
  let xs = mk({n})
  var acc = 0
  var r = 0
  while r < {rounds} {{
    let s = {sort_call}
    acc = acc + s[0] + s[{last}]
    r = r + 1
  }}
  println(int.to_string(acc))
}}
"#,
        last = n - 1
    )
}

/// The one place a relation's measured line is printed (`RATCHET …`): the CI
/// log is where a ceiling is re-read from when a kernel or a machine changes.
fn record(line: String) {
    println!("RATCHET {line}");
}

fn emit(src: &str) -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir("perf_ratchet.almd", src).expect("front");
    almide_wasm::emit_program(&ir).expect("emit")
}

/// Wall milliseconds of one run of an emitted kernel.
fn time(bytes: &[u8]) -> f64 {
    let t = Instant::now();
    let r = run_wasm(bytes).expect("run");
    assert_eq!(r.exit, 0, "kernel exited nonzero: {}", r.stderr);
    t.elapsed().as_secs_f64() * 1000.0
}

/// Best-of-3 wall milliseconds for one kernel source (emit once).
fn measure(src: &str) -> f64 {
    let bytes = emit(src);
    (0..3).map(|_| time(&bytes)).fold(f64::INFINITY, f64::min)
}

/// Best-of-5 wall milliseconds for each of two kernels, their runs
/// INTERLEAVED.
fn measure_pair(a: &str, b: &str) -> (f64, f64) {
    let (a, b) = (emit(a), emit(b));
    (0..5).fold((f64::INFINITY, f64::INFINITY), |(ta, tb), _| (ta.min(time(&a)), tb.min(time(&b))))
}

#[cfg_attr(debug_assertions, ignore = "timing gate is release-only (CI: release-shape job)")]
#[test]
fn sort_asymptotic_and_lockstep_relations() {
    let _alone = alone();
    const N: usize = 4_000;
    const ROUNDS: usize = 200;
    let sorts: &[(&str, String, String)] = &[
        ("list.sort", kernel("list.sort(xs)", N, ROUNDS), kernel("list.sort(xs)", 4 * N, ROUNDS)),
        (
            "list.sort_by",
            kernel("list.sort_by(xs, (x) => 0 - x)", N, ROUNDS),
            kernel("list.sort_by(xs, (x) => 0 - x)", 4 * N, ROUNDS),
        ),
    ];
    let mut small_ms = Vec::new();
    for (name, small, big) in sorts {
        let ts = measure(small);
        let tb = measure(big);
        // Anti-vacuous: a small-side measurement under 5ms means the
        // workload got elided or the sizes drifted — re-size, don't trust.
        assert!(ts >= 5.0, "{name}: small size measured {ts:.1}ms — too fast to gate on, re-size the kernel");
        let ratio = tb / ts;
        record(format!("{name} t({N})={ts:.1}ms t({})={tb:.1}ms ratio={ratio:.2}", 4 * N));
        assert!(
            ratio <= 8.0,
            "{name}: t(4n)/t(n) = {ratio:.2} > 8 — the sort left the n log n class \
             (merge sort predicts ~4.6, O(n^2) predicts ~16; survey C2 is the precedent)"
        );
        small_ms.push(ts);
    }
    // R2: lockstep sort_by stays within a constant factor of sort.
    let (sort_t, sort_by_t) = (small_ms[0], small_ms[1]);
    let overhead = sort_by_t / sort_t;
    record(format!("lockstep sort_by/sort = {overhead:.2}"));
    assert!(
        overhead <= 4.0,
        "sort_by/sort = {overhead:.2} > 4 — the lockstep merge picked up more than a constant factor"
    );
}

/// `rounds` passes over a preallocated `List[Float]` of `n` elements, each
/// pass either storing into every element (`xs[i] = xs[i] + 1.0`) or only
/// reading it (`acc = acc + xs[i]`) — the fft butterfly's access, isolated.
fn index_kernel(n: usize, rounds: usize, store: bool) -> String {
    let (decl, step, out) = if store {
        ("", "xs[i] = xs[i] + 1.0", "xs[0]")
    } else {
        ("  var acc = 0.0\n", "acc = acc + xs[i]", "acc")
    };
    format!(
        r#"fn main() -> Unit = {{
  var xs: List[Float] = list.repeat(0.5, {n})
{decl}  var r = 0
  while r < {rounds} {{
    for i in 0..<{n} {{
      {step}
    }}
    r = r + 1
  }}
  println(float.to_string({out}))
}}
"#
    )
}

/// R5 + R6 (#2150): the two ways an element store has gone wrong on this leg.
#[cfg_attr(debug_assertions, ignore = "timing gate is release-only (CI: release-shape job)")]
#[test]
fn index_store_class_and_store_read_parity() {
    let _alone = alone();
    const N: usize = 50_000;
    const ROUNDS: usize = 600;
    // R5 asymptotic class at a fixed total of stores: t(4n, r/4) / t(n, r).
    // A store is O(1) and predicts ~1; the #1729 shape (a fresh block copy
    // per store) is O(n) per store and predicts ~4 — the fft row's ~3,500x
    // at 2^18. The gate line is 2.5.
    let ts = measure(&index_kernel(N, ROUNDS, true));
    let tb = measure(&index_kernel(4 * N, ROUNDS / 4, true));
    assert!(ts >= 5.0, "index store: measured {ts:.1}ms — too fast to gate on, re-size the kernel");
    let class = tb / ts;
    record(format!("index store t(n={N})={ts:.1}ms t(4n, r/4)={tb:.1}ms ratio={class:.2}"));
    assert!(
        class <= 2.5,
        "index store: t(4n, r/4)/t(n, r) = {class:.2} > 2.5 — a store costs O(len) again (the #1729 \
         copy-per-write class, fft's ~3,500x cliff)"
    );
    // R6 store/read parity at the same n: a store in a loop that reaches the
    // list only element-wise judges copy-on-write once per loop entry
    // (cow_hoist.rs), so it costs a read plus a store. Judging per store (a
    // call, a global compare and a reference-count load each) was the bulk of
    // fft's remaining wasm/native gap.
    let tr = measure(&index_kernel(N, ROUNDS, false));
    let parity = ts / tr;
    record(format!("index store/read t(store)={ts:.1}ms t(read)={tr:.1}ms ratio={parity:.2}"));
    assert!(
        parity <= STORE_READ_CEILING,
        "index store/read = {parity:.2} > {STORE_READ_CEILING} — the element-only loop is judging \
         copy-on-write per store again (cow_hoist.rs, #2150)"
    );
}

/// A/B on an M4 Pro, 2026-09-24, same kernel: 1.13 with the judge hoisted
/// per loop entry, 2.92 with it run per store. The line sits between.
const STORE_READ_CEILING: f64 = 2.0;

/// `rounds` copies of `len` bytes from one 64-byte buffer into another, the
/// windows fixed — a decoder's per-step literal copy, isolated.
fn short_copy_kernel(len: usize, rounds: usize) -> String {
    format!(
        r#"fn main() -> Unit = {{
  let src = bytes.zeros(64)
  var dst = bytes.zeros(64)
  var r = 0
  while r < {rounds} {{
    bytes.copy_from(dst, src, 8, 4, {len})
    r = r + 1
  }}
  println(int.to_string(bytes.len(dst)))
}}
"#
    )
}

/// R9 (#5014): the two sides differ by ONE byte of length and by which arm
/// of bytes_copy.rs moves it — the inline tier, or the call that takes the
/// first length past it (the window move since #5022, `memory.copy` before)
/// — so their ratio is the price of leaving the site over the inline tier
/// and nothing else.
#[cfg_attr(debug_assertions, ignore = "timing gate is release-only (CI: release-shape job)")]
#[test]
fn a_short_copy_does_not_pay_for_memory_copy() {
    let _alone = alone();
    const ROUNDS: usize = 12_000_000;
    let (inline, called) = measure_pair(&short_copy_kernel(16, ROUNDS), &short_copy_kernel(17, ROUNDS));
    assert!(inline >= 5.0, "short copy: measured {inline:.1}ms — too fast to gate on, re-size the kernel");
    let ratio = inline / called;
    record(format!("short copy t(16 bytes)={inline:.1}ms t(17 bytes)={called:.1}ms ratio={ratio:.2}"));
    assert!(
        ratio <= SHORT_COPY_CEILING,
        "short copy: t(16)/t(17) = {ratio:.2} > {SHORT_COPY_CEILING} — a 16-byte bytes.copy_from costs \
         what a `memory.copy` call costs again (bytes_copy.rs, #5014)"
    );
}

/// Measured 2026-12-06 on a GCE n2-standard-8 (the harness's wasmtime): 0.51,
/// 0.50, 0.50 — 44 ms against 87. The fault the line is there for, sixteen
/// bytes going through `memory.copy`, would read about 0.69: that call was
/// measured at 60 ms for this count the day before, when seventeen bytes
/// still took it (the ratio then read 0.64 to 0.67 and the line was 0.85).
/// 0.69 is computed from those two runs, not measured as one. The line sits
/// between.
///
/// In THIS runner seventeen bytes cost more through the window move than
/// they did through `memory.copy` (87 ms against 60): it arms the epoch
/// watchdog, which makes the engine check the epoch at every function
/// entry (`almide_wasm_run::run_wasm`). The product's embedded host arms
/// none, and there the same copy is a quarter cheaper than before (20M
/// copies of 17 bytes: 160 ms before, 121 with the window move).
const SHORT_COPY_CEILING: f64 = 0.6;

/// `rounds` walks over two agreeing windows of `n` bytes — a compressor's
/// match extension, isolated. `run` writes the loop as an equal run (limit
/// first, compare last); otherwise the compare comes first, which is the
/// same walk one byte at a time (equal_run.rs admits only the first).
fn equal_run_kernel(n: usize, rounds: usize, run: bool) -> String {
    let cond = if run { format!("i < {n} and a[i] == b[i]") } else { format!("a[i] == b[i] and i < {n}") };
    format!(
        r#"fn main() -> Unit = {{
  let a = bytes.zeros({n} + 8)
  let b = bytes.zeros({n} + 8)
  var total = 0
  var r = 0
  while r < {rounds} {{
    var i = 0
    while {cond} {{
      i = i + 1
    }}
    total = total + i
    r = r + 1
  }}
  println(int.to_string(total))
}}
"#
    )
}

/// R11 (#5021): both sides walk the same bytes to the same answer; one is
/// the loop the equal-run prefix takes eight steps of at once.
#[cfg_attr(debug_assertions, ignore = "timing gate is release-only (CI: release-shape job)")]
#[test]
fn an_equal_run_takes_eight_bytes_a_step() {
    let _alone = alone();
    const N: usize = 4096;
    const ROUNDS: usize = 30_000;
    let (wide, narrow) = measure_pair(&equal_run_kernel(N, ROUNDS, true), &equal_run_kernel(N, ROUNDS, false));
    assert!(wide >= 5.0, "equal run: measured {wide:.1}ms — too fast to gate on, re-size the kernel");
    let ratio = wide / narrow;
    record(format!("equal run t(prefix)={wide:.1}ms t(byte at a time)={narrow:.1}ms ratio={ratio:.2}"));
    assert!(
        ratio <= EQUAL_RUN_CEILING,
        "equal run: t(prefix)/t(byte at a time) = {ratio:.2} > {EQUAL_RUN_CEILING} — the loop over two agreeing \
         byte windows compares one byte a step again (equal_run.rs, #5021)"
    );
}

/// Measured 2026-12-05 on a GCE n2-standard-8 (the harness's wasmtime): 0.18,
/// 0.18, 0.18 (39 ms against 224). Without the prefix both sides are the
/// same walk and the ratio reads ~1; the line sits between.
const EQUAL_RUN_CEILING: f64 = 0.5;

/// `rounds` passes over a `Bytes` of `n` bytes, each pass either storing
/// every byte through a typed writer (`bytes.put_u8(b, i, 7)`) or only
/// reading it (`acc = acc + b[i]`) — a compressor's output loop, isolated.
fn byte_kernel(n: usize, rounds: usize, store: bool) -> String {
    let (decl, step, out) = if store {
        ("", "bytes.put_u8(b, i, 7)", "b[0]")
    } else {
        ("  var acc = 0\n", "acc = acc + b[i]", "acc")
    };
    format!(
        r#"fn main() -> Unit = {{
  var b = bytes.zeros({n})
{decl}  var r = 0
  while r < {rounds} {{
    for i in 0..<{n} {{
      {step}
    }}
    r = r + 1
  }}
  println(int.to_string({out}))
}}
"#
    )
}

/// R10 (#3345 on `Bytes`): R6's relation for a byte buffer. A loop that
/// reaches the buffer only through its in-place stores and borrowing reads
/// judges copy-on-write once per loop entry, so a store costs its room test
/// and its byte — about twice the index read since #5021 (see the ceiling);
/// judged per store it pays a call, a global compare and a reference-count
/// load for every byte on top.
#[cfg_attr(debug_assertions, ignore = "timing gate is release-only (CI: release-shape job)")]
#[test]
fn a_byte_store_in_a_loop_costs_like_a_read() {
    let _alone = alone();
    const N: usize = 50_000;
    const ROUNDS: usize = 600;
    let (ts, tr) = measure_pair(&byte_kernel(N, ROUNDS, true), &byte_kernel(N, ROUNDS, false));
    assert!(tr >= 5.0, "byte read: measured {tr:.1}ms — too fast to gate on, re-size the kernel");
    let parity = ts / tr;
    record(format!("byte store/read t(store)={ts:.1}ms t(read)={tr:.1}ms ratio={parity:.2}"));
    assert!(
        parity <= BYTE_STORE_READ_CEILING,
        "byte store/read = {parity:.2} > {BYTE_STORE_READ_CEILING} — the store-only loop is judging \
         copy-on-write per store again (cow_hoist.rs, #3345)"
    );
}

/// A/B on a GCE n2-standard-8, 2026-12-05, same kernel (the harness's
/// wasmtime): 0.92, 0.93, 0.93 with the judge hoisted per loop entry; 2.09,
/// 2.08, 2.07 with it run per store — the read side at 77 ms then, the
/// judge about 88 ms of the store side. The line sat between, at 1.5.
///
/// #5021 halved the READ side the same day (38 ms: `b[i]` compares once
/// against the loop's hoisted length, which the typed writer's room test
/// does not take), so the same store now reads 1.93, 1.96, 2.01 against it
/// and a judge per store would read about 4.3 (163 ms over 38, computed from
/// the A/B above, not re-measured). The line is re-drawn between those.
const BYTE_STORE_READ_CEILING: f64 = 3.0;

/// mandelbrot's escape-time inner loop over an `n`×`n` grid: a tight float
/// loop with a tiny body, where a per-back-edge check is a large fraction.
fn escape_time_kernel(n: usize) -> String {
    format!(
        r#"fn main() -> Unit = {{
  var inside = 0
  var y = 0
  while y < {n} {{
    let ci = 2.0 * float.from(y) / {n}.0 - 1.0
    var x = 0
    while x < {n} {{
      let cr = 2.0 * float.from(x) / {n}.0 - 1.5
      var zr = 0.0
      var zi = 0.0
      var it = 0
      while it < 50 and zr * zr + zi * zi <= 4.0 {{
        let t = zr * zr - zi * zi + cr
        zi = 2.0 * zr * zi + ci
        zr = t
        it = it + 1
      }}
      if it == 50 then inside = inside + 1 else ()
      x = x + 1
    }}
    y = y + 1
  }}
  println(int.to_string(inside))
}}
"#
    )
}

/// R7 (#2150): `almide bench --target wasm` times the program, not the
/// harness's watchdog. The in-process test runner (`run_wasm`) arms a 30 s
/// epoch deadline, and epoch interruption makes wasmtime check the epoch at
/// every loop header — 1.9x on mandelbrot at 4000, the whole of its embedded
/// wasm/native gap. The timing runner (`run_wasm_unbounded`) must not carry
/// it: t(unbounded) / t(watchdog) on the escape-time loop reads ~0.5 when it
/// does not; the gate line is 0.85 (a re-armed watchdog reads ~1.0).
#[cfg_attr(debug_assertions, ignore = "timing gate is release-only (CI: release-shape job)")]
#[test]
fn timing_runner_carries_no_watchdog_tax() {
    let _alone = alone();
    let src = escape_time_kernel(1000);
    let ir = almide_spine::s5::lower_to_ir("perf_ratchet.almd", &src).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("emit");
    let best = |run: &dyn Fn(&[u8]) -> anyhow::Result<almide_wasm_run::RunResult>| {
        (0..3)
            .map(|_| {
                let t = Instant::now();
                let r = run(&bytes).expect("run");
                assert_eq!(r.exit, 0, "kernel exited nonzero: {}", r.stderr);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .fold(f64::INFINITY, f64::min)
    };
    let watched = best(&almide_wasm_run::run_wasm);
    let timed = best(&almide_wasm_run::run_wasm_unbounded);
    assert!(watched >= 5.0, "escape-time: measured {watched:.1}ms — too fast to gate on, re-size the kernel");
    let ratio = timed / watched;
    record(format!("timing runner/watchdog runner t={timed:.1}ms / {watched:.1}ms ratio={ratio:.2}"));
    assert!(
        ratio <= 0.85,
        "timing runner / watchdog runner = {ratio:.2} > 0.85 — `almide bench --target wasm` pays the \
         epoch watchdog's per-loop-header check again (run_wasm_unbounded, #2150)"
    );
}

/// One `list.group_by` over `n` String keys drawn from a `k`-word
/// vocabulary — the wordfreq shape (#2156) with the vocabulary size as
/// the free variable.
fn group_by_kernel(n: usize, k: usize) -> String {
    format!(
        r#"fn main() -> Unit = {{
  let xs = list.range(0, {n}) |> list.map((i) => int.to_string((i * 7919) % {k}))
  let g = list.group_by(xs, (w) => w)
  println(int.to_string(map.len(g)))
}}
"#
    )
}

#[cfg_attr(debug_assertions, ignore = "timing gate is release-only (CI: release-shape job)")]
#[test]
fn group_by_key_count_relation() {
    let _alone = alone();
    const N: usize = 200_000;
    const K_SMALL: usize = 40;
    const K_BIG: usize = 4_000;
    let ts = measure(&group_by_kernel(N, K_SMALL));
    let tb = measure(&group_by_kernel(N, K_BIG));
    // Anti-vacuous: the small-vocabulary side must still be a measurement.
    assert!(ts >= 2.0, "group_by: K={K_SMALL} measured {ts:.1}ms — too fast to gate on, re-size the kernel");
    let ratio = tb / ts;
    record(format!("list.group_by t(K={K_SMALL})={ts:.1}ms t(K={K_BIG})={tb:.1}ms ratio={ratio:.2}"));
    assert!(
        ratio <= 8.0,
        "list.group_by: t(K={K_BIG})/t(K={K_SMALL}) = {ratio:.2} > 8 — the lookup left the index lane \
         (the accumulator must grow in place so its address is stable; a per-key copy pins it to the \
         linear scan, #2156's 110x)"
    );
}

/// The `fib` shape (#2577) and its hand-written accumulator form, as a
/// LIBRARY so both are exports the gate can call without a host.
const ACCUM_SRC: &str = r#"fn fib(n: Int) -> Int = if n < 2 then n else fib(n - 1) + fib(n - 2)

fn fib_acc(n: Int, acc: Int) -> Int = if n < 2 then acc + n else fib_acc(n - 2, acc + fib_acc(n - 1, 0))
"#;

/// Re-encode a module so every entry into function `target` increments a
/// new exported i64 global `__calls` — an exact dynamic call count.
struct CountCalls {
    target: u32,
    imported_funcs: u32,
    imported_globals: u32,
    next_body: u32,
    counter: Option<u32>,
}

impl wasm_encoder::reencode::Reencode for CountCalls {
    type Error = std::convert::Infallible;

    fn parse_global_section(
        &mut self,
        globals: &mut wasm_encoder::GlobalSection,
        section: wasmparser::GlobalSectionReader<'_>,
    ) -> Result<(), wasm_encoder::reencode::Error<Self::Error>> {
        self.counter = Some(self.imported_globals + section.count());
        wasm_encoder::reencode::utils::parse_global_section(self, globals, section)?;
        let ty = wasm_encoder::GlobalType { val_type: wasm_encoder::ValType::I64, mutable: true, shared: false };
        globals.global(ty, &wasm_encoder::ConstExpr::i64_const(0));
        Ok(())
    }

    fn parse_export_section(
        &mut self,
        exports: &mut wasm_encoder::ExportSection,
        section: wasmparser::ExportSectionReader<'_>,
    ) -> Result<(), wasm_encoder::reencode::Error<Self::Error>> {
        wasm_encoder::reencode::utils::parse_export_section(self, exports, section)?;
        exports.export("__calls", wasm_encoder::ExportKind::Global, self.counter.expect("a global section"));
        Ok(())
    }

    fn parse_function_body(
        &mut self,
        code: &mut wasm_encoder::CodeSection,
        func: wasmparser::FunctionBody<'_>,
    ) -> Result<(), wasm_encoder::reencode::Error<Self::Error>> {
        use wasm_encoder::Instruction as I;
        let this = self.imported_funcs + self.next_body;
        self.next_body += 1;
        let mut f = self.new_function_with_parsed_locals(&func)?;
        if this == self.target {
            let g = self.counter.expect("globals precede code");
            for i in [I::GlobalGet(g), I::I64Const(1), I::I64Add, I::GlobalSet(g)] {
                f.instruction(&i);
            }
        }
        let mut reader = func.get_operators_reader()?;
        while !reader.eof() {
            f.instruction(&self.parse_instruction(&mut reader)?);
        }
        code.function(&f);
        Ok(())
    }
}

/// Call export `name` of `bytes` with `args`, counting entries into it.
/// Returns (calls, result).
fn counted_call(bytes: &[u8], name: &str, args: &[wasmtime::Val]) -> (i64, i64) {
    use wasmparser::{ExternalKind, Parser, Payload, TypeRef};
    let (mut funcs, mut globals, mut target) = (0, 0, None);
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.expect("parse") {
            Payload::ImportSection(s) => {
                for imp in s.into_imports() {
                    match imp.expect("import").ty {
                        TypeRef::Func(_) => funcs += 1,
                        TypeRef::Global(_) => globals += 1,
                        _ => {}
                    }
                }
            }
            Payload::ExportSection(s) => {
                for e in s {
                    let e = e.expect("export");
                    if e.name == name && e.kind == ExternalKind::Func {
                        target = Some(e.index);
                    }
                }
            }
            _ => {}
        }
    }
    let mut counter = CountCalls {
        target: target.expect("fn export"),
        imported_funcs: funcs,
        imported_globals: globals,
        next_body: 0,
        counter: None,
    };
    let mut module = wasm_encoder::Module::new();
    wasm_encoder::reencode::Reencode::parse_core_module(&mut counter, &mut module, Parser::new(0), bytes)
        .expect("reencode");
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, module.finish()).expect("module");
    let mut linker = wasmtime::Linker::new(&engine);
    linker.define_unknown_imports_as_traps(&module).expect("imports");
    let mut store = wasmtime::Store::new(&engine, ());
    let inst = linker.instantiate(&mut store, &module).expect("instantiate");
    let f = inst.get_func(&mut store, name).expect("fn");
    let mut out = [wasmtime::Val::I64(0)];
    f.call(&mut store, args, &mut out).expect("call");
    let calls = inst.get_global(&mut store, "__calls").expect("counter").get(&mut store).unwrap_i64();
    (calls, out[0].unwrap_i64())
}

/// R8 (#2577): accumulator recursion elimination, as an exact CALL COUNT
/// (no clock). `fib(n - 1) + fib(n - 2)` must reach wasm as ONE recursive
/// call plus a loop — LLVM's accumulator TRE, which the native leg gets
/// through TailCallOpt — so fib(n) enters `fib` exactly fib(n + 1) times,
/// the hand-written accumulator form's count. As emitted before #2577 it
/// entered 2 fib(n + 1) - 1 times (29.9M against 14.9M for fib(35)).
/// A call count, not wasmtime fuel: the loop form executes MORE operators
/// than the two-call form (fuel 3.64M against 2.43M at fib(25)) and still
/// runs faster, so fuel would gate the wrong direction.
///
/// The loop's own call then takes one level inline (`almide_ir::self_peel`):
/// a round's `fib(m - 1)` runs as a loop of its own that calls only for its
/// odd steps, so fib(n) enters `fib` exactly fib(n) times — fewer again than
/// the hand-written accumulator form. Losing the peel reads fib(n + 1);
/// losing the accumulator rewrite reads 2 fib(n + 1) - 1.
#[test]
fn accumulator_recursion_halves_the_calls() {
    let _alone = alone();
    let ir = almide_spine::s5::lower_to_ir("perf_ratchet.almd", ACCUM_SRC).expect("front");
    let (bytes, _) = almide_wasm::emit_library_with_ops(&ir).expect("emit");
    const N: i64 = 25;
    const FIB_N_PLUS_1: i64 = 121_393;
    let (plain, a) = counted_call(&bytes, "fib", &[wasmtime::Val::I64(N)]);
    let (acc, b) = counted_call(&bytes, "fib_acc", &[wasmtime::Val::I64(N), wasmtime::Val::I64(0)]);
    record(format!("fib({N}) calls: emitted={plain} accumulator form={acc}"));
    assert_eq!((a, b), (75_025, 75_025), "fib({N}) answered wrong");
    // Anti-vacuous: the counter sees the hand-written form's calls.
    assert_eq!(acc, FIB_N_PLUS_1, "the call counter is not counting fib_acc's entries");
    const FIB_N: i64 = 75_025;
    assert_eq!(
        plain, FIB_N,
        "fib({N}) entered `fib` {plain} times, not fib({N}) = {FIB_N}: {FIB_N_PLUS_1} is the accumulator \
         loop without its inlined call (almide_ir::self_peel did not fire), more is the second \
         recursive call back (almide_ir::accum_tre did not fire on the structural leg, #2577)"
    );
}

/// The preconditions of `almide_ir::accum_tre`, read off the two #2577
/// fixtures: every recursive fn of the rewritten fixture is a candidate, and
/// no fn of the declined one is (Float, String, effect, a call in the
/// condition, division, an equality bound, subtraction).
#[test]
fn accumulator_recursion_preconditions_match_the_fixtures() {
    let _alone = alone();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/wasm_cross");
    let candidates = |file: &str| -> Vec<(String, bool)> {
        let src = std::fs::read_to_string(root.join(file)).expect("fixture");
        let ir = almide_spine::s5::lower_to_ir(file, &src).expect("front");
        ir.functions
            .iter()
            .filter(|f| f.name.as_str() != "main")
            .map(|f| (f.name.as_str().to_string(), almide_ir::accum_tre::is_candidate(f)))
            .collect()
    };
    let taken = candidates("accum_recursion_int.almd");
    assert_eq!(taken.len(), 7, "{taken:?}");
    assert!(taken.iter().all(|(_, c)| *c), "a rewritten-fixture fn was declined: {taken:?}");
    let declined = candidates("accum_recursion_declined.almd");
    assert!(declined.len() >= 8, "{declined:?}");
    assert!(declined.iter().all(|(_, c)| !*c), "a declined-fixture fn was taken: {declined:?}");
}
