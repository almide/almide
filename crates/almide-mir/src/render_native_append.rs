use crate::render_native::{as_str_arg, var, NTy};
use crate::{CallArg, MirFunction, Op, ValueId};
use std::collections::BTreeMap;

pub(crate) fn self_append_window(func: &MirFunction, i: usize) -> Option<(ValueId, ValueId, ValueId)> {
    let [Op::CallFn { dst: Some(d), name, args, .. }, drop, Op::SetLocal { local, src }] = func.ops.get(i..i + 3)? else {
        return None;
    };
    let v = list_drop_of(drop)?;
    let [CallArg::Handle(s), CallArg::Handle(x)] = args.as_slice() else {
        return None;
    };
    let concat = name == "__str_concat" || crate::native_list_ops::is_list_concat(name);
    (concat && v == s && local == s && src == d && x != s).then_some((*s, *x, *d))
}

fn list_drop_of(op: &Op) -> Option<&ValueId> {
    match op {
        Op::Drop { v } | Op::DropListStr { v } | Op::DropListListStr { v } | Op::DropVariant { v, .. } => Some(v),
        _ => None,
    }
}

pub(crate) fn str_self_append(func: &MirFunction, i: usize, tys: &BTreeMap<ValueId, NTy>) -> Option<String> {
    let (s, x, d) = self_append_window(func, i)?;
    let (s, x, d) = (&s, &x, &d);
    if tys.get(s) != Some(&NTy::Str) || func.ret == Some(*d) || touches(func, *d) != 2 {
        return None;
    }
    let xt = *tys.get(x)?;
    matches!(xt, NTy::Str | NTy::StrRef).then(|| format!("{}.push_str({});", var(*s), as_str_arg(&var(*x), xt)))
}

pub(crate) fn touches(func: &MirFunction, v: ValueId) -> usize {
    let mut vals = Vec::new();
    for op in &func.ops {
        crate::mir_ops::op_values(op, &mut vals);
    }
    vals.iter().filter(|&&w| w == v).count()
}

pub(crate) fn list_self_append(
    func: &MirFunction,
    i: usize,
    tys: &BTreeMap<ValueId, NTy>,
    borrow_arms: &std::collections::BTreeSet<ValueId>,
) -> Option<String> {
    let (s, x, d) = self_append_window(func, i)?;
    let st = *tys.get(&s)?;
    if !matches!(st, NTy::Vec | NTy::VecStr | NTy::Rec(_)) || func.ret == Some(d) || touches(func, d) != 2 {
        return None;
    }
    let (_, own) = crate::native_list_ops::as_slice(&var(s), st)?;
    let xt = *tys.get(&x)?;
    let (xs, x_own) = crate::native_list_ops::as_slice(&var(x), xt)?;
    if own != x_own {
        return None;
    }
    if st == NTy::Vec && crate::render_native_move::is_stack_single(x) {
        return Some(format!("{}.push({}[0]);", var(s), var(x)));
    }
    if xt == st && !crate::render_native_move::is_stack_lit(x) && crate::render_native_move::last_use(func, i, x, xt, borrow_arms) {
        return Some(format!("{}.append(&mut {});", var(s), var(x)));
    }
    Some(format!("{}.extend_from_slice({xs});", var(s)))
}

pub(crate) fn list_push(func: &MirFunction, i: usize, tys: &BTreeMap<ValueId, NTy>) -> Option<String> {
    if crate::render_native_move::drill_no_moves() {
        return None;
    }
    let Op::ListLit { dst: lit, elems } = func.ops.get(i)? else {
        return None;
    };
    let (s, x, d) = self_append_window(func, i + 1)?;
    if x != *lit || tys.get(&s) != Some(&NTy::Vec) || func.ret == Some(d) || touches(func, d) != 2 {
        return None;
    }
    if elems.is_empty() || !elems.iter().all(|e| tys.get(e) == Some(&NTy::I64)) || elems.contains(&s) {
        return None;
    }
    let mut vals = Vec::new();
    for op in func.ops.iter().filter(|op| !crate::render_native_move::bookkeeping(op)) {
        crate::mir_ops::op_values(op, &mut vals);
    }
    if vals.iter().filter(|&&w| w == *lit).count() != 2 || func.ret == Some(*lit) {
        return None;
    }
    Some(match elems.as_slice() {
        [e] => format!("{}.push({});", var(s), var(*e)),
        many => format!(
            "{}.extend_from_slice(&[{}]);",
            var(s),
            many.iter().map(|e| var(*e)).collect::<Vec<_>>().join(", ")
        ),
    })
}
