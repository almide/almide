use crate::lower::LowerError;
use crate::{CallArg, IntOp, MirFunction, MirProgram, Op, Repr, ValueId};
use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NTy {
    Never,
    I64,
    F32,
    Bool,
    Str,
    StrRef,
    Vec,
    VecRef,
    F64,
    Res,
    VecStr,
    VecStrRef,
    Rec(u16),
    RecRef(u16),
    Opt,
    ResStr,
}

impl NTy {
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
    pub(crate) fn lane(self) -> Self {
        match self {
            NativeSigKind::Narrow { .. } => NativeSigKind::I64,
            k => k,
        }
    }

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

const STACK_GUARD_GLUE_SHIM: &str = "#[inline(never)]\nfn almide_stack_guard_install() {\n    #[cfg(all(any(target_os = \"linux\", target_os = \"macos\"), not(miri)))]\n    almide_stack_guard::install();\n    let _ = ALMIDE_HOST_WORKER.set((almide_host_worker_builder, almide_host_worker_guard));\n}\nfn almide_host_worker_builder() -> std::thread::Builder {\n    let b = std::thread::Builder::new();\n    if std::env::var_os(\"RUST_MIN_STACK\").is_some() {\n        return b;\n    }\n    #[cfg(all(any(target_os = \"linux\", target_os = \"macos\"), not(miri)))]\n    {\n        let main = almide_stack_guard::main_stack_size();\n        if main > 0 {\n            return b.stack_size(main.min(1 << 30));\n        }\n    }\n    b\n}\nfn almide_host_worker_guard() {\n    #[cfg(all(any(target_os = \"linux\", target_os = \"macos\"), not(miri)))]\n    almide_stack_guard::register();\n}\n#[cfg(any(target_os = \"linux\", target_os = \"macos\"))]\nfn almide_stack_guard_stdout() {}";
pub(crate) const OOB_SHIM: &str = "#[cold]\n#[inline(never)]\nfn almide_oob() -> ! {\n    almide_abort(\"index out of bounds\")\n}";
const IDX_GET_SHIM: &str = "fn almide_idx_get(v: &[i64], i: i64) -> i64 {\n        if i < 0 || i as usize >= v.len() { almide_oob() }\n        v[i as usize]\n}";
const IDX_SET_SHIM: &str = "fn almide_idx_set(v: &mut [i64], i: i64, x: i64) {\n        if i < 0 || i as usize >= v.len() { almide_oob() }\n        v[i as usize] = x;\n}";

pub(crate) fn as_str_arg(code: &str, t: NTy) -> String {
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

pub(crate) fn as_f64_arg(code: &str, t: NTy) -> Result<String, LowerError> {
    match t {
        NTy::F64 => Ok(code.to_string()),
        NTy::I64 => Ok(format!("f64::from_bits({code} as u64)")),
        _ => Err(wall("native: float op on a heap value")),
    }
}

use crate::render_native_op_families::{
    render_native_meter_op, render_native_result_op,
    render_native_scalar_op, render_native_termination_op,
};
use crate::render_native_shims::{
    shim, shim_rust_name, CHARGE_SHIM, COUNTER_SHIM, CUT_RET_MARKER,
};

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
    render_items(prog, sigs, false)
}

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
        bodies.push_str(crate::render_native_inline::attr(func, sigs));
        bodies.push_str(&rendered);
        bodies.push('\n');
        texts.insert(func.name.clone(), rendered);
    }
    bodies.push_str(&crate::native_hof::array_twins(&texts)?);
    if fan_rendered() && !user_fns.contains_key("main") {
        used_shims.push(almide_base::native_stack_guard::NATIVE_STACK_GUARD);
        used_shims.push(STACK_GUARD_GLUE_SHIM);
    }
    used_shims.extend(crate::native_slot_rewrite::heap_slot_statics());
    used_shims.push(OOB_SHIM);

    let mut out = String::from(
        "// Generated by the Almide v1 trust spine (native leg).\n\
         #![allow(unused_variables, unused_mut, unreachable_code, dead_code, non_snake_case, uncommon_codepoints, confusable_idents, mixed_script_confusables)]\n\n",
    );
    let aliased = crate::native_floor::runtime_items_named_by(&crate::render_native_rec::alias_targets()).map_err(wall)?;
    used_shims.extend(aliased);
    let key_defs = crate::render_native_rec::key_encode_defs();
    if !key_defs.is_empty() {
        used_shims.extend(crate::native_floor::runtime_items_named_by(&key_defs).map_err(wall)?);
    }
    let bodies = crate::render_native_rec::place_key_registration(&bodies, &key_defs);
    used_shims.extend(crate::native_foreign::runtime_items()?);
    used_shims.extend(crate::native_callbacks::runtime_items()?);
    used_shims.extend(crate::render_native_swap_runs::runtime_items(&bodies).map_err(wall)?);
    let fs_scope = crate::native_fs_scope::plan(&used_shims, &bodies).map_err(wall)?;
    if let Some(scope) = &fs_scope {
        let support = crate::native_floor::scoped_fs_runtime_items(&scope.prelude, &used_shims, fan_rendered()).map_err(wall)?;
        used_shims.extend(support);
    }
    used_shims.sort();
    used_shims.dedup();
    let (runtime, glue): (Vec<&str>, Vec<&str>) = used_shims.into_iter().partition(|s| crate::native_floor::is_runtime_text(s));
    if fan_rendered() || !runtime_module {
        out.push_str(&crate::render_native_str::almide_string_alias());
        for s in runtime {
            out.push_str(if fan_rendered() && s == crate::native_floor::floor_header() {
                s.strip_suffix(crate::native_floor::FLOOR_IO_HEADER).expect("floor IO suffix")
            } else { s });
            out.push_str("\n\n");
        }
        out.push_str(&crate::render_native_rec::runtime_default_impls());
    } else {
        out.push_str(RT_MOD_BEGIN);
        out.push_str(&format!("pub mod {RT_MOD} {{\n{RT_MOD_ATTRS}\n"));
        out.push_str(&crate::render_native_str::almide_string_alias());
        for s in runtime {
            if is_one_line_constructor(s) {
                out.push_str("#[inline]\n");
            }
            out.push_str(&crate::native_floor::pub_items(s));
            out.push_str("\n\n");
        }
        out.push_str(&crate::render_native_rec::runtime_default_impls());
        out.push_str(&format!("}}\n{RT_MOD_END}pub use {RT_MOD}::*;\n\n"));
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
        let at = out.find("\n\n").map_or(0, |i| i + 2);
        out.insert_str(at, &fan_glue());
        out = route_exits(&out);
    } else if runtime_module {
        out = crate::native_floor::route_process_exits(&out, "almide_host_exit");
    }
    Ok(out)
}

fn is_one_line_constructor(item: &str) -> bool {
    let t = item.trim();
    !t.contains('\n') && (t.starts_with("pub fn ") || t.starts_with("fn ")) && builds_its_return_type(t).is_some()
}

fn builds_its_return_type(t: &str) -> Option<()> {
    let (head, body) = t.split_once('{')?;
    let ret = head.rsplit_once("->")?.1.trim();
    (!ret.is_empty() && ret.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && body.trim_start().starts_with(&format!("{ret}::")))
        .then_some(())
}

fn lambda_index(user_fns: &BTreeMap<&str, &MirFunction>, name: &str) -> Option<usize> {
    user_fns
        .keys()
        .filter(|n| n.starts_with("__lambda_"))
        .position(|n| *n == name)
}

fn repr_nty(repr: &Repr, borrowed: bool) -> Result<NTy, LowerError> {
    match repr {
        Repr::Scalar { .. } => Ok(NTy::I64),
        Repr::Ptr { .. } | Repr::Boxed { .. } => Ok(if borrowed { NTy::StrRef } else { NTy::Str }),
    }
}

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
            Some(NativeSigKind::Res) => NTy::Res,
            None => repr_nty(&p.repr, true)?,
        };
        let nty = if func.owned_params.contains(&p.value) || func.inout_params.contains(&p.value) { owned_nty(nty) } else { nty };
        tys.insert(p.value, nty);
    }
    Ok(tys)
}

fn drop_unread_static_strs(out: String) -> String {
    let lines: Vec<&str> = out.lines().collect();
    let name_of = |l: &str| -> Option<String> {
        let t = l.trim_start();
        let rest = t.strip_prefix("let mut ")?;
        let (name, tail) = rest.split_once(": AlmideString = { static S: crate::almide_str_block::AlmideStrStatic<")?;
        tail.ends_with("AlmideString::from_static(&S) };").then(|| name.to_string())
    };
    if !lines.iter().any(|l| name_of(l).is_some()) {
        return out;
    }
    let mut named: std::collections::HashMap<&str, (usize, usize)> = std::collections::HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        for word in l.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| w.starts_with('v')) {
            let (count, last) = named.entry(word).or_insert((0, usize::MAX));
            if *last != i {
                (*count, *last) = (*count + 1, i);
            }
        }
    }
    let used = |name: &str| named.get(name).map_or(0, |(count, _)| *count);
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
