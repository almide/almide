use almide_ir::IrExpr;
use wasm_encoder::ValType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn tail_str_append_arg(
        &mut self,
        k: usize,
        a: &IrExpr,
        want: SliceTy,
        self_tail: bool,
    ) -> Result<bool, EmitError> {
        if !self_tail || self.metered || !self.tail_release_allowed || want != STR {
            return Ok(false);
        }
        let Some((left, right)) = crate::stmts_append::concat_operands(a, almide_ir::BinOp::ConcatStr)
        else {
            return Ok(false);
        };
        let IrExprKind::Var { id } = &left.kind else { return Ok(false) };
        if self.cells.contains(id) {
            return Ok(false);
        }
        let Some(&(idx, SliceTy::Scalar(Scalar::Str))) = self.locals.get(id) else {
            return Ok(false);
        };
        if idx != k as u32 || !self.rc_frame_params.contains(&idx) {
            return Ok(false);
        }
        self.f.instructions().local_get(idx);
        self.lower(right, Some(STR))?;
        let release = self.hold_owned_operand(right)?;
        self.f.instructions().call(F_STR_APPEND);
        self.release_owned_operand(release);
        self.witness_arg_moved(left, want);
        self.tail_consumed.insert(idx);
        Ok(true)
    }

    pub(crate) fn tail_list_append_arg(
        &mut self,
        k: usize,
        a: &IrExpr,
        want: SliceTy,
        self_tail: bool,
    ) -> Result<bool, EmitError> {
        if !self_tail || self.metered || !self.tail_release_allowed {
            return Ok(false);
        }
        let SliceTy::List(h) = want else { return Ok(false) };
        let Some((left, right)) = crate::stmts_append::concat_operands(a, almide_ir::BinOp::ConcatList)
        else {
            return Ok(false);
        };
        let IrExprKind::Var { id } = &left.kind else { return Ok(false) };
        if self.cells.contains(id) {
            return Ok(false);
        }
        let Some(&(idx, SliceTy::List(lh))) = self.locals.get(id) else { return Ok(false) };
        if lh != h || idx != k as u32 || !self.rc_frame_params.contains(&idx) {
            return Ok(false);
        }
        let IrExprKind::List { elements } = &right.kind else { return Ok(false) };
        let [elem] = &elements[..] else { return Ok(false) };
        let el = self.types.el(h);
        let cow = self.cow_fn_of(SliceTy::List(h));
        self.f.instructions().local_get(idx).call(cow);
        self.lower(elem, Some(el))?;
        if el.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        self.rc_share_guard(elem, el);
        self.witness_store(elem, el);
        let push = if el.slot_size() == 8 { F_LIST_PUSH_8 } else { F_LIST_PUSH_4 };
        self.f.instructions().call(push);
        self.witness_arg_moved(left, want);
        self.tail_consumed.insert(idx);
        Ok(true)
    }

    pub(crate) fn tail_list_prepend_arg(
        &mut self,
        k: usize,
        a: &IrExpr,
        want: SliceTy,
        self_tail: bool,
    ) -> Result<bool, EmitError> {
        if !self_tail || self.metered || !self.tail_release_allowed {
            return Ok(false);
        }
        let SliceTy::List(h) = want else { return Ok(false) };
        let Some((left, right)) = prepend_operands(a) else { return Ok(false) };
        let IrExprKind::Var { id } = &right.kind else { return Ok(false) };
        if self.cells.contains(id) {
            return Ok(false);
        }
        let Some(&(idx, SliceTy::List(lh))) = self.locals.get(id) else { return Ok(false) };
        if lh != h || idx != k as u32 || !self.rc_frame_params.contains(&idx) {
            return Ok(false);
        }
        let IrExprKind::List { elements } = &left.kind else { return Ok(false) };
        let [elem] = &elements[..] else { return Ok(false) };
        let el = self.types.el(h);
        let stride = el.slot_size();
        let cow = self.cow_fn_of(SliceTy::List(h));
        self.f.instructions().local_get(idx).call(cow);
        self.lower(elem, Some(el))?;
        if el.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        self.rc_share_guard(elem, el);
        self.witness_store(elem, el);
        let push = if stride == 8 { F_LIST_PUSH_8 } else { F_LIST_PUSH_4 };
        self.f.instructions().call(push);
        self.shift_pushed_to_front(stride)?;
        self.witness_arg_moved(right, want);
        self.tail_consumed.insert(idx);
        Ok(true)
    }

    pub(crate) fn shift_pushed_to_front(&mut self, stride: u32) -> Result<(), EmitError> {
        let blk = self.hold_i32()?;
        let last = self.hold_i32()?;
        let v = if stride == 8 { self.hold_i64()? } else { self.hold_i32()? };
        let payload = almide_layout::PAYLOAD as i32;
        let mut i = self.f.instructions();
        i.local_set(blk);
        i.local_get(blk).i32_load(len_memarg()).i32_const(stride as i32).i32_sub().local_set(last);
        i.local_get(blk).local_get(last).i32_add();
        if stride == 8 { i.i64_load(slot_memarg(0)) } else { i.i32_load(slot_memarg(0)) };
        i.local_set(v);
        i.local_get(blk).i32_const(payload + stride as i32).i32_add();
        i.local_get(blk).i32_const(payload).i32_add();
        i.local_get(last);
        i.memory_copy(0, 0);
        i.local_get(blk).local_get(v);
        if stride == 8 { i.i64_store(slot_memarg(0)) } else { i.i32_store(slot_memarg(0)) };
        i.local_get(blk);
        if stride == 8 { self.release_i64() } else { self.release_i32() };
        self.release_i32();
        self.release_i32();
        Ok(())
    }
}

pub(crate) fn grown_param_is_read_later(a: &IrExpr, later: &[IrExpr]) -> bool {
    use almide_ir::BinOp::{ConcatList, ConcatStr};
    let append = |op| crate::stmts_append::concat_operands(a, op).map(|(left, _)| left);
    let grown = [append(ConcatStr), append(ConcatList), prepend_operands(a).map(|(_, right)| right)];
    grown.into_iter().flatten().any(|g| match &g.kind {
        IrExprKind::Var { id } => later.iter().any(|o| crate::rc_ownership::rc_mentions_var(o, *id)),
        _ => false,
    })
}

pub(crate) fn prepend_operands(a: &IrExpr) -> Option<(&IrExpr, &IrExpr)> {
    let op = almide_ir::BinOp::ConcatList;
    match &a.kind {
        IrExprKind::BinOp { op: o, left, right } if *o == op => Some((left, right)),
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.len() == 1 => {
            let almide_ir::IrStmtKind::Bind { var: t, value: bound, .. } = &stmts[0].kind else { return None };
            let IrExprKind::BinOp { op: o, left, right } = &tail.kind else { return None };
            if *o != op || !matches!(&left.kind, IrExprKind::Var { id } if id == t) {
                return None;
            }
            Some((bound, right))
        }
        _ => None,
    }
}
