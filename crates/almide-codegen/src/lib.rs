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
mod pass_own_place_operands;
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

pub fn codegen_with(program: &mut IrProgram, target: Target, options: &CodegenOptions) -> CodegenOutput {
    let config = target::configure(target);
    let prof = almide_base::env::flag("ALMIDE_PROFILE");
    let pt = almide_base::profile::ProfileTimer::start(prof);

    program.codegen_annotations.meter_in_codegen = options.meter_in_codegen;
    verify_names::repair_bare_type_names(program);
    verify_names::assert_names_resolvable(program);

    let owned = std::mem::take(program);
    let transformed = config.pipeline.run(owned, target);
    *program = transformed;
    if let Some(pt) = &pt { eprintln!("[prof:codegen] pipeline={:.3}s", pt.elapsed_secs()); }

    pass_concretize_types::assert_types_concretized(program);

    if target == Target::Rust {
        verify_temp_names::assert_no_captured_temps(program);
    }

    if target == Target::Rust {
        let mode = almide_base::env::var("ALMIDE_CERTIFY_OWNERSHIP")
            .unwrap_or_else(|| if cfg!(debug_assertions) { "fail".to_string() } else { "off".to_string() });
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

    match target {
        Target::Wgsl => CodegenOutput::Source(emit_wgsl::emit(program)),
        _ => CodegenOutput::Source(emit_source(program, target, &config, options)),
    }
}

fn rust_runtime_prelude(for_crate: bool) -> String {
    let vis = if for_crate { "pub " } else { "" };
    let macro_attr = if for_crate { "#[macro_export]\n" } else { "" };
    let mut s = String::new();
    s.push_str(&prelude_string::string_prelude(vis));
    s.push_str(&format!("{macro_attr}#[allow(unused_macros)]\nmacro_rules! almide_list {{\n    () => {{ $crate::AlmideList::new() }};\n    ($x:expr; $n:expr) => {{ (&&$crate::AlmideListElem::new($x)).almide_list_fill($n) }};\n    ($($x:expr),+ $(,)?) => {{ $crate::AlmideList::from([$($x),+]) }};\n}}\n"));
    s.push_str("impl<T: Clone> AlmideConcat<AlmideList<T>> for AlmideList<T> { type Output = AlmideList<T>; #[inline(always)] fn concat(self, rhs: AlmideList<T>) -> AlmideList<T> { let mut r = self; r.extend(rhs); r } }\n");
    s.push_str("impl<T: Clone> AlmideConcat<Vec<T>> for Vec<T> { type Output = Vec<T>; #[inline(always)] fn concat(self, rhs: Vec<T>) -> Vec<T> { let mut r = self; r.extend(rhs); r } }\n");
    s.push_str(&format!("{vis}static ALMIDE_STDOUT_BUF: std::sync::Mutex<Option<std::io::BufWriter<std::io::Stdout>>> = std::sync::Mutex::new(None);\n"));
    s.push_str("thread_local! { static ALMIDE_STDOUT_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }\n");
    s.push_str("struct AlmideStdoutHeld;\nimpl Drop for AlmideStdoutHeld { fn drop(&mut self) { let _ = ALMIDE_STDOUT_HELD.try_with(|h| h.set(false)); } }\n");
    s.push_str(&format!("{vis}fn almide_stdout_with<R>(f: impl FnOnce(&mut std::io::BufWriter<std::io::Stdout>) -> R) -> R {{ if ALMIDE_STDOUT_HELD.with(|h| h.replace(true)) {{ panic!(\"stdout written while this thread is writing it\") }} let _held = AlmideStdoutHeld; let mut g = ALMIDE_STDOUT_BUF.lock().unwrap_or_else(std::sync::PoisonError::into_inner); f(g.get_or_insert_with(|| std::io::BufWriter::with_capacity(65536, std::io::stdout()))) }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_is_terminal() -> bool {{ static TTY: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *TTY.get_or_init(|| std::io::IsTerminal::is_terminal(&std::io::stdout())) }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_flush() {{ if ALMIDE_STDOUT_HELD.with(|h| h.get()) {{ return; }} if let Some(w) = ALMIDE_STDOUT_BUF.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut() {{ let _ = std::io::Write::flush(w); }} }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_try_flush() -> bool {{ let mut g = match ALMIDE_STDOUT_BUF.try_lock() {{ Ok(g) => g, Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(), Err(std::sync::TryLockError::WouldBlock) => return false }}; if let Some(w) = g.as_mut() {{ let _ = std::io::Write::flush(w); }} true }}\n"));
    s.push_str(&HOST_LIFECYCLE_PRELUDE.replace("pub(crate) ", vis));
    s.push_str(&format!("{vis}fn almide_stdout_finish() {{ almide_at_exit_run(); almide_stdout_flush(); drop(ALMIDE_STDOUT_BUF.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()); drop(std::panic::take_hook()); }}\n"));
    s.push_str(&format!("{vis}fn almide_abort(msg: impl std::fmt::Display) -> ! {{ almide_contained_unwind(|| msg.to_string()); almide_abort_exit(msg) }}\n"));
    s.push_str(&format!("{vis}fn almide_abort_oom() -> ! {{ almide_abort_exit(\"out of memory\") }}\n"));
    s.push_str(&format!("{vis}fn almide_abort_exit(msg: impl std::fmt::Display) -> ! {{ almide_fan_trap_wait(); static ALMIDE_ABORTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false); if ALMIDE_ABORTING.swap(true, std::sync::atomic::Ordering::SeqCst) {{ loop {{ std::thread::park(); }} }} {{ let _ = std::io::Write::write_fmt(&mut std::io::stderr().lock(), format_args!(\"Error: {{}}\\n\", msg)); }} almide_stdout_flush(); std::process::exit(1) }}\n"));
    s.push_str(&format!("{vis}fn almide_panic_abort(msg: std::fmt::Arguments<'_>) -> ! {{ almide_contained_unwind(|| format!(\"PANIC: {{}}\", msg)); almide_fan_trap_wait(); static ALMIDE_PANICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false); if ALMIDE_PANICKING.swap(true, std::sync::atomic::Ordering::SeqCst) {{ loop {{ std::thread::park(); }} }} almide_stdout_flush(); {{ let _ = std::io::Write::write_fmt(&mut std::io::stderr().lock(), format_args!(\"PANIC: {{}}\", msg)); }} std::process::exit(1) }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_panic {{ ($($arg:tt)*) => {{ if cfg!(test) && std::env::var_os(\"ALMIDE_TEST_ABORT_PROBE\").is_none() {{ panic!($($arg)*) }} else {{ $crate::almide_panic_abort(format_args!($($arg)*)) }} }}; }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_write_fmt(args: std::fmt::Arguments<'_>, newline: bool) {{ if almide_fan_active() {{ return almide_fan_write_fmt(false, args, newline); }} almide_stdout_with(|w| {{ let _ = std::io::Write::write_fmt(w, args); if newline {{ let _ = std::io::Write::write_all(w, b\"\\n\"); }} if newline || almide_stdout_is_terminal() {{ let _ = std::io::Write::flush(w); }} }}); }}\n"));
    s.push_str(&format!("{vis}fn almide_stdout_write_bytes(bytes: &[u8]) {{ if almide_fan_active() {{ return almide_out_write(false, bytes); }} almide_stdout_with(|w| {{ let _ = std::io::Write::write_all(w, bytes); if bytes.contains(&b'\\n') || almide_stdout_is_terminal() {{ let _ = std::io::Write::flush(w); }} }}); }}\n"));
    s.push_str(&format!("{vis}fn almide_stderr_write_bytes(bytes: &[u8]) {{ almide_stdout_flush(); almide_out_write(true, bytes); }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_println {{ ($($arg:tt)*) => {{ $crate::almide_stdout_write_fmt(format_args!($($arg)*), true) }}; }}\n"));
    s.push_str(&format!("{vis}fn almide_stderr_write_fmt(args: std::fmt::Arguments<'_>, newline: bool) {{ if almide_fan_active() {{ return almide_fan_write_fmt(true, args, newline); }} let mut e = std::io::stderr().lock(); let _ = std::io::Write::write_fmt(&mut e, args); if newline {{ let _ = std::io::Write::write_all(&mut e, b\"\\n\"); }} }}\n"));
    s.push_str(&format!("{vis}fn almide_fan_write_fmt(err: bool, args: std::fmt::Arguments<'_>, newline: bool) {{ let mut v: Vec<u8> = Vec::new(); let _ = std::io::Write::write_fmt(&mut v, args); if newline {{ v.push(b'\\n'); }} almide_out_write(err, &v) }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_eprintln {{ ($($arg:tt)*) => {{ $crate::almide_stderr_write_fmt(format_args!($($arg)*), true) }}; }}\n"));
    s.push_str(&prelude_fan::fan_timeline_prelude(vis));
    s.push_str(&prelude_stack::stack_guard_prelude(vis));
    s.push_str(&format!("{macro_attr}macro_rules! almide_eq {{ ($a:expr, $b:expr) => {{ ($a) == ($b) }}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_ne {{ ($a:expr, $b:expr) => {{ ($a) != ($b) }}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_div {{ ($a:expr, $b:expr) => {{{{ let (__a, __b) = ($a, $b); match __a.checked_div(__b) {{ Some(__v) => __v, None => {{ $crate::almide_abort(if __b == 0 {{ \"division by zero\" }} else {{ \"integer overflow\" }}); }} }} }}}}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_mod {{ ($a:expr, $b:expr) => {{{{ let (__a, __b) = ($a, $b); match __a.checked_rem(__b) {{ Some(__v) => __v, None => {{ $crate::almide_abort(if __b == 0 {{ \"division by zero\" }} else {{ \"integer overflow\" }}); }} }} }}}}; }}\n"));
    s.push_str(&prelude_rem::rem_const_prelude(vis));
    s.push_str(&format!("{macro_attr}macro_rules! almide_pow {{ ($a:expr, $b:expr) => {{{{ let mut __b = $a; let __e0 = ($b) as i64; if __e0 < 0 {{ $crate::almide_abort(\"negative exponent\"); }} let mut __e = __e0 as u64; let mut __r = __b.pow(0); while __e > 0 {{ if __e & 1 == 1 {{ __r = __r.wrapping_mul(__b); }} __e >>= 1; if __e > 0 {{ __b = __b.wrapping_mul(__b); }} }} __r }}}}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_index_ref {{ ($xs:expr, $i:expr) => {{{{ let (__xs, __i) = (&$xs, $i as i64); if __i < 0 || (__i as u64) >= __xs.len() as u64 {{ $crate::almide_abort(\"index out of bounds\"); }} &__xs[__i as usize] }}}}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_index {{ ($xs:expr, $i:expr) => {{{{ let (__xs, __i) = (&$xs, $i as i64); if __i < 0 || (__i as u64) >= __xs.len() as u64 {{ $crate::almide_abort(\"index out of bounds\"); }} __xs[__i as usize].clone() }}}}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_list_get_ref {{ ($xs:expr, $i:expr) => {{ ($xs).get(($i) as usize) }}; }}\n"));
    s.push_str(&format!("{macro_attr}macro_rules! almide_index_set {{ ($xs:expr, $i:expr, $v:expr) => {{{{ let __i = $i as i64; if __i < 0 || (__i as u64) >= $xs.len() as u64 {{ $crate::almide_abort(\"index out of bounds\"); }} $xs[__i as usize] = $v; }}}}; }}\n"));
    s.push_str(&format!("pub struct AlmideRcCow<T>({vis}std::rc::Rc<T>);\n"));
    s.push_str("impl<T: std::fmt::Debug> std::fmt::Debug for AlmideRcCow<T> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.fmt(f) } }\n");
    s.push_str("impl<T: Clone> Clone for AlmideRcCow<T> { fn clone(&self) -> Self { AlmideRcCow(std::rc::Rc::clone(&self.0)) } }\n");
    s.push_str("impl<T: Default> Default for AlmideRcCow<T> { fn default() -> Self { AlmideRcCow(std::rc::Rc::new(T::default())) } }\n");
    s.push_str("impl<T: PartialEq> PartialEq for AlmideRcCow<T> { fn eq(&self, other: &Self) -> bool { *self.0 == *other.0 } }\n");
    s.push_str("impl<T: PartialEq> PartialEq<T> for AlmideRcCow<T> { fn eq(&self, other: &T) -> bool { *self.0 == *other } }\n");
    s.push_str("impl PartialEq<&str> for AlmideRcCow<String> { fn eq(&self, other: &&str) -> bool { self.0.as_str() == *other } }\n");
    s.push_str("impl<T: Eq> Eq for AlmideRcCow<T> {}\n");
    s.push_str("impl<T: PartialOrd> PartialOrd for AlmideRcCow<T> { fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { (*self.0).partial_cmp(&*other.0) } }\n");
    s.push_str("impl<T: Ord> Ord for AlmideRcCow<T> { fn cmp(&self, other: &Self) -> std::cmp::Ordering { (*self.0).cmp(&*other.0) } }\n");
    s.push_str("impl<T> std::ops::Deref for AlmideRcCow<T> { type Target = T; fn deref(&self) -> &T { &self.0 } }\n");
    s.push_str("impl<T: Clone> std::ops::DerefMut for AlmideRcCow<T> { #[inline(always)] fn deref_mut(&mut self) -> &mut T { if std::rc::Rc::get_mut(&mut self.0).is_none() { return std::rc::Rc::make_mut(&mut self.0); } std::rc::Rc::get_mut(&mut self.0).unwrap() } }\n");
    s.push_str(&format!("impl<T> AlmideRcCow<T> {{ {vis}fn new(v: T) -> Self {{ AlmideRcCow(std::rc::Rc::new(v)) }} {vis}fn make_mut(&mut self) -> &mut T where T: Clone {{ std::rc::Rc::make_mut(&mut self.0) }} {vis}fn into_inner(self) -> T where T: Clone {{ std::rc::Rc::try_unwrap(self.0).unwrap_or_else(|rc| (*rc).clone()) }} }}\n"));
    s.push_str("impl<T> From<T> for AlmideRcCow<T> { fn from(v: T) -> Self { AlmideRcCow::new(v) } }\n");
    s.push_str(&format!("impl<T> AlmideRcCow<T> {{ #[inline(always)] {vis}fn from_rc(r: std::rc::Rc<T>) -> Self {{ AlmideRcCow(r) }} #[inline(always)] {vis}fn into_rc(self) -> std::rc::Rc<T> {{ self.0 }} }}\n"));
    s.push_str(&format!("thread_local! {{ static ALMIDE_EMPTY_BYTES_RC: std::rc::Rc<AlmideList<u8>> = std::rc::Rc::new(AlmideList::new()); }}\n#[inline(always)] {vis}fn almide_empty_bytes_rc() -> std::rc::Rc<AlmideList<u8>> {{ ALMIDE_EMPTY_BYTES_RC.with(|e| e.clone()) }}\n"));
    s.push_str("impl From<AlmideRcCow<AlmideList<u8>>> for AlmideList<u8> { fn from(v: AlmideRcCow<AlmideList<u8>>) -> Self { v.into_inner() } }\n");
    s.push_str("impl<T: std::fmt::Display> std::fmt::Display for AlmideRcCow<T> { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { self.0.fmt(f) } }\n");
    s.push_str("impl<T: std::hash::Hash> std::hash::Hash for AlmideRcCow<T> { fn hash<H: std::hash::Hasher>(&self, state: &mut H) { self.0.hash(state) } }\n");
    s.push_str("impl<T: Clone, Rhs> AlmideConcat<Rhs> for AlmideRcCow<T> where T: AlmideConcat<Rhs> { type Output = AlmideRcCow<<T as AlmideConcat<Rhs>>::Output>; #[inline(always)] fn concat(self, rhs: Rhs) -> Self::Output { AlmideRcCow::new((*self).clone().concat(rhs)) } }\n");
    s.push_str(&format!("{vis}struct AlmideSharedMut<T>({vis}std::rc::Rc<std::cell::RefCell<T>>);\n"));
    s.push_str("impl<T> Clone for AlmideSharedMut<T> { fn clone(&self) -> Self { AlmideSharedMut(std::rc::Rc::clone(&self.0)) } }\n");
    s.push_str("impl<T: std::fmt::Debug> std::fmt::Debug for AlmideSharedMut<T> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.borrow().fmt(f) } }\n");
    s.push_str("impl<T: PartialEq> PartialEq for AlmideSharedMut<T> { fn eq(&self, other: &Self) -> bool { *self.0.borrow() == *other.0.borrow() } }\n");
    s.push_str(&format!("impl<T> AlmideSharedMut<T> {{ {vis}fn new(v: T) -> Self {{ AlmideSharedMut(std::rc::Rc::new(std::cell::RefCell::new(v))) }} {vis}fn get(&self) -> T where T: Clone {{ self.0.borrow().clone() }} {vis}fn set(&self, v: T) {{ *self.0.borrow_mut() = v; }} {vis}fn borrow(&self) -> std::cell::Ref<'_, T> {{ self.0.borrow() }} {vis}fn borrow_mut(&self) -> std::cell::RefMut<'_, T> {{ self.0.borrow_mut() }} }}\n"));
    s.push_str(&format!("impl<T> AlmideSharedMut<T> {{ #[inline(always)] {vis}fn borrow_proven(&self, var: &'static str) -> std::cell::Ref<'_, T> {{ match self.0.try_borrow() {{ Ok(r) => r, Err(_) => almide_shared_cell_misproof(var) }} }} }}\n"));
    s.push_str(&format!("#[cold] #[inline(never)] {vis}fn almide_shared_cell_misproof(var: &str) -> ! {{ panic!(\"almide: shared cell `{{var}}` is mutably borrowed at a read pass_shared_cell_borrow proved safe (#1143); the pass's statement-proof was wrong — report it\") }}\n"));
    s.push_str(&format!("{vis}struct AlmideWriteBack<'a, T, F: FnMut() -> T>({vis}&'a mut T, {vis}F);\n"));
    s.push_str("impl<'a, T, F: FnMut() -> T> Drop for AlmideWriteBack<'a, T, F> { fn drop(&mut self) { *self.0 = (self.1)(); } }\n");
    s.push_str(&almide_repr_prelude(vis));
    s.push_str(&prelude_box::box_prelude(vis));
    s.push_str(&prelude_region::region_arena_prelude(vis, prelude_region::region_trap_armed()));
    s
}

fn almide_repr_prelude(vis: &str) -> String {
    let mut s = String::new();
    s.push_str(&format!("{vis}trait AlmideRepr {{ fn almide_repr(&self) -> String; }}\n"));
    s.push_str(&format!("{vis}fn almide_repr<T: AlmideRepr + ?Sized>(x: &T) -> String {{ x.almide_repr() }}\n"));
    s.push_str(&format!("{vis}fn almide_repr_str(sv: &str) -> String {{ format!(\"\\\"{{}}\\\"\", sv.replace('\\\\', \"\\\\\\\\\").replace('\\\"', \"\\\\\\\"\").replace('\\n', \"\\\\n\").replace('\\r', \"\\\\r\").replace('\\t', \"\\\\t\")) }}\n"));
    for t in ["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "bool"] {
        s.push_str(&format!("impl AlmideRepr for {t} {{ fn almide_repr(&self) -> String {{ format!(\"{{}}\", self) }} }}\n"));
    }
    s.push_str("impl AlmideRepr for () { fn almide_repr(&self) -> String { \"()\".to_string() } }\n");
    s.push_str("impl AlmideRepr for std::string::String { fn almide_repr(&self) -> String { almide_repr_str(self) } }\n");
    s.push_str("impl AlmideRepr for str { fn almide_repr(&self) -> String { almide_repr_str(self) } }\n");
    s.push_str("impl<T: AlmideRepr> AlmideRepr for std::vec::Vec<T> { fn almide_repr(&self) -> String { let mut o = String::from(\"[\"); for (i, e) in self.iter().enumerate() { if i > 0 { o.push_str(\", \"); } o.push_str(&e.almide_repr()); } o.push(']'); o } }\n");
    s.push_str("impl<T: AlmideRepr> AlmideRepr for AlmideList<T> { fn almide_repr(&self) -> String { let mut o = String::from(\"[\"); for (i, e) in self.iter().enumerate() { if i > 0 { o.push_str(\", \"); } o.push_str(&e.almide_repr()); } o.push(']'); o } }\n");
    s.push_str("impl<T: AlmideRepr> AlmideRepr for std::option::Option<T> { fn almide_repr(&self) -> String { match self { Some(v) => format!(\"some({})\", v.almide_repr()), None => \"none\".to_string() } } }\n");
    s.push_str("impl<T: AlmideRepr, E: AlmideRepr> AlmideRepr for std::result::Result<T, E> { fn almide_repr(&self) -> String { match self { Ok(v) => format!(\"ok({})\", v.almide_repr()), Err(e) => format!(\"err({})\", e.almide_repr()) } } }\n");
    s.push_str("impl<T: AlmideRepr> AlmideRepr for AlmideRcCow<T> { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    s.push_str("impl<T: AlmideRepr + Clone> AlmideRepr for AlmideSharedMut<T> { fn almide_repr(&self) -> String { self.0.borrow().almide_repr() } }\n");
    s.push_str("impl<T: AlmideRepr + ?Sized> AlmideRepr for &T { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    s.push_str("impl<T: AlmideRepr + ?Sized> AlmideRepr for &mut T { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    s.push_str("impl<T: AlmideRepr + ?Sized> AlmideRepr for std::boxed::Box<T> { fn almide_repr(&self) -> String { (**self).almide_repr() } }\n");
    let names = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L"];
    for arity in 2..=names.len() {
        let used = &names[..arity];
        let bounds = used.iter().map(|n| format!("{n}: AlmideRepr")).collect::<Vec<_>>().join(", ");
        let tys = used.join(", ");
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

fn append_runtime_module_lines(
    module: &str,
    source: &str,
    use_set: &mut std::collections::HashSet<String>,
    use_lines: &mut Vec<String>,
    body_lines: &mut Vec<String>,
) {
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

fn dedup_use_lines(use_lines: Vec<String>, use_set: &std::collections::HashSet<String>) -> Vec<String> {
    use_lines.into_iter().filter(|line| {
        if let Some(rest) = line.strip_prefix("use ").and_then(|s| s.strip_suffix(';')) {
            if !rest.contains('{') {
                if let Some(pos) = rest.rfind("::") {
                    let prefix = &rest[..pos];
                    let item = &rest[pos + 2..];
                    let dominated = use_set.iter().any(|other| {
                        if let Some(orest) = other.strip_prefix("use ").and_then(|s| s.strip_suffix(';')) {
                            if let Some(opos) = orest.find("::{") {
                                let oprefix = &orest[..opos];
                                if oprefix == prefix {
                                    let items_str = &orest[opos + 3..orest.len() - 1];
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
    let mut needed: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (name, _) in crate::generated::rust_runtime::RUST_RUNTIME_MODULES {
        if !RUNTIME_MODULE_CRATES.iter().any(|(m, _)| m == name) {
            needed.insert(*name);
        }
    }
    out.push_str(&rust_runtime_modules(&needed));
    if needed.contains("matrix") {
        out.push('\n');
        out.push_str(crate::generated::rust_runtime::ALMIDE_KERNEL_INLINE);
        out.push('\n');
    }
    out
}

fn emit_source(program: &mut IrProgram, target: Target, config: &target::TargetConfig, options: &CodegenOptions) -> String {
    let ann = std::mem::take(&mut program.codegen_annotations);
    let mut ctx = walker::RenderContext::new(&config.templates, &program.var_table)
        .with_target(target)
        .with_annotations(ann);
    ctx.repr_c = options.repr_c;
    ctx.trace = options.trace;
    let user_code = walker::render_program(&ctx, program);
    let user_code = walker::key_encode::place(user_code, program, &ctx);

    let mut output = String::new();
    match target {
        Target::Rust => {
            output.push_str("#![allow(unused_parens, unused_variables, dead_code, unused_imports, unused_mut, unused_must_use, uncommon_codepoints, confusable_idents, mixed_script_confusables)]\n\n");
            output.push_str(&rust_runtime_prelude(false));
            let mut needed: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for m in &program.used_stdlib_modules {
                needed.insert(m.as_str());
            }
            needed.extend(rust_idents::referenced_runtime_modules(&user_code));
            if crate::fs_scope::FsScope::applies_to(&user_code) {
                needed.insert("fs");
            }
            resolve_runtime_deps(&mut needed);
            output.push_str(&rust_runtime_modules(&needed));
            if needed.contains("matrix") {
                output.push('\n');
                output.push_str(crate::generated::rust_runtime::ALMIDE_KERNEL_INLINE);
                output.push('\n');
            }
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
