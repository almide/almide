use crate::{MirFunction, Op, ValueId};

fn values(op: &Op) -> Vec<ValueId> {
    let mut out = Vec::new();
    crate::mir_ops::op_values(op, &mut out);
    out
}

fn release(op: &Op) -> bool {
    crate::render_native_move::bookkeeping(op)
        && !matches!(op, Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. })
        && values(op).len() == 1
}

fn owned_heap(f: &MirFunction, v: ValueId) -> bool {
    f.ops.iter().any(|op| match op {
        Op::Alloc { dst, repr, .. } => *dst == v && repr.is_heap(),
        Op::CallFn { dst, result, .. } | Op::CallIndirect { dst, result, .. } => {
            *dst == Some(v) && result.is_some_and(|r| r.is_heap())
        }
        Op::Dup { dst, .. } => *dst == v,
        _ => false,
    })
}

fn top_region(ops: &[Op], end: usize) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut els = None;
    for k in (0..=end).rev() {
        match ops[k] {
            Op::EndIf { .. } => depth += 1,
            Op::Else { .. } if depth == 1 => els = Some(k),
            Op::IfThen { .. } => {
                depth -= 1;
                if depth == 0 {
                    let open = ops[..k].iter().fold(0i32, |d, op| match op {
                        Op::IfThen { .. } | Op::LoopStart => d + 1,
                        Op::EndIf { .. } | Op::LoopEnd => d - 1,
                        _ => d,
                    });
                    return (open == 0).then_some(k).zip(els);
                }
            }
            _ => {}
        }
    }
    None
}

fn without_handover(arm: &[Op], v: ValueId) -> Vec<Op> {
    let mut out = arm.to_vec();
    if let Some(at) = out.iter().rposition(|op| values(op).contains(&v)) {
        if matches!(out[at], Op::Consume { v: c } if c == v) {
            out.remove(at);
        }
    }
    out
}

fn step(f: &MirFunction) -> Option<MirFunction> {
    let ret = f.ret?;
    let ops = &f.ops;
    let end = ops.iter().rposition(|op| !release(op))?;
    let Op::EndIf { val: Some(else_val) } = ops[end] else { return None };
    let (start, els) = top_region(ops, end)?;
    let (Op::IfThen { cond, dst: Some(join) }, Op::Else { val: Some(then_val) }) = (&ops[start], &ops[els]) else { return None };
    let tail = &ops[end + 1..];
    if *join != ret || tail.iter().any(|op| values(op).contains(join)) {
        return None;
    }
    let (then_arm, else_arm) = (&ops[start + 1..els], &ops[els + 1..end]);
    let regions = |arm: &[Op]| arm.iter().any(|op| matches!(op, Op::IfThen { .. } | Op::LoopStart | Op::Return { .. }));
    let then_leaves = match (regions(then_arm), regions(else_arm)) {
        (_, false) => false,
        (false, true) => true,
        (true, true) => return None,
    };
    let (leaving, leaving_val, staying, staying_val) =
        if then_leaves { (then_arm, *then_val, else_arm, else_val) } else { (else_arm, else_val, then_arm, *then_val) };
    if !owned_heap(f, leaving_val) {
        return None;
    }
    let mut out = ops[..start].to_vec();
    out.push(Op::IfThen { cond: *cond, dst: None });
    if !then_leaves {
        out.push(Op::Else { val: None });
    }
    out.extend(without_handover(leaving, leaving_val));
    out.extend(tail.iter().cloned());
    out.push(Op::Return { val: Some(leaving_val) });
    if then_leaves {
        out.push(Op::Else { val: None });
    }
    out.push(Op::EndIf { val: None });
    out.extend(without_handover(staying, staying_val));
    out.extend(tail.iter().cloned());
    Some(MirFunction { ops: out, ret: Some(staying_val), ..f.clone() })
}

pub(crate) fn unnest(func: &MirFunction) -> Option<MirFunction> {
    if !func.call_moves.is_empty() {
        return None;
    }
    let mut f = step(func)?;
    while let Some(next) = step(&f) {
        f = next;
    }
    crate::mir_wellformed::check_return_terminal(&f).is_ok().then_some(f)
}

#[cfg(test)]
#[path = "native_tail_unnest_test.rs"]
mod tests;
