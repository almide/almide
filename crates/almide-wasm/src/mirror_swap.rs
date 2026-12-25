use std::collections::HashMap;

use almide_ir::{BinOp, IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::int_range::Range;
use crate::*;

const MOST_HELD: u32 = 4;

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(e.kind, IrExprKind::Var { id } if id == v)
}

fn element(e: &IrExpr) -> Option<(VarId, VarId)> {
    let IrExprKind::IndexAccess { object, index } = &e.kind else { return None };
    match (&object.kind, &index.kind) {
        (IrExprKind::Var { id: xs }, IrExprKind::Var { id: at }) => Some((*xs, *at)),
        _ => None,
    }
}

fn steps(s: &IrStmt, v: VarId, op: BinOp) -> bool {
    let IrStmtKind::Assign { var, value } = &s.kind else { return false };
    let IrExprKind::BinOp { op: found, left, right } = &value.kind else { return false };
    *var == v && *found == op && is_var(left, v) && matches!(right.kind, IrExprKind::LitInt { value: 1 })
}

pub(crate) fn mirror_swap(cond: &IrExpr, body: &[IrStmt]) -> Option<(VarId, VarId, VarId)> {
    let IrExprKind::BinOp { op: BinOp::Lt, left, right } = &cond.kind else { return None };
    let (IrExprKind::Var { id: lo }, IrExprKind::Var { id: hi }) = (&left.kind, &right.kind) else { return None };
    let (lo, hi) = (*lo, *hi);
    let [hold, front, back, up, down] = body else { return None };
    let IrStmtKind::Bind { var: held, value, .. } = &hold.kind else { return None };
    let (xs, first) = element(value)?;
    let IrStmtKind::IndexAssign { target: a, index: ai, value: av } = &front.kind else { return None };
    let IrStmtKind::IndexAssign { target: b, index: bi, value: bv } = &back.kind else { return None };
    let shape = lo != hi
        && first == lo
        && *a == xs
        && is_var(ai, lo)
        && element(av) == Some((xs, hi))
        && *b == xs
        && is_var(bi, hi)
        && is_var(bv, *held)
        && steps(up, lo, BinOp::AddInt)
        && steps(down, hi, BinOp::SubInt);
    shape.then_some((xs, lo, hi))
}

pub(crate) fn swapped_from_zero(before: &[IrStmt], walk: &IrExpr) -> Option<VarId> {
    let IrExprKind::While { cond, body } = &walk.kind else { return None };
    let (xs, lo, hi) = mirror_swap(cond, body)?;
    let [.., low, high] = before else { return None };
    let zero = matches!(&low.kind, IrStmtKind::Bind { var, value, .. } if *var == lo && matches!(value.kind, IrExprKind::LitInt { value: 0 }));
    let end = matches!(&high.kind, IrStmtKind::Bind { var, value, .. } if *var == hi && matches!(value.kind, IrExprKind::Var { .. }));
    (zero && end).then_some(xs)
}

pub(crate) fn element_copy(var: VarId, body: &[IrStmt]) -> Option<(VarId, VarId)> {
    let [IrStmt { kind: IrStmtKind::IndexAssign { target, index, value }, .. }] = body else { return None };
    let (src, at) = element(value)?;
    (is_var(index, var) && at == var && *target != src).then_some((*target, src))
}

pub(crate) fn shift_down(var: VarId, body: &[IrStmt]) -> Option<VarId> {
    let [IrStmt { kind: IrStmtKind::IndexAssign { target, index, value }, .. }] = body else { return None };
    let IrExprKind::IndexAccess { object, index: next } = &value.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::AddInt, left, right } = &next.kind else { return None };
    let one_on = is_var(left, var) && matches!(right.kind, IrExprKind::LitInt { value: 1 });
    (is_var(index, var) && is_var(object, *target) && one_on).then_some(*target)
}

impl Emitter<'_> {
    fn plain_slots(&self, xs: VarId) -> Option<(u32, crate::ETy)> {
        let &(idx, SliceTy::List(h)) = self.locals.get(&xs)? else { return None };
        let el = self.types.el(h);
        (!self.metered && self.hold_i32_depth + MOST_HELD <= crate::emitter::HOLD_I32_POOL / 2 && !self.cells.contains(&xs) && el.slot_size() == 8 && !self.elem_is_handle(el)).then_some((idx, h))
    }

    fn judged_block(&mut self, xs: VarId, h: crate::ETy, block: u32) {
        let cow = self.cow_fn_of(SliceTy::List(h));
        let rebound = self.emit_local_cow(xs, cow, block);
        self.witness_local_cow(xs, rebound);
    }

    pub(crate) fn runs_before_rounds(
        &mut self,
        (var, tuple): (VarId, Option<&[VarId]>),
        rounds: &IrExpr,
        (at, stop): (u32, u32),
        body: &[IrStmt],
    ) -> Result<bool, EmitError> {
        let from_zero = matches!(&rounds.kind, IrExprKind::Range { start, inclusive: false, .. } if matches!(start.kind, IrExprKind::LitInt { value: 0 }));
        if !from_zero || tuple.is_some() {
            return Ok(false);
        }
        Ok(self.copy_prefix(var, at, stop, body)? || self.shift_prefix(var, at, stop, body)?)
    }

    fn copy_prefix(&mut self, var: VarId, at: u32, stop: u32, body: &[IrStmt]) -> Result<bool, EmitError> {
        let Some((dst, src)) = element_copy(var, body) else { return Ok(false) };
        let (Some((_, h)), Some((from, g))) = (self.plain_slots(dst), self.plain_slots(src)) else { return Ok(false) };
        if h != g {
            return Ok(false);
        }
        let (to, p) = (self.hold_i32()?, self.hold_i32()?);
        let (q, end) = (self.hold_i32()?, self.hold_i32()?);
        self.f.instructions().local_get(stop).i64_const(2).i64_ge_s().if_(BlockType::Empty);
        self.judged_block(dst, h, to);
        let slot = slot_memarg(0);
        let mut i = self.f.instructions();
        i.local_get(stop).i64_const(2).i64_ge_u();
        for list in [to, from] {
            i.local_get(stop).local_get(list).i32_load(len_memarg()).i32_const(3).i32_shr_u().i64_extend_i32_u().i64_le_u().i32_and();
        }
        let _ = i;
        crate::witness::bounds::run(crate::witness::bounds::Run::Copy, self.f);
        let mut i = self.f.instructions();
        i.if_(BlockType::Empty);
        i.local_get(to).local_set(p).local_get(from).local_set(q);
        i.local_get(to).local_get(stop).i32_wrap_i64().i32_const(-2).i32_and().i32_const(3).i32_shl().i32_add().local_set(end);
        i.loop_(BlockType::Empty);
        i.local_get(p).local_get(q).v128_load(slot).v128_store(slot);
        i.local_get(q).i32_const(16).i32_add().local_set(q);
        i.local_get(p).i32_const(16).i32_add().local_tee(p).local_get(end).i32_lt_u().br_if(0).end();
        i.local_get(stop).i64_const(-2).i64_and().local_set(at);
        i.end().end();
        let _ = i;
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(true)
    }

    fn shift_prefix(&mut self, var: VarId, at: u32, stop: u32, body: &[IrStmt]) -> Result<bool, EmitError> {
        let Some(xs) = shift_down(var, body) else { return Ok(false) };
        let Some((_, h)) = self.plain_slots(xs) else { return Ok(false) };
        let (block, p, end) = (self.hold_i32()?, self.hold_i32()?, self.hold_i32()?);
        self.f.instructions().local_get(stop).i64_const(1).i64_ge_s().if_(BlockType::Empty);
        self.judged_block(xs, h, block);
        let mut i = self.f.instructions();
        i.local_get(stop).i64_const(1).i64_ge_u();
        i.local_get(stop).local_get(block).i32_load(len_memarg()).i32_const(3).i32_shr_u().i64_extend_i32_u().i64_lt_u().i32_and();
        let _ = i;
        crate::witness::bounds::run(crate::witness::bounds::Run::Shift, self.f);
        let mut i = self.f.instructions();
        i.if_(BlockType::Empty);
        i.local_get(block).local_set(p);
        i.local_get(block).local_get(stop).i32_wrap_i64().i32_const(3).i32_shl().i32_add().local_set(end);
        i.loop_(BlockType::Empty);
        i.local_get(p).local_get(p).i64_load(slot_memarg(8)).i64_store(slot_memarg(0));
        i.local_get(p).i32_const(8).i32_add().local_tee(p).local_get(end).i32_lt_u().br_if(0).end();
        i.local_get(stop).local_set(at);
        i.end().end();
        let _ = i;
        for _ in 0..3 {
            self.release_i32();
        }
        Ok(true)
    }

    pub(crate) fn try_mirror_swap(&mut self, cond: &IrExpr, body: &[IrStmt], entry: &HashMap<VarId, Range>) -> Result<bool, EmitError> {
        let Some((xs, lo, hi)) = mirror_swap(cond, body) else { return Ok(false) };
        if [lo, hi].iter().any(|v| self.cells.contains(v)) {
            return Ok(false);
        }
        let (Some((_, h)), Some(&(l, INT)), Some(&(r, INT))) = (self.plain_slots(xs), self.locals.get(&lo), self.locals.get(&hi))
        else {
            return Ok(false);
        };
        let from_zero = entry.get(&lo) == Some(&(0, 0));
        let block = self.hold_i32()?;
        let (p, q) = (self.hold_i32()?, self.hold_i32()?);
        let t = self.hold_i64()?;
        let msg = self.pool.intern("index out of bounds");
        self.f.instructions().local_get(l).local_get(r).i64_lt_s().if_(BlockType::Empty);
        self.judged_block(xs, h, block);
        let mut i = self.f.instructions();
        if !from_zero {
            i.local_get(l).local_get(r).i64_ge_u();
        }
        i.local_get(r).local_get(block).i32_load(len_memarg()).i32_const(3).i32_shr_u().i64_extend_i32_u().i64_ge_u();
        if !from_zero {
            i.i32_or();
        }
        let _ = i;
        crate::witness::bounds::run(crate::witness::bounds::Run::Swap, self.f);
        self.f.instructions().if_(BlockType::Empty).i32_const(msg as i32);
        self.emit_error_frame_abort();
        self.witness_abort_site();
        let slot = slot_memarg(0);
        let mut i = self.f.instructions();
        i.end();
        i.local_get(block).local_get(r).i32_wrap_i64().i32_const(3).i32_shl().i32_add().local_set(q);
        i.local_get(block);
        if !from_zero {
            i.local_get(l).i32_wrap_i64().i32_const(3).i32_shl().i32_add();
        }
        i.local_set(p);
        i.loop_(BlockType::Empty);
        i.local_get(p).i64_load(slot).local_set(t);
        i.local_get(p).local_get(q).i64_load(slot).i64_store(slot);
        i.local_get(q).local_get(t).i64_store(slot);
        i.local_get(p).i32_const(8).i32_add().local_tee(p);
        i.local_get(q).i32_const(8).i32_sub().local_tee(q);
        i.i32_lt_u().br_if(0).end();
        i.local_get(r).local_get(l).i64_sub().i64_const(1).i64_add().i64_const(1).i64_shr_u().local_set(t);
        i.local_get(l).local_get(t).i64_add().local_set(l);
        i.local_get(r).local_get(t).i64_sub().local_set(r);
        i.end();
        let _ = i;
        self.release_i64();
        for _ in 0..3 {
            self.release_i32();
        }
        Ok(true)
    }
}
