use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use wasm_encoder::{BlockType, MemArg};

use crate::arm::{ArgMode, Lowered};
use crate::emitter::Emitter;
use crate::types_table::NamedDef;
use crate::*;

fn consumed_read(value: &IrExpr) -> Option<&IrExpr> {
    let read = match &value.kind {
        IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => return consumed_read(expr),
        _ if let Some(source) = reuse_root(value) => source,
        IrExprKind::SpreadRecord { base, .. } => base.as_ref(),
        _ => return crate::concat_dying::concat_read(value),
    };
    matches!(read.kind, IrExprKind::Var { .. }).then_some(read)
}

fn reused_source(value: &IrExpr) -> Option<&IrExpr> {
    let IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func, .. }, args, .. } = &value.kind else {
        return None;
    };
    let r = almide_types::reuse::of(module.as_str(), func.as_str())?;
    if args.len() != r.arity {
        return None;
    }
    args.get(r.param)
}

fn reuse_root(value: &IrExpr) -> Option<&IrExpr> {
    let src = reused_source(value)?;
    if matches!(src.kind, IrExprKind::Var { .. }) {
        return Some(src);
    }
    let root = reuse_root(src)?;
    let IrExprKind::Var { id } = &root.kind else { return None };
    let IrExprKind::Call { args, .. } = &value.kind else { return None };
    let outer_reads = args.iter().any(|a| !std::ptr::eq(a, src) && crate::rc_ownership::rc_mentions_var(a, *id));
    (!outer_reads).then_some(root)
}

fn inert(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::LitInt { .. }
        | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::Unit
        | IrExprKind::Var { .. } => true,
        IrExprKind::Record { fields, .. } => fields.iter().all(|(_, f)| inert(f)),
        IrExprKind::Tuple { elements } | IrExprKind::List { elements } => elements.iter().all(inert),
        _ => false,
    }
}

pub(crate) fn tail_consumed_reads<'e>(e: &'e IrExpr, subjects: &mut Vec<&'e IrExpr>, out: &mut Vec<&'e IrExpr>) {
    match &e.kind {
        IrExprKind::Block { expr: Some(t), .. } => match crate::concat_dying::concat_read(e) {
            Some(read) => {
                if let IrExprKind::Var { id } = &read.kind
                    && !subjects.iter().any(|s| crate::rc_ownership::rc_mentions_var(s, *id))
                {
                    out.push(read);
                }
            }
            None => tail_consumed_reads(t, subjects, out),
        },
        IrExprKind::If { then, else_, .. } => {
            tail_consumed_reads(then, subjects, out);
            tail_consumed_reads(else_, subjects, out);
        }
        IrExprKind::Match { subject, arms } => {
            subjects.push(subject.as_ref());
            for a in arms {
                tail_consumed_reads(&a.body, subjects, out);
            }
            subjects.pop();
        }
        _ => {
            if let Some(read) = consumed_read(e)
                && let IrExprKind::Var { id } = &read.kind
                && !subjects.iter().any(|s| crate::rc_ownership::rc_mentions_var(s, *id))
            {
                out.push(read);
            }
        }
    }
}

fn base_reads(fields: &[(almide_base::intern::Sym, IrExpr)], b: VarId) -> Option<Vec<(almide_base::intern::Sym, u32)>> {
    struct Reads {
        b: VarId,
        loops: u32,
        bad: bool,
        seen: Vec<(almide_base::intern::Sym, u32)>,
    }
    impl IrVisitor for Reads {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Member { object, field } if matches!(&object.kind, IrExprKind::Var { id } if *id == self.b) => {
                    let n = if self.loops > 0 { 2 } else { 1 };
                    match self.seen.iter_mut().find(|(f, _)| f == field) {
                        Some((_, c)) => *c += n,
                        None => self.seen.push((*field, n)),
                    }
                }
                IrExprKind::Var { id } if *id == self.b => self.bad = true,
                IrExprKind::Lambda { .. } => self.bad |= crate::rc_ownership::rc_mentions_var(e, self.b),
                IrExprKind::While { .. } | IrExprKind::ForIn { .. } => {
                    self.loops += 1;
                    walk_expr(self, e);
                    self.loops -= 1;
                }
                _ => walk_expr(self, e),
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            let target = match &s.kind {
                IrStmtKind::Assign { var, .. }
                | IrStmtKind::IndexAssign { target: var, .. }
                | IrStmtKind::MapInsert { target: var, .. }
                | IrStmtKind::FieldAssign { target: var, .. }
                | IrStmtKind::ListSwap { target: var, .. }
                | IrStmtKind::ListReverse { target: var, .. }
                | IrStmtKind::ListRotateLeft { target: var, .. }
                | IrStmtKind::RcInc { var }
                | IrStmtKind::RcDec { var } => Some(*var),
                IrStmtKind::ListCopySlice { dst, src, .. } => [*dst, *src].into_iter().find(|v| *v == self.b),
                _ => None,
            };
            self.bad |= target == Some(self.b);
            walk_stmt(self, s);
        }
    }
    let mut r = Reads { b, loops: 0, bad: false, seen: Vec::new() };
    for (_, e) in fields {
        r.visit_expr(e);
    }
    (!r.bad).then_some(r.seen)
}

fn member_reads(fields: &[(almide_base::intern::Sym, IrExpr)], b: VarId, f: almide_base::intern::Sym) -> Vec<usize> {
    struct Find {
        b: VarId,
        f: almide_base::intern::Sym,
        owning: std::collections::HashSet<usize>,
        out: Vec<usize>,
    }
    fn key(e: &IrExpr) -> usize {
        e as *const IrExpr as usize
    }
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            let owning = self.owning.contains(&key(e));
            if owning
                && let Some(left) = crate::concat_dying::taken_append_left(e, self.b)
                && matches!(&left.kind, IrExprKind::Member { field, .. } if *field == self.f)
            {
                self.owning.insert(key(left));
            }
            match &e.kind {
                IrExprKind::Member { object, field }
                    if *field == self.f && matches!(&object.kind, IrExprKind::Var { id } if *id == self.b) =>
                {
                    if owning {
                        self.out.push(key(e));
                    }
                    return;
                }
                IrExprKind::Call {
                    target: almide_ir::CallTarget::Named { .. } | almide_ir::CallTarget::Module { .. },
                    args,
                    ..
                } => self.owning.extend(args.iter().map(key)),
                IrExprKind::If { then, else_, .. } if owning => self.owning.extend([key(then), key(else_)]),
                IrExprKind::Match { arms, .. } if owning => self.owning.extend(arms.iter().map(|a| key(&a.body))),
                IrExprKind::Block { stmts, expr } => {
                    self.owning.extend(stmts.iter().filter_map(|s| match &s.kind {
                        IrStmtKind::Bind { value, .. } => Some(key(value)),
                        _ => None,
                    }));
                    if owning && let Some(t) = expr {
                        self.owning.insert(key(t));
                    }
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut fd = Find { b, f, owning: fields.iter().map(|(_, e)| key(e)).collect(), out: Vec::new() };
    for (_, e) in fields {
        fd.visit_expr(e);
    }
    fd.out
}

impl Emitter<'_> {
    pub(crate) fn note_dying(&mut self, value: &IrExpr, var: Option<VarId>, on: bool) {
        let Some(read) = consumed_read(value) else { return };
        let IrExprKind::Var { id } = &read.kind else { return };
        if var.is_none_or(|v| v == *id) {
            self.owned_call_marks.set_dying(read, on);
        }
    }

    pub(crate) fn note_dying_tail(&mut self, body: &IrExpr, var: Option<VarId>, on: bool) {
        let mut reads = Vec::new();
        tail_consumed_reads(body, &mut Vec::new(), &mut reads);
        for read in reads {
            if let IrExprKind::Var { id } = &read.kind
                && var.is_none_or(|v| v == *id)
            {
                self.owned_call_marks.set_dying(read, on);
            }
        }
    }

    pub(crate) fn note_tail_reuse_args(&mut self, args: &[IrExpr], on: bool) {
        if self.metered {
            return;
        }
        for (k, a) in args.iter().enumerate() {
            let Some(read) = reuse_root(a) else { continue };
            let IrExprKind::Var { id } = &read.kind else { continue };
            let Some(&(idx, _)) = self.locals.get(id) else { continue };
            if self.cells.contains(id) || !self.rc_frame_params.contains(&idx) {
                continue;
            }
            let mut others = args.iter().enumerate().filter(|(k2, _)| *k2 != k);
            if others.any(|(_, o)| crate::rc_ownership::rc_mentions_var(o, *id)) {
                continue;
            }
            self.owned_call_marks.set_dying(read, on);
        }
    }

    pub(crate) fn dying_local(&mut self, read: &IrExpr) -> Option<(VarId, u32, SliceTy)> {
        if !self.owned_call_marks.take_dying(read) || self.metered {
            return None;
        }
        let IrExprKind::Var { id } = &read.kind else { return None };
        let &(idx, ty) = self.locals.get(id)?;
        (!self.cells.contains(id) && self.holds_credit(idx) && self.rc_droppable(ty)).then_some((*id, idx, ty))
    }

    pub(crate) fn empty_dying(&mut self, id: VarId, idx: u32) {
        self.f.instructions().i32_const(0).local_set(idx);
        self.witness_move_and_empty(id, false);
    }

    pub(crate) fn empty_dying_into_hold(&mut self, id: VarId, idx: u32) {
        self.f.instructions().i32_const(0).local_set(idx);
        self.witness_move_into_hold(id);
    }

    pub(crate) fn owned_receiver(&mut self, m: &IrExpr, operands: &[&IrExpr]) -> Option<Option<(VarId, u32, SliceTy)>> {
        if self.metered {
            return None;
        }
        let dying = if self.owned_call_marks.is_dying(m) {
            let dying = self.dying_local(m);
            let mentioned =
                dying.is_some_and(|(id, ..)| operands.iter().any(|o| crate::rc_ownership::rc_mentions_var(o, id)));
            if mentioned { None } else { dying }
        } else {
            None
        };
        if dying.is_none() && !self.rc_owned_result(m) && !self.owned_call_marks.has_take(m) {
            return None;
        }
        Some(dying)
    }

    pub(crate) fn judged_receiver(&mut self, m: &IrExpr, operands: &[&IrExpr]) -> Option<Option<(VarId, u32, SliceTy)>> {
        match self.owned_receiver(m, operands) {
            None if !self.metered && !matches!(m.kind, almide_ir::IrExprKind::Var { .. }) => Some(None),
            got => got,
        }
    }

    pub(crate) fn try_map_upsert_owned(&mut self, m: &IrExpr, ops: [&IrExpr; 3]) -> Result<Option<Lowered>, EmitError> {
        let [key, init, cb] = ops;
        let (params, body) = self.hof_lambda(cb, 1)?;
        let Some(dying) = self.judged_receiver(m, &ops) else { return Ok(None) };
        self.owned_call_marks.set_moving(m, dying.is_some());
        let got = self.lower_arg(m, None, ArgMode::Retain)?;
        self.owned_call_marks.set_moving(m, false);
        let SliceTy::Map(kt, vt) = got else {
            return unsup(&format!("map-op-of:{got:?}"));
        };
        let (k, v) = (self.types.el(kt), self.types.el(vt));
        let mh = self.hold_i32()?;
        self.f.instructions().local_set(mh);
        if let Some((id, idx, _)) = dying {
            self.empty_dying_into_hold(id, idx);
        }
        self.witness_rc_hold_move(mh);
        let fns = self.map_set_fns(k, v)?;
        let kh = self.hold_for(k)?;
        self.lower_arg(key, Some(k), ArgMode::Retain)?;
        self.f.instructions().local_set(kh);
        if self.witness_src_local(key).is_none() && self.rc_droppable(k) {
            self.witness_rc_hold_move(kh);
        }
        let ih = self.hold_for(v)?;
        let lazy = inert(init);
        if !lazy {
            self.lower_arg(init, Some(v), ArgMode::Retain)?;
            self.f.instructions().local_set(ih);
        }
        let (oh, eh) = (self.hold_i32()?, self.hold_i32()?);
        self.emit_map_scan_into(mh, kh, eh, (k, v), fns);
        let voff = crate::collections::entry_layout(k, v).1 as i32;
        self.f.instructions().local_get(eh).if_(BlockType::Empty);
        self.f.instructions().local_get(eh).i32_const(voff).i32_add();
        self.load_ty_slot_at(v);
        self.f.instructions().local_set(params[0]);
        self.witness_once_open(cb);
        self.lower(body, Some(v))?;
        self.rc_share_guard(body, v);
        self.witness_store(body, v);
        if !lazy {
            self.arm_release_hold(ih, v, init);
        }
        self.f.instructions().local_set(ih);
        self.witness_once_arm();
        if lazy {
            self.f.instructions().else_();
            self.lower_arg(init, Some(v), ArgMode::Retain)?;
            self.f.instructions().local_set(ih);
        }
        self.f.instructions().end();
        self.witness_once_close();
        self.emit_map_set_judged_at(super::MapSetHolds { mh, kh, eh, vh: ih }, oh, (k, v), fns)?;
        self.f.instructions().local_get(mh);
        self.release_i32();
        self.release_i32();
        self.release_for(v);
        self.release_for(k);
        self.release_i32();
        Ok(Some(Lowered::owned(got)))
    }

    pub(crate) fn try_map_update_owned(&mut self, m: &IrExpr, ops: [&IrExpr; 2]) -> Result<Option<Lowered>, EmitError> {
        let [key, cb] = ops;
        let (params, body) = self.hof_lambda(cb, 1)?;
        let Some(dying) = self.judged_receiver(m, &ops) else { return Ok(None) };
        self.owned_call_marks.set_moving(m, dying.is_some());
        let got = self.lower_arg(m, None, ArgMode::Retain)?;
        self.owned_call_marks.set_moving(m, false);
        let SliceTy::Map(kt, vt) = got else {
            return unsup(&format!("map-op-of:{got:?}"));
        };
        let (k, v) = (self.types.el(kt), self.types.el(vt));
        let mh = self.hold_i32()?;
        self.f.instructions().local_set(mh);
        if let Some((id, idx, _)) = dying {
            self.empty_dying_into_hold(id, idx);
        }
        self.witness_rc_hold_move(mh);
        let fns = self.map_set_fns(k, v)?;
        let kh = self.hold_for(k)?;
        self.lower_arg(key, Some(k), ArgMode::Retain)?;
        self.f.instructions().local_set(kh);
        if self.witness_src_local(key).is_none() && self.rc_droppable(k) {
            self.witness_rc_hold_move(kh);
        }
        let ih = self.hold_for(v)?;
        let (oh, eh) = (self.hold_i32()?, self.hold_i32()?);
        self.emit_map_scan_into(mh, kh, eh, (k, v), fns);
        let voff = crate::collections::entry_layout(k, v).1 as i32;
        self.f.instructions().local_get(eh).if_(BlockType::Empty);
        self.f.instructions().local_get(eh).i32_const(voff).i32_add();
        self.load_ty_slot_at(v);
        self.f.instructions().local_set(params[0]);
        self.witness_once_open(cb);
        self.lower(body, Some(v))?;
        self.rc_share_guard(body, v);
        self.witness_store(body, v);
        self.f.instructions().local_set(ih);
        self.witness_once_arm();
        self.f.instructions().end();
        self.witness_once_close();
        self.f.instructions().local_get(eh).if_(BlockType::Empty);
        self.emit_map_set_judged_at(super::MapSetHolds { mh, kh, eh, vh: ih }, oh, (k, v), fns)?;
        self.f.instructions().else_();
        self.emit_release_hold(kh, k);
        self.f.instructions().end();
        self.f.instructions().local_get(mh);
        self.release_i32();
        self.release_i32();
        self.release_for(v);
        self.release_for(k);
        self.release_i32();
        Ok(Some(Lowered::owned(got)))
    }

    pub(crate) fn try_map_set_owned(&mut self, m: &IrExpr, key: &IrExpr, value: &IrExpr) -> Result<Option<Lowered>, EmitError> {
        let Some(dying) = self.judged_receiver(m, &[key, value]) else { return Ok(None) };
        self.owned_call_marks.set_moving(m, dying.is_some());
        let got = self.lower_arg(m, None, ArgMode::Retain)?;
        self.owned_call_marks.set_moving(m, false);
        let SliceTy::Map(kt, vt) = got else {
            return unsup(&format!("map-op-of:{got:?}"));
        };
        let (k, v) = (self.types.el(kt), self.types.el(vt));
        let mh = self.hold_i32()?;
        self.f.instructions().local_set(mh);
        if let Some((id, idx, _)) = dying {
            self.empty_dying_into_hold(id, idx);
        }
        self.witness_rc_hold_move(mh);
        let fns = self.map_set_fns(k, v)?;
        let kh = self.hold_for(k)?;
        self.lower_arg(key, Some(k), ArgMode::Retain)?;
        self.f.instructions().local_set(kh);
        if self.witness_src_local(key).is_none() && self.rc_droppable(k) {
            self.witness_rc_hold_move(kh);
        }
        let vh = self.hold_for(v)?;
        self.lower_arg(value, Some(v), ArgMode::Retain)?;
        self.f.instructions().local_set(vh);
        self.emit_map_set_judged(mh, kh, vh, (k, v), fns)?;
        self.f.instructions().local_get(mh);
        self.release_for(v);
        self.release_for(k);
        self.release_i32();
        Ok(Some(Lowered::owned(got)))
    }

    pub(crate) fn try_spread_dying(
        &mut self,
        base: &IrExpr,
        fields: &[(almide_base::intern::Sym, IrExpr)],
    ) -> Result<Option<SliceTy>, EmitError> {
        if !self.owned_call_marks.is_dying(base) {
            return Ok(None);
        }
        let Some((id, idx, ty)) = self.dying_local(base) else { return Ok(None) };
        let SliceTy::Named(ti) = ty else { return Ok(None) };
        let NamedDef::Record(def) = &self.types.def(ti) else { return Ok(None) };
        let mut slots = Vec::new();
        let mut poss = Vec::new();
        for (fname, _) in fields {
            match def.fields.iter().position(|fi| fi.name == fname.as_str()) {
                Some(k) => {
                    slots.push((def.fields[k].ty, def.fields[k].offset));
                    poss.push(k);
                }
                None => return Ok(None),
            }
        }
        let Some(reads) = base_reads(fields, id) else { return Ok(None) };
        let mut takes = Vec::new();
        for ((fname, _), &(fty, off)) in fields.iter().zip(&slots) {
            if self.elem_is_handle(fty) && reads.iter().any(|(f, n)| f == fname && *n == 1) {
                takes.extend(member_reads(fields, id, *fname).into_iter().map(|e| (e, off)));
            }
        }
        let (copy, dec) = (self.copy_fn_of(ty), self.dec_fn_of(ty));
        let hold = self.hold_i32()?;
        let rc = MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        {
            let mut i = self.f.instructions();
            i.local_get(idx).local_tee(hold).global_get(G_LINE_END).i32_ge_u();
            i.local_get(hold).i32_load(rc).i32_const(1).i32_eq();
            i.i32_and().i32_eqz().if_(BlockType::Empty);
            i.local_get(hold).call(copy).local_get(hold).call(dec).local_set(hold);
            i.end();
            i.local_get(hold).local_set(idx);
        }
        for &(e, off) in &takes {
            self.owned_call_marks.set_take(e, Some(off));
        }
        let mut vals = Vec::new();
        for ((_, fexpr), &(fty, _)) in fields.iter().zip(&slots) {
            let vh = self.hold_for(fty)?;
            self.lower(fexpr, Some(fty))?;
            self.rc_share_guard(fexpr, fty);
            self.witness_store(fexpr, fty);
            self.f.instructions().local_set(vh);
            vals.push(vh);
        }
        for &(e, _) in &takes {
            self.owned_call_marks.set_take(e, None);
        }
        for ((&(fty, off), &vh), &pos) in slots.iter().zip(&vals).zip(&poss) {
            if self.elem_is_handle(fty) {
                let dec = self.dec_fn_of(fty);
                self.slot_release(|em| {
                    em.f.instructions().local_get(hold).i32_load(slot_memarg(off));
                    em.fw_field(ty, None, pos);
                    em.f.instructions().call(dec);
                    Ok(())
                })?;
            }
            self.f.instructions().local_get(hold);
            self.f.instructions().local_get(vh);
            self.store_ty_slot(fty, off);
            self.fw_field(ty, None, pos);
        }
        self.empty_dying(id, idx);
        self.f.instructions().local_get(hold);
        for &(fty, _) in slots.iter().rev() {
            self.release_for(fty);
        }
        self.release_i32();
        Ok(Some(ty))
    }

    pub(crate) fn try_take_slot(&mut self, e: &IrExpr, fty: SliceTy, (rty, pos): (SliceTy, usize)) -> Result<bool, EmitError> {
        let Some(off) = self.owned_call_marks.take_slot(e) else { return Ok(false) };
        let t = self.hold_i32()?;
        self.f.instructions().local_tee(t);
        self.load_ty_slot(fty, off);
        self.fw_field(rty, None, pos);
        self.f.instructions().local_get(t).i32_const(0).i32_store(slot_memarg(off));
        self.fw_field(rty, None, pos);
        self.release_i32();
        self.owned_call_marks.mark(e);
        Ok(true)
    }
}
