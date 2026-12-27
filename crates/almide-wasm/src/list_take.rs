use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use almide_types::types::{Ty, TypeConstructorId};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::list_range_head::LoopSrc;
use crate::*;

#[derive(Clone, Copy)]
pub(crate) struct ListTake {
    flag: u32,
    window: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct TakeSite<'e> {
    read: &'e IrExpr,
    take: ListTake,
    elem: SliceTy,
    at: (u32, u32),
    param: u32,
}

pub(crate) struct CursorPlan<'e> {
    read: Option<&'e IrExpr>,
    dying: Option<(VarId, u32)>,
}

struct Reads {
    of: VarId,
    count: usize,
    leaves: bool,
}

impl IrVisitor for Reads {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } if *id == self.of => self.count += 1,
            IrExprKind::Try { .. }
            | IrExprKind::Unwrap { .. }
            | IrExprKind::Break
            | IrExprKind::Continue
            | IrExprKind::TailCall { .. }
            | IrExprKind::Fan { .. } => self.leaves = true,
            _ => {}
        }
        walk_expr(self, e);
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        if matches!(s.kind, IrStmtKind::Guard { .. }) {
            self.leaves = true;
        }
        walk_stmt(self, s);
    }
}

impl Reads {
    fn new(of: VarId) -> Self {
        Reads { of, count: 0, leaves: false }
    }

    fn in_expr(e: &IrExpr, of: VarId) -> Self {
        let mut n = Reads::new(of);
        n.visit_expr(e);
        n
    }
}

pub(crate) fn reads(e: &IrExpr, p: VarId) -> usize {
    Reads::in_expr(e, p).count
}

fn stmt_reading(stmts: &[IrStmt], p: VarId) -> Option<&IrExpr> {
    stmts.iter().find_map(|s| match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } | IrStmtKind::Expr { expr: value } => {
            (reads(value, p) == 1).then_some(value)
        }
        _ => None,
    })
}

pub(crate) fn operand_reading(e: &IrExpr, p: VarId) -> Option<&IrExpr> {
    let one = |e: &&IrExpr| reads(e, p) == 1;
    match &e.kind {
        IrExprKind::BinOp { op, left, right } if !matches!(op, BinOp::And | BinOp::Or) => [&**left, &**right].into_iter().find(one),
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => elements.iter().find(one),
        IrExprKind::OptionSome { expr } => Some(expr),
        IrExprKind::Block { stmts, expr } => stmt_reading(stmts, p).or_else(|| expr.as_deref().filter(one)),
        _ => None,
    }
}

fn strict_ty(t: &Ty) -> bool {
    match t {
        Ty::Int | Ty::Float | Ty::Bool | Ty::String => true,
        Ty::Applied(TypeConstructorId::List, _) => true,
        _ => false,
    }
}

impl Emitter<'_> {
    fn callee(&self, target: &CallTarget) -> Option<&FnInfo> {
        let at = match target {
            CallTarget::Named { name } => {
                let name = name.as_str();
                self.cur_module
                    .and_then(|m| self.table.by_name.get(&format!("{m}.{name}")))
                    .or_else(|| self.table.by_name.get(name))
                    .copied()?
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "string" => {
                self.resolve_qualified(&format!("{module}.{func}"))?
            }
            _ => return None,
        };
        self.table.infos.get(at)
    }

    fn lowers_args_once(&self, target: &CallTarget, args: &[IrExpr]) -> bool {
        match target {
            CallTarget::Named { name } => match self.callee(target) {
                Some(info) => !info.scoped_entry,
                None => matches!(name.as_str(), "println" | "eprintln"),
            },
            CallTarget::Module { module, func, .. } => {
                let body = self.resolve_qualified(&format!("{module}.{func}")).and_then(|at| self.table.infos.get(at));
                almide_ir::fusion::stdlib_module_is_pure(module.as_str())
                    && args.iter().all(|a| strict_ty(&a.ty))
                    && body.is_none_or(|info| !info.scoped_entry)
            }
            _ => false,
        }
    }

    fn reads_once(&self, n: &Reads) -> bool {
        n.count == 1 && self.keeps_to_itself(n)
    }

    fn keeps_to_itself(&self, n: &Reads) -> bool {
        !n.leaves && !self.metered && !self.cells.contains(&n.of)
    }

    fn sole_moved_read_stmts<'e>(&self, body: &'e [IrStmt], p: VarId) -> Option<&'e IrExpr> {
        let mut n = Reads::new(p);
        for s in body {
            n.visit_stmt(s);
        }
        self.reads_once(&n).then(|| stmt_reading(body, p)).flatten().and_then(|e| self.moved_read_in(e, p))
    }

    pub(crate) fn read_once_in(&self, body: &IrExpr, p: VarId) -> bool {
        self.reads_once(&Reads::in_expr(body, p))
    }

    pub(crate) fn moved_read_in<'e>(&self, body: &'e IrExpr, p: VarId) -> Option<&'e IrExpr> {
        let mut at = body;
        loop {
            if let Some(inner) = operand_reading(at, p) {
                at = inner;
                continue;
            }
            let IrExprKind::Call { target, args, .. } = &at.kind else { return None };
            if !self.lowers_args_once(target, args) {
                return None;
            }
            let (k, a) = args.iter().enumerate().find(|(_, a)| reads(a, p) == 1)?;
            if matches!(a.kind, IrExprKind::Var { .. }) {
                return self.callee(target)?.param_owned.get(k).copied().unwrap_or(false).then_some(a);
            }
            at = a;
        }
    }

    fn lambda_read<'e>(&self, cb: &'e IrExpr, k: usize) -> Option<&'e IrExpr> {
        let IrExprKind::Lambda { params, body, .. } = &cb.kind else { return None };
        let p = params.get(k)?.0;
        self.reads_once(&Reads::in_expr(body, p)).then(|| self.moved_read_in(body, p)).flatten()
    }

    pub(crate) fn take_site_open<'e>(
        &mut self,
        (cb, k): (&'e IrExpr, usize),
        parked: usize,
        elem: SliceTy,
        at: (u32, u32),
        param: u32,
    ) -> Result<Option<TakeSite<'e>>, EmitError> {
        if self.borrowed_temps.len() <= parked || !self.is_owned_handle(elem) {
            return Ok(None);
        }
        let Some(read) = self.lambda_read(cb, k) else { return Ok(None) };
        let take = self.list_take_open(at.0)?;
        if let Some(w) = self.witness.as_mut() {
            w.probe_parked_temp(at.0, take.window);
        }
        Ok(Some(TakeSite { read, take, elem, at, param }))
    }

    pub(crate) fn take_source_open<'e>(
        &mut self,
        cb: (&'e IrExpr, usize),
        parked: usize,
        src: LoopSrc,
        param: u32,
    ) -> Result<Option<TakeSite<'e>>, EmitError> {
        match src {
            LoopSrc::Block { elem, base, idx, kept: None, .. } => self.take_site_open(cb, parked, elem, (base, idx), param),
            _ => Ok(None),
        }
    }

    pub(crate) fn keep_site_open(&mut self, cb: &IrExpr, parked: usize, elem: SliceTy, source: u32) -> Result<Option<ListTake>, EmitError> {
        let IrExprKind::Lambda { params, body, .. } = &cb.kind else { return Ok(None) };
        let stays = params.first().is_some_and(|(p, _)| self.keeps_to_itself(&Reads::in_expr(body, *p)));
        if self.borrowed_temps.len() <= parked || !self.is_owned_handle(elem) || !stays {
            return Ok(None);
        }
        let take = self.list_take_open(source)?;
        if let Some(w) = self.witness.as_mut() {
            w.probe_parked_temp(source, take.window);
        }
        Ok(Some(take))
    }

    pub(crate) fn keep_elem(&mut self, take: ListTake, elem: SliceTy, at: (u32, u32), param: u32) {
        self.witness_branch_open();
        self.witness_branch_arm();
        if let Some(w) = self.witness.as_mut() {
            w.held_nothing_yet(param);
        }
        self.list_take_elem(take, elem, at, param);
        if let Some(w) = self.witness.as_mut() {
            w.settle_local(param, 'm');
        }
        self.witness_branch_arm();
        self.witness_branch_close();
    }

    pub(crate) fn is_owned_handle(&self, elem: SliceTy) -> bool {
        self.rc_droppable(elem) && self.elem_is_handle(elem)
    }

    fn walked_local(&mut self, iterable: &IrExpr) -> Option<(VarId, u32)> {
        let IrExprKind::Var { id } = &iterable.kind else { return None };
        if self.moves.walked != Some(*id) || self.cells.contains(id) {
            return None;
        }
        let &(idx, _) = self.locals.get(id)?;
        (idx >= self.rc_param_ceiling && self.holds_credit(idx)).then_some((*id, idx))
    }

    pub(crate) fn cursor_plan<'e>(
        &mut self,
        (var, ty): (VarId, SliceTy),
        parts: Option<&[VarId]>,
        iterable: &IrExpr,
        body: &'e [IrStmt],
    ) -> CursorPlan<'e> {
        let whole = parts.is_none() && self.is_owned_handle(ty);
        let read = whole.then(|| self.sole_moved_read_stmts(body, var)).flatten();
        let dying = read.and_then(|_| self.walked_local(iterable));
        self.owned_call_marks.set_moving(iterable, dying.is_some());
        CursorPlan { read, dying }
    }

    pub(crate) fn cursor_holds(&mut self, plan: &CursorPlan<'_>, iterable: &IrExpr) {
        self.owned_call_marks.set_moving(iterable, false);
        if let Some((id, idx)) = plan.dying {
            self.empty_dying(id, idx);
        }
    }

    pub(crate) fn take_cursor_open<'e>(
        &mut self,
        plan: &CursorPlan<'e>,
        owned: bool,
        elem: SliceTy,
        at: (u32, u32),
        param: u32,
    ) -> Result<Option<TakeSite<'e>>, EmitError> {
        let Some(read) = plan.read.filter(|_| owned) else { return Ok(None) };
        let take = self.list_take_open(at.0)?;
        if let Some(w) = self.witness.as_mut() {
            w.probe_cursor(at.0, take.window);
        }
        Ok(Some(TakeSite { read, take, elem, at, param }))
    }

    pub(crate) fn take_site_enter(&mut self, site: &Option<TakeSite<'_>>) {
        let Some(site) = site else { return };
        if let Some(w) = self.witness.as_mut() {
            w.held_nothing_yet(site.param);
        }
        self.list_take_elem(site.take, site.elem, site.at, site.param);
        self.owned_call_marks.set_taken(site.read, site.param);
    }

    pub(crate) fn take_site_close(&mut self, open: bool) {
        if open {
            self.release_i32();
        }
    }

    pub(crate) fn take_site_leave(&mut self, site: &Option<TakeSite<'_>>) -> Result<(), EmitError> {
        let Some(site) = site else { return Ok(()) };
        if self.owned_call_marks.end_taken(site.read) != 1 {
            return unsup("list-take:read");
        }
        Ok(())
    }

    fn list_take_open(&mut self, bh: u32) -> Result<ListTake, EmitError> {
        let flag = self.hold_i32()?;
        let from = self.f.byte_len();
        let window = self.uniqueness_test(bh);
        self.f.instructions().local_set(flag);
        crate::witness::rc::site_window(window, from, self.f.byte_len());
        Ok(ListTake { flag, window })
    }

    pub(crate) fn uniqueness_test(&mut self, block: u32) -> u64 {
        let rc = wasm_encoder::MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let window = crate::witness::rc::site_id();
        let from = self.f.byte_len();
        let mut i = self.f.instructions();
        i.local_get(block).global_get(G_LINE_END).i32_ge_u();
        i.local_get(block).i32_load(rc).i32_const(1).i32_eq().i32_and();
        crate::witness::rc::site_window(window, from, self.f.byte_len());
        window
    }

    fn list_take_elem(&mut self, take: ListTake, elem: SliceTy, (bh, ih): (u32, u32), param: u32) {
        self.f.instructions().local_get(take.flag).if_(BlockType::Empty);
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        let window = crate::witness::rc::site_id();
        let from = self.f.byte_len();
        self.f
            .instructions()
            .local_get(bh)
            .local_get(ih)
            .i32_const(elem.slot_size() as i32)
            .i32_mul()
            .i32_add()
            .i32_const(0);
        self.store_ty_slot(elem, 0);
        crate::witness::rc::site_window(window, from, self.f.byte_len());
        if let Some(w) = self.witness.as_mut() {
            w.take_into(param, window);
        }
        self.f.instructions().else_();
        let else_at = self.arm_anchor_here();
        self.witness_branch_arm();
        self.witness_branch_anchor(else_at);
        self.f.instructions().local_get(param).call(F_INC);
        if let Some(w) = self.witness.as_mut()
            && !w.share_local(param)
        {
            w.poison();
        }
        self.witness_branch_close();
        self.f.instructions().end();
    }

    pub(crate) fn settle_taken(&mut self, e: &IrExpr, op: char) -> bool {
        let Some(local) = self.owned_call_marks.use_taken(e) else { return false };
        if let Some(w) = self.witness.as_mut() {
            w.note_arg(crate::witness_hooks::node(e));
            w.settle_local(local, op);
        }
        true
    }
}
