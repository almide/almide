fn owned_of_ref(t: NTy) -> NTy {
    match t {
        NTy::StrRef => NTy::Str,
        NTy::VecRef => NTy::Vec,
        NTy::RecRef(j) => NTy::Rec(j),
        _ => NTy::VecStr,
    }
}

fn unread_copy(func: &MirFunction, at: usize, dst: ValueId) -> bool {
    let mut vs = Vec::new();
    func.ret != Some(dst)
        && func.ops.iter().enumerate().all(|(j, op)| {
            if j == at {
                return true;
            }
            vs.clear();
            crate::mir_ops::op_values(op, &mut vs);
            !vs.contains(&dst) || crate::native_move_params::is_release(op, dst)
        })
}
