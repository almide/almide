use almide_ir::{IrExpr, IrExprKind};
use wasm_encoder::ValType;

use crate::emitter::Emitter;
use crate::*;

fn single_literal(e: &IrExpr) -> Option<&IrExpr> {
    match &e.kind {
        IrExprKind::List { elements } if elements.len() == 1 => elements.first(),
        _ => None,
    }
}

impl Emitter<'_> {
    pub(crate) fn try_concat_dying(&mut self, e: &IrExpr) -> Result<Option<SliceTy>, EmitError> {
        if self.metered || !matches!(e.kind, IrExprKind::BinOp { .. } | IrExprKind::Block { .. }) {
            return Ok(None);
        }
        if let Some(t) = self.try_concat_taken(e)? {
            return Ok(Some(t));
        }
        if let Some(t) = self.try_str_concat_dying(e)? {
            return Ok(Some(t));
        }
        let is_var = |e: &IrExpr| matches!(e.kind, IrExprKind::Var { .. });
        let shape = match crate::stmts_append::concat_operands(e, almide_ir::BinOp::ConcatList) {
            Some((l, r)) if is_var(l) && single_literal(r).is_some() => Some((l, r, false)),
            _ => match crate::tail_append::prepend_operands(e) {
                Some((l, r)) if is_var(r) && single_literal(l).is_some() => Some((r, l, true)),
                _ => None,
            },
        };
        let Some((read, lit, front)) = shape else { return Ok(None) };
        let Some(elem) = single_literal(lit) else { return Ok(None) };
        if !self.owned_call_marks.is_dying(read) {
            return Ok(None);
        }
        let Some((id, idx, ty)) = self.dying_local(read) else { return Ok(None) };
        let SliceTy::List(h) = ty else { return Ok(None) };
        if crate::rc_ownership::rc_mentions_var(elem, id) {
            return Ok(None);
        }
        self.in_tail = false;
        let el = self.types.el(h);
        let cow = self.cow_fn_of(ty);
        self.f.instructions().local_get(idx);
        self.empty_dying(id, idx);
        self.f.instructions().call(cow);
        self.lower(elem, Some(el))?;
        if el.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        self.rc_share_guard(elem, el);
        self.witness_store(elem, el);
        let push = if el.slot_size() == 8 { F_LIST_PUSH_8 } else { F_LIST_PUSH_4 };
        self.f.instructions().call(push);
        if front {
            self.shift_pushed_to_front(el.slot_size())?;
        }
        Ok(Some(ty))
    }
}

impl Emitter<'_> {
    fn try_str_concat_dying(&mut self, e: &IrExpr) -> Result<Option<SliceTy>, EmitError> {
        let Some((read, right)) = crate::stmts_append::concat_operands(e, almide_ir::BinOp::ConcatStr) else {
            return Ok(None);
        };
        if !matches!(read.kind, IrExprKind::Var { .. }) || !self.owned_call_marks.is_dying(read) {
            return Ok(None);
        }
        let IrExprKind::Var { id: vid } = &read.kind else { return Ok(None) };
        if crate::rc_ownership::rc_mentions_var(right, *vid) {
            return Ok(None);
        }
        let Some((id, idx, ty)) = self.dying_local(read) else { return Ok(None) };
        if ty != STR {
            return Ok(None);
        }
        self.in_tail = false;
        self.f.instructions().local_get(idx);
        self.empty_dying(id, idx);
        self.append_owned_str(right)?;
        Ok(Some(STR))
    }

    fn try_concat_taken(&mut self, e: &IrExpr) -> Result<Option<SliceTy>, EmitError> {
        if let Some((left, right)) = crate::stmts_append::concat_operands(e, almide_ir::BinOp::ConcatStr)
            && self.owned_call_marks.has_take(left)
        {
            self.in_tail = false;
            let got = self.lower(left, Some(STR))?;
            if got != STR {
                return unsup("concat-taken:str");
            }
            self.append_owned_str(right)?;
            return Ok(Some(STR));
        }
        let Some((left, lit)) = crate::stmts_append::concat_operands(e, almide_ir::BinOp::ConcatList) else {
            return Ok(None);
        };
        let Some(elem) = single_literal(lit) else { return Ok(None) };
        if !self.owned_call_marks.has_take(left) {
            return Ok(None);
        }
        self.in_tail = false;
        let ty = self.lower(left, None)?;
        let SliceTy::List(h) = ty else { return unsup("concat-taken:list") };
        let el = self.types.el(h);
        let cow = self.cow_fn_of(ty);
        self.f.instructions().call(cow);
        self.lower(elem, Some(el))?;
        if el.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        self.rc_share_guard(elem, el);
        self.witness_store(elem, el);
        let push = if el.slot_size() == 8 { F_LIST_PUSH_8 } else { F_LIST_PUSH_4 };
        self.f.instructions().call(push);
        Ok(Some(ty))
    }

    fn append_owned_str(&mut self, right: &IrExpr) -> Result<(), EmitError> {
        self.lower(right, Some(STR))?;
        let release = self.hold_owned_operand(right)?;
        self.f.instructions().call(F_STR_APPEND);
        self.release_owned_operand(release);
        Ok(())
    }
}

pub(crate) fn concat_read(value: &IrExpr) -> Option<&IrExpr> {
    let is_var = |e: &IrExpr| matches!(e.kind, IrExprKind::Var { .. });
    match crate::stmts_append::concat_operands(value, almide_ir::BinOp::ConcatList) {
        Some((l, r)) if is_var(l) && single_literal(r).is_some() => Some(l),
        _ => match crate::tail_append::prepend_operands(value) {
            Some((l, r)) if is_var(r) && single_literal(l).is_some() => Some(r),
            _ => match crate::stmts_append::concat_operands(value, almide_ir::BinOp::ConcatStr) {
                Some((l, _)) if is_var(l) => Some(l),
                _ => None,
            },
        },
    }
}

pub(crate) fn taken_append_left(e: &IrExpr, b: almide_ir::VarId) -> Option<&IrExpr> {
    let is_field_of_b = |l: &IrExpr| matches!(&l.kind, IrExprKind::Member { object, .. } if matches!(object.kind, IrExprKind::Var { id } if id == b));
    if let Some((l, r)) = crate::stmts_append::concat_operands(e, almide_ir::BinOp::ConcatStr)
        && is_field_of_b(l)
        && !crate::rc_ownership::rc_mentions_var(r, b)
    {
        return Some(l);
    }
    let (l, r) = crate::stmts_append::concat_operands(e, almide_ir::BinOp::ConcatList)?;
    let x = single_literal(r)?;
    (is_field_of_b(l) && !crate::rc_ownership::rc_mentions_var(x, b)).then_some(l)
}
