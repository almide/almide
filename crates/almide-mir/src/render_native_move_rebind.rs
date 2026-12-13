use crate::{MirFunction, Op, ValueId};

pub(super) fn rebound_before_read(func: &MirFunction, at: usize, src: ValueId, inout: bool) -> bool {
    let mut depth = 0usize;
    let mut reads = Vec::new();
    for op in &func.ops[at + 1..] {
        match op {
            Op::IfThen { .. } | Op::LoopStart => depth += 1,
            Op::EndIf { .. } | Op::LoopEnd | Op::Else { .. } if depth == 0 => return false,
            Op::EndIf { .. } | Op::LoopEnd => depth -= 1,
            Op::Return { .. } if inout => return false,
            Op::Consume { v } | Op::Borrow { v } if inout && *v == src => return false,
            _ => {}
        }
        if depth == 0 {
            if let Op::SetLocal { local, src: s } = op {
                if *local == src {
                    return *s != src;
                }
            }
        }
        if super::bookkeeping(op) {
            continue;
        }
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        if reads.contains(&src) {
            return false;
        }
    }
    false
}
