use std::collections::HashSet;

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use wasm_encoder::{BlockType, MemArg};

use crate::arm::{ArgMode, Lowered};
use crate::emitter::Emitter;
use crate::*;

#[derive(Clone, Copy)]
struct RemoveFns {
    scan: u32,
    forget: Option<u32>,
    drop_map: u32,
    tomb: Option<(u32, u32)>,
}

pub(crate) fn tomb_vars_of(body: &IrExpr) -> HashSet<VarId> {
    struct Scan(HashSet<VarId>);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind {
                if module.as_str() == "list"
                    && func.as_str() == "fold"
                    && let Some(IrExprKind::Lambda { params, body, .. }) = args.get(2).map(|a| &a.kind)
                    && let Some(&(acc, _)) = params.first()
                    && !tail_removes_of(body, acc).is_empty()
                {
                    self.0.insert(acc);
                }
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Assign { var, value } = &s.kind
                && !tail_removes_of(value, *var).is_empty()
            {
                self.0.insert(*var);
            }
            walk_stmt(self, s);
        }
    }
    let mut s = Scan(HashSet::new());
    s.visit_expr(body);
    s.0
}

fn is_keyed_block(ty: &almide_types::types::Ty) -> bool {
    use almide_types::types::TypeConstructorId as C;
    matches!(ty, almide_types::types::Ty::Applied(C::Map | C::Set, _))
}

pub(crate) fn tail_removes_of(e: &IrExpr, var: VarId) -> Vec<*const IrExpr> {
    fn walk(e: &IrExpr, var: VarId, out: &mut Vec<*const IrExpr>) {
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Module { func, .. }, args, .. }
                if func.as_str() == "remove" && args.len() == 2 && is_keyed_block(&args[0].ty) =>
            {
                if matches!(args[0].kind, IrExprKind::Var { id } if id == var) {
                    out.push(&args[0] as *const IrExpr);
                }
            }
            IrExprKind::Block { expr: Some(tail), .. } => walk(tail, var, out),
            IrExprKind::If { then, else_, .. } => {
                walk(then, var, out);
                walk(else_, var, out);
            }
            IrExprKind::Match { arms, .. } => arms.iter().for_each(|a| walk(&a.body, var, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(e, var, &mut out);
    out
}

#[derive(Clone, Copy)]
pub(crate) struct RemoveHolds {
    pub(crate) mh: u32,
    pub(crate) eh: u32,
}

impl Emitter<'_> {
    fn map_remove_fns(&mut self, k: SliceTy, v: SliceTy) -> Result<RemoveFns, EmitError> {
        let scan = self.keyed_find(k)?;
        let forget = self.keyed_remove(k);
        let drop_map = self.dec_fn_of(SliceTy::Map(self.types.intern(k), self.types.intern(v)));
        Ok(RemoveFns { scan, forget, drop_map, tomb: None })
    }

    pub(crate) fn settle_tomb_read(&mut self, id: &VarId, ty: SliceTy) {
        if self.raw_map_read || !self.tomb_vars.contains(id) || self.cells.contains(id) {
            return;
        }
        let (k, koff, esz) = match ty {
            SliceTy::Map(kt, vt) => {
                let (k, v) = (self.types.el(kt), self.types.el(vt));
                let (koff, _, esz) = crate::collections::entry_layout(k, v);
                (k, koff, esz)
            }
            SliceTy::Set(h) => {
                let e = self.types.el(h);
                (e, 0, e.slot_size())
            }
            _ => return,
        };
        let Some(settle) = self.keyed_settle(k) else { return };
        self.f.instructions().i32_const(esz as i32).i32_const(koff as i32).i32_const(1).call(settle);
    }

    pub(crate) fn with_tomb_tail<T>(&mut self, var: VarId, e: &IrExpr, f: impl FnOnce(&mut Self) -> T) -> T {
        let marks: Vec<usize> = if self.tomb_vars.contains(&var) && !self.cells.contains(&var) {
            tail_removes_of(e, var).into_iter().map(|p| p as usize).collect()
        } else {
            Vec::new()
        };
        for m in &marks {
            self.tomb_tail.insert(*m);
        }
        let got = f(self);
        for m in &marks {
            self.tomb_tail.remove(m);
        }
        got
    }

    fn hole_lane(&self, m: &IrExpr, dying: Option<(VarId, u32, SliceTy)>) -> bool {
        dying.is_some_and(|(id, idx, _)| self.tomb_vars.contains(&id) && idx >= self.rc_param_ceiling)
            && self.tomb_tail.contains(&(m as *const IrExpr as usize))
    }

    fn lower_remove_receiver(&mut self, m: &IrExpr, dying: Option<(VarId, u32, SliceTy)>, hole: bool) -> Result<SliceTy, EmitError> {
        self.owned_call_marks.set_moving(m, dying.is_some());
        self.raw_map_read = hole;
        let got = self.lower_arg(m, None, ArgMode::Retain);
        self.raw_map_read = false;
        self.owned_call_marks.set_moving(m, false);
        got
    }

    pub(crate) fn lower_map_receiver(&mut self, m: &IrExpr, raw: bool) -> Result<SliceTy, EmitError> {
        self.raw_map_read = raw && matches!(m.kind, IrExprKind::Var { .. });
        let got = self.lower_arg(m, None, ArgMode::Borrow);
        self.raw_map_read = false;
        got
    }

    pub(crate) fn tomb_receiver(&self, m: &IrExpr) -> bool {
        matches!(&m.kind, IrExprKind::Var { id } if self.tomb_vars.contains(id) && !self.cells.contains(id))
    }

    pub(crate) fn emit_map_live_count(&mut self, stride: u32, holed: bool) -> Result<(), EmitError> {
        if !holed {
            self.f.instructions().i32_load(len_memarg()).i32_const(stride as i32).i32_div_u();
            return Ok(());
        }
        let mh = self.hold_i32()?;
        let dead = self.map_dead_fn();
        let mut i = self.f.instructions();
        i.local_tee(mh).i32_load(len_memarg()).i32_const(stride as i32).i32_div_u();
        i.local_get(mh).call(dead).i32_sub();
        self.release_i32();
        Ok(())
    }

    fn emit_release_and_clear(&mut self, eh: u32, off: u32, ty: SliceTy) -> Result<(), EmitError> {
        if !self.elem_is_handle(ty) {
            return Ok(());
        }
        self.slot_release(|em| {
            em.f.instructions().local_get(eh);
            if off != 0 {
                em.f.instructions().i32_const(off as i32).i32_add();
            }
            em.emit_release_slot_at(ty);
            Ok(())
        })?;
        let at = MemArg { offset: u64::from(off), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        self.f.instructions().local_get(eh).i32_const(almide_layout::NULL_ADDR as i32).i32_store(at);
        Ok(())
    }

    fn emit_map_remove_hole(&mut self, h: RemoveHolds, k: SliceTy, v: SliceTy, fns: RemoveFns, (kill, settle): (u32, u32)) -> Result<(), EmitError> {
        let RemoveHolds { mh, eh } = h;
        let (koff, voff, esz) = crate::collections::entry_layout(k, v);
        let mut i = self.f.instructions();
        i.local_get(mh).i32_const(esz as i32).i32_const(koff as i32).local_get(eh).call(kill);
        i.if_(BlockType::Empty);
        self.emit_release_and_clear(eh, voff, v)?;
        self.emit_release_and_clear(eh, koff, k)?;
        let mut i = self.f.instructions();
        i.local_get(mh).i32_const(esz as i32).i32_const(koff as i32).i32_const(0).call(settle).drop();
        i.else_();
        self.emit_map_remove_shift(h, k, v, fns.forget)?;
        self.f.instructions().end();
        Ok(())
    }

    pub(crate) fn emit_map_remove_copy(&mut self, h: RemoveHolds, k: SliceTy, v: SliceTy) -> Result<(), EmitError> {
        let RemoveHolds { mh, eh } = h;
        let esz = crate::collections::entry_layout(k, v).2 as i32;
        let payload = almide_layout::PAYLOAD as i32;
        let ho = self.hold_i32()?;
        let hp = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_get(eh).i32_eqz().if_(BlockType::Empty);
        i.local_get(mh).i32_load(len_memarg()).call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(payload).i32_add();
        i.local_get(mh).i32_const(payload).i32_add();
        i.local_get(mh).i32_load(len_memarg());
        i.memory_copy(0, 0);
        i.else_();
        i.local_get(eh).local_get(mh).i32_const(payload).i32_add().i32_sub().local_set(hp);
        i.local_get(mh).i32_load(len_memarg()).i32_const(esz).i32_sub();
        i.call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(payload).i32_add();
        i.local_get(mh).i32_const(payload).i32_add();
        i.local_get(hp);
        i.memory_copy(0, 0);
        i.local_get(ho).i32_const(payload).i32_add().local_get(hp).i32_add();
        i.local_get(eh).i32_const(esz).i32_add();
        i.local_get(mh).i32_load(len_memarg()).local_get(hp).i32_sub().i32_const(esz).i32_sub();
        i.memory_copy(0, 0);
        i.end();
        let mt = SliceTy::Map(self.types.intern(k), self.types.intern(v));
        self.emit_inc_entries(ho, mt, None);
        self.f.instructions().local_get(ho);
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    fn emit_map_remove_shift(&mut self, RemoveHolds { mh, eh }: RemoveHolds, k: SliceTy, v: SliceTy, forget: Option<u32>) -> Result<(), EmitError> {
        let (koff, voff, esz) = crate::collections::entry_layout(k, v);
        self.emit_release_and_clear(eh, koff, k)?;
        self.emit_release_and_clear(eh, voff, v)?;
        let esz = esz as i32;
        let mut i = self.f.instructions();
        i.local_get(eh).local_get(eh).i32_const(esz).i32_add();
        i.local_get(mh).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_get(mh).i32_load(len_memarg()).i32_add();
        i.local_get(eh).i32_sub().i32_const(esz).i32_sub();
        i.memory_copy(0, 0);
        i.local_get(mh).local_get(mh).i32_load(len_memarg()).i32_const(esz).i32_sub().i32_store(len_memarg());
        if let Some(forget) = forget {
            i.local_get(mh).i32_const(0).call(forget).drop();
        }
        Ok(())
    }

    fn emit_map_remove_judged(&mut self, h: RemoveHolds, (k, v): (SliceTy, SliceTy), fns: RemoveFns) -> Result<(), EmitError> {
        let RemoveHolds { mh, eh } = h;
        let rc = MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let oh = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_get(eh).if_(BlockType::Empty);
            i.local_get(mh).global_get(G_LINE_END).i32_ge_u();
            i.local_get(mh).i32_load(rc).i32_const(1).i32_eq();
            i.i32_and().if_(BlockType::Empty);
        }
        match fns.tomb {
            Some(tomb) => self.emit_map_remove_hole(h, k, v, fns, tomb)?,
            None => self.emit_map_remove_shift(h, k, v, fns.forget)?,
        }
        self.f.instructions().else_();
        self.emit_map_remove_copy(RemoveHolds { mh, eh }, k, v)?;
        let mut i = self.f.instructions();
        i.local_set(oh).local_get(mh).call(fns.drop_map).local_get(oh).local_set(mh);
        i.end().end();
        self.release_i32();
        Ok(())
    }

    fn emit_map_remove_scanned(&mut self, mh: u32, kh: u32, kv: (SliceTy, SliceTy), fns: RemoveFns) -> Result<(), EmitError> {
        let (koff, _, esz) = crate::collections::entry_layout(kv.0, kv.1);
        let eh = self.hold_i32()?;
        self.f
            .instructions()
            .local_get(mh)
            .i32_const(esz as i32)
            .i32_const(koff as i32)
            .local_get(kh)
            .call(fns.scan)
            .local_set(eh);
        self.emit_map_remove_judged(RemoveHolds { mh, eh }, kv, fns)?;
        self.release_i32();
        Ok(())
    }

    pub(crate) fn try_map_remove_owned(&mut self, m: &IrExpr, key: &IrExpr) -> Result<Option<Lowered>, EmitError> {
        let Some(dying) = self.owned_receiver(m, &[key]) else { return Ok(None) };
        let hole = self.hole_lane(m, dying);
        let got = self.lower_remove_receiver(m, dying, hole)?;
        let SliceTy::Map(kt, vt) = got else {
            return unsup(&format!("map-op-of:{got:?}"));
        };
        let (k, v) = (self.types.el(kt), self.types.el(vt));
        let mh = self.hold_i32()?;
        self.f.instructions().local_set(mh);
        if let Some((id, idx, _)) = dying {
            self.empty_dying(id, idx);
        }
        let mut fns = self.map_remove_fns(k, v)?;
        if hole {
            fns.tomb = self.keyed_kill(k);
        }
        let kh = self.hold_for(k)?;
        self.lower_arg(key, Some(k), ArgMode::Borrow)?;
        self.f.instructions().local_set(kh);
        self.emit_map_remove_scanned(mh, kh, (k, v), fns)?;
        self.arm_retained_released(m);
        self.f.instructions().local_get(mh);
        self.release_for(k);
        self.release_i32();
        Ok(Some(Lowered::owned(got)))
    }

    pub(crate) fn try_set_remove_owned(&mut self, s: &IrExpr, x: &IrExpr) -> Result<Option<Lowered>, EmitError> {
        let Some(dying) = self.owned_receiver(s, &[x]) else { return Ok(None) };
        let hole = self.hole_lane(s, dying);
        let got = self.lower_remove_receiver(s, dying, hole)?;
        let SliceTy::Set(h) = got else {
            return unsup(&format!("set-op-of:{got:?}"));
        };
        let e = self.types.el(h);
        let sh = self.hold_i32()?;
        self.f.instructions().local_set(sh);
        if let Some((id, idx, _)) = dying {
            self.empty_dying(id, idx);
        }
        let scan = self.keyed_find(e)?;
        let forget = self.keyed_remove(e);
        let tomb = if hole { self.keyed_kill(e) } else { None };
        let drop_set = self.dec_fn_of(got);
        let xh = self.hold_for(e)?;
        self.lower_arg(x, Some(e), ArgMode::Borrow)?;
        self.f.instructions().local_set(xh);
        let eh = self.hold_i32()?;
        let oh = self.hold_i32()?;
        let rc = MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let stride = e.slot_size() as i32;
        {
            let mut i = self.f.instructions();
            i.local_get(sh).i32_const(stride).i32_const(0).local_get(xh).call(scan).local_tee(eh);
            i.if_(BlockType::Empty);
            i.local_get(sh).global_get(G_LINE_END).i32_ge_u();
            i.local_get(sh).i32_load(rc).i32_const(1).i32_eq();
            i.i32_and().if_(BlockType::Empty);
        }
        match tomb {
            Some((kill, settle)) => {
                let mut i = self.f.instructions();
                i.local_get(sh).i32_const(stride).i32_const(0).local_get(eh).call(kill);
                i.if_(BlockType::Empty);
                self.emit_release_and_clear(eh, 0, e)?;
                let mut i = self.f.instructions();
                i.local_get(sh).i32_const(stride).i32_const(0).i32_const(0).call(settle).drop();
                i.else_();
                self.emit_set_remove_shift(sh, eh, e, forget)?;
                self.f.instructions().end();
            }
            None => self.emit_set_remove_shift(sh, eh, e, forget)?,
        }
        self.f.instructions().else_();
        self.emit_set_remove_copy(sh, eh, e)?;
        let mut i = self.f.instructions();
        i.local_set(oh).local_get(sh).call(drop_set).local_get(oh).local_set(sh);
        i.end().end();
        i.local_get(sh);
        self.arm_retained_released(s);
        self.release_i32();
        self.release_i32();
        self.release_for(e);
        self.release_i32();
        Ok(Some(Lowered::owned(got)))
    }

    fn emit_set_remove_shift(&mut self, sh: u32, eh: u32, e: SliceTy, forget: Option<u32>) -> Result<(), EmitError> {
        let stride = e.slot_size() as i32;
        self.emit_release_and_clear(eh, 0, e)?;
        let mut i = self.f.instructions();
        i.local_get(eh).local_get(eh).i32_const(stride).i32_add();
        i.local_get(sh).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_get(sh).i32_load(len_memarg()).i32_add();
        i.local_get(eh).i32_sub().i32_const(stride).i32_sub();
        i.memory_copy(0, 0);
        i.local_get(sh).local_get(sh).i32_load(len_memarg()).i32_const(stride).i32_sub().i32_store(len_memarg());
        if let Some(forget) = forget {
            i.local_get(sh).i32_const(0).call(forget).drop();
        }
        Ok(())
    }
}
