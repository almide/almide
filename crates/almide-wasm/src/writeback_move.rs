use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};

use crate::emitter::Emitter;

fn mentions_beyond_scalar(a: &IrExpr, var: VarId, lends: &dyn Fn(&CallTarget, &[IrExpr]) -> bool) -> bool {
    struct Reads<'l> {
        var: VarId,
        other: bool,
        lends: &'l dyn Fn(&CallTarget, &[IrExpr]) -> bool,
    }
    impl IrVisitor for Reads<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            let v = self.var;
            let is_var = move |x: &IrExpr| matches!(&x.kind, IrExprKind::Var { id } if *id == v);
            match &e.kind {
                IrExprKind::IndexAccess { object, index } if is_var(object) => self.visit_expr(index),
                IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } if is_var(object) => {}
                IrExprKind::Var { id } if *id == self.var => self.other = true,
                IrExprKind::Block { stmts, expr: Some(tail) }
                    if stmts.iter().all(|s| matches!(&s.kind, IrStmtKind::Bind { mutability: almide_ir::Mutability::Let, ty, .. } if scalar_ty(ty))) =>
                {
                    for s in stmts {
                        if let IrStmtKind::Bind { value, .. } = &s.kind {
                            self.visit_expr(value);
                        }
                    }
                    self.visit_expr(tail);
                }
                IrExprKind::Block { .. } | IrExprKind::Lambda { .. } => self.other |= crate::rc_ownership::rc_mentions_var(e, self.var),
                IrExprKind::Call { target, args, .. } if scalar_ty(&e.ty) && args.iter().any(|x| is_var(x)) => {
                    if !(self.lends)(target, args) {
                        self.other = true;
                        return;
                    }
                    for x in args.iter().filter(|x| !is_var(x)) {
                        self.visit_expr(x);
                    }
                }
                _ => walk_expr(self, e),
            }
        }
    }
    if !scalar_ty(&a.ty) {
        return crate::rc_ownership::rc_mentions_var(a, var);
    }
    let mut r = Reads { var, other: false, lends };
    r.visit_expr(a);
    r.other
}

fn scalar_ty(t: &almide_types::types::Ty) -> bool {
    use almide_types::types::Ty;
    matches!(
        t,
        Ty::Int | Ty::Float | Ty::Bool | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 | Ty::Float32 | Ty::Float64
    )
}

fn inert_ty(t: &almide_types::types::Ty) -> bool {
    use almide_types::types::Ty;
    match t {
        Ty::Applied(_, args) | Ty::Tuple(args) => args.iter().all(inert_ty),
        Ty::Fn { .. } | Ty::Named(..) | Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. } => false,
        Ty::TypeVar(_) | Ty::Union(_) | Ty::Unknown | Ty::Never => false,
        _ => true,
    }
}

#[derive(Default)]
pub(crate) struct BlockMoves {
    pub(crate) temp: Option<VarId>,
    pub(crate) walked: Option<VarId>,
    pub(crate) matched: Option<VarId>,
    move_in: Option<MoveIn>,
}

pub(crate) enum MoveSet {
    Vars(Vec<Place>),
    Any,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Window {
    Open,
    Closed,
}

pub(crate) enum Emptied {
    Var(VarId, u32, crate::SliceTy),
    Slot(u32, u32, bool),
    Global(VarId, u32),
}

#[path = "move_in_site.rs"]
mod move_in_site;
use move_in_site::{move_in_site, MoveIn, Subject};
pub(crate) use move_in_site::Place;

#[derive(Default)]
pub(crate) struct MovedPlaces(std::collections::HashMap<usize, Vec<Place>>);

impl MovedPlaces {
    pub(crate) fn note(&mut self, stmts: &[IrStmt], tail: Option<&IrExpr>) {
        for i in 0..stmts.len() {
            for (args, places) in move_in_site(stmts, tail, i).into_iter().flat_map(MoveIn::calls) {
                self.0.entry(args).or_default().extend(places);
            }
        }
    }

    pub(crate) fn at(&self, args: &[IrExpr]) -> &[Place] {
        self.0.get(&(args.as_ptr() as usize)).map_or(&[], Vec::as_slice)
    }
}

pub(crate) fn once_bound(body: &IrExpr) -> std::collections::HashSet<VarId> {
    struct Count(std::collections::HashMap<VarId, (u32, bool)>);
    impl IrVisitor for Count {
        fn visit_stmt(&mut self, s: &IrStmt) {
            match &s.kind {
                IrStmtKind::Bind { var, .. } => self.0.entry(*var).or_default().0 += 1,
                IrStmtKind::Assign { var, .. } => self.0.entry(*var).or_default().1 = true,
                IrStmtKind::BindDestructure { .. } | IrStmtKind::FieldAssign { .. } | IrStmtKind::IndexAssign { .. } => {}
                _ => {}
            }
            walk_stmt(self, s);
        }
    }
    let mut c = Count(Default::default());
    c.visit_expr(body);
    c.0.into_iter().filter(|(_, (binds, assigned))| *binds == 1 && !assigned).map(|(v, _)| v).collect()
}

fn is_one_call(s: &IrStmt) -> bool {
    let value = match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => value,
        IrStmtKind::Expr { expr } => expr,
        _ => return false,
    };
    matches!(value.kind, IrExprKind::Call { .. })
}

pub(crate) fn movable_temp(stmts: &[IrStmt], tail: Option<&IrExpr>, i: usize) -> Option<VarId> {
    let value = match &stmts.get(i)?.kind {
        IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. } => value,
        _ => return None,
    };
    let IrExprKind::Var { id } = &value.kind else { return None };
    let bound_before = stmts[..i]
        .iter()
        .any(|s| matches!(&s.kind, IrStmtKind::Bind { var, .. } if var == id));
    (bound_before && reads_in_block(stmts, tail, *id) == 1).then_some(*id)
}

fn walked_temp(stmts: &[IrStmt], tail: Option<&IrExpr>, i: usize) -> Option<VarId> {
    let walk = match stmts.get(i).map(|s| &s.kind) {
        Some(IrStmtKind::Expr { expr }) => expr,
        Some(_) => return None,
        None => tail?,
    };
    let IrExprKind::ForIn { iterable, .. } = &walk.kind else { return None };
    let IrExprKind::Var { id } = &iterable.kind else { return None };
    let bound_before = stmts[..i]
        .iter()
        .any(|s| matches!(&s.kind, IrStmtKind::Bind { var, mutability: almide_ir::Mutability::Let, .. } if var == id));
    (bound_before && reads_in_block(stmts, tail, *id) == 1).then_some(*id)
}

fn matched_temp<'s>(stmts: &'s [IrStmt], tail: Option<&IrExpr>, i: usize) -> Option<(VarId, &'s IrExpr)> {
    let taken = match stmts.get(i).map(|s| &s.kind) {
        Some(IrStmtKind::Expr { expr } | IrStmtKind::Bind { value: expr, .. } | IrStmtKind::Assign { value: expr, .. }) => expr,
        Some(_) => return None,
        None => tail?,
    };
    let IrExprKind::Match { subject, .. } = &taken.kind else { return None };
    let IrExprKind::Var { id } = &subject.kind else { return None };
    let bound = stmts[..i].iter().find_map(|s| match &s.kind {
        IrStmtKind::Bind { var, mutability: almide_ir::Mutability::Let, value, .. } if var == id => Some(value),
        _ => None,
    })?;
    (reads_in_block(stmts, tail, *id) == 1).then_some((*id, bound))
}

pub(crate) fn reads_in_block(stmts: &[IrStmt], tail: Option<&IrExpr>, var: VarId) -> usize {
    struct Count(VarId, usize);
    impl IrVisitor for Count {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::Var { id } if *id == self.0) {
                self.1 += 1;
            }
            walk_expr(self, e);
        }
    }
    let mut c = Count(var, 0);
    for s in stmts {
        c.visit_stmt(s);
    }
    if let Some(t) = tail {
        c.visit_expr(t);
    }
    c.1
}

impl Emitter<'_> {
    fn matched_fresh(&self, stmts: &[IrStmt], tail: Option<&IrExpr>, i: usize) -> Option<VarId> {
        matched_temp(stmts, tail, i).filter(|(_, bound)| self.rc_owned_result(bound)).map(|(id, _)| id)
    }

    pub(crate) fn lower_block_stmts(&mut self, stmts: &[IrStmt], tail: Option<&IrExpr>) -> Result<(), crate::EmitError> {
        self.lower_stmts_moving(stmts, tail, Self::lower_stmt)
    }

    pub(crate) fn lower_stmts_moving(
        &mut self,
        stmts: &[IrStmt],
        tail: Option<&IrExpr>,
        mut lower: impl FnMut(&mut Self, &IrStmt) -> Result<(), crate::EmitError>,
    ) -> Result<(), crate::EmitError> {
        let mut settle: Option<MoveIn> = None;
        self.known_empty.clear();
        let outer = self.moves.move_in.take();
        let outer_judged = self.judged_global;
        let mut scope = crate::carrier_release::ListScope::open(tail.is_some());
        for (i, s) in stmts.iter().enumerate() {
            self.judged_global = i.checked_sub(1).and_then(|p| self.judged_run(&stmts[p], s)).or(outer_judged);
            let site = move_in_site(stmts, tail, i);
            if let Some(m) = &site
                && m.subject.is_some()
            {
                settle = Some(m.clone());
            }
            self.moves = BlockMoves { temp: movable_temp(stmts, tail, i), walked: walked_temp(stmts, tail, i), matched: self.matched_fresh(stmts, tail, i), move_in: MoveIn::joined(site, &outer) };
            self.ranges_enter_stmt(s);
            self.release_dead_binds_before_carrier(s);
            self.nulled_by_call.clear();
            self.bind_into_null = self.null_temp_bind(stmts, tail, i);
            let owed_before = self.owed_empty.clone();
            lower(self, s)?;
            for t in owed_before {
                if self.owed_empty.contains(&t) {
                    let value = IrExpr { kind: IrExprKind::Var { id: t }, ty: almide_types::types::Ty::Unit, span: None, def_id: None };
                    self.settle_owed_empty(None, &value);
                }
            }
            if let Some(t) = self.bind_into_null.take() {
                self.owed_empty.push(t);
            }
            let nulled = std::mem::take(&mut self.nulled_by_call);
            scope.bound(s);
            self.ranges_leave_stmt(s);
            self.moves = BlockMoves::default();
            if settle.as_ref().is_some_and(|m| m.last == i) {
                self.settle_subject(settle.take().and_then(|m| m.subject));
            }
            self.known_empty = if is_one_call(s) { nulled.into_iter().collect() } else { Default::default() };
        }
        self.known_empty.clear();
        self.judged_global = outer_judged;
        self.moves.move_in = outer;
        self.moves.walked = walked_temp(stmts, tail, stmts.len());
        self.moves.matched = self.matched_fresh(stmts, tail, stmts.len());
        self.ranges_leave_list(stmts, tail);
        Ok(())
    }

    pub(crate) fn lower_fold_body(&mut self, cb: &IrExpr, body: &IrExpr, want: crate::SliceTy) -> Result<(), crate::EmitError> {
        let acc = match &cb.kind {
            IrExprKind::Lambda { params, .. } => params.first().map(|(v, _)| *v),
            _ => None,
        };
        let local = acc.and_then(|v| self.locals.get(&v).map(|&(idx, _)| (v, idx)));
        let owner = local.filter(|&(v, idx)| {
            !self.cells.contains(&v) && idx >= self.rc_param_ceiling && self.elem_is_handle(want)
        });
        if self.metered {
            return self.lower_metered_fold_body(owner.map(|(_, idx)| idx), body, want);
        }
        let Some((acc, idx)) = owner else {
            self.lower(body, Some(want))?;
            return Ok(());
        };
        let outer = self.moves.move_in.take();
        self.moves.move_in = MoveIn::joined(move_in_site::fold_site(body, acc), &outer);
        let fresh = self.rc_owned.insert(idx);
        self.note_dying_tail(body, Some(acc), true);
        let got = self.lower(body, Some(want));
        self.note_dying_tail(body, Some(acc), false);
        if fresh {
            self.rc_owned.remove(&idx);
        }
        self.moves.move_in = outer;
        got.map(|_| ())
    }

    fn lower_metered_fold_body(&mut self, acc: Option<u32>, body: &IrExpr, want: crate::SliceTy) -> Result<(), crate::EmitError> {
        let held = acc.filter(|_| self.rc_droppable(want));
        let mark = self.arm_rests.mark();
        if let Some(idx) = held {
            self.arm_rests.hold_local(idx, want);
        }
        let got = self.lower(body, Some(want));
        self.arm_rests.truncate(mark);
        got.map(|_| ())
    }

    fn settle_subject(&mut self, subject: Option<Subject>) {
        let Some(sub) = subject else { return };
        let Some(&(idx, ty)) = self.locals.get(&sub.var) else { return };
        if !self.rc_owned.contains(&idx) || self.cells.contains(&sub.var) {
            return;
        }
        let other_droppable = sub.others.iter().any(|b| self.locals.get(b).is_none_or(|&(_, bty)| self.rc_droppable(bty)));
        if other_droppable {
            self.release_written_slots(idx, ty, &sub.written);
            return;
        }
        let dec = self.dec_fn_of(ty);
        self.f.instructions().local_get(idx).call(dec);
        self.witness_dec(idx);
        self.empty_moved_temp(Some(idx));
    }

    fn release_written_slots(&mut self, idx: u32, ty: crate::SliceTy, written: &[usize]) {
        let crate::SliceTy::Tuple(ti) = ty else { return };
        let fields = self.types.tuple_def(ti).fields;
        let slots: Vec<(u32, u32)> = written
            .iter()
            .filter_map(|&k| fields.get(k).copied())
            .filter(|&(fty, _)| self.rc_droppable(fty))
            .map(|(fty, off)| (self.dec_fn_of(fty), off))
            .collect();
        if slots.is_empty() {
            return;
        }
        let rc = wasm_encoder::MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let mut i = self.f.instructions();
        i.local_get(idx).global_get(crate::G_LINE_END).i32_ge_u();
        i.local_get(idx).i32_load(rc).i32_const(1).i32_eq();
        i.i32_and().if_(wasm_encoder::BlockType::Empty);
        let _ = i;
        for (dec, off) in slots {
            let _ = self.slot_release(|em| {
                em.f.instructions().local_get(idx).i32_load(crate::slot_memarg(off)).call(dec);
                Ok(())
            });
            self.f.instructions().local_get(idx).i32_const(0).i32_store(crate::slot_memarg(off));
        }
        self.f.instructions().end();
    }

    pub(crate) fn note_dying_frame_tail(&mut self, body: &IrExpr) {
        self.note_dying_tail(body, None, true);
        self.moves.move_in = move_in_site::frame_tail_sites(body);
    }

    pub(crate) fn take_move_in(&mut self, args: &[IrExpr], open: bool, tail: bool) -> MoveSet {
        match &self.moves.move_in {
            Some(m) if open && let Some(vars) = m.vars_at(args) => MoveSet::Vars(vars),
            _ if open && tail => MoveSet::Any,
            _ => MoveSet::Vars(Vec::new()),
        }
    }

    pub(crate) fn try_move_in_arg(
        &mut self,
        move_in: &MoveSet,
        args: &[IrExpr],
        (i, k): (usize, usize),
        want: crate::SliceTy,
        window: Window,
    ) -> Result<Option<Emptied>, crate::EmitError> {
        let info = &self.table.infos[i];
        let is_mut = info.param_mut_decl.get(k) == Some(&true);
        let last = !is_mut && window == Window::Open && self.owned_call_marks.is_last_pass(&args[k]);
        let sited = match move_in {
            MoveSet::Vars(v) => !v.is_empty(),
            MoveSet::Any => is_mut,
        };
        if !(last || sited)
            || info.param_owned.get(k) != Some(&true)
            || !self.rc_droppable(want)
        {
            return Ok(None);
        }
        let Some(place) = Place::of(&args[k]) else { return Ok(None) };
        let root = match place {
            Place::Var(v) | Place::Field(v, _) => v,
        };
        let Some(&(idx, root_ty)) = self.locals.get(&root) else {
            return self.try_move_in_global(move_in, args, (i, k), place, want);
        };
        let listed = match move_in {
            _ if last && !self.cells.contains(&root) => true,
            MoveSet::Vars(v) => v.contains(&place),
            MoveSet::Any => matches!(place, Place::Var(_)) && !self.cells.contains(&root),
        };
        if !listed || self.other_arg_holds(args, k, root) {
            return Ok(None);
        }
        let frame_tail = self.moves.move_in.as_ref().is_some_and(|m| m.is_frame_tail(args, place));
        if self.cells.contains(&root) && (frame_tail || self.call_runs_closures(i)) {
            return Ok(None);
        }
        let Some(emptied) = self.emptied_place(place, idx, root_ty, want)? else { return Ok(None) };
        self.hand_over_moved(&emptied, &args[k], want, is_mut)?;
        Ok(Some(emptied))
    }

    fn other_arg_holds(&self, args: &[IrExpr], k: usize, var: VarId) -> bool {
        let lends = |target: &CallTarget, cargs: &[IrExpr]| -> bool {
            if let CallTarget::Module { module, func, .. } = target {
                let at = |j: usize| matches!(&cargs[j].kind, IrExprKind::Var { id } if *id == var);
                return (0..cargs.len())
                    .filter(|&j| at(j))
                    .all(|j| crate::bytes_rw::borrows_buffer(module.as_str(), func.as_str(), j));
            }
            let CallTarget::Named { name } = target else { return false };
            let Some(ci) = self.resolve_named_fn(name.as_str()).filter(|_| !self.cells.contains(&var)) else {
                return false;
            };
            let info = &self.table.infos[ci];
            let reach_none = matches!(self.work.global_reach.borrow().get(ci), Some(Some(set)) if set.is_empty());
            info.refuse.is_none()
                && info.import.is_none()
                && !info.yields_address
                && !info.scoped_entry
                && info.params.len() == cargs.len()
                && !info.param_mut_decl.iter().chain(&info.param_mut).any(|&m| m)
                && reach_none
                && cargs.iter().all(|x| inert_ty(&x.ty))
        };
        args.iter().enumerate().any(|(j, o)| j != k && mentions_beyond_scalar(o, var, &lends))
    }

    pub(crate) fn holds_credit(&self, idx: u32) -> bool {
        if idx < self.rc_param_ceiling { self.rc_frame_params.contains(&idx) } else { self.rc_owned.contains(&idx) }
    }

    fn emptied_place(&self, place: Place, idx: u32, root_ty: crate::SliceTy, want: crate::SliceTy) -> Result<Option<Emptied>, crate::EmitError> {
        Ok(match place {
            Place::Var(id) if self.cells.contains(&id) || self.holds_credit(idx) => Some(Emptied::Var(id, idx, root_ty)),
            Place::Var(_) => None,
            Place::Field(h, field) => {
                let in_cell = self.cells.contains(&h);
                if !(in_cell || self.holds_credit(idx)) || !matches!(root_ty, crate::SliceTy::Named(_)) {
                    return Ok(None);
                }
                let (fty, off) = self.record_field_slot(root_ty, &field)?;
                (fty == want && self.elem_is_handle(fty)).then_some(Emptied::Slot(idx, off, in_cell))
            }
        })
    }

    fn hand_over_moved(&mut self, emptied: &Emptied, arg: &IrExpr, want: crate::SliceTy, is_mut: bool) -> Result<(), crate::EmitError> {
        match *emptied {
            Emptied::Var(..) | Emptied::Global(..) => {
                if !self.lower_mut_param_arg(arg, is_mut)? {
                    self.lower(arg, Some(want))?;
                }
            }
            Emptied::Slot(rec, off, in_cell) => {
                self.make_mut_place_unique(arg)?;
                self.f.instructions().local_get(rec);
                if in_cell {
                    self.f.instructions().i32_load(crate::slot_memarg(0));
                }
                self.f.instructions().i32_load(crate::slot_memarg(off));
            }
        }
        self.modes_arg(want, true);
        if let Some(w) = self.witness.as_mut() {
            w.note_arg(arg as *const IrExpr as usize);
            w.convention('m');
        }
        Ok(())
    }

    fn try_move_in_global(
        &mut self,
        move_in: &MoveSet,
        args: &[IrExpr],
        (i, k): (usize, usize),
        place: Place,
        want: crate::SliceTy,
    ) -> Result<Option<Emptied>, crate::EmitError> {
        let Place::Var(id) = place else { return Ok(None) };
        let g = (self.var_space, id);
        let Some(&(gidx, _)) = self.globals.get(&g) else { return Ok(None) };
        let reaches = !matches!(self.work.global_reach.borrow().get(i), Some(Some(set)) if !set.contains(&g));
        let frame_tail = self.moves.move_in.as_ref().is_some_and(|m| m.is_frame_tail(args, place));
        if reaches
            || frame_tail
            || !matches!(move_in, MoveSet::Vars(v) if v.contains(&place))
            || self.other_arg_holds(args, k, id)
        {
            return Ok(None);
        }
        let emptied = Emptied::Global(id, gidx);
        let is_mut = self.table.infos[i].param_mut_decl.get(k) == Some(&true);
        self.hand_over_moved(&emptied, &args[k], want, is_mut)?;
        Ok(Some(emptied))
    }

    fn null_temp_bind(&self, stmts: &[IrStmt], tail: Option<&IrExpr>, i: usize) -> Option<VarId> {
        let IrStmtKind::Bind { var, value, .. } = &stmts.get(i)?.kind else { return None };
        if !matches!(value.kind, IrExprKind::Call { .. }) || movable_temp(stmts, tail, i + 1) != Some(*var) {
            return None;
        }
        if !self.once_bound.contains(var) || self.cells.contains(var) {
            return None;
        }
        let &(idx, ty) = self.locals.get(var)?;
        let alone = self.locals.values().filter(|&&(j, _)| j == idx).count() == 1;
        (alone && idx >= self.rc_param_ceiling && self.rc_droppable(ty)).then_some(*var)
    }

    pub(crate) fn settle_owed_empty(&mut self, moved: Option<u32>, value: &IrExpr) {
        let IrExprKind::Var { id } = &value.kind else { return };
        let Some(k) = self.owed_empty.iter().position(|t| t == id) else { return };
        self.owed_empty.remove(k);
        if moved.is_some() {
            return;
        }
        let Some(&(idx, ty)) = self.locals.get(id) else { return };
        let dec = self.dec_fn_of(ty);
        self.f.instructions().local_get(idx).call(dec).i32_const(0).local_set(idx);
        if let Some(w) = self.witness.as_mut() {
            if !w.dec_local(idx) {
                w.poison();
            }
            w.empty_local(idx);
        }
    }

    pub(crate) fn empty_moved_in(&mut self, emptied: &[Emptied]) -> Result<(), crate::EmitError> {
        self.nulled_by_call.clear();
        for e in emptied {
            match *e {
                Emptied::Var(id, idx, ty) => {
                    self.f.instructions().i32_const(0);
                    self.emit_store_var(id, idx, ty)?;
                    self.witness_move_and_empty(id, false);
                    if !self.cells.contains(&id) {
                        self.nulled_by_call.push(idx);
                    }
                }
                Emptied::Global(id, gidx) => {
                    self.f.instructions().i32_const(0).global_set(gidx);
                    self.witness_move_and_empty(id, true);
                }
                Emptied::Slot(rec, off, in_cell) => {
                    self.f.instructions().local_get(rec);
                    if in_cell {
                        self.f.instructions().i32_load(crate::slot_memarg(0));
                    }
                    self.f.instructions().i32_const(0).i32_store(crate::slot_memarg(off));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn witness_move_and_empty(&mut self, id: VarId, global: bool) {
        let Some(l) = self.witness_holder(id, global) else { return };
        let Some(w) = self.witness.as_mut() else { return };
        if !w.move_local(l) {
            w.poison();
        }
        w.empty_local(l);
    }

    pub(crate) fn witness_move_into_hold(&mut self, id: VarId) {
        let Some(l) = self.witness_holder(id, false) else { return };
        let Some(w) = self.witness.as_mut() else { return };
        if !w.move_local_into_hold(l) {
            w.poison();
        }
        w.empty_local(l);
    }

    pub(crate) fn take_moved_temp(&mut self, value: &IrExpr) -> Option<u32> {
        let t = self.moves.temp.take()?;
        if !matches!(&value.kind, IrExprKind::Var { id } if *id == t) || self.cells.contains(&t) {
            return None;
        }
        let &(idx, ty) = self.locals.get(&t)?;
        (idx >= self.rc_param_ceiling && self.rc_droppable(ty) && self.rc_owned.contains(&idx)).then_some(idx)
    }

    pub(crate) fn empty_moved_temp(&mut self, moved: Option<u32>) {
        let Some(idx) = moved else { return };
        self.f.instructions().i32_const(0).local_set(idx);
        if let Some(w) = self.witness.as_mut() {
            w.empty_local(idx);
        }
    }

    pub(crate) fn witness_transfer(&mut self, dst: u32, released_old: bool, src: u32) {
        if let Some(w) = self.witness.as_mut()
            && !w.transfer(dst, released_old, src)
        {
            w.poison();
        }
    }
}
