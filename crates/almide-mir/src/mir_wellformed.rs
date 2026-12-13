use std::collections::HashSet;

use crate::mir_ops::{defined_value, op_reads, op_values};
use crate::{MirFunction, Op, ValueId};

pub(crate) fn check_def_before_use(func: &MirFunction) -> Result<(), String> {
    let mut defined: HashSet<ValueId> = func.params.iter().map(|p| p.value).collect();
    let mut reads: Vec<ValueId> = Vec::new();
    let mut values: Vec<ValueId> = Vec::new();
    for (i, op) in func.ops.iter().enumerate() {
        reads.clear();
        values.clear();
        op_reads(op, &mut reads);
        op_values(op, &mut values);
        let mut partition: Vec<ValueId> = defined_value(op).into_iter().collect();
        partition.extend(reads.iter().copied());
        let mut sorted_partition = partition.clone();
        let mut sorted_values = values.clone();
        sorted_partition.sort_unstable();
        sorted_values.sort_unstable();
        if sorted_partition != sorted_values {
            return Err(format!(
                "INTERNAL mir-wellformed: op {i} ({op:?}) in `{}`: defines+reads {:?} \
                 does not partition op_values {:?}",
                func.name, partition, values
            ));
        }
        for r in &reads {
            if !defined.contains(r) {
                return Err(format!(
                    "INTERNAL mir-wellformed: op {i} ({op:?}) in `{}` reads {:?} \
                     before any definition",
                    func.name, r
                ));
            }
        }
        if let Some(d) = defined_value(op) {
            defined.insert(d);
        }
        let _ = matches!(op, Op::SetLocal { .. });
    }
    if let Some(r) = func.ret {
        if !defined.contains(&r) {
            return Err(format!(
                "INTERNAL mir-wellformed: `{}` returns {:?}, which no op defines",
                func.name, r
            ));
        }
    }
    Ok(())
}

pub(crate) fn check_return_terminal(func: &MirFunction) -> Result<(), String> {
    struct Fr {
        then_returned: bool,
        in_else: bool,
    }
    let mut stack: Vec<Fr> = Vec::new();
    let mut prev_was_return = false;
    for (i, op) in func.ops.iter().enumerate() {
        if prev_was_return && !matches!(op, Op::Else { .. } | Op::EndIf { .. }) {
            return Err(format!(
                "INTERNAL mir-wellformed: op {i} ({op:?}) in `{}` follows a `Return` \
                 inside the same arm — `Return` is terminal",
                func.name
            ));
        }
        match op {
            Op::Return { val } => {
                if stack.is_empty() {
                    return Err(format!(
                        "INTERNAL mir-wellformed: op {i} in `{}` is a top-level `Return` \
                         — the tail already returns; `Return` must sit inside an `IfThen` arm",
                        func.name
                    ));
                }
                if val.is_some() != func.ret.is_some() {
                    return Err(format!(
                        "INTERNAL mir-wellformed: op {i} in `{}`: `Return` value presence \
                         ({val:?}) does not match the fn's ret ({:?})",
                        func.name, func.ret
                    ));
                }
                prev_was_return = true;
                continue;
            }
            Op::IfThen { .. } => stack.push(Fr { then_returned: false, in_else: false }),
            Op::Else { .. } => {
                if let Some(fr) = stack.last_mut() {
                    fr.then_returned = prev_was_return;
                    fr.in_else = true;
                }
            }
            Op::EndIf { .. } => {
                if let Some(fr) = stack.pop() {
                    let then_returned = fr.then_returned || (prev_was_return && !fr.in_else);
                    let else_returned = prev_was_return && fr.in_else;
                    if then_returned && else_returned {
                        return Err(format!(
                            "INTERNAL mir-wellformed: op {i} in `{}`: both arms of one \
                             `IfThen` end in `Return` — lower the both-return shape as \
                             the ordinary tail instead",
                            func.name
                        ));
                    }
                }
            }
            _ => {}
        }
        prev_was_return = false;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_def_before_use;
    use crate::{MirFunction, Op, ValueId};

    fn func(ops: Vec<Op>, ret: Option<ValueId>) -> MirFunction {
        MirFunction {
            name: "negctl".to_string(),
            ops,
            ret,
            ..MirFunction::default()
        }
    }

    #[test]
    fn well_formed_function_passes() {
        let f = func(
            vec![
                Op::Const { dst: ValueId(0) },
                Op::Dup { dst: ValueId(1), src: ValueId(0) },
            ],
            Some(ValueId(1)),
        );
        assert_eq!(check_def_before_use(&f), Ok(()));
    }

    #[test]
    fn a_dynamic_charge_reads_its_operand() {
        let f = func(
            vec![
                Op::Const { dst: ValueId(0) },
                Op::ChargeDyn { site: 0, src: ValueId(0) },
            ],
            Some(ValueId(0)),
        );
        assert_eq!(check_def_before_use(&f), Ok(()));
    }

    #[test]
    fn read_before_definition_is_a_named_wall() {
        let f = func(vec![Op::Dup { dst: ValueId(1), src: ValueId(0) }], None);
        let err = check_def_before_use(&f).expect_err("undefined read must be rejected");
        assert!(
            err.contains("INTERNAL mir-wellformed") && err.contains("before any definition"),
            "wall must be named and cite the violation, got: {err}"
        );
    }

    #[test]
    fn undefined_return_value_is_a_named_wall() {
        let f = func(vec![Op::Const { dst: ValueId(0) }], Some(ValueId(9)));
        let err = check_def_before_use(&f).expect_err("undefined return must be rejected");
        assert!(
            err.contains("INTERNAL mir-wellformed") && err.contains("no op defines"),
            "wall must be named and cite the violation, got: {err}"
        );
    }
}

pub(crate) fn aborts_before_arm_end(ops: &[Op], at: usize) -> bool {
    if !matches!(ops.get(at), Some(Op::Prim {
        kind: crate::PrimKind::Die | crate::PrimKind::ProcExit, dst: None, ..
    })) || !matches!(ops.get(at + 1), Some(Op::Else { val: None } | Op::EndIf { val: None })) {
        return false;
    }
    let mut depth = 0;
    for op in ops[..at].iter().rev() {
        match op {
            Op::EndIf { .. } => depth += 1,
            Op::IfThen { dst, .. } if depth == 0 => return dst.is_some(),
            Op::IfThen { .. } => depth -= 1,
            _ => {}
        }
    }
    false
}
