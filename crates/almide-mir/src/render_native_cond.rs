use crate::{IntOp, MirFunction, Op, PrimKind, ValueId};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static COND_CMPS: RefCell<BTreeSet<ValueId>> = const { RefCell::new(BTreeSet::new()) };
}

fn is_cmp_int_op(op: &IntOp) -> bool {
    matches!(
        op,
        IntOp::Eq
            | IntOp::Ne
            | IntOp::Lt
            | IntOp::Le
            | IntOp::Gt
            | IntOp::Ge
    )
}

fn cmp_def(op: &Op) -> Option<ValueId> {
    match op {
        Op::IntBinOp { dst, op, .. } if is_cmp_int_op(op) => Some(*dst),
        Op::Prim { kind: PrimKind::FloatCmp(_), dst: Some(d), args } if args.len() == 2 => Some(*d),
        _ => None,
    }
}

pub(crate) fn set_cond_cmps(func: &MirFunction) {
    let drill = almide_base::env::flag("ALMIDE_NATIVE_DRILL_COND_I64");
    let mut seen: BTreeMap<ValueId, (u32, u32, bool)> = BTreeMap::new();
    let mut vals = Vec::new();
    for op in &func.ops {
        if crate::render_native_move::bookkeeping(op) {
            continue;
        }
        let def = cmp_def(op);
        let cond = match op {
            Op::IfThen { cond, .. } | Op::LoopBreakUnless { cond } => Some(*cond),
            _ => None,
        };
        vals.clear();
        crate::mir_ops::op_values(op, &mut vals);
        for v in &vals {
            let e = seen.entry(*v).or_default();
            if Some(*v) == def {
                e.0 += 1;
            } else if Some(*v) == cond {
                e.1 += 1;
            } else {
                e.2 = true;
            }
        }
    }
    let cmps: BTreeSet<ValueId> = seen
        .into_iter()
        .filter(|(v, (defs, conds, other))| !drill && *defs == 1 && *conds >= 1 && !*other && func.ret != Some(*v))
        .map(|(v, _)| v)
        .collect();
    COND_CMPS.with(|m| *m.borrow_mut() = cmps);
}

pub(crate) fn is_cond_cmp(v: ValueId) -> bool {
    COND_CMPS.with(|m| m.borrow().contains(&v))
}

pub(crate) fn bind(d: ValueId, expr: &str) -> String {
    if is_cond_cmp(d) {
        format!("let {}: bool = {expr};", crate::render_native::var(d))
    } else {
        format!("let mut {}: i64 = ({expr}) as i64;", crate::render_native::var(d))
    }
}

pub(crate) fn truthy(cond: ValueId) -> String {
    if is_cond_cmp(cond) {
        crate::render_native::var(cond)
    } else {
        format!("{} != 0", crate::render_native::var(cond))
    }
}

pub(crate) fn falsy(cond: ValueId) -> String {
    if is_cond_cmp(cond) {
        format!("!{}", crate::render_native::var(cond))
    } else {
        format!("{} == 0", crate::render_native::var(cond))
    }
}
