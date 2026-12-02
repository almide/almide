//! MIR → native Rust renderer — the NATIVE leg of the trust spine (#764).
//!
//! Renders the SAME Perceus-disciplined MIR the wasm leg consumes, mapping the
//! ownership ops onto Rust's own memory management instead of literal RC:
//!
//!   Dup        → `.clone()` / `.to_string()` (a new owned handle; the clone IS the +1)
//!   Drop       → erased — Rust's scope-end (or reassignment) drop realizes the free.
//!                `verify_ownership` certifies the balance on the SAME ops pre-render.
//!   CallFn     → a user fn call, or a CLOSED runtime-boundary shim (`print_str`,
//!                `int.to_string`, `__str_concat`, …) mapped to native Rust —
//!                mirroring v0's runtime/rs floor, never re-implemented inline
//!
//! Ownership modes across calls follow the MIR call-mode signature: a heap arg is
//! BORROWED (`&str` param), a heap result is FRESH OWNED (`String` return).
//!
//! HONEST WALL: anything outside the rung subset returns `Err(LowerError::
//! Unsupported)` — the CLI falls back to v0. A rendered program is never wrong;
//! an unrenderable one declines loudly. Same discipline as the wasm ladder.
//!
//! Rung-2 subset: i64 scalars; String values (literals, `int.to_string`,
//! `__str_concat`, `string.eq`, `string.len`); String params/returns on user fns;
//! full scalar-or-String control flow (if-as-value, loops).

use crate::lower::LowerError;
use crate::{CallArg, IntOp, MirFunction, MirProgram, Op, Repr, ValueId};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The native type a MIR value renders to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NTy {
    /// Uninhabited payload; functions returning it have a diverging ABI.
    Never,
    I64,
    /// A real f32 only at a typed collection runtime boundary.
    F32,
    /// A real `bool` only at a typed collection runtime boundary (a
    /// `Set[Bool]`'s element, #4795); MIR carries Bool as an i64 lane.
    Bool,
    /// An OWNED `String` local (fresh from a literal alloc, a heap-returning
    /// call, or a clone).
    Str,
    /// A BORROWED `&str` — a heap fn param (the MIR call mode borrows heap args).
    StrRef,
    /// An OWNED `Vec<i64>` local (rung 4 — a scalar-list literal / clone / call result).
    Vec,
    /// A BORROWED `&[i64]` — a scalar-list fn param (the same borrow call mode).
    VecRef,
    /// A real `f64` local (rung 5 — no i64-bits convention on native). MIR
    /// carries Float as i64 BITS; the boundary into a float op converts via
    /// `f64::from_bits` (bit-exact), and every float-op result stays `f64`.
    F64,
    /// An OWNED `Result<i64, String>` local — the T1-3 native Result carrier
    /// (produced by the `native_result_rewrite` prims / a Res-returning call).
    Res,
    /// An OWNED `Vec<AlmideString>` local — a `List[String]` slot block (#4006
    /// List[String] slab), built and read through `render_native_addr`.
    VecStr,
    /// A BORROWED `&[AlmideString]` — a `List[String]` fn param.
    VecStrRef,
    /// An OWNED generated record struct (`render_native_rec`, by table index).
    Rec(u16),
    /// A BORROWED `&AlmdRecN` — a heap-record fn param.
    RecRef(u16),
    /// An `Option<i64>` local — the native scalar-Option carrier (#4006
    /// family B; produced by the `native_option_rewrite` prims, an
    /// Opt-returning call, or an Option param). `Copy`: passed by value.
    Opt,
    /// An OWNED `Result<AlmideString, AlmideString>` — the String-Ok Result
    /// carrier (#4006 family C; `native_result_str_rewrite`).
    ResStr,
}

impl NTy {
    /// The generated type an owned or borrowed record-like value has.
    pub(crate) fn rec(self) -> Option<u16> {
        match self {
            NTy::Rec(i) | NTy::RecRef(i) => Some(i),
            _ => None,
        }
    }
    fn is_stringy(self) -> bool {
        matches!(self, NTy::Str | NTy::StrRef)
    }
    fn is_veccy(self) -> bool {
        matches!(self, NTy::Vec | NTy::VecRef)
    }
}

/// The DECLARED signature kind of a param/return, computed by the pipeline from the
/// Almide-level `Ty` (a `MirParam` carries only reprs — `Repr::Ptr` is String OR
/// List, and only the declaration disambiguates). Rung 4: scalar lists join strings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NativeSigKind {
    Never,
    I64,
    Str,
    ListI64,
    F64,
    /// `Result<i64, String>` — the T1-3 native Result carrier (returns only).
    Res,
    /// `List[String]` — `&[AlmideString]` in, `Vec<AlmideString>` out.
    ListStr,
    /// A heap record — `&AlmdRecN` in, `AlmdRecN` out (`render_native_rec`).
    Rec(u16),
    /// `Option<i64>` — an Option of a scalar (Int, Bool, Float as bits).
    Opt,
    /// `Result<AlmideString, AlmideString>` — a `Result[String, String]`.
    ResStr,
    /// A narrow integer (`Int8`..`UInt32`) crossing a call boundary as its
    /// real Rust type (`i32`, `u8`, …): the value is the lane's i64 inside
    /// the body, converted with `as` at the boundary (#4006). The MIR keeps
    /// every narrow value re-wrapped, so both conversions are exact.
    Narrow { bits: u8, signed: bool },
}

impl NativeSigKind {
    /// The kind on the i64 lane: a narrow integer travels as `i64` where an
    /// ABI is shared by dispatch (a closure table, a function value).
    pub(crate) fn lane(self) -> Self {
        match self {
            NativeSigKind::Narrow { .. } => NativeSigKind::I64,
            k => k,
        }
    }

    /// The Rust spelling of a narrow integer kind (`None` for any other kind).
    pub(crate) fn narrow_rust(self) -> Option<&'static str> {
        let NativeSigKind::Narrow { bits, signed } = self else { return None };
        Some(match (bits, signed) {
            (8, true) => "i8",
            (16, true) => "i16",
            (32, true) => "i32",
            (8, false) => "u8",
            (16, false) => "u16",
            _ => "u32",
        })
    }
}

/// fn name → (param kinds, return kind; None = Unit). Built by the pipeline where
/// the declared `Ty` is visible; the render trusts it (the precision wall already
/// rejected anything outside these kinds).
pub type NativeSigs =
    std::collections::BTreeMap<String, (Vec<NativeSigKind>, Option<NativeSigKind>)>;

pub(crate) fn wall(msg: impl Into<String>) -> LowerError {
    LowerError::Unsupported(msg.into())
}

pub(crate) fn var(v: ValueId) -> String {
    format!("v{}", v.0)
}

/// The rung-4 bounds-checked element accessors — byte-identical abort text to the
/// wasm `$elem_addr_chk` ("Error: index out of bounds" + exit 1) and to v0 native.
/// C-196: call-stack exhaustion is the defined abort `Error: stack overflow` +
/// exit 1, as the codegen leg's runtime prelude makes it. The guard module is
/// shared with that leg (`almide_base::native_stack_guard`); this render's
/// stdout is std's own line-buffered handle, so the handler has no buffer of
/// ours to write out first. Kept out of line, as v0's install sits in its
/// runtime rlib: its cost reads the process's memory map, which differs from
/// binary to binary, and the small-program perf check
/// (scripts/check-native-v1-perf-small.sh) leaves it out of a program's work
/// by toggling collection on this function.
///
/// It also names this render's worker rule for a host module's threads
/// (`http.serve`'s handlers, ADR-0020 §5.5; the prelude's
/// `ALMIDE_HOST_WORKER`): the main thread's stack size (#4617) and the
/// overflow handler, as the standard codegen's fan workers get.
const STACK_GUARD_GLUE_SHIM: &str = "#[inline(never)]\nfn almide_stack_guard_install() {\n    #[cfg(all(any(target_os = \"linux\", target_os = \"macos\"), not(miri)))]\n    almide_stack_guard::install();\n    let _ = ALMIDE_HOST_WORKER.set((almide_host_worker_builder, almide_host_worker_guard));\n}\nfn almide_host_worker_builder() -> std::thread::Builder {\n    let b = std::thread::Builder::new();\n    if std::env::var_os(\"RUST_MIN_STACK\").is_some() {\n        return b;\n    }\n    #[cfg(all(any(target_os = \"linux\", target_os = \"macos\"), not(miri)))]\n    {\n        let main = almide_stack_guard::main_stack_size();\n        if main > 0 {\n            return b.stack_size(main.min(1 << 30));\n        }\n    }\n    b\n}\nfn almide_host_worker_guard() {\n    #[cfg(all(any(target_os = \"linux\", target_os = \"macos\"), not(miri)))]\n    almide_stack_guard::register();\n}\n#[cfg(any(target_os = \"linux\", target_os = \"macos\"))]\nfn almide_stack_guard_stdout() {}";
/// The out-of-bounds exit every rendered element check takes: one cold,
/// out-of-line function, as the standard codegen's checks call
/// `almide_abort`. Written at each check, the message's formatting made every
/// indexing function large enough that a caller's inlining declined it (a
/// decode loop called per symbol paid a call frame per symbol).
pub(crate) const OOB_SHIM: &str = "#[cold]\n#[inline(never)]\nfn almide_oob() -> ! {\n    almide_abort(\"index out of bounds\")\n}";
const IDX_GET_SHIM: &str = "fn almide_idx_get(v: &[i64], i: i64) -> i64 {\n        if i < 0 || i as usize >= v.len() { almide_oob() }\n        v[i as usize]\n}";
const IDX_SET_SHIM: &str = "fn almide_idx_set(v: &mut [i64], i: i64, x: i64) {\n        if i < 0 || i as usize >= v.len() { almide_oob() }\n        v[i as usize] = x;\n}";

/// Borrow a stringy value as `&str` for a call argument.
pub(crate) fn as_str_arg(code: &str, t: NTy) -> String {
    // A string literal's binding passes the literal itself (#4006,
    // no-perf-loss): the same bytes, and a comparison of two literals folds.
    let literal = code
        .strip_prefix('v')
        .and_then(|n| n.parse::<u32>().ok())
        .and_then(|n| crate::render_native_move::static_str_operand(ValueId(n)));
    match t {
        NTy::Str if literal.is_some() => literal.unwrap_or_default(),
        NTy::Str => format!("&{code}"),
        NTy::StrRef => code.to_string(),
        NTy::Vec | NTy::VecRef => unreachable!("as_str_arg on vec"),
        NTy::Never | NTy::I64 | NTy::F32 | NTy::Bool | NTy::F64 => unreachable!("as_str_arg on scalar"),
        NTy::Res => unreachable!("as_str_arg on a Result carrier"),
        NTy::VecStr | NTy::VecStrRef => unreachable!("as_str_arg on a string list"),
        NTy::Rec(_) | NTy::RecRef(_) => unreachable!("as_str_arg on a record"),
        NTy::Opt => unreachable!("as_str_arg on an Option carrier"),
        NTy::ResStr => unreachable!("as_str_arg on a Result carrier"),
    }
}

/// Read a MIR scalar as a real `f64`: an I64 local holds the f64 BITS (the MIR
/// Float convention — every float literal is a `ConstInt` of the bits), an F64
/// local IS the value. Bit-exact either way.
pub(crate) fn as_f64_arg(code: &str, t: NTy) -> Result<String, LowerError> {
    match t {
        NTy::F64 => Ok(code.to_string()),
        NTy::I64 => Ok(format!("f64::from_bits({code} as u64)")),
        _ => Err(wall("native: float op on a heap value")),
    }
}

/// The CLOSED runtime-boundary map: self-hosted runtime fn name → (arg NTys
/// [stringy args listed as `Str`], result, native Rust shim). Adding a name here
/// is adding to the trusted floor — keep it tiny; everything else walls. Every
/// addition needs a differential-corpus row in the same PR
/// (tests/native_v1_differential_test.rs).
use crate::render_native_op_families::{
    render_native_meter_op, render_native_result_op,
    render_native_scalar_op, render_native_termination_op,
};
use crate::render_native_shims::{
    shim, shim_rust_name, CHARGE_SHIM, COUNTER_SHIM, CUT_RET_MARKER,
};

/// The Perceus balance is machine-checked on the SAME ops this render erases
/// Drops from — the certificate that scope-end drop realizes it. A violation is
/// a wall. `ALMIDE_DUMP_VERIFY` dumps every verify-stage op list, including
/// functions whose ownership passes but whose later rendering may refuse.
fn verify_ownership_or_wall(func: &MirFunction) -> Result<(), LowerError> {
    if almide_base::env::flag("ALMIDE_DUMP_VERIFY") {
        use std::io::Write as _;
        let mut err = std::io::stderr();
        let _ = writeln!(err, "== verify-stage fn {} ==", func.name);
        for (i, op) in func.ops.iter().enumerate() {
            let _ = writeln!(err, "  [{i}] {op:?}");
        }
    }
    let Err(violations) = crate::verify_ownership(func) else {
        return Ok(());
    };
    Err(wall(format!(
        "native: ownership verification failed for `{}`: {violations:?}",
        func.name
    )))
}

/// Rung-5 closures slab: the CallIndirect dispatch tables. One dispatcher per
/// ARITY (user args beyond the env block); the index space is the SAME
/// name-sorted lambda order `Op::FuncRef` renders (both derive from the
/// `user_fns` BTreeMap, so def and call site agree by construction). An
/// i64-returning lambda gets an arm, and so does a Unit one (its arm runs it
/// and yields 0, which the only call that reaches it — a CallIndirect with no
/// destination — discards); a heap-returning one is reachable only through a
/// CallIndirect with a heap result, which walls in `render_fn`, so its missing
/// arm can never be hit; the `_` arm is the §13 controlled halt.
fn push_closure_dispatch_tables(
    out: &mut String,
    user_fns: &BTreeMap<&str, &MirFunction>,
    fn_rets: &BTreeMap<String, Option<NTy>>,
    sigs: &NativeSigs,
) {
    let mut arities: BTreeMap<usize, Vec<(usize, &str)>> = BTreeMap::new();
    for arity in crate::render_native_closure::demanded_scalar_arities() {
        arities.entry(arity).or_default();
    }
    let lambda_names = user_fns
        .keys()
        .copied()
        .filter(|n| n.starts_with("__lambda_"));
    for (idx, name) in lambda_names.enumerate() {
        if !matches!(fn_rets.get(name), Some(Some(NTy::I64 | NTy::F64)) | Some(None)) {
            continue;
        }
        // A heap-param lambda dispatches through its signature's typed table.
        if sigs.get(name).is_some_and(|(ps, _)| ps.iter().skip(1).any(|k| !matches!(k, NativeSigKind::I64 | NativeSigKind::F64))) {
            continue;
        }
        let arity = user_fns[name].params.len().saturating_sub(1);
        arities.entry(arity).or_default().push((idx, name));
    }
    for (arity, fns) in arities {
        let env_ty = fns.first().map(|(_, name)| crate::render_native_closure::dispatch_env(sigs, name))
            .unwrap_or("&__AlmdClosure");
        let params: String = (0..arity).map(|i| format!(", a{i}: i64")).collect();
        out.push_str(&format!(
            "#[inline]\nfn __almd_ci_{arity}(idx: i64, env: {env_ty}{params}) -> i64 {{\n    match idx {{\n"
        ));
        for (idx, name) in fns {
            // This table serves the MIR scalar ABI: every argument/result
            // is an i64 lane. Decode/encode Float only at the declared
            // lambda boundary, preserving the bits for its scalar caller.
            let args: String = (0..arity).map(|i| {
                if sigs.get(name).and_then(|(ps, _)| ps.get(i + 1)) == Some(&NativeSigKind::F64) {
                    format!(", f64::from_bits(a{i} as u64)")
                } else { format!(", a{i}") }
            }).collect();
            if fn_rets.get(name) == Some(&None) {
                out.push_str(&format!("        {idx} => {{ {}(env{args}); 0 }}\n", mangle(name)));
            } else if fn_rets.get(name) == Some(&Some(NTy::F64)) {
                out.push_str(&format!("        {idx} => {}(env{args}).to_bits() as i64,\n", mangle(name)));
            } else {
                out.push_str(&format!("        {idx} => {}(env{args}),\n", mangle(name)));
            }
        }
        out.push_str(
            "        _ => { almide_abort(\"closure index out of range\") }\n    }\n}\n\n",
        );
    }
}

/// The runtime part of a rendered program: a module named [`RT_MOD`]
/// between the two marker lines, its body a valid crate root of its own
/// (the build splits it out, `src/cli/native_rt_crate.rs`).
pub const RT_MOD: &str = "almide_v1_rt";
pub const RT_MOD_BEGIN: &str = "// __ALMIDE_V1_RT_BEGIN__\n";
pub const RT_MOD_END: &str = "// __ALMIDE_V1_RT_END__\n";
const RT_MOD_ATTRS: &str = "#![allow(dead_code, unused_imports, unused_variables, unused_mut, unused_parens, non_snake_case, non_camel_case_types, uncommon_codepoints, confusable_idents, mixed_script_confusables)]";

/// Render a whole MIR program to a self-contained Rust source, or WALL.
pub fn try_render_native_program(
    prog: &MirProgram,
    sigs: &NativeSigs,
) -> Result<String, LowerError> {
    let user_fns: BTreeMap<&str, &MirFunction> = prog
        .functions
        .iter()
        .map(|f| (f.name.as_str(), f))
        .collect();
    if !user_fns.contains_key("main") && !crate::native_test_harness::active() {
        return Err(wall("native: no main in the MIR program"));
    }
    render_items(prog, sigs, true)
}

/// [`try_render_native_program`] without the `main` requirement: the shims,
/// every fn and the closure dispatch tables. The metered-region splice
/// (#3669) renders its region fns through here, with no `main` of its own.
pub fn render_native_items(prog: &MirProgram, sigs: &NativeSigs) -> Result<String, LowerError> {
    // The splice lives inside the host program, whose runtime it shares: no
    // runtime module of its own.
    render_items(prog, sigs, false)
}

/// Probe linked bodies after a refused program render. Only a renderer
/// refusal can propose a declared runtime route; retained bodies still pass
/// ownership verification in the final render, before certificates are made.
/// The caller restores the representation table and resets render state before
/// using the proposal. Each surviving call is checked again by native_hof.
pub(crate) fn refused_native_bodies(
    prog: &MirProgram,
    sigs: &NativeSigs,
    linked: &std::collections::BTreeSet<String>,
) -> Result<BTreeMap<String, LowerError>, LowerError> {
    let user_fns = prog.functions.iter().map(|f| (f.name.as_str(), f)).collect();
    crate::render_native_keyed::set_program(&user_fns, sigs);
    crate::native_capture_borrow::plan(prog);
    let mut refused = BTreeMap::new();
    for func in prog.functions.iter().filter(|f| linked.contains(&f.name)) {
        match render_fn(func, &user_fns, sigs, &mut Vec::new()) {
            Err(e) => { refused.insert(func.name.clone(), e.with_fn_context(&func.name)); }
            Ok(_) => verify_ownership_or_wall(func)?,
        }
    }
    Ok(refused)
}

fn render_items(prog: &MirProgram, sigs: &NativeSigs, runtime_module: bool) -> Result<String, LowerError> {
    let _dispatch = crate::render_native_closure::DispatchScope::enter();
    crate::render_native_rec::reset_capture_kinds();
    crate::native_capture_borrow::plan(prog);
    let user_fns: BTreeMap<&str, &MirFunction> = prog
        .functions
        .iter()
        .map(|f| (f.name.as_str(), f))
        .collect();
    let mut used_shims: Vec<&'static str> = vec![crate::native_floor::floor_header()];
    let mut bodies = String::new();
    fan_rendered_reset();
    crate::render_native_keyed::set_program(&user_fns, sigs);
    crate::render_native_bounds::reset();
    let mut fn_rets: BTreeMap<String, Option<NTy>> = BTreeMap::new();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for func in &prog.functions {
        verify_ownership_or_wall(func)?;
        let (rendered, ret_nty) = render_fn(func, &user_fns, sigs, &mut used_shims)
            .map_err(|e| e.with_fn_context(&func.name))?;
        let rendered = crate::render_native_narrow::narrow_locals(func, sigs, rendered);
        let rendered = narrow_abi_wrapper(func, sigs, rendered)?;
        let rendered = crate::render_native_keyed::specialize(func, rendered)?;
        fn_rets.insert(func.name.clone(), ret_nty);
        // Ahead of the finished text: the rewrites above read its signature first.
        bodies.push_str(crate::render_native_inline::attr(func, sigs));
        bodies.push_str(&rendered);
        bodies.push('\n');
        texts.insert(func.name.clone(), rendered);
    }
    bodies.push_str(&crate::native_hof::array_twins(&texts)?);
    // Libtest supplies the entry point, so a test-only fan program has no
    // rendered main to bring in the worker stack-guard dependencies.
    if fan_rendered() && !user_fns.contains_key("main") {
        used_shims.push(almide_base::native_stack_guard::NATIVE_STACK_GUARD);
        used_shims.push(STACK_GUARD_GLUE_SHIM);
    }
    used_shims.extend(crate::native_slot_rewrite::heap_slot_statics());
    // Every element check exits through it (never inlined, dropped by the
    // linker when no check is written).
    used_shims.push(OOB_SHIM);

    let mut out = String::from(
        "// Generated by the Almide v1 trust spine (native leg).\n\
         #![allow(unused_variables, unused_mut, unreachable_code, dead_code, non_snake_case, uncommon_codepoints, confusable_idents, mixed_script_confusables)]\n\n",
    );
    // The runtime types the generated table aliases travel with their
    // definitions, whether or not a body operates on them (#4514).
    let aliased = crate::native_floor::runtime_items_named_by(&crate::render_native_rec::alias_targets()).map_err(wall)?;
    used_shims.extend(aliased);
    // #4787: the key bytes of the generated Set element / Map key types, and
    // the runtime items they name (the trait, the registration fn).
    let key_defs = crate::render_native_rec::key_encode_defs();
    if !key_defs.is_empty() {
        used_shims.extend(crate::native_floor::runtime_items_named_by(&key_defs).map_err(wall)?);
    }
    let bodies = crate::render_native_rec::place_key_registration(&bodies, &key_defs);
    used_shims.extend(crate::native_foreign::runtime_items()?);
    used_shims.extend(crate::native_callbacks::runtime_items()?);
    let fs_scope = crate::native_fs_scope::plan(&used_shims, &bodies).map_err(wall)?;
    if let Some(scope) = &fs_scope {
        let support = crate::native_floor::scoped_fs_runtime_items(&scope.prelude, &used_shims, fan_rendered()).map_err(wall)?;
        used_shims.extend(support);
    }
    used_shims.sort();
    used_shims.dedup();
    let (runtime, glue): (Vec<&str>, Vec<&str>) = used_shims.into_iter().partition(|s| crate::native_floor::is_runtime_text(s));
    if fan_rendered() || !runtime_module {
        // The fan runtime's output macros and exit routing reach every item
        // after them, the runtime's included: one crate, as before.
        out.push_str(&crate::render_native_str::almide_string_alias());
        for s in runtime {
            // Fan glue owns these sinks, including raw bytes, for every arm.
            out.push_str(if fan_rendered() && s == crate::native_floor::floor_header() {
                s.strip_suffix(crate::native_floor::FLOOR_IO_HEADER).expect("floor IO suffix")
            } else { s });
            out.push_str("\n\n");
        }
        out.push_str(&crate::render_native_rec::runtime_default_impls());
    } else {
        // The runtime part — the shared string buffer and the runtime items
        // the floor takes along — in one module the program reaches through
        // a glob. The build compiles it as a crate of its own under the
        // runtime's profile, as v0 links its runtime rlib: no debug
        // assertions, overflow checks pinned off (owner ruling 2026-11-02);
        // the program's own code keeps the program profile.
        out.push_str(RT_MOD_BEGIN);
        out.push_str(&format!("pub mod {RT_MOD} {{\n{RT_MOD_ATTRS}\n"));
        out.push_str(&crate::render_native_str::almide_string_alias());
        for s in runtime {
            // A one-line runtime constructor (`value.int`'s `{ AlmideValue::Int(n) }`)
            // is inlined into the program across the crate split, as it is
            // inside v0's single crate: without the hint the program pays a
            // call per value built at the program profile's opt-level.
            if is_one_line_constructor(s) {
                out.push_str("#[inline]\n");
            }
            out.push_str(&crate::native_floor::pub_items(s));
            out.push_str("\n\n");
        }
        out.push_str(&crate::render_native_rec::runtime_default_impls());
        out.push_str(&format!("}}\n{RT_MOD_END}pub use {RT_MOD}::*;\n\n"));
        // ADR-0037: `almide_list!` builds the list block in the program
        // as in the runtime; a macro does not travel through the glob.
        out.push_str(crate::render_native_str::almide_list_macro());
    }
    let user_start = out.len();
    out.push_str(&crate::render_native_rec::struct_defs());
    out.push_str(&key_defs);
    out.push_str(&crate::render_native_rec::closure_env_defs());
    for s in glue {
        out.push_str(s);
        out.push_str("\n\n");
    }
    out.push_str(&bodies);
    // Rung-5 closures slab: the CallIndirect dispatch tables. One dispatcher per
    // ARITY (user args beyond the env block); the index space is the SAME
    // name-sorted lambda order `Op::FuncRef` renders (both derive from the
    // `user_fns` BTreeMap, so def and call site agree by construction). Only an
    // i64-returning lambda gets an arm — a heap-returning one is reachable only
    // through a CallIndirect with a heap result, which walls above, so its
    // missing arm can never be hit; the `_` arm is the §13 controlled halt.
    push_closure_dispatch_tables(&mut out, &user_fns, &fn_rets, sigs);
    crate::render_native_closure::push_typed_dispatch_tables(&mut out, &user_fns, sigs);
    if crate::native_capture_borrow::active() {
        let user = crate::native_capture_borrow::spell_closure_refs(&out[user_start..], &crate::render_native_rec::closure_ref_names());
        out.truncate(user_start);
        out.push_str(&user);
    }
    if let Some(scope) = fs_scope {
        let user = scope.wrap_calls(&out[user_start..]).map_err(wall)?;
        out.truncate(user_start);
        out.push_str(&scope.prelude);
        out.push_str(&user);
        out.insert_str(0, &format!("{}\n", almide_codegen::fs_scope::SCOPE_MARKER));
    }
    if fan_rendered() {
        // #4006 family H: the fan runtime ahead of every other item (its
        // output macros shadow std's for all that follows), and every exit
        // through the trap wait.
        let at = out.find("\n\n").map_or(0, |i| i + 2);
        out.insert_str(at, &fan_glue());
        out = route_exits(&out);
    } else if runtime_module {
        out = crate::native_floor::route_process_exits(&out, "almide_host_exit");
    }
    Ok(out)
}

/// A runtime fn written on one line whose body only builds a value of its
/// declared return type (`-> T { T::Variant(…) }`): a constructor.
fn is_one_line_constructor(item: &str) -> bool {
    let t = item.trim();
    !t.contains('\n') && (t.starts_with("pub fn ") || t.starts_with("fn ")) && builds_its_return_type(t).is_some()
}

/// `Some` iff the one-line fn `t`'s body starts by naming its return type.
fn builds_its_return_type(t: &str) -> Option<()> {
    let (head, body) = t.split_once('{')?;
    let ret = head.rsplit_once("->")?.1.trim();
    (!ret.is_empty() && ret.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && body.trim_start().starts_with(&format!("{ret}::")))
        .then_some(())
}

/// The `Op::FuncRef` table index of a lifted lambda: its position in the
/// NAME-SORTED lambda list (the `user_fns` BTreeMap order — the same order the
/// dispatch tables above are generated from).
fn lambda_index(user_fns: &BTreeMap<&str, &MirFunction>, name: &str) -> Option<usize> {
    user_fns
        .keys()
        .filter(|n| n.starts_with("__lambda_"))
        .position(|n| *n == name)
}

/// Native param/result NTy for a repr: scalars are i64; a heap repr is a STRING
/// (the pipeline's precision wall on declared `Ty` guarantees this).
fn repr_nty(repr: &Repr, borrowed: bool) -> Result<NTy, LowerError> {
    match repr {
        Repr::Scalar { .. } => Ok(NTy::I64),
        Repr::Ptr { .. } | Repr::Boxed { .. } => Ok(if borrowed { NTy::StrRef } else { NTy::Str }),
    }
}

/// Seed the value-type map with the function's PARAM NTys. The MIR call mode
/// BORROWS heap args. The DECLARED kind (from the sig table) disambiguates a
/// heap `Repr::Ptr` param: `&str` vs `&[i64]`.
fn seed_param_ntys(
    func: &MirFunction,
    sigs: &NativeSigs,
) -> Result<BTreeMap<ValueId, NTy>, LowerError> {
    let own_sig = sigs.get(func.name.as_str());
    let mut tys: BTreeMap<ValueId, NTy> = BTreeMap::new();
    for (i, p) in func.params.iter().enumerate() {
        let nty = match own_sig.and_then(|(ps, _)| ps.get(i)) {
            Some(NativeSigKind::Never) => NTy::Never,
            Some(NativeSigKind::ListI64) => NTy::VecRef,
            Some(NativeSigKind::ListStr) => NTy::VecStrRef,
            Some(NativeSigKind::Rec(i)) => NTy::RecRef(*i),
            Some(NativeSigKind::Str) => NTy::StrRef,
            Some(NativeSigKind::I64 | NativeSigKind::Narrow { .. }) => NTy::I64,
            Some(NativeSigKind::F64) => NTy::F64,
            Some(NativeSigKind::Opt) => NTy::Opt,
            Some(NativeSigKind::ResStr) => NTy::ResStr,
            // A carrier Result param (#4006 family C) arrives by value.
            Some(NativeSigKind::Res) => NTy::Res,
            None => repr_nty(&p.repr, true)?,
        };
        // A MOVE param (#4006 class P) arrives as the caller's own value.
        let nty = if func.owned_params.contains(&p.value) || func.inout_params.contains(&p.value) { owned_nty(nty) } else { nty };
        tys.insert(p.value, nty);
    }
    Ok(tys)
}

/// A string literal's binding that nothing reads (#4006, no-perf-loss): every
/// read of it rendered the literal itself as a `&str` operand
/// (`render_native_move::static_str_operand`), so its static block view is
/// built and dropped per evaluation for nothing. The binding goes; a static
/// block's drop is a no-op, so nothing else changes.
fn drop_unread_static_strs(out: String) -> String {
    let lines: Vec<&str> = out.lines().collect();
    let name_of = |l: &str| -> Option<String> {
        let t = l.trim_start();
        let rest = t.strip_prefix("let mut ")?;
        let (name, tail) = rest.split_once(": AlmideString = { static S: crate::almide_str_block::AlmideStrStatic<")?;
        tail.ends_with("AlmideString::from_static(&S) };").then(|| name.to_string())
    };
    let used = |name: &str| {
        lines.iter().filter(|l| {
            l.match_indices(name).any(|(at, _)| {
                let before = l[..at].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                let after = l[at + name.len()..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                before && after
            })
        })
        .count()
    };
    let mut kept = String::with_capacity(out.len());
    for l in &lines {
        if name_of(l).is_some_and(|n| used(&n) == 1) {
            continue;
        }
        kept.push_str(l);
        kept.push('\n');
    }
    kept
}

/// The owned counterpart of a borrowed param type: what a MOVE param (#4006
/// class P) holds.
pub(crate) fn owned_nty(t: NTy) -> NTy {
    match t {
        NTy::VecRef => NTy::Vec,
        NTy::VecStrRef => NTy::VecStr,
        NTy::RecRef(i) => NTy::Rec(i),
        NTy::StrRef => NTy::Str,
        other => other,
    }
}

include!("render_native_loop.rs");
include!("render_native_loop_helpers.rs");
include!("render_native_tail.rs");
include!("render_native_b.rs");
include!("render_native_b_tail.rs");
include!("render_native_fan.rs");
include!("render_native_rem.rs");
