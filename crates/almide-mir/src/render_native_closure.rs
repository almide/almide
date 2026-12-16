use crate::lower::LowerError;
use crate::render_native::{var, wall, NTy, NativeSigKind, NativeSigs};
use crate::{CallArg, MirFunction, Op, ValueId};
use std::collections::BTreeMap;
use std::fmt::Write as _;

fn kind_code(k: NativeSigKind) -> String {
    match k {
        NativeSigKind::Never => "n".into(),
        NativeSigKind::I64 | NativeSigKind::Narrow { .. } => "i".into(),
        NativeSigKind::F64 => "f".into(),
        NativeSigKind::Str => "s".into(),
        NativeSigKind::ListI64 => "l".into(),
        NativeSigKind::ListStr => "ls".into(),
        NativeSigKind::Rec(i) => format!("r{i}"),
        NativeSigKind::Opt => "o".into(),
        NativeSigKind::Res => "e".into(),
        NativeSigKind::ResStr => "es".into(),
    }
}

fn param_spelling(k: NativeSigKind) -> String {
    match k {
        NativeSigKind::Never => "std::convert::Infallible".into(),
        NativeSigKind::I64 | NativeSigKind::Narrow { .. } => "i64".into(),
        NativeSigKind::F64 => "f64".into(),
        NativeSigKind::Str => "&str".into(),
        NativeSigKind::ListI64 => "&[i64]".into(),
        NativeSigKind::ListStr => "&[AlmideString]".into(),
        NativeSigKind::Rec(i) => format!("&{}", crate::render_native_rec::struct_name(i)),
        NativeSigKind::Opt => "Option<i64>".into(),
        NativeSigKind::Res => "Result<i64, AlmideString>".into(),
        NativeSigKind::ResStr => "Result<AlmideString, AlmideString>".into(),
    }
}

pub(crate) fn owned_nty(k: NativeSigKind) -> NTy {
    match k {
        NativeSigKind::Never => NTy::Never,
        NativeSigKind::I64 | NativeSigKind::Narrow { .. } => NTy::I64,
        NativeSigKind::F64 => NTy::F64,
        NativeSigKind::Str => NTy::Str,
        NativeSigKind::ListI64 => NTy::Vec,
        NativeSigKind::ListStr => NTy::VecStr,
        NativeSigKind::Rec(i) => NTy::Rec(i),
        NativeSigKind::Opt => NTy::Opt,
        NativeSigKind::Res => NTy::Res,
        NativeSigKind::ResStr => NTy::ResStr,
    }
}

pub(crate) fn arg_kind(t: NTy) -> NativeSigKind {
    match t {
        NTy::Never => NativeSigKind::Never,
        NTy::I64 | NTy::F32 | NTy::Bool => NativeSigKind::I64,
        NTy::F64 => NativeSigKind::F64,
        NTy::Str | NTy::StrRef => NativeSigKind::Str,
        NTy::Vec | NTy::VecRef => NativeSigKind::ListI64,
        NTy::VecStr | NTy::VecStrRef => NativeSigKind::ListStr,
        NTy::Rec(i) | NTy::RecRef(i) => NativeSigKind::Rec(i),
        NTy::Opt => NativeSigKind::Opt,
        NTy::Res => NativeSigKind::Res,
        NTy::ResStr => NativeSigKind::ResStr,
    }
}

pub(crate) fn sig_key(ps: &[NativeSigKind], moved: &[bool], ret: Option<NativeSigKind>) -> Option<String> {
    if ps.iter().all(|p| *p == NativeSigKind::I64) && ret == Some(NativeSigKind::I64) {
        return None;
    }
    let mut k = format!("{}", ps.len());
    for (i, p) in ps.iter().enumerate() {
        k.push('_');
        k.push_str(&kind_code(*p));
        if moved.get(i).copied().unwrap_or(false) {
            k.push('m');
        }
    }
    k.push_str("__");
    k.push_str(&ret.map(kind_code).unwrap_or_else(|| "u".into()));
    Some(k)
}

pub(crate) fn demand_borrowed_dispatch(params: &[NTy], ret: Option<NTy>) -> String {
    let ps: Vec<_> = params.iter().copied().map(arg_kind).collect();
    demand_dispatch(&ps, ret.map(arg_kind))
}

pub(crate) fn demand_handed_dispatch(ps: &[NativeSigKind], handed: &[bool], ret: Option<NativeSigKind>) -> Option<String> {
    let key = sig_key(ps, handed, ret)?;
    DEMANDED.with(|d| d.borrow_mut().insert(key.clone(), (ps.to_vec(), handed.to_vec(), ret)));
    Some(key)
}

pub(crate) fn demand_dispatch(ps: &[NativeSigKind], ret: Option<NativeSigKind>) -> String {
    let lent = vec![false; ps.len()];
    let key = sig_key(ps, &lent, ret).unwrap_or_else(|| ps.len().to_string());
    DEMANDED.with(|d| d.borrow_mut().insert(key.clone(), (ps.to_vec(), lent, ret)));
    key
}

pub(crate) fn lambda_moves(f: &MirFunction) -> Vec<bool> {
    f.params.iter().skip(1).map(|p| f.owned_params.contains(&p.value)).collect()
}

fn owned_copy(k: NativeSigKind, a: &str) -> String {
    match k {
        NativeSigKind::Str => format!("AlmideString::from({a})"),
        NativeSigKind::ListI64 | NativeSigKind::ListStr => format!("AlmideToList::to_list({a})"),
        _ => format!("ToOwned::to_owned({a})"),
    }
}

pub(crate) fn lambda_sig(sigs: &NativeSigs, name: &str) -> Option<(Vec<NativeSigKind>, Option<NativeSigKind>)> {
    let (ps, r) = sigs.get(name)?;
    Some((ps.get(1..)?.to_vec(), *r))
}

type DispatchTables<'a> = BTreeMap<String, (Vec<NativeSigKind>, Vec<bool>, Option<NativeSigKind>, Vec<(usize, &'a str)>)>;

type DispatchSignature = (Vec<NativeSigKind>, Vec<bool>, Option<NativeSigKind>);
thread_local! {
    static DEMANDED: std::cell::RefCell<BTreeMap<String, DispatchSignature>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}
pub(crate) struct DispatchScope(BTreeMap<String, DispatchSignature>);
impl DispatchScope {
    pub(crate) fn enter() -> Self { Self(DEMANDED.with(|d| d.replace(BTreeMap::new()))) }
}
impl Drop for DispatchScope {
    fn drop(&mut self) { DEMANDED.with(|d| d.replace(std::mem::take(&mut self.0))); }
}
pub(crate) fn demanded_scalar_arities() -> Vec<usize> {
    DEMANDED.with(|d| d.borrow().values()
        .filter(|(ps, modes, ret)| sig_key(ps, modes, *ret).is_none())
        .map(|(ps, _, _)| ps.len()).collect())
}

pub(crate) fn push_typed_dispatch_tables(out: &mut String, user_fns: &BTreeMap<&str, &MirFunction>, sigs: &NativeSigs) {
    let mut tables: DispatchTables<'_> = BTreeMap::new();
    DEMANDED.with(|d| for (key, (ps, modes, ret)) in d.borrow().iter() {
        if sig_key(ps, modes, *ret).is_some() {
            tables.insert(key.clone(), (ps.clone(), modes.clone(), *ret, Vec::new()));
        }
    });
    let lambdas: Vec<(usize, &str, Vec<NativeSigKind>, Option<NativeSigKind>)> = user_fns
        .keys()
        .copied()
        .filter(|n| n.starts_with("__lambda_"))
        .enumerate()
        .filter_map(|(idx, name)| lambda_sig(sigs, name).map(|(ps, ret)| (idx, name, ps, ret)))
        .collect();
    for (_, name, ps, ret) in &lambdas {
        for m in [vec![false; ps.len()], lambda_moves(user_fns[name])] {
            let Some(key) = sig_key(ps, &m, *ret) else { continue };
            tables.entry(key).or_insert_with(|| (ps.clone(), m, *ret, Vec::new()));
        }
    }
    for (idx, name, ps, ret) in lambdas {
        for (tps, _, tret, fns) in tables.values_mut() {
            if *tps == ps && *tret == ret && !fns.contains(&(idx, name)) {
                fns.push((idx, name));
            }
        }
    }
    for (key, (ps, handed, ret, fns)) in tables {
        let env_ty = fns.first().map(|(_, name)| dispatch_env(sigs, name)).unwrap_or("&__AlmdClosure");
        let params: String = ps
            .iter()
            .zip(&handed)
            .enumerate()
            .map(|(i, (k, h))| match h {
                true => format!(", a{i}: {}", crate::render_native_rec::owned_ty(owned_nty(*k))),
                false => format!(", a{i}: {}", param_spelling(*k)),
            })
            .collect();
        let ret_s = ret.map(|r| format!(" -> {}", crate::render_native_rec::owned_ty(owned_nty(r)))).unwrap_or_default();
        let _ = write!(out, "#[inline]\nfn __almd_ci_{key}(idx: i64, env: {env_ty}{params}){ret_s} {{\n    match idx {{\n");
        for (idx, name) in fns {
            let takes = lambda_moves(user_fns[name]);
            let args: String = ps
                .iter()
                .enumerate()
                .map(|(i, k)| match (handed[i], takes.get(i).copied().unwrap_or(false)) {
                    (false, true) if param_spelling(*k).starts_with('&') => format!(", {}", owned_copy(*k, &format!("a{i}"))),
                    (true, false) if param_spelling(*k).starts_with('&') => format!(", &a{i}"),
                    _ => format!(", a{i}"),
                })
                .collect();
            let _ = writeln!(out, "        {idx} => {}(env{args}),", crate::render_native::mangle(name));
        }
        out.push_str("        _ => { almide_abort(\"closure index out of range\") }\n    }\n}\n\n");
    }
}

type IndirectArgs = (Vec<NativeSigKind>, Vec<bool>, Vec<String>);
fn indirect_args(rest: &[CallArg], handed: &[ValueId], tys: &BTreeMap<ValueId, NTy>) -> Result<IndirectArgs, LowerError> {
    let mut kinds = Vec::new();
    let mut moved = Vec::new();
    let mut codes = Vec::new();
    for a in rest {
        let (code, t) = match a {
            CallArg::Handle(v) | CallArg::Scalar(v) => {
                (var(*v), *tys.get(v).ok_or_else(|| wall("native: CallIndirect arg untyped"))?)
            }
            CallArg::Imm(n) => (format!("{n}i64"), NTy::I64),
            other => return Err(wall(format!("native: CallIndirect arg {other:?}"))),
        };
        let handed_here = matches!(a, CallArg::Handle(v) if handed.contains(v));
        kinds.push(arg_kind(t));
        moved.push(handed_here);
        codes.push(match t {
            _ if handed_here => code,
            NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_) => format!("&{code}"),
            NTy::Res | NTy::ResStr => format!("{code}.clone()"),
            _ => code,
        });
    }
    Ok((kinds, moved, codes))
}

fn indirect_env(env: &ValueId, tys: &BTreeMap<ValueId, NTy>) -> Result<String, LowerError> {
    let et = *tys.get(env).ok_or_else(|| wall("native: CallIndirect env untyped"))?;
    match et {
        NTy::Rec(i) if crate::render_native_rec::closure_sig(i).is_some() => Ok(format!("&{}", var(*env))),
        NTy::RecRef(i) if crate::render_native_rec::closure_sig(i).is_some() => Ok(var(*env)),
        _ => Err(wall("native: CallIndirect env is not a closure block")),
    }
}

pub(crate) fn render_typed_call_indirect(
    op: &Op,
    handed: &[ValueId],
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Result<bool, LowerError> {
    let Op::CallIndirect { dst, table_idx, args, .. } = op else { return Ok(false) };
    let Some((CallArg::Handle(env), rest)) = args.split_first() else {
        return Err(wall("native: CallIndirect without a leading env arg"));
    };
    let (mut kinds, moved, mut codes) = indirect_args(rest, handed, tys)?;
    let Some(NTy::Rec(i) | NTy::RecRef(i)) = tys.get(env).copied() else {
        return Err(wall("native: CallIndirect env is not a closure block"));
    };
    let Some((params, ret)) = crate::render_native_rec::closure_sig(i) else {
        return Err(wall("native: an indirect call through an environment with no checked function type"));
    };
    if params.len() != kinds.len() { return Err(wall("native: indirect call arity disagrees with its checked function type")); }
    for ((kind, code), want) in kinds.iter_mut().zip(&mut codes).zip(&params) {
        let got = owned_nty(*kind);
        if got != *want && !crate::native_value_repr::same_owned(got, *want) {
            *code = crate::native_value_repr::scalar_recode(code, got, *want)
                .ok_or_else(|| wall("native: indirect argument disagrees with its checked function type"))?;
        }
        *kind = arg_kind(*want);
    }
    let ret = ret.map(arg_kind);
    let key = sig_key(&kinds, &moved, ret).unwrap_or_else(|| kinds.len().to_string());
    DEMANDED.with(|d| d.borrow_mut().insert(key.clone(), (kinds.clone(), moved, ret)));
    let env_code = indirect_env(env, tys)?;
    let call = format!(
        "__almd_ci_{key}({}, {env_code}{})",
        var(*table_idx),
        codes.iter().map(|c| format!(", {c}")).collect::<String>()
    );
    for _ in 0..indent {
        out.push_str("    ");
    }
    match (dst, ret) {
        (Some(d), Some(r)) => {
            let t = owned_nty(r);
            tys.insert(*d, t);
            let _ = writeln!(out, "let mut {}: {} = {call};", var(*d), crate::render_native_rec::owned_ty(t));
        }
        (None, _) => {
            let _ = writeln!(out, "{call};");
        }
        (Some(_), None) => return Err(wall("native: a Unit closure result bound to a value")),
    }
    Ok(true)
}

pub(crate) fn dispatch_env(sigs: &NativeSigs, name: &str) -> &'static str {
    if sigs.get(name).and_then(|(ps, _)| ps.first())
        .is_some_and(|k| crate::render_native_rec::is_closure(owned_nty(*k))) {
        "&__AlmdClosure"
    } else { "&[i64]" }
}

pub(crate) fn handed_after(func: &MirFunction, i: usize) -> Vec<ValueId> {
    let mut out = Vec::new();
    for j in (i + 1..func.ops.len()).take_while(|j| func.call_moves.contains(j)) {
        crate::mir_ops::op_values(&func.ops[j], &mut out);
    }
    out
}

#[cfg(test)]
mod handed_dispatch_tests {
    use super::*;

    #[test]
    fn a_keyless_handed_signature_is_refused() {
        let i = NativeSigKind::I64;
        assert_eq!(demand_handed_dispatch(&[i], &[true], Some(i)), None);
        let key = demand_handed_dispatch(&[NativeSigKind::Str], &[true], Some(i)).expect("a handed string has a key");
        assert_eq!(Some(key), sig_key(&[NativeSigKind::Str], &[true], Some(i)));
    }
}
