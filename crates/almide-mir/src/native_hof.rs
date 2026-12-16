use crate::lower::LowerError;
use crate::render_native::{var, wall, NTy, NativeSigKind, NativeSigs};
use crate::render_native_closure as clo;
use crate::render_native_rec as rec;
use crate::{CallArg, MirFunction, Op, ValueId};
use almide_lang::ast::{AttrValue, Decl, TypeExpr};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq)]
enum DTy {
    Var(String),
    Unit,
    Int,
    Bool,
    Float,
    Str,
    Matrix,
    Value,
    Bytes,
    Runtime(crate::native_runtime_types::RuntimeType),
    List(Box<DTy>),
    Tuple(Vec<DTy>),
    Opt(Box<DTy>),
    Result(Box<DTy>, Box<DTy>),
    Map(Box<DTy>, Box<DTy>),
    Set(Box<DTy>),
    Fn(Vec<DTy>, Box<DTy>),
}

#[derive(Clone, Debug)]
pub(crate) struct Hof {
    /// The runtime body the declaration names.
    pub symbol: String,
    params: Vec<(DTy, bool)>,
    mutable: Vec<bool>,
    matrix_ref_lists: Vec<bool>,
    ret: DTy,
    items: Vec<&'static str>,
    /// The twin's name.
    pub twin: String,
    bounds: Vec<(String, almide_lang::capability_bounds::Cap)>,
    owned: Option<(usize, String)>,
    factory: Option<(usize, String)>,
}

include!("native_hof_decl_types.rs");

fn rust_agrees(d: &DTy, r: &str) -> Option<bool> {
    let by_ref = r.starts_with('&');
    let r = r.strip_prefix('&').unwrap_or(r);
    let ok = scalar_agrees(d, r, by_ref).unwrap_or_else(|| composite_agrees(d, r, by_ref));
    ok.then_some(by_ref)
}

fn scalar_agrees(d: &DTy, r: &str, by_ref: bool) -> Option<bool> {
    Some(match d {
        DTy::Unit => (r == "()" || r.is_empty()) && !by_ref,
        DTy::Int => r == "i64",
        DTy::Bool => r == "bool",
        DTy::Float => r == "f64",
        DTy::Str => (by_ref && r == "str") || (!by_ref && r == "AlmideString"),
        DTy::Matrix => r == "AlmideMatrix",
        DTy::Value => r == "AlmideValue",
        DTy::Bytes => r == "AlmideList<u8>" || (by_ref && r == "[u8]"),
        DTy::Runtime(runtime) => r == runtime.rust(),
        DTy::Var(_) => r.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !by_ref,
        _ => return None,
    })
}

fn composite_agrees(d: &DTy, r: &str, by_ref: bool) -> bool {
    match d {
        DTy::Tuple(_) => r.starts_with('(') && r.ends_with(')') && !by_ref,
        DTy::List(e) => {
            let inner = r.strip_prefix("AlmideList<").and_then(|x| x.strip_suffix('>')).or_else(|| r.strip_prefix('[').and_then(|x| x.strip_suffix(']')));
            let bare_param = inner.is_some_and(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_uppercase()));
            (r.starts_with("AlmideList<") || (by_ref && r.starts_with('['))) && !(bare_param && !matches!(**e, DTy::Var(_)))
        }
        DTy::Opt(_) => r.starts_with("Option<"),
        DTy::Map(..) => r.starts_with("AlmideMap<"),
        DTy::Set(_) => r.starts_with("AlmideSet<"),
        DTy::Result(..) => r.starts_with("Result<"),
        DTy::Fn(..) => r.starts_with("std::rc::Rc<dynFn(") && !by_ref,
        _ => false,
    }
}

fn registry_call(impl_fn: &str) -> Option<String> {
    crate::mir_ops::self_host_runtime()
        .iter()
        .find_map(|(_, pairs)| pairs.iter().find(|(i, _)| *i == impl_fn).map(|(_, c)| c.to_string()))
        .or_else(|| crate::host_ops::host_op_for_call_name(impl_fn)
            .map(|h| format!("{}.{}", h.module, h.func)))
        .or_else(|| unlinked(impl_fn).then(|| impl_fn.to_string()))
}

fn unlinked(call: &str) -> bool {
    call.split_once('.').is_some_and(|(module, _)| almide_lang::stdlib_info::bundled_source(module).is_some())
        && !crate::mir_ops::self_host_runtime().iter().any(|(_, pairs)| pairs.iter().any(|(_, source)| *source == call))
}

pub(crate) fn declared_only(call: &str) -> bool {
    (unlinked(call) || sequential_map_call(call)) && of(call).is_some_and(|h| h.params.iter().any(|(d, _)| matches!(d, DTy::Fn(..))))
}

fn derive(impl_fn: &str) -> Option<Hof> {
    if sequential_map_call(impl_fn) {
        return sequential_map_hof().ok();
    }
    derive_explained(impl_fn).ok()
}

include!("native_hof_derive.rs");

include!("native_hof_static.rs");
include!("native_hof_generic.rs");
include!("native_hof_parallel.rs");
include!("native_hof_specialize.rs");
include!("native_hof_matrix.rs");

pub(crate) fn of(impl_fn: &str) -> Option<&'static Hof> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<&'static Hof>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(impl_fn) {
        return *hit;
    }
    let made = derive(impl_fn).map(|h| &*Box::leak(Box::new(h)));
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(impl_fn.to_string(), made);
    made
}

pub(crate) fn takes_by_value(call: &str, k: usize) -> bool {
    let hofs: Vec<&Hof> = crate::mir_ops::self_host_runtime()
        .iter()
        .flat_map(|(_, pairs)| pairs.iter())
        .filter(|(implementation, source)| *source == call || *implementation == call)
        .filter_map(|(implementation, _)| of(implementation))
        .collect();
    !hofs.is_empty()
        && hofs.iter().all(|h| {
            !h.mutable.iter().any(|m| *m)
                && !h.params.iter().any(|(d, _)| matches!(d, DTy::Fn(..)))
                && matches!(h.params.get(k), Some((d, false)) if !matches!(d, DTy::Fn(..)) && !has_runtime_tuple(d))
        })
}

pub(crate) fn declared_call(call: &str) -> bool {
    crate::mir_ops::self_host_runtime().iter().any(|(_, pairs)| {
        pairs.iter().any(|(implementation, source)| *source == call && of(implementation).is_some())
    }) || (crate::host_ops::host_op_for_call_name(call).is_some() && of(call).is_some()) || declared_only(call)
}

#[derive(Default)]
struct State {
    at: Option<(String, usize, bool)>,
    origins: BTreeMap<ValueId, (String, Vec<ValueId>)>,
    sites: BTreeMap<(String, usize), String>,
    pruned: BTreeSet<String>,
    elided: BTreeSet<(String, ValueId)>,
    array_twins: BTreeMap<String, (usize, ValueId)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub(crate) fn reset(pruned: BTreeSet<String>, elided: BTreeSet<(String, ValueId)>) {
    STATE.with(|s| *s.borrow_mut() = State { pruned, elided, ..State::default() });
}

pub(crate) fn capability_program(functions: Vec<MirFunction>) -> BTreeMap<String, MirFunction> {
    let sites = sites();
    functions.into_iter().map(|mut f| {
        for (at, op) in f.ops.iter_mut().enumerate() {
            let Some(symbol) = sites.get(&(f.name.clone(), at)) else { continue };
            let Some(host) = crate::host_ops::HOST_OPS.iter().find(|o| o.symbol == symbol) else { continue };
            if let Op::CallFn { name, .. } = op { *name = format!("{}.{}", host.module, host.func); }
        }
        (f.name.clone(), f)
    }).collect()
}

pub(crate) fn elided(func: &MirFunction, op: &Op) -> bool {
    let Op::ListLit { dst, .. } = op else { return false };
    STATE.with(|s| s.borrow().elided.contains(&(func.name.clone(), *dst)))
}

pub(crate) fn elidable(functions: &[MirFunction], sites: &BTreeMap<(String, usize), String>) -> BTreeSet<(String, ValueId)> {
    let mut out = BTreeSet::new();
    for f in functions {
        if !sites.keys().any(|(n, _)| *n == f.name) {
            continue;
        }
        for blk in closure_origins(f).keys() {
            if f.ret == Some(*blk) || f.params.iter().any(|p| p.value == *blk) {
                continue;
            }
            let only_served = f.ops.iter().enumerate().all(|(i, op)| {
                let mut reads = Vec::new();
                crate::mir_ops::op_reads(op, &mut reads);
                !reads.contains(blk)
                    || crate::render_native_move::bookkeeping(op)
                    || (matches!(op, Op::CallFn { .. }) && sites.contains_key(&(f.name.clone(), i)))
            });
            if only_served {
                out.insert((f.name.clone(), *blk));
            }
        }
    }
    out
}

pub(crate) fn record_served(function: &str, at: usize, symbol: &str) {
    STATE.with(|st| st.borrow_mut().sites.insert((function.to_string(), at), symbol.to_string()));
}

pub(crate) fn sites() -> BTreeMap<(String, usize), String> {
    STATE.with(|s| s.borrow().sites.clone())
}

pub(crate) fn pruned(name: &str) -> bool {
    STATE.with(|s| s.borrow().pruned.contains(name))
}

pub(crate) fn lambda_of(v: ValueId) -> Option<String> {
    STATE.with(|s| s.borrow().origins.get(&v).map(|(name, _)| name.clone()))
}

pub(crate) fn current_fn() -> Option<String> {
    STATE.with(|s| s.borrow().at.as_ref().map(|(f, _, _)| f.clone()))
}

pub(crate) fn at(func: &MirFunction, i: usize) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.at.as_ref().is_none_or(|(f, _, _)| *f != func.name) {
            s.origins = closure_origins(func);
        }
        let handed = func.call_moves.contains(&(i + 1));
        s.at = Some((func.name.clone(), i, handed));
    });
}

fn closure_origins(func: &MirFunction) -> BTreeMap<ValueId, (String, Vec<ValueId>)> {
    let refs: BTreeMap<ValueId, &str> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::FuncRef { dst, name } => Some((*dst, name.as_str())),
            _ => None,
        })
        .collect();
    if refs.is_empty() {
        return BTreeMap::new();
    }
    let mut count: BTreeMap<ValueId, usize> = BTreeMap::new();
    for op in &func.ops {
        let set = match op {
            Op::SetLocal { local, .. } => Some(*local),
            op => crate::mir_ops::defined_value(op),
        };
        if let Some(v) = set {
            *count.entry(v).or_default() += 1;
        }
    }
    let once = |v: ValueId| count.get(&v) == Some(&1);
    let mut out: BTreeMap<_, _> = func.ops
        .iter()
        .filter_map(|op| match op {
            Op::ListLit { dst, elems } if once(*dst) => {
                let name = refs.get(elems.first()?)?;
                once(elems[0]).then(|| (*dst, (name.to_string(), elems.clone())))
            }
            _ => None,
        })
        .collect();
    let (_, _, bases) = crate::render_native_addr::block_bases(func);
    for op in &func.ops {
        let Op::Prim { kind: crate::PrimKind::Store { width: 8 }, args, .. } = op else { continue };
        let [addr, rhs] = args.as_slice() else { continue };
        let Some((block, Some(off))) = bases.get(addr) else { continue };
        let Some(name) = refs.get(rhs) else { continue };
        let stores = func.ops.iter().filter(|op| matches!(op, Op::Prim { kind: crate::PrimKind::Store { .. }, args, .. }
            if args.first().and_then(|a| bases.get(a)) == Some(&(*block, Some(*off))))).count();
        if *off == i64::from(crate::lower::layout::BLOCK_HEADER) && once(*block) && once(*rhs) && stores == 1 {
            out.insert(*block, (name.to_string(), Vec::new()));
        }
    }
    out
}

include!("native_hof_types.rs");
include!("native_hof_mut.rs");

const LANE_F64: &str = "trait AlmdLaneF64 { fn lane_f64(self) -> f64; }\nimpl AlmdLaneF64 for f64 { #[inline] fn lane_f64(self) -> f64 { self } }\nimpl AlmdLaneF64 for i64 { #[inline] fn lane_f64(self) -> f64 { f64::from_bits(self as u64) } }";

fn adapter(lambda: Option<&str>, env: &str, (ps, moved, lent, strs): (&[NativeSigKind], &[bool], &[bool], &[bool]), bits: &[Lane], (ret, ret_lane): (NativeSigKind, Lane)) -> Option<String> {
    if ps.iter().chain([&ret]).any(|k| matches!(k, NativeSigKind::Narrow { .. })) {
        return None;
    }
    let spell = |k: NativeSigKind, b: Lane| match b {
        Lane::F64 => "f64".to_string(),
        Lane::Bool => "bool".to_string(),
        Lane::Same => rec::owned_ty(clo::owned_nty(k)),
    };
    let (is_lent, lent_str) = (|i: usize| lent.get(i).copied().unwrap_or(false), |i: usize| strs.get(i).copied().unwrap_or(false));
    let params: Vec<String> = ps.iter().zip(bits).enumerate()
        .map(|(i, (k, b))| if lent_str(i) { format!("__p{i}: &str") } else { format!("__p{i}: {}{}", if is_lent(i) { "&" } else { "" }, spell(*k, *b)) }).collect();
    let args: String = ps
        .iter()
        .zip(bits)
        .enumerate()
        .map(|(i, (k, b))| match (k, b) {
            (_, Lane::F64) => format!(", __p{i}.to_bits() as i64"),
            (_, Lane::Bool) => format!(", __p{i} as i64"),
            _ if is_lent(i) && moved.get(i).copied().unwrap_or(false) => format!(", (*__p{i}).clone()"),
            _ if is_lent(i) || lent_str(i) => format!(", __p{i}"),
            (NativeSigKind::Str | NativeSigKind::ListI64 | NativeSigKind::ListStr | NativeSigKind::Rec(_), _)
                if !moved.get(i).copied().unwrap_or(false) => format!(", &__p{i}"),
            _ => format!(", __p{i}"),
        })
        .collect();
    let handed: Vec<bool> = if lambda.is_none() { moved.to_vec() } else { Vec::new() };
    let call = format!("{}{args})", callback_head(lambda, env, ps, &handed, Some(ret))?);
    let (call, ret_ty) = match ret_lane {
        Lane::F64 => (format!("AlmdLaneF64::lane_f64({call})"), "f64".to_string()),
        Lane::Bool => (format!("({call}) != 0"), "bool".to_string()),
        Lane::Same => (call, spell(ret, Lane::Same)),
    };
    Some(format!("|{}| -> {ret_ty} {{ {call} }}", params.join(", ")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lane {
    Same,
    F64,
    Bool,
}

fn lent_var(h: &Hof, k: usize) -> Option<&str> {
    let (DTy::Opt(e), false) = h.params.get(k)? else { return None };
    let DTy::Var(t) = &**e else { return None };
    let callbacks = h.params.iter().filter(|(d, _)| matches!(d, DTy::Fn(..))).count();
    let free = callbacks == 1
        && h.owned.is_none()
        && !h.mutable.contains(&true)
        && !mentions_var(&h.ret, t)
        && !h.bounds.iter().any(|(v, _)| v == t)
        && h.params.iter().enumerate().all(|(j, (d, _))| j == k || match d {
            DTy::Fn(ps, r) => !mentions_var(r, t) && ps.iter().all(|p| matches!(p, DTy::Var(v) if v == t) || !mentions_var(p, t)),
            d => !mentions_var(d, t),
        });
    free.then_some(t.as_str())
}

fn mentions_var(d: &DTy, t: &str) -> bool {
    match d {
        DTy::Var(v) => v == t,
        DTy::List(e) | DTy::Opt(e) | DTy::Set(e) => mentions_var(e, t),
        DTy::Map(a, b) | DTy::Result(a, b) => mentions_var(a, t) || mentions_var(b, t),
        DTy::Tuple(es) => es.iter().any(|e| mentions_var(e, t)),
        DTy::Fn(ps, r) => ps.iter().any(|e| mentions_var(e, t)) || mentions_var(r, t),
        _ => false,
    }
}

include!("native_hof_lent.rs");

pub(crate) fn lends_receiver(name: &str, k: usize) -> bool {
    !parallel_selected(name) && of(name).is_some_and(|h| lent_var(h, k).is_some())
}

fn runtime_arg(code: &str, got: NTy, by_ref: bool, dying: bool) -> String {
    let owned = matches!(got, NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_) | NTy::Res | NTy::ResStr);
    match (by_ref, got) {
        (true, _) if owned || matches!(got, NTy::I64 | NTy::F64 | NTy::Opt) => format!("&{code}"),
        (true, _) => code.to_string(),
        (false, NTy::I64 | NTy::F64 | NTy::Opt) => code.to_string(),
        (false, _) if owned && dying => crate::render_native_move::take_expr(code),
        (false, _) if owned => format!("{code}.clone()"),
        (false, NTy::StrRef) => format!("AlmideString::from({code})"),
        (false, NTy::VecRef | NTy::VecStrRef) => crate::render_native_addr::owned_list(code),
        (false, _) => format!("{code}.clone()"),
    }
}

fn call_args(call: &crate::render_native::NativeCall<'_>, fname: &str, tys: &BTreeMap<ValueId, NTy>) -> Option<Vec<(String, NTy)>> {
    call.args
        .iter()
        .map(|a| match a {
            CallArg::Handle(v) if STATE.with(|st| st.borrow().elided.contains(&(fname.to_string(), *v))) => Some((var(*v), NTy::Vec)),
            a => crate::render_native::call_arg(a, tys).ok(),
        })
        .collect()
}

include!("native_hof_callbacks.rs");

pub(crate) fn try_render(
    call: crate::render_native::NativeCall<'_>,
    user_fns: &BTreeMap<&str, &MirFunction>,
    sigs: &NativeSigs,
    s: crate::render_native::OpSink<'_>,
) -> Result<bool, LowerError> {
    let crate::render_native::OpSink { tys, out, indent, used_shims } = s;
    let Some((hof, at, served)) = plan(&call, user_fns, sigs, tys) else { return Ok(false) };
    let (expr, ret, prelude, shims, reads) = served;
    for slot in reads {
        crate::render_native_bounds::check(slot);
        crate::render_native_bounds::access(slot);
    }
    if almide_codegen::generated::runtime_fn_modes::crosses_threads(&hof.symbol) { crate::render_native::require_fan_runtime(); }
    used_shims.push(crate::native_floor::floor_header());
    used_shims.extend(hof.items.iter().copied());
    used_shims.extend(shims);
    let pad = "    ".repeat(indent);
    for line in &prelude {
        out.push_str(&format!("{pad}{line}\n"));
    }
    match call.dst {
        Some(d) => {
            tys.insert(*d, ret);
            out.push_str(&format!("{pad}let mut {}: {} = {expr};\n", var(*d), rec::owned_ty(ret)));
        }
        None => out.push_str(&format!("{pad}{expr};\n")),
    }
    STATE.with(|st| st.borrow_mut().sites.insert(at, hof.symbol.clone()));
    Ok(true)
}

type Served = (String, NTy, Vec<String>, Vec<&'static str>, Vec<crate::render_native_bounds::Slot>);

fn plan(
    call: &crate::render_native::NativeCall<'_>,
    user_fns: &BTreeMap<&str, &MirFunction>,
    sigs: &NativeSigs,
    tys: &BTreeMap<ValueId, NTy>,
) -> Option<(&'static Hof, (String, usize), Served)> {
    let hof = if parallel_selected(call.name) { parallel_hof()? } else { of(call.name).or_else(|| refused_map_link(call.name))? };
    let (at, origins) = STATE.with(|st| {
        let st = st.borrow();
        st.at.clone().filter(|a| !a.2).map(|a| (a, st.origins.clone()))
    })?;
    let hof = host_callback_route(hof, call.args, &origins, user_fns)?;
    if call.args.len() != hof.params.len() {
        return None;
    }
    let got = call_args(call, &at.0, tys)?;
    crate::trace::trace_for("ALMIDE_DBG_LOWER_FN", &at.0, || format!("HOF {}:{} {} got={got:?} result={:?} params={:?}", at.0, at.1, call.name, declared_result(call, user_fns), hof.params));
    let declared_return = declared_result(call, user_fns);
    let mut env = plan_env(hof, &got, declared_return)?;
    let (lent, elem) = lent_receivers(call.args, hof, &env);
    let lent_t = lent.map(|l| l.2).or(elem.as_ref().map(|e| e.0));
    let cx = FnArgCx { user_fns, sigs, tys, origins: &origins, at: at.1, bounds: &hof.bounds, lent: lent_t, elem_lent: elem.is_some(), key: key_only_var(hof), str_lent: lent.is_none() && elem.is_none() && str_lent_route(hof).is_some() };
    let (mut rendered, mut side) = (Vec::new(), FnArgOut::default());
    let mut twin = hof.twin.as_str();
    for (k, (((d, by_ref), (code, t)), a)) in hof.params.iter().zip(&got).zip(call.args.iter()).enumerate() {
        if hof.matrix_ref_lists[k] {
            rendered.push(format!("&{code}.iter().collect::<AlmideList<_>>()"));
            continue;
        }
        if lent.is_some_and(|l| l.0 == k) {
            rendered.push(code.clone());
            continue;
        }
        if hof.mutable[k] {
            if has_value_conversion(d) || generic_scalar_lane(&env, d, *t, &hof.bounds).is_some() { return None; }
            rendered.push(mutable_place_arg(a, code, *t, tys)?);
            continue;
        }
        if let Some(owned) = handed_over(hof, k, a, *t) {
            twin = owned;
            rendered.push(runtime_arg(code, *t, false, true));
            continue;
        } else if let Some(want) = generic_scalar_lane(&env, d, *t, &hof.bounds) {
            let value = crate::native_value_repr::scalar_recode(code, *t, want)?;
            rendered.push(if *by_ref { format!("&({value})") } else { value });
            continue;
        }
        rendered.push(declared_arg(&cx, &mut env, &mut side, (hof, k), (d, *by_ref), (a, code.as_str(), *t))?);
    }
    if let (Some((k, v, _)), true) = (lent, side.lent) {
        rendered[k] = var(v);
    }
    twin = elem_twin_taken(twin, hof, elem.as_ref(), &mut side);
    if declared_return.is_none() && kind_of(&env, &hof.ret).is_none() {
        let ret = sigs.get(call.name)?.1?;
        bind_param(&mut env, &hof.ret, clo::owned_nty(ret))?;
    }
    let ret = declared_return.or_else(|| kind_of(&env, &hof.ret))?;
    if almide_codegen::generated::runtime_fn_modes::crosses_threads(&hof.symbol) { side.prelude.append(&mut side.share); }
    if hof.symbol == "almide_rt_list_flat_map" && twin == hof.twin {
        twin = flat_map_array_route(call, (&origins, user_fns), &mut rendered, &mut side).unwrap_or(twin);
    }
    let expr = format!("{}({})", twin, rendered.join(", "));
    let expr = runtime_result_as(&env, &hof.ret, &expr, ret)?;
    Some((hof, (at.0, at.1), (expr, ret, side.prelude, side.shims, side.reads)))
}

include!("native_hof_plan.rs");
include!("native_hof_owned.rs");

fn value_arg(hof: &Hof, (at, k): (usize, usize), (a, code, t): (&CallArg, &str, NTy), side: &mut FnArgOut) -> String {
    let by_ref = hof.params[k].1;
    if hof.mutable.iter().any(|m| *m) {
        let snapshot = format!("__arg_{}_{}", at, k);
        let owned = crate::render_native::owned_nty(t);
        let value = runtime_arg(code, t, false, false);
        side.prelude.push(format!("let {snapshot} = {value};"));
        return if by_ref { runtime_arg(&snapshot, owned, true, false) } else { snapshot };
    }
    let taken = match a {
        CallArg::Handle(v) if !by_ref => crate::render_native_move::taken_arg(*v).and_then(|take| {
            let owned = crate::render_native::owned_nty(t);
            (owned != t).then(|| (format!("{{ {take} }}"), owned))
        }),
        _ => None,
    };
    match taken {
        Some((take, owned)) => runtime_arg(&take, owned, false, true),
        None => {
            if let Some(shared) = shared_place_arg(a, t, by_ref) { return shared; }
            let dying = matches!(a, CallArg::Handle(v) if crate::render_native_move::moving_arg(*v));
            runtime_arg(code, t, by_ref, dying)
        }
    }
}

pub(crate) fn serve_or(
    refused: LowerError,
    call: crate::render_native::NativeCall<'_>,
    user_fns: &BTreeMap<&str, &MirFunction>,
    sigs: &NativeSigs,
    s: crate::render_native::OpSink<'_>,
) -> Result<(), LowerError> {
    if try_render(call, user_fns, sigs, s)? {
        Ok(())
    } else {
        Err(refused)
    }
}

pub(crate) fn render_pruned(
    call: crate::render_native::NativeCall<'_>,
    user_fns: &BTreeMap<&str, &MirFunction>,
    sigs: &NativeSigs,
    s: crate::render_native::OpSink<'_>,
) -> Result<(), LowerError> {
    if try_render(call, user_fns, sigs, s)? {
        Ok(())
    } else {
        Err(wall(format!("native: the runtime route of `{}` refused the call it served before", call.name)))
    }
}

pub(crate) fn prune(
    functions: &mut Vec<MirFunction>,
    linked: &BTreeSet<String>,
    sites: &BTreeMap<(String, usize), String>,
) -> BTreeSet<String> {
    let by_name: BTreeMap<&str, &MirFunction> = functions.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut seen: BTreeSet<String> = functions.iter().filter(|f| !linked.contains(&f.name)).map(|f| f.name.clone()).collect();
    let mut todo: Vec<String> = seen.iter().cloned().collect();
    while let Some(n) = todo.pop() {
        let Some(f) = by_name.get(n.as_str()) else { continue };
        for (i, op) in f.ops.iter().enumerate() {
            let callee = match op {
                Op::CallFn { name, .. } if !sites.contains_key(&(n.clone(), i)) => name,
                Op::FuncRef { name, .. } => name,
                _ => continue,
            };
            if seen.insert(callee.clone()) {
                todo.push(callee.clone());
            }
        }
    }
    let dropped: BTreeSet<String> = functions.iter().filter(|f| !seen.contains(&f.name)).map(|f| f.name.clone()).collect();
    functions.retain(|f| seen.contains(&f.name));
    dropped
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_linked_combinators_have_their_runtime_route() {
        for (impl_fn, symbol) in [
            ("list_fold_str", "almide_rt_list_fold"),
            ("list_map_str", "almide_rt_list_map"),
            ("list_map", "almide_rt_list_map"),
            ("list_flat_map_str", "almide_rt_list_flat_map"),
            ("list_flat_map_h", "almide_rt_list_flat_map"),
            ("option_map", "almide_rt_option_map"),
            ("matrix_map", "almide_rt_matrix_map"),
            ("set_filter", "almide_rt_set_filter"),
            ("set_filter_str", "almide_rt_set_filter"),
            ("set_map", "almide_rt_set_map"),
            ("set_fold", "almide_rt_set_fold"),
            ("set_fold_str", "almide_rt_set_fold"),
            ("set_any", "almide_rt_set_any"),
            ("set_all", "almide_rt_set_all"),
            ("bytes_split", "almide_rt_bytes_split"),
            ("float_to_string", "almide_rt_float_to_string"),
        ] {
            let derived = super::derive_explained(impl_fn);
            assert_eq!(derived.as_ref().map(|h| h.symbol.as_str()), Ok(symbol), "{impl_fn}");
        }
    }

    #[test]
    fn a_body_without_a_function_param_calls_its_runtime_body_as_it_is() {
        let derived = super::derive_explained("list_contains_str");
        assert_eq!(derived.as_ref().map(|h| (h.symbol.as_str(), h.twin.as_str())), Ok(("almide_rt_list_contains", "almide_rt_list_contains")));
    }
}


include!("native_hof_result.rs");

include!("native_hof_bounds.rs");
include!("native_hof_tuple.rs");

fn declared_result(call: &crate::render_native::NativeCall<'_>, user_fns: &BTreeMap<&str, &MirFunction>) -> Option<NTy> {
    let fname = STATE.with(|s| s.borrow().at.as_ref().map(|a| a.0.clone()))?;
    let key = user_fns.get(fname.as_str())?.aggregate_blocks.get(&(*call.dst)?)?;
    rec::declared_kind(key)
}

pub(crate) fn check_result(call: &crate::render_native::NativeCall<'_>, user_fns: &BTreeMap<&str, &MirFunction>, sigs: &NativeSigs) -> Result<(), LowerError> {
    if of(call.name).is_none() { return Ok(()); }
    if let (Some(want), Some((_, Some(got)))) = (declared_result(call, user_fns), sigs.get(call.name)) {
        if !crate::native_value_repr::same_owned(want, clo::owned_nty(*got)) {
            return Err(wall(format!("native: linked result of `{}` differs from its checked call type", call.name)));
        }
    }
    Ok(())
}
