#![recursion_limit = "512"]
//! Codegen v3: Three-layer architecture
//!
//! ```text
//! IrProgram (typed IR)
//!     ↓
//! Layer 1: Core IR normalization (target-agnostic)
//!     ↓
//! Layer 2: Semantic Rewrite (target-specific Nanopass pipeline)
//!     ↓
//! Layer 3: Emit (target-specific output)
//!     Rust/TS/JS → Template Renderer (TOML-driven syntax) → source code
//!     WASM       → Direct binary emit → .wasm bytes
//! ```
//!
//! Single entry point: `codegen(program, target) → CodegenOutput`
//!
//! Design references:
//! - MLIR progressive lowering (dialect conversion)
//! - Haxe Reflaxe (plugin trait for target addition)
//! - Nanopass framework (many small passes, each doing one thing)
//! - NLLB-200 (shared encoder + language-specific decoder)
//! - Cranelift ISLE (rules-as-data for verifiability)

pub mod annotations;
pub mod generated;

/// Shared native host lifecycle state, also used by the certified renderer.
pub const HOST_LIFECYCLE_PRELUDE: &str = include_str!("prelude_host_lifecycle.rs");
pub mod strip_test_blocks;
pub mod pass;
pub mod verify_names;
pub mod verify_temp_names;
pub mod use_kind;
pub mod certify_ownership;
pub mod pass_borrow_inference;
pub mod pass_box_deref;
pub mod pass_builtin_lowering;
pub mod pass_decode_slot_hint;
pub mod pass_decode_err_frame;
pub mod pass_capture_clone;
pub mod pass_shared_cell_borrow;
pub mod pass_clone;
pub mod pass_clone_loops;
pub mod pass_clone_interp;
mod pass_clone_compare;
mod pass_clone_places;
mod pass_clone_head;
mod pass_clone_select;
mod pass_clone_projection;
mod pass_clone_record_fields;
pub mod pass_top_let_storage;
pub mod pass_var_storage;
pub mod pass_borrow_lowering;
pub mod pass_slice_binders;
pub mod pass_str_map_key;
pub mod pass_box_take;
pub mod pass_thread_share;
mod pass_instance_factory;
pub mod owned_source;
pub mod pass_owned_source_hoist;
pub mod pass_fan_lowering;
pub mod pass_list_pattern;
mod pass_list_pattern_nested;
pub mod pass_own_place_operands;
pub mod pass_match_subject;
pub mod pass_pattern_literal_guard;
pub mod pass_result_propagation;
pub mod pass_intrinsic_lowering;
pub mod pass_normalize_runtime_calls;
pub mod pass_stdlib_lowering;
pub mod pass_stream_fusion;
pub mod pass_chain_source_borrow;
mod pass_fan_local_state;
pub mod pass_effect_inference;
pub mod effect_flow;
pub mod pass_tco;
pub mod pass_licm;
pub mod pass_peephole;
pub mod pass_range_counting;
pub mod pass_str_view_rebind;
mod pass_host_faces;
mod pass_loop_appenders;
pub mod pass_metered_region_delegate;
pub mod pass_meter_charge;
pub mod pass_region_window;
pub mod pass_region_window_clone;
pub mod pass_region_window_native;
mod prelude_region;
pub mod prelude_string;
mod prelude_fan;
mod prelude_stack;
mod prelude_rem;
mod prelude_box;
pub use prelude_region::region_arena_prelude_source;
pub mod perceus_verified;
pub mod pass_egg_saturation;
pub mod pass_matrix_shape_spec;
pub mod pass_const_fold;
pub mod pass_rust_lowering;
mod pass_rust_lowering_stmts;
pub mod pass_rust_lowering_fan;
pub mod pass_lambda_type_resolve;
pub mod pass_concretize_types;
pub mod pass_resolve_calls;
pub mod pass_unify_var_tables;
pub mod pass_ir_link_flatten;
pub mod template;
pub mod target;
pub mod walker;
pub mod reachability;
pub mod emit_wgsl;

use almide_ir::*;
use pass::Target;

/// Codegen output: source code for text targets, binary for WASM.
pub enum CodegenOutput {
    Source(String),
    Binary(Vec<u8>),
}

/// Options that control codegen behavior beyond target selection.
#[derive(Debug, Clone, Default)]
pub struct CodegenOptions {
    /// Emit `#[repr(C)]` on structs/enums for stable C ABI layout.
    pub repr_c: bool,
    /// #572: prepend a `// almd: fn <name> @ line <N>` anchor comment to
    /// every rendered function (the source-to-generated correspondence
    /// unit). Default off — the emitted bytes stay identical to the
    /// baselines; `--trace-map` turns it on and derives the sidecar map
    /// from these anchors.
    pub trace: bool,
    /// Waiver for the Perceus RC gate (`--emit-unverified`): when a function
    /// fails Perceus verification, emit it anyway with a warning instead of
    /// refusing the build. A violation is a compiler bug (callee-inserted RC,
    /// not user code), so the default is a hard error; this flag exists only as
    /// an explicit, recorded escape hatch for shipping despite a known leak.
    pub allow_unverified: bool,
    /// Meter the `fan.bounded` / `fan.race` / `fan.timeout` regions in this
    /// codegen (#3673, `MeterChargePass`) instead of delegating them to the
    /// v1-rendered region module. The caller links the meter's runtime
    /// (`almide_mir::pipeline::native_meter_runtime`).
    pub meter_in_codegen: bool,
}

/// Marker the Rust emitter inserts between the inlined runtime preamble and the
/// user code. The rlib fast path splits generated source here: everything before
/// is the runtime (provided instead by the precompiled `almide_rt` rlib), and
/// everything after — the user code — is wrapped into a slim main that links it.
pub const RT_BOUNDARY_MARKER: &str = "//__ALMIDE_RT_BOUNDARY__";

/// Rebuild full generated Rust source into a slim main that links the `almide_rt`
/// rlib instead of inlining the runtime. Splits on [`RT_BOUNDARY_MARKER`]: the
/// user code (after the marker) is prefixed with the crate attrs and
/// `extern crate almide_rt`. No std name is imported at the crate root (#4284):
/// a user type may be named `HashMap` or `HashSet`, so the emitted code spells
/// std items by full path. Returns `None` if the marker is absent (e.g. the
/// source predates this emitter or isn't a Rust target) so callers fall back.
pub fn slim_main_with_external_runtime(full_rs: &str) -> Option<String> {
    let idx = full_rs.find(RT_BOUNDARY_MARKER)?;
    let user_code = full_rs[idx + RT_BOUNDARY_MARKER.len()..].trim_start_matches('\n');
    let mut out = String::new();
    out.push_str("#![allow(unused_parens, unused_variables, dead_code, unused_imports, unused_mut, unused_must_use, uncommon_codepoints, confusable_idents, mixed_script_confusables)]\n\n");
    out.push_str("#[macro_use] extern crate almide_rt;\nuse almide_rt::*;\n\n");
    out.push_str(user_code);
    Some(out)
}

// Strip `mod tests { ... }` blocks from runtime source (avoid conflicts with user tests).
// The stripper is `strip_test_blocks::strip_test_blocks`, ONE copy shared verbatim with
// `buildscript/runtime_registry.rs` (#2511): it counts braces in code only, and refuses
// to delete to end of file when a block's end is lost.
use crate::strip_test_blocks::strip_test_blocks;

/// Unified codegen entry point: IR → Nanopass pipeline → target output.
///
/// Handles all targets through a single path:
/// - Rust/TS/JS: Nanopass → Walker (template renderer) → source code
/// - WASM: Nanopass → direct binary emit → .wasm bytes
pub fn codegen(program: &mut IrProgram, target: Target) -> CodegenOutput {
    codegen_with(program, target, &CodegenOptions::default())
}

/// Matrix ops with a native (Rust) intrinsic but no WASM lowering: no primitive
/// decomposition (`@rewrite` desugar) and no hand-written wasm arm, so the wasm
/// emitter cannot lower a call to them. Empty since #1827: the packed-GGUF Qwen3
/// blocks and their GEMVs link self-hosted bodies on wasm
/// (stdlib/matrix_shape.almd). Add an op here only if you introduce another
/// native-only matrix intrinsic; the CLI then rejects WASM builds that call it
/// with a clear message instead of letting the emitter ICE.
pub const NATIVE_ONLY_MATRIX_OPS: &[&str] = &[];

/// If the program calls a native-only matrix op (see [`NATIVE_ONLY_MATRIX_OPS`]),
/// return its name. The CLI uses this to reject WASM builds at build time with a
/// clear diagnostic rather than an emitter ICE.
pub fn program_uses_native_only_matrix_on_wasm(program: &IrProgram) -> Option<&'static str> {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    use almide_ir::{CallTarget, IrExprKind};
    struct Scan {
        found: Option<&'static str>,
    }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, expr: &almide_ir::IrExpr) {
            if self.found.is_some() {
                return;
            }
            if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } = &expr.kind {
                if module.as_str() == "matrix" {
                    let f = func.as_str();
                    if let Some(op) = NATIVE_ONLY_MATRIX_OPS.iter().copied().find(|o| *o == f) {
                        self.found = Some(op);
                        return;
                    }
                }
            }
            walk_expr(self, expr);
        }
        fn visit_stmt(&mut self, stmt: &almide_ir::IrStmt) {
            if self.found.is_some() {
                return;
            }
            walk_stmt(self, stmt);
        }
    }
    // Only REACHABLE bodies can block the build: an unreachable native-only op
    // (e.g. in an imported module's unused fn) is pruned by the WASM emitter, so it
    // must not fail the build. Uses the SAME reachability the emitter prunes by, so
    // the pre-check and the emit agree (#644).
    let reachable = reachability::reachable_fn_names(program);
    let is_reachable = |module: Option<&str>, name: &str| {
        reachability::registered_keys(module, name)
            .iter()
            .any(|k| reachable.contains(k))
    };
    let mut scan = Scan { found: None };
    for func in &program.functions {
        if !is_reachable(None, func.name.as_str()) {
            continue;
        }
        scan.visit_expr(&func.body);
        if scan.found.is_some() {
            return scan.found;
        }
    }
    for m in &program.modules {
        let mname = m.name.to_string();
        for func in &m.functions {
            if !is_reachable(Some(&mname), func.name.as_str()) {
                continue;
            }
            scan.visit_expr(&func.body);
            if scan.found.is_some() {
                return scan.found;
            }
        }
    }
    None
}

// The `Verified`/`Canonical` type-state certificates and their Perceus/canonical
// checks were retired with the wasm pipeline they gated (#930): the v0 wasm
// emitter they guarded was deleted in #782, and the live equivalents are
// almide-mir's per-build ownership certificate (`verify_ownership` + the PCC
// gate) and its deterministic render order.

pub fn codegen_with(program: &mut IrProgram, target: Target, options: &CodegenOptions) -> CodegenOutput {
    let config = target::configure(target);
    let prof = almide_base::env::flag("ALMIDE_PROFILE");
    // Time only through the sanctioned, wasm-safe shim. Raw std::time is
    // forbidden in this crate (it panics on wasm32-unknown-unknown, the browser
    // playground target) — see almide_base::profile and the forbidden-impurities
    // CI gate.
    let pt = almide_base::profile::ProfileTimer::start(prof);

    // NameResolutionTotal (completeness §1a), two steps while declarations
    // are still in canonical (pre-mangle) state:
    // 1. repair — rewrite unambiguous bare type references (lambda params,
    //    fold-lowered locals, alias-qualified annotations, …) to their
    //    canonical qualified name, the state producers were supposed to pin
    //    (#433/#681 family);
    // 2. gate — refuse whatever is still bare-with-qualified-decl (genuinely
    //    ambiguous), turning the silent E0425 / wasm-trap class into a
    //    structured compiler-bug report.
    program.codegen_annotations.meter_in_codegen = options.meter_in_codegen;
    verify_names::repair_bare_type_names(program);
    verify_names::assert_names_resolvable(program);

    // Layer 2: Run Nanopass pipeline (semantic rewrites — takes ownership, returns modified)
    let owned = std::mem::take(program);
    let transformed = config.pipeline.run(owned, target);
    *program = transformed;
    if let Some(pt) = &pt { eprintln!("[prof:codegen] pipeline={:.3}s", pt.elapsed_secs()); }

    // HARD type-completeness gate (both targets, both debug and release).
    // After the full pipeline, every reachable IrExpr.ty must be concrete —
    // no Unknown/TypeVar and no value-position Never. A residual is a compiler
    // bug: WASM emit would silently fall back to i32 (`ty_to_valtype`'s catch-all,
    // the `fan.map` silent-miscompile class) and Rust emit to an arbitrary type.
    // `assert_types_concretized` refuses to emit and aborts with a clean,
    // span-tagged diagnostic (a controlled error, not an ICE). Stage-1(iv) of
    // the correctness completeness roadmap.
    pass_concretize_types::assert_types_concretized(program);

    // SynthesizedNameCapture (#3049): the Rust walker renders a var by its
    // NAME, so a compiler temp read under a later temp's shared name would
    // silently take that temp's value. Refuse to emit instead (both profiles).
    if target == Target::Rust {
        verify_temp_names::assert_no_captured_temps(program);
    }

    // Ownership certifier (#2231): re-derive each occurrence's use from the
    // final IR and check the passes' verdicts. `ALMIDE_CERTIFY_OWNERSHIP` =
    // `report` prints, `fail` aborts, `off` skips. Unset, a DEBUG build
    // certifies and fails — the corpus ledger is empty, so every violation
    // is a defect the build that made it should refuse (rustc's debug-only
    // MIR validation, Swift's SIL verifier); a release build skips it.
    if target == Target::Rust {
        let mode = almide_base::env::var("ALMIDE_CERTIFY_OWNERSHIP")
            .unwrap_or_else(|| if cfg!(debug_assertions) { "fail".to_string() } else { "off".to_string() });
        // `census` (#2410) measures what C3's `in_loop` exclusion abstains
        // from, rather than judging: one line per compiled program, aggregated
        // over the corpus by the caller. It emits no verdict and fails nothing.
        if mode == "census" {
            let c = certify_ownership::census(program);
            eprintln!(
                "[CLONE CENSUS] clones={} in_loop={} fresh={} nonfresh={}",
                c.clones, c.skipped_in_loop, c.skipped_in_loop_fresh, c.skipped_in_loop_nonfresh
            );
        }
        if mode == "report" || mode == "fail" {
            let violations = certify_ownership::certify(program);
            for v in &violations {
                eprintln!("[CERTIFY OWNERSHIP] {v}");
            }
            if mode == "fail" && !violations.is_empty() {
                panic!("ownership certifier: {} violation(s) (#2231)", violations.len());
            }
        }
    }

    let _et = almide_base::profile::ProfileTimer::start(prof);

    // Layer 3: Target-specific emit
    match target {
        Target::Wgsl => CodegenOutput::Source(emit_wgsl::emit(program)),
        _ => CodegenOutput::Source(emit_source(program, target, &config, options)),
    }
}


/// The fixed runtime prelude: AlmideConcat trait + impls, the almide_eq!/almide_ne!
/// macros, and the AlmideRcCow<T> COW value type with its impls.
///
/// `for_crate` toggles between two emission modes:
/// - `false` (inline): private items, plain `macro_rules!` — one self-contained main.rs.
/// - `true` (rlib): `pub` items + `#[macro_export]` so a slim user main can link this
///   as the `almide_rt` crate (`use almide_rt::*` + `#[macro_use] extern crate`).
fn rust_runtime_prelude(for_crate: bool) -> String {
    let vis = if for_crate { "pub " } else { "" };
    let macro_attr = if for_crate { "#[macro_export]\n" } else { "" };
    let mut s = String::new();
    // ADR-0013: the Almide String (the shared buffer `AlmideStr`), its
    // boundary conversion and the `AlmideConcat` trait (prelude_string.rs).
    s.push_str(&prelude_string::string_prelude(vis));
    // ADR-0037 D6: an Almide list is `AlmideList<T>`, the counted block the
    // string prelude splices in; `almide_list![..]` builds one as `vec!` does a Vec.
    s.push_str(&format!("{macro_attr}#[allow(unused_macros)]\nmacro_rules! almide_list {{\n    () => {{ $crate::AlmideList::new() }};\n    ($x:expr; $n:expr) => {{ (&&$crate::AlmideListElem::new($x)).almide_list_fill($n) }};\n    ($($x:expr),+ $(,)?) => {{ $crate::AlmideList::from([$($x),+]) }};\n}}\n"));
    s.push_str("impl<T: Clone> AlmideConcat<AlmideList<T>> for AlmideList<T> { type Output = AlmideList<T>; #[inline(always)] fn concat(self, rhs: AlmideList<T>) -> AlmideList<T> { let mut r = self; r.extend(rhs); r } }\n");
    s.push_str("impl<T: Clone> AlmideConcat<Vec<T>> for Vec<T> { type Output = Vec<T>; #[inline(always)] fn concat(self, rhs: Vec<T>) -> Vec<T> { let mut r = self; r.extend(rhs); r } }\n");
    // ONE stdout buffer (#2245). `println` used to lower to Rust's `println!`,
    // whose `Stdout` is line-buffered whatever it is attached to — one write
    // syscall per line, 50k lines = 0.35 s — while `io.write` went through a
    // separate 64 KiB BufWriter flushed per call to keep program order across
    // the two handles. Every stdout write now goes through this buffer, so the
    // order is the program's by construction. The buffer is LINE-buffered
    // (#3417): a write that ends a line flushes it, as Rust's own `println!`
    // does on any stdout and as the verified native render (which lowers to
    // `println!`) already did — a program that walls into this codegen must
    // not hold a watcher's or a server's output until exit when stdout is a
    // pipe or a file. What the buffer still saves is the second syscall of
    // `print`-without-newline pieces and of a line written in fragments; on a
    // terminal every write flushes. Other flush points: exit (the `fn main` wrapper), a panic (the
    // hook the wrapper installs), `io.print` (interactive output — always),
    // `process.exit`, before a child process runs (its output must follow
    // ours), and before every stdin read (a prompt precedes the read).
    // `eprintln` stays unbuffered on stderr, so the RELATIVE order of stdout
    // and stderr is not preserved when stdout is not a terminal — the same as
    // every C/Rust program; the bytes on each stream are unchanged.
    // ONE buffer for the PROCESS (ADR-0020 §5.5, #2665, C-474): `http.serve`
    // runs handlers on worker threads, and what they print must not stay in a
    // buffer only its own thread could flush. So the buffer sits behind a
    // `Mutex`: a print call appends its bytes under the lock — they reach the
    // stream contiguously, whatever other threads print — and whoever flushes
    // (a line end, the exit, a forced server stop) flushes every thread's
    // output. It is made by the first write. The stack-overflow handler
    // (C-196, prelude_stack.rs) and the forced stop read it with `try_lock`
    // and never make one or wait for one. A thread that writes while it is
    // writing (a value whose formatting prints) panics, as the `RefCell` this
    // replaces did, instead of waiting on itself; a flush from inside a write
    // (the panic hook) is skipped for the same reason.
    s.push_str(&format!("{vis}static ALMIDE_STDOUT_BUF: std::sync::Mutex<Option<std::io::BufWriter<std::io::Stdout>>> = std::sync::Mutex::new(None);\n"));
    s.push_str("thread_local! { static ALMIDE_STDOUT_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }\n");
    s.push_str("struct AlmideStdoutHeld;\nimpl Drop for AlmideStdoutHeld { fn drop(&mut self) { let _ = ALMIDE_STDOUT_HELD.try_with(|h| h.set(false)); } }\n");
    s.push_str(&format!("{vis}fn almide_stdout_with<R>(f: impl FnOnce(&mut std::io::BufWriter<std::io::Stdout>) -> R) -> R {{ if ALMIDE_STDOUT_HELD.with(|h| h.replace(true)) {{ panic!(\"stdout written while this thread is writing it\") }} let _held = AlmideStdoutHeld; let mut g = ALMIDE_STDOUT_BUF.lock().unwrap_or_else(std::sync::PoisonError::into_inner); f(g.get_or_insert_with(|| std::io::BufWriter::with_capacity(65536, std::io::stdout()))) }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_is_terminal() -> bool {{ static TTY: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *TTY.get_or_init(|| std::io::IsTerminal::is_terminal(&std::io::stdout())) }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_flush() {{ if ALMIDE_STDOUT_HELD.with(|h| h.get()) {{ return; }} if let Some(w) = ALMIDE_STDOUT_BUF.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut() {{ let _ = std::io::Write::flush(w); }} }}\n"));
    // The flush of a forced stop (ADR-0020 §5.6): it never waits. `false` when
    // another thread holds the buffer (a print in progress) — the caller tries
    // again on its next tick.
    s.push_str(&format!("{vis}fn almide_stdout_try_flush() -> bool {{ let mut g = match ALMIDE_STDOUT_BUF.try_lock() {{ Ok(g) => g, Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(), Err(std::sync::TryLockError::WouldBlock) => return false }}; if let Some(w) = g.as_mut() {{ let _ = std::io::Write::flush(w); }} true }}\n"));
    // The exit-time teardown a linked runtime module owns (#4214): `process`
    // sets it the first time a child starts, to stop every `process.start`
    // child neither waited on nor stopped, so no child outlives the program.
    // The prelude names no module symbol — a program that never starts a
    // child does not link `process` — and pays one load when the slot is
    // empty. ONE slot: a second module with exit-time work makes it a list.
    // Every native exit route runs it: main's return and main's effect error
    // (the `fn main` wrapper's `almide_stdout_finish`, below) and
    // `process.exit` (runtime/rs/src/process.rs).
    s.push_str(&HOST_LIFECYCLE_PRELUDE.replace("pub(crate) ", vis));
    // The exit-time counterpart: the module teardown above, then flush, then
    // give back the two allocations the
    // buffer and the panic hook hold — the 64 KiB buffer (swapped for a
    // zero-capacity writer; the main thread's thread-locals are never
    // destructed at process exit) and the hook's box (`take_hook` restores
    // the default) — so the allocation ledger sees a process that frees what
    // it allocated, not a leak by design.
    s.push_str(&format!("{vis}fn almide_stdout_finish() {{ almide_at_exit_run(); almide_stdout_flush(); drop(ALMIDE_STDOUT_BUF.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()); drop(std::panic::take_hook()); }}\n"));
    // The ONE runtime abort (#3022): `Error: <msg>\n` on stderr, then exit 1
    // (the §13 termination convention). Every abort the runtime and the
    // prelude macros raise goes through here, behind a process-wide once-guard:
    // several `fan` / parallel-list workers can each reach an abort before the
    // first one's `process::exit` lands, and each used to print its own line —
    // the wasm leg runs the chunks one after another and prints one. The first
    // caller prints, flushes its own thread's stdout buffer and exits; a later
    // caller parks forever (the exit already in flight ends it) without
    // printing, so exactly one line and the same exit code on every leg. The
    // stderr write ignores its error: a panic here would leave the guard taken
    // and turn the abort into a join panic (exit 101).
    // A request-scoped abort (#4203): while `http.serve` runs a handler it sets
    // ALMIDE_CONTAIN on its thread, and an abort there unwinds with the text it
    // would have printed instead of ending the process; the serve loop catches
    // it and answers that one request with the fixed 500. `resume_unwind` skips
    // the panic hook, so no Rust banner is printed. Off the flag (everywhere
    // else, and in a `fan` arm's own thread) the abort is unchanged.
    // The runtime tables a handler can open handles in (the process-wide net
    // tables, #4199) register a hook here once per process (#4203). The serve
    // loop calls every hook on its own thread with 0 before a handler, 1
    // after it returns and 2 after it aborted: an abort closes what the
    // handler opened and left open, since a table entry is not a value the
    // unwind drops. What a handler opened is recorded per thread (the shared
    // cores' request logs), so another thread's handles are never closed.
    // Out of memory is never contained (row 1 of the security table): an
    // allocation that failed part-way through a handler leaves the data it was
    // building half made, and a server that answered 500 and kept serving
    // would go on with it. So the out-of-memory sites call `almide_abort_oom`,
    // which skips `almide_contained_unwind` and ends the process under
    // ALMIDE_CONTAIN too. The kind is the call path, never the message text.
    s.push_str(&format!("{vis}fn almide_abort(msg: impl std::fmt::Display) -> ! {{ almide_contained_unwind(|| msg.to_string()); almide_abort_exit(msg) }}\n"));
    s.push_str(&format!("{vis}fn almide_abort_oom() -> ! {{ almide_abort_exit(\"out of memory\") }}\n"));
    s.push_str(&format!("{vis}fn almide_abort_exit(msg: impl std::fmt::Display) -> ! {{ almide_fan_trap_wait(); static ALMIDE_ABORTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false); if ALMIDE_ABORTING.swap(true, std::sync::atomic::Ordering::SeqCst) {{ loop {{ std::thread::park(); }} }} {{ let _ = std::io::Write::write_fmt(&mut std::io::stderr().lock(), format_args!(\"Error: {{}}\\n\", msg)); }} almide_stdout_flush(); std::process::exit(1) }}\n"));
    // `panic(msg)` (#3118): the SAME once-guarded abort, spelled the way C-219
    // pins it on every leg — `PANIC: <msg>` on stderr with NO trailing newline,
    // exit 1 — never a raw Rust panic (exit 101 + the thread banner). A `--test`
    // build keeps the unwinding panic: libtest reports one failed test from its
    // payload — except in an abort-site child of `testing.assert_aborts`
    // (ADR-0029), which ALMIDE_TEST_ABORT_PROBE marks at run time so a helper
    // the closure calls aborts the C-219 way too. The `cfg!(test)` sits in
    // the MACRO so it is read in the crate the `panic` is written in — the
    // prelude may be compiled once, as a crate of its own, without `--test`.
    s.push_str(&format!("{vis}fn almide_panic_abort(msg: std::fmt::Arguments<'_>) -> ! {{ almide_contained_unwind(|| format!(\"PANIC: {{}}\", msg)); almide_fan_trap_wait(); static ALMIDE_PANICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false); if ALMIDE_PANICKING.swap(true, std::sync::atomic::Ordering::SeqCst) {{ loop {{ std::thread::park(); }} }} almide_stdout_flush(); {{ let _ = std::io::Write::write_fmt(&mut std::io::stderr().lock(), format_args!(\"PANIC: {{}}\", msg)); }} std::process::exit(1) }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_panic {{ ($($arg:tt)*) => {{ if cfg!(test) && std::env::var_os(\"ALMIDE_TEST_ABORT_PROBE\").is_none() {{ panic!($($arg)*) }} else {{ $crate::almide_panic_abort(format_args!($($arg)*)) }} }}; }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_write_fmt(args: std::fmt::Arguments<'_>, newline: bool) {{ if almide_fan_active() {{ return almide_fan_write_fmt(false, args, newline); }} almide_stdout_with(|w| {{ let _ = std::io::Write::write_fmt(w, args); if newline {{ let _ = std::io::Write::write_all(w, b\"\\n\"); }} if newline || almide_stdout_is_terminal() {{ let _ = std::io::Write::flush(w); }} }}); }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_write_bytes(bytes: &[u8]) {{ if almide_fan_active() {{ return almide_out_write(false, bytes); }} almide_stdout_with(|w| {{ let _ = std::io::Write::write_all(w, bytes); if bytes.contains(&b'\\n') || almide_stdout_is_terminal() {{ let _ = std::io::Write::flush(w); }} }}); }}\n"));
    s.push_str(&format!("{vis}fn almide_stderr_write_bytes(bytes: &[u8]) {{ almide_stdout_flush(); almide_out_write(true, bytes); }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_println {{ ($($arg:tt)*) => {{ $crate::almide_stdout_write_fmt(format_args!($($arg)*), true) }}; }}\n"));
    // `eprintln` (ADR-0024 D5): unbuffered on stderr as before, except inside a
    // `fan` element, where it joins the element's one stdout+stderr timeline.
    s.push_str(&format!("{vis}fn almide_stderr_write_fmt(args: std::fmt::Arguments<'_>, newline: bool) {{ if almide_fan_active() {{ return almide_fan_write_fmt(true, args, newline); }} let mut e = std::io::stderr().lock(); let _ = std::io::Write::write_fmt(&mut e, args); if newline {{ let _ = std::io::Write::write_all(&mut e, b\"\\n\"); }} }}\n"));
    s.push_str(&format!("{vis}fn almide_fan_write_fmt(err: bool, args: std::fmt::Arguments<'_>, newline: bool) {{ let mut v: Vec<u8> = Vec::new(); let _ = std::io::Write::write_fmt(&mut v, args); if newline {{ v.push(b'\\n'); }} almide_out_write(err, &v) }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_eprintln {{ ($($arg:tt)*) => {{ $crate::almide_stderr_write_fmt(format_args!($($arg)*), true) }}; }}\n"));
    s.push_str(&prelude_fan::fan_timeline_prelude(vis));
    s.push_str(&prelude_stack::stack_guard_prelude(vis));
    s.push_str(&format!("{macro_attr}macro_rules! almide_eq {{ ($a:expr, $b:expr) => {{ ($a) == ($b) }}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_ne {{ ($a:expr, $b:expr) => {{ ($a) != ($b) }}; }}\n"));
    // almide_div!/almide_mod!: total integer `/` and `%`. `checked_div`/`checked_rem`
    // return `None` for BOTH a zero divisor AND signed `MIN / -1` overflow, so one
    // arm distinguishes the two messages by the divisor (b == 0). Generic over every
    // int width (i8..i64, u*); the Call form is not const-evaluable, so rustc's
    // `deny(unconditional_panic)` never fires on a literal `10 / 0` and the diagnostic
    // is the runtime abort below — byte-identical to the §13 termination convention
    // (`Error: <msg>\n` + exit 1) and to the WASM div/mod trap.
    s.push_str(&format!("{macro_attr}macro_rules! almide_div {{ ($a:expr, $b:expr) => {{{{ let (__a, __b) = ($a, $b); match __a.checked_div(__b) {{ Some(__v) => __v, None => {{ $crate::almide_abort(if __b == 0 {{ \"division by zero\" }} else {{ \"integer overflow\" }}); }} }} }}}}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_mod {{ ($a:expr, $b:expr) => {{{{ let (__a, __b) = ($a, $b); match __a.checked_rem(__b) {{ Some(__v) => __v, None => {{ $crate::almide_abort(if __b == 0 {{ \"division by zero\" }} else {{ \"integer overflow\" }}); }} }} }}}}; }}\n"));
    s.push_str(&prelude_rem::rem_const_prelude(vis));
    // almide_pow!: integer `^`. A CALL form, not `{left}.pow({right} as u32)`, for
    // two reasons that were both live divergences (#895):
    //   * PRECEDENCE — `-3i64.pow(2)` parses as `-(3.pow(2))` == -9, because Rust
    //     binds method calls tighter than unary minus. The wasm leg (which routes
    //     `^` to `math.__pow`) said 9. The same trap was already fixed for Float `^`
    //     by giving it a call form; Int kept the operator form and kept the bug.
    //   * NEGATIVE EXPONENT — `exp as u32` wrapped a `-1` into 4294967295 and
    //     computed garbage, where wasm aborts. `^` is TOTAL like `/` and `%`
    //     (C-001 family): a negative exponent has no integer result, so it aborts
    //     with the same `Error: negative exponent` + exit 1 as the wasm __pow_trap.
    // Exponentiation-by-squaring with WRAPPING multiply, matching the wrap-
    // arithmetic contract and `almide_rt_math_pow` step for step. Generic over
    // every int width: the accumulator starts at `__b.pow(0)` — one AT THE
    // BASE'S OWN WIDTH — so a sized-int base keeps its width instead of
    // widening to i64, and rustc has a concrete receiver type for the
    // `wrapping_mul` below (a bare `1` literal is an ambiguous `{integer}` that
    // no method call can resolve).
    s.push_str(&format!("{macro_attr}macro_rules! almide_pow {{ ($a:expr, $b:expr) => {{{{ let mut __b = $a; let __e0 = ($b) as i64; if __e0 < 0 {{ $crate::almide_abort(\"negative exponent\"); }} let mut __e = __e0 as u64; let mut __r = __b.pow(0); while __e > 0 {{ if __e & 1 == 1 {{ __r = __r.wrapping_mul(__b); }} __e >>= 1; if __e > 0 {{ __b = __b.wrapping_mul(__b); }} }} __r }}}}; }}\n"));
    // almide_index!/almide_index_set!: bounds-checked `xs[i]` get/set that abort
    // with the UNIFIED message (`Error: index out of bounds\n` + exit 1), so a
    // native OOB index matches the wasm trap and the div/mod abort contract
    // (#554/C-072) instead of a raw Rust panic (exit 101). i64 index is range-
    // checked against len as usize; negative or >= len aborts.
    s.push_str(&format!("{macro_attr}macro_rules! almide_index_ref {{ ($xs:expr, $i:expr) => {{{{ let (__xs, __i) = (&$xs, $i as i64); if __i < 0 || (__i as u64) >= __xs.len() as u64 {{ $crate::almide_abort(\"index out of bounds\"); }} &__xs[__i as usize] }}}}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_index {{ ($xs:expr, $i:expr) => {{{{ let (__xs, __i) = (&$xs, $i as i64); if __i < 0 || (__i as u64) >= __xs.len() as u64 {{ $crate::almide_abort(\"index out of bounds\"); }} __xs[__i as usize].clone() }}}}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_list_get_ref {{ ($xs:expr, $i:expr) => {{ ($xs).get(($i) as usize) }}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_index_set {{ ($xs:expr, $i:expr, $v:expr) => {{{{ let __i = $i as i64; if __i < 0 || (__i as u64) >= $xs.len() as u64 {{ $crate::almide_abort(\"index out of bounds\"); }} $xs[__i as usize] = $v; }}}}; }}\n"));
    // AlmideRcCow<T>: COW value type. Clone = Rc::clone (O(1)), mutation = Rc::make_mut (COW).
    // Inspired by Swift's value type semantics.
    // The type is `pub` in every mode: `Bytes` and `Matrix` are this type, and
    // a self-hosted stdlib fn over one is emitted `pub fn` — a private struct
    // in its signature is rustc's `private_interfaces` warning in every
    // single-file program that reaches the module (`list.join[T: Text]` pulls
    // in `bytes`, its other conformer).
    s.push_str(&format!("pub struct AlmideRcCow<T>({vis}std::rc::Rc<T>);\n"));
    s.push_str("impl<T: std::fmt::Debug> std::fmt::Debug for AlmideRcCow<T> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.fmt(f) } }\n");
    s.push_str("impl<T: Clone> Clone for AlmideRcCow<T> { fn clone(&self) -> Self { AlmideRcCow(std::rc::Rc::clone(&self.0)) } }\n");
    // `std::mem::take` of a `mut` COW param into an `@reuse` owned twin
    // (`b = bytes.drop_end(b, 1)` in `bytes.pop`, #4756) leaves an empty value behind.
    s.push_str("impl<T: Default> Default for AlmideRcCow<T> { fn default() -> Self { AlmideRcCow(std::rc::Rc::new(T::default())) } }\n");
    s.push_str("impl<T: PartialEq> PartialEq for AlmideRcCow<T> { fn eq(&self, other: &Self) -> bool { *self.0 == *other.0 } }\n");
    s.push_str("impl<T: PartialEq> PartialEq<T> for AlmideRcCow<T> { fn eq(&self, other: &T) -> bool { *self.0 == *other } }\n");
    s.push_str("impl PartialEq<&str> for AlmideRcCow<String> { fn eq(&self, other: &&str) -> bool { self.0.as_str() == *other } }\n");
    // #3555: ordering is the value's own (`list.min` / `sort` over `Bytes`
    // or `Matrix` require `Ord`), exactly as equality is.
    s.push_str("impl<T: Eq> Eq for AlmideRcCow<T> {}\n");
    s.push_str("impl<T: PartialOrd> PartialOrd for AlmideRcCow<T> { fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { (*self.0).partial_cmp(&*other.0) } }\n");
    s.push_str("impl<T: Ord> Ord for AlmideRcCow<T> { fn cmp(&self, other: &Self) -> std::cmp::Ordering { (*self.0).cmp(&*other.0) } }\n");
    s.push_str("impl<T> std::ops::Deref for AlmideRcCow<T> { type Target = T; fn deref(&self) -> &T { &self.0 } }\n");
    // Every in-place write (`bytes.set_*`, `list.push`, ...) goes through here.
    // `Rc::make_mut` does not inline, so the common case — the value is not
    // shared — paid a call per write; `get_mut` is that case, inlined.
    s.push_str("impl<T: Clone> std::ops::DerefMut for AlmideRcCow<T> { #[inline(always)] fn deref_mut(&mut self) -> &mut T { if std::rc::Rc::get_mut(&mut self.0).is_none() { return std::rc::Rc::make_mut(&mut self.0); } std::rc::Rc::get_mut(&mut self.0).unwrap() } }\n");
    s.push_str(&format!("impl<T> AlmideRcCow<T> {{ {vis}fn new(v: T) -> Self {{ AlmideRcCow(std::rc::Rc::new(v)) }} {vis}fn make_mut(&mut self) -> &mut T where T: Clone {{ std::rc::Rc::make_mut(&mut self.0) }} {vis}fn into_inner(self) -> T where T: Clone {{ std::rc::Rc::try_unwrap(self.0).unwrap_or_else(|rc| (*rc).clone()) }} }}\n"));
    s.push_str("impl<T> From<T> for AlmideRcCow<T> { fn from(v: T) -> Self { AlmideRcCow::new(v) } }\n");
    // #4550: a module-level Bytes global is TAKEN into a stdlib `mut`-param
    // call (`render_call_with_taken_global_places`): its cell's `Rc` moves into
    // the callee's `AlmideRcCow` and back, and the cell holds a shared empty
    // placeholder meanwhile — no allocation per call (wrapping the taken `Vec`
    // in a fresh `Rc` was one malloc and one free per 4-byte write).
    s.push_str(&format!("impl<T> AlmideRcCow<T> {{ #[inline(always)] {vis}fn from_rc(r: std::rc::Rc<T>) -> Self {{ AlmideRcCow(r) }} #[inline(always)] {vis}fn into_rc(self) -> std::rc::Rc<T> {{ self.0 }} }}\n"));
    s.push_str(&format!("thread_local! {{ static ALMIDE_EMPTY_BYTES_RC: std::rc::Rc<AlmideList<u8>> = std::rc::Rc::new(AlmideList::new()); }}\n#[inline(always)] {vis}fn almide_empty_bytes_rc() -> std::rc::Rc<AlmideList<u8>> {{ ALMIDE_EMPTY_BYTES_RC.with(|e| e.clone()) }}\n"));
    // #3577: a runtime twin that takes its Bytes source by value
    // (`impl Into<Vec<u8>>`) gets the buffer out of the wrapper — moved when
    // this is the only holder, copied when shared.
    s.push_str("impl From<AlmideRcCow<AlmideList<u8>>> for AlmideList<u8> { fn from(v: AlmideRcCow<AlmideList<u8>>) -> Self { v.into_inner() } }\n");
    s.push_str("impl<T: std::fmt::Display> std::fmt::Display for AlmideRcCow<T> { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { self.0.fmt(f) } }\n");
    s.push_str("impl<T: std::hash::Hash> std::hash::Hash for AlmideRcCow<T> { fn hash<H: std::hash::Hasher>(&self, state: &mut H) { self.0.hash(state) } }\n");
    // Blanket AlmideConcat: AlmideRcCow<T> + Rhs and AlmideRcCow<T> + Val<U> — 2 impls cover all combos.
    s.push_str("impl<T: Clone, Rhs> AlmideConcat<Rhs> for AlmideRcCow<T> where T: AlmideConcat<Rhs> { type Output = AlmideRcCow<<T as AlmideConcat<Rhs>>::Output>; #[inline(always)] fn concat(self, rhs: Rhs) -> Self::Output { AlmideRcCow::new((*self).clone().concat(rhs)) } }\n");
    // AlmideSharedMut<T>: shared interior-mutable cell for a non-Copy `var` captured and
    // mutated through a closure (Closure v2, P6). The non-Copy analogue of the
    // `Rc<Cell<T>>` used for Copy captures: `Clone` is `Rc::clone` (O(1), shares the
    // SAME cell) so a `move` closure's mutation is visible to the enclosing scope —
    // unlike `AlmideRcCow`, whose `make_mut` clones on a shared write and loses it. The
    // `get`/`set` API mirrors `Cell` so reads/assigns lower identically for both.
    s.push_str(&format!("{vis}struct AlmideSharedMut<T>({vis}std::rc::Rc<std::cell::RefCell<T>>);\n"));
    s.push_str("impl<T> Clone for AlmideSharedMut<T> { fn clone(&self) -> Self { AlmideSharedMut(std::rc::Rc::clone(&self.0)) } }\n");
    s.push_str("impl<T: std::fmt::Debug> std::fmt::Debug for AlmideSharedMut<T> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.borrow().fmt(f) } }\n");
    s.push_str("impl<T: PartialEq> PartialEq for AlmideSharedMut<T> { fn eq(&self, other: &Self) -> bool { *self.0.borrow() == *other.0.borrow() } }\n");
    s.push_str(&format!("impl<T> AlmideSharedMut<T> {{ {vis}fn new(v: T) -> Self {{ AlmideSharedMut(std::rc::Rc::new(std::cell::RefCell::new(v))) }} {vis}fn get(&self) -> T where T: Clone {{ self.0.borrow().clone() }} {vis}fn set(&self, v: T) {{ *self.0.borrow_mut() = v; }} {vis}fn borrow(&self) -> std::cell::Ref<'_, T> {{ self.0.borrow() }} {vis}fn borrow_mut(&self) -> std::cell::RefMut<'_, T> {{ self.0.borrow_mut() }} }}\n"));
    // #2186: the in-place read `SharedCellBorrowPass` proves safe (#1143) goes
    // through `borrow_proven`, so a wrong statement-proof is a panic that
    // names the pass and the Almide variable instead of a bare
    // `already mutably borrowed: BorrowError` from inside `RefCell`.
    s.push_str(&format!("impl<T> AlmideSharedMut<T> {{ #[inline(always)] {vis}fn borrow_proven(&self, var: &'static str) -> std::cell::Ref<'_, T> {{ match self.0.try_borrow() {{ Ok(r) => r, Err(_) => almide_shared_cell_misproof(var) }} }} }}\n"));
    s.push_str(&format!("#[cold] #[inline(never)] {vis}fn almide_shared_cell_misproof(var: &str) -> ! {{ panic!(\"almide: shared cell `{{var}}` is mutably borrowed at a read pass_shared_cell_borrow proved safe (#1143); the pass's statement-proof was wrong — report it\") }}\n"));
    // #3154: a `mut` param a closure captures and the fn writes lives in a
    // shared cell for the call; this guard holds the caller's `&mut` place and
    // stores the cell's final value into it when the frame unwinds — on the
    // tail, on a `?` propagation, on every exit (copy-in/write-back, #3103).
    s.push_str(&format!("{vis}struct AlmideWriteBack<'a, T, F: FnMut() -> T>({vis}&'a mut T, {vis}F);\n"));
    s.push_str("impl<'a, T, F: FnMut() -> T> Drop for AlmideWriteBack<'a, T, F> { fn drop(&mut self) { *self.0 = (self.1)(); } }\n");
    s.push_str(&almide_repr_prelude(vis));
    s.push_str(&prelude_box::box_prelude(vis));
    s.push_str(&prelude_region::region_arena_prelude(vis, prelude_region::region_trap_armed()));
    s
}

/// The `AlmideRepr` trait + std-type impls used by compound string interpolation.
///
/// `"${compound}"` must render a value back to its **Almide literal form**
/// (`[1, 2, 3]`, `["a": 1]`, `(1, "x")`, `some(v)`, …) byte-identically on the
/// Rust and WASM targets. Each compound interpolation part is lowered (by the
/// walker) to `almide_repr(&part)`; recursion is automatic via the trait, so a
/// `List[Map[String, List[Int]]]` composes with no per-shape generated code.
///
/// String *escaping inside a container* mirrors `almide_rt_value_stringify`
/// exactly (`\\ \" \n \r \t`) so the two repr layers never diverge. A BARE
/// top-level `${s}` String stays raw — the walker only routes *compound* parts
/// here, so the quoting `impl AlmideRepr for String` is reached only from inside
/// a container.
///
/// Numeric/Bool reprs delegate to the same `Display` path as bare interpolation
/// (`format!("{}", …)`), never a second formatter, so an `Int`/`Float`/`Bool`
/// inside a container reads identically to the same value interpolated bare.
///
/// `AlmideMap` / `AlmideSet` impls live in their runtime modules (map.rs /
/// set.rs) because those types are only pulled in when `needed` — emitting the
/// impl here would reference an undefined type in std-only programs.
fn almide_repr_prelude(vis: &str) -> String {
    let mut s = String::new();
    s.push_str(&format!("{vis}trait AlmideRepr {{ fn almide_repr(&self) -> String; }}\n"));
    // Free function: the uniform call site the walker emits for a compound part.
    s.push_str(&format!("{vis}fn almide_repr<T: AlmideRepr + ?Sized>(x: &T) -> String {{ x.almide_repr() }}\n"));
    // Escape a string for container context — identical set to almide_rt_value_stringify.
    s.push_str(&format!("{vis}fn almide_repr_str(sv: &str) -> String {{ format!(\"\\\"{{}}\\\"\", sv.replace('\\\\', \"\\\\\\\\\").replace('\\\"', \"\\\\\\\"\").replace('\\n', \"\\\\n\").replace('\\r', \"\\\\r\").replace('\\t', \"\\\\t\")) }}\n"));
    // Primitives: numbers/bools route through the SAME Display path as bare interp.
    for t in ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "bool"] {
        s.push_str(&format!("impl AlmideRepr for {t} {{ fn almide_repr(&self) -> String {{ format!(\"{{}}\", self) }} }}\n"));
    }
    // Strings inside a container are double-quoted + escaped. The impl TARGET of
    // every std type below is FULLY QUALIFIED (`std::string::String`,
    // `std::boxed::Box`, …): a user `type Box = { … }` / `type Vec = …` lowers to
    // a `pub struct Box`/`pub struct Vec` that would otherwise SHADOW the std type
    // at the impl site, binding this blanket impl to the user struct (E0614:
    // `(**self)` on a non-pointer, or a method-not-found). Qualifying pins each
    // blanket to the real std type so the user's own type keeps its generated impl.
    // Unit: `()` — the payload of Result[Unit, E] / Option[Unit] interpolation
    // (#1121: `"${try_each(...)}"` emitted almide_repr(&Ok(())) with no impl,
    // a rustc E0277 behind the codegen wall).
    s.push_str("impl AlmideRepr for () { fn almide_repr(&self) -> String { \"()\".to_string() } }\n");
    s.push_str("impl AlmideRepr for std::string::String { fn almide_repr(&self) -> String { almide_repr_str(self) } }\n");
    s.push_str("impl AlmideRepr for str { fn almide_repr(&self) -> String { almide_repr_str(self) } }\n");
    // List: `[a, b, c]`, empty `[]`.
    s.push_str("impl<T: AlmideRepr> AlmideRepr for std::vec::Vec<T> { fn almide_repr(&self) -> String { let mut o = String::from(\"[\"); for (i, e) in self.iter().enumerate() { if i > 0 { o.push_str(\", \"); } o.push_str(&e.almide_repr()); } o.push(']'); o } }\n");
    s.push_str("impl<T: AlmideRepr> AlmideRepr for AlmideList<T> { fn almide_repr(&self) -> String { let mut o = String::from(\"[\"); for (i, e) in self.iter().enumerate() { if i > 0 { o.push_str(\", \"); } o.push_str(&e.almide_repr()); } o.push(']'); o } }\n");
    // Option: `some(v)` / `none`.
    s.push_str("impl<T: AlmideRepr> AlmideRepr for std::option::Option<T> { fn almide_repr(&self) -> String { match self { Some(v) => format!(\"some({})\", v.almide_repr()), None => \"none\".to_string() } } }\n");
    // Result: `ok(v)` / `err(e)`.
    s.push_str("impl<T: AlmideRepr, E: AlmideRepr> AlmideRepr for std::result::Result<T, E> { fn almide_repr(&self) -> String { match self { Ok(v) => format!(\"ok({})\", v.almide_repr()), Err(e) => format!(\"err({})\", e.almide_repr()) } } }\n");
    // AlmideRcCow / AlmideSharedMut transparently forward to the wrapped value.
    s.push_str("impl<T: AlmideRepr> AlmideRepr for AlmideRcCow<T> { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    s.push_str("impl<T: AlmideRepr + Clone> AlmideRepr for AlmideSharedMut<T> { fn almide_repr(&self) -> String { self.0.borrow().almide_repr() } }\n");
    // Reference forwarders so `almide_repr(&&x)` and slice elements compose.
    s.push_str("impl<T: AlmideRepr + ?Sized> AlmideRepr for &T { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    // A `mut` parameter is `&mut T` in the fn body, and interpolating it
    // (`"${xs}"`) reprs `&(xs)` — `&&mut T` (#3093: E0277 for every type).
    s.push_str("impl<T: AlmideRepr + ?Sized> AlmideRepr for &mut T { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    s.push_str("impl<T: AlmideRepr + ?Sized> AlmideRepr for std::boxed::Box<T> { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    // Tuples: `(a, b, …)` for arities 2..=12 (the parser caps tuple width well below this).
    let names = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L"];
    for arity in 2..=names.len() {
        let used = &names[..arity];
        let bounds = used.iter().map(|n| format!("{n}: AlmideRepr")).collect::<Vec<_>>().join(", ");
        let tys = used.join(", ");
        // Build the body: push each `self.i.almide_repr()` separated by ", ".
        let pushes = (0..arity).map(|i| {
            let sep = if i > 0 { "o.push_str(\", \"); " } else { "" };
            format!("{sep}o.push_str(&self.{i}.almide_repr());")
        }).collect::<Vec<_>>().join(" ");
        s.push_str(&format!(
            "impl<{bounds}> AlmideRepr for ({tys},) {{ fn almide_repr(&self) -> String {{ let mut o = String::from(\"(\"); {pushes} o.push(')'); o }} }}\n"
        ));
    }
    s
}

/// Resolve inter-module runtime dependencies into `needed` (auto-extracted from
/// source by build.rs — no manual whitelist). Fixpoint over RUNTIME_DEPS.
fn resolve_runtime_deps(needed: &mut std::collections::HashSet<&str>) {
    let mut added = true;
    while added {
        added = false;
        for (module, deps) in crate::generated::rust_runtime::RUNTIME_DEPS {
            if needed.contains(module) {
                for dep in *deps {
                    if needed.insert(dep) { added = true; }
                }
            }
        }
    }
}

/// Process one runtime module's (already-test-block-stripped) source lines,
/// appending top-level `use` lines into `use_set`/`use_lines` (deduped) and
/// everything else into `body_lines`. Extracted from `rust_runtime_modules`
/// (cog>30 decomposition, second round): a write-only accumulator over
/// `use_set`/`use_lines`/`body_lines`, never read back to change its own
/// branching within this call.
///
/// No runtime item is ever skipped in favour of a walker-emitted one: every
/// runtime type carries a reserved `Almide*` spelling the walker never
/// emits a decl for (walker/runtime_owned.rs, #1821). The former name-keyed
/// `#[derive] pub struct` skip — which deduped the bundled `FileStat` /
/// `ProcessStatus` twins — silently substituted a USER struct of that name
/// for the runtime's, breaking the runtime's own constructors (E0560).
fn append_runtime_module_lines(
    module: &str,
    source: &str,
    use_set: &mut std::collections::HashSet<String>,
    use_lines: &mut Vec<String>,
    body_lines: &mut Vec<String>,
) {
    // The embedded text is OUR source, checked module by module by the build script
    // (buildscript/runtime_registry.rs), so an unterminated test block here is a compiler
    // bug and not a user error. Stop loudly naming the file and the opening line: the one
    // thing we must never do is silently emit a module with its tail deleted (#2511).
    let stripped = strip_test_blocks(source, &format!("runtime/rs/src/{module}.rs"))
        .unwrap_or_else(|e| panic!("almide-codegen: {e}"));
    let lines: Vec<&str> = stripped.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        if let Some(next) = try_consume_use_line(&lines, i, use_set, use_lines) {
            i = next;
            continue;
        }
        body_lines.push(lines[i].to_string());
        i += 1;
    }
    body_lines.push(String::new());
}

/// Try to consume a top-level `use a::b::X;` line at `lines[i]` (not
/// indented). On match, records it in `use_set`/`use_lines` (deduped) and
/// returns the next line index. Extracted from `append_runtime_module_lines`.
fn try_consume_use_line(
    lines: &[&str],
    i: usize,
    use_set: &mut std::collections::HashSet<String>,
    use_lines: &mut Vec<String>,
) -> Option<usize> {
    let line = lines[i];
    let trimmed = line.trim();
    if !line.starts_with(' ') && !line.starts_with('\t')
        && trimmed.starts_with("use ") && trimmed.ends_with(';')
    {
        if use_set.insert(trimmed.to_string()) {
            use_lines.push(trimmed.to_string());
        }
        Some(i + 1)
    } else {
        None
    }
}

/// Remove single-item `use a::b::X;` lines when a group `use
/// a::b::{..., X, ...};` already covers them. Extracted from
/// `rust_runtime_modules`.
fn dedup_use_lines(use_lines: Vec<String>, use_set: &std::collections::HashSet<String>) -> Vec<String> {
    use_lines.into_iter().filter(|line| {
        // Parse: use path::Item;
        if let Some(rest) = line.strip_prefix("use ").and_then(|s| s.strip_suffix(';')) {
            if !rest.contains('{') {
                if let Some(pos) = rest.rfind("::") {
                    let prefix = &rest[..pos];
                    let item = &rest[pos + 2..];
                    // Check if any group import covers this item
                    let dominated = use_set.iter().any(|other| {
                        if let Some(orest) = other.strip_prefix("use ").and_then(|s| s.strip_suffix(';')) {
                            if let Some(opos) = orest.find("::{") {
                                let oprefix = &orest[..opos];
                                if oprefix == prefix {
                                    let items_str = &orest[opos + 3..orest.len() - 1]; // strip ::{ and }
                                    return items_str.split(',').any(|i| i.trim() == item);
                                }
                            }
                        }
                        false
                    });
                    if dominated { return false; }
                }
            }
        }
        true
    }).collect()
}

/// The `needed` runtime modules as crate-root source (#4345): their bodies
/// inside the private [`runtime_namespace::RUNTIME_MODULE`] (which sees the
/// crate root through `use super::*`), then one re-export per item whose name
/// lies in the runtime's namespace. A helper spelled anything else (`mk`,
/// `sha256`, a shared core's `request`) never reaches the root, so it cannot
/// collide with a user item. The hoisted `use` lines stand at both levels, so
/// each scope keeps the traits they bring.
fn rust_runtime_modules(needed: &std::collections::HashSet<&str>) -> String {
    let mut use_set = std::collections::HashSet::new();
    let mut use_lines = Vec::new();
    let mut body_lines = Vec::new();
    for (name, source) in crate::generated::rust_runtime::RUST_RUNTIME_MODULES {
        if needed.contains(name) {
            append_runtime_module_lines(name, source, &mut use_set, &mut use_lines, &mut body_lines);
        }
    }
    let use_lines = dedup_use_lines(use_lines, &use_set);
    let mut bodies = String::new();
    for line in &body_lines { bodies.push_str(line); bodies.push('\n'); }
    let mut out = String::new();
    for u in &use_lines { out.push_str(u); out.push('\n'); }
    out.push_str(&format!("mod {} {{\nuse super::*;\n", runtime_namespace::RUNTIME_MODULE));
    for u in &use_lines { out.push_str(u); out.push('\n'); }
    out.push_str(&bodies);
    out.push_str("}\n");
    out.push_str(&runtime_namespace::runtime_reexports(&bodies));
    out
}

mod runtime_crates;
pub use runtime_crates::{runtime_crate_deps, RUNTIME_MODULE_CRATES};
mod runtime_namespace;
pub use runtime_namespace::RUNTIME_MODULE;
pub mod rust_idents;
pub mod fs_scope;
pub mod runtime_reach;
pub mod test_harness;

/// Emit the full `almide_rt` runtime crate source: the prelude (pub items +
/// exported macros) plus every std-only runtime module. Built once into an
/// `.rlib` and linked by slim user mains (see `CodegenOptions::external_runtime`).
///
/// Deterministic — depends only on the embedded runtime sources and the compiler
/// version, so callers can cache the resulting rlib keyed by a hash of this output.
pub fn emit_runtime_crate() -> String {
    let mut out = String::new();
    out.push_str("#![allow(unused_parens, unused_variables, dead_code, unused_imports, unused_mut, unused_must_use, non_snake_case, uncommon_codepoints, confusable_idents, mixed_script_confusables)]\n\n");
    out.push_str(&rust_runtime_prelude(true));
    // Every std-only runtime module (exclude external-dep modules).
    let mut needed: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (name, _) in crate::generated::rust_runtime::RUST_RUNTIME_MODULES {
        if !RUNTIME_MODULE_CRATES.iter().any(|(m, _)| m == name) {
            needed.insert(*name);
        }
    }
    out.push_str(&rust_runtime_modules(&needed));
    // matrix.rs calls `almide_kernel::…`; embed the kernel as a crate-local module so
    // the single-crate runtime rlib resolves it (no extern). Always present here — the
    // shared rlib includes every std module, matrix among them.
    if needed.contains("matrix") {
        out.push('\n');
        out.push_str(crate::generated::rust_runtime::ALMIDE_KERNEL_INLINE);
        out.push('\n');
    }
    out
}

/// Emit source code for text targets (Rust, TypeScript, JavaScript).
fn emit_source(program: &mut IrProgram, target: Target, config: &target::TargetConfig, options: &CodegenOptions) -> String {
    // Template-driven rendering (walker reads annotations, never checks types)
    let ann = std::mem::take(&mut program.codegen_annotations);
    let mut ctx = walker::RenderContext::new(&config.templates, &program.var_table)
        .with_target(target)
        .with_annotations(ann);
    ctx.repr_c = options.repr_c;
    ctx.trace = options.trace;
    let user_code = walker::render_program(&ctx, program);
    // #4787: the key bytes of the program's Set element / Map key types.
    let user_code = walker::key_encode::place(user_code, program, &ctx);

    // Prepend runtime preamble
    let mut output = String::new();
    match target {
        Target::Rust => {
            output.push_str("#![allow(unused_parens, unused_variables, dead_code, unused_imports, unused_mut, unused_must_use, uncommon_codepoints, confusable_idents, mixed_script_confusables)]\n\n");
            output.push_str(&rust_runtime_prelude(false));
            // Include runtime modules referenced in the IR. The IrProgram tracks
            // which stdlib modules are used across all functions and transitive
            // dependencies — no text search.
            let mut needed: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for m in &program.used_stdlib_modules {
                needed.insert(m.as_str());
            }
            // The call-driven set misses an operator's runtime call (float `**`
            // → `almide_rt_math_fpow`) and a runtime-owned TYPE reference
            // (#1829): union in the modules the user code's IDENTIFIERS name,
            // never its literals (#3486) — `rust_idents::referenced_runtime_modules`.
            needed.extend(rust_idents::referenced_runtime_modules(&user_code));
            // A call a `[permissions] fs` guard wraps (a unix socket path, a
            // region's directory) needs the scope's items, which live in the
            // fs runtime: without it a scoped build does not compile.
            if crate::fs_scope::FsScope::applies_to(&user_code) {
                needed.insert("fs");
            }
            resolve_runtime_deps(&mut needed);
            output.push_str(&rust_runtime_modules(&needed));
            // matrix.rs calls `almide_kernel::…`; when matrix is included, drop the
            // embedded kernel in beside it — above the boundary, so it stays in the
            // runtime preamble (the rlib split and the inline build both keep it).
            if needed.contains("matrix") {
                output.push('\n');
                output.push_str(crate::generated::rust_runtime::ALMIDE_KERNEL_INLINE);
                output.push('\n');
            }
            // Boundary marker: everything above is the inlined runtime preamble,
            // everything below is user code. The rlib fast path (see CLI) splits
            // here to swap the preamble for `extern crate almide_rt`.
            output.push_str(RT_BOUNDARY_MARKER);
            output.push('\n');
        }
        _ => {}
    }
    output.push_str(&user_code);
    output
}

/// The first statements of a native `main` (#1950): SIGPIPE back to its
/// default disposition, so a closed reader ends the program quietly. The
/// certified native render (#4006) opens its `main` with the same text the
/// standard codegen does, rather than a copy of it.
pub fn main_sigpipe_prelude_text() -> &'static str {
    walker::MAIN_SIGPIPE_PRELUDE
}

/// The allocator policy every native `main` sets after SIGPIPE (#4620); the
/// certified native render opens its `main` with the same text.
pub fn main_alloc_prelude_text() -> &'static str {
    walker::MAIN_ALLOC_PRELUDE
}

/// The fan timeline runtime (prelude_fan.rs) as an inline program's text, for
/// the certified native render's threaded fan groups (#4006 family H): the
/// same runtime the standard codegen emits, verbatim.
pub fn fan_timeline_prelude_text() -> String {
    prelude_fan::fan_timeline_prelude("")
}

/// The constant-divisor remainder runtime (`almide_rem_const`), for the
/// certified native render (#4006): the same text the standard codegen
/// emits, verbatim, so both routes spell `x % <literal>` alike.
pub fn rem_const_prelude_text() -> String {
    prelude_rem::rem_const_prelude("")
}

/// Whether `x % d` takes the [`rem_const_prelude_text`] form — one rule for
/// both routes.
pub fn rem_const_divisor(d: i64) -> bool {
    prelude_rem::rem_const_applies(d)
}
