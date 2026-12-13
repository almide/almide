use crate::emitter::Emitter;
use crate::SliceTy;

#[derive(Clone, Copy)]
pub(crate) enum WCredit {
    Obj(u32),
    Local(u32),
}

impl Emitter<'_> {
    pub(crate) fn witness_once_open(&mut self, cb: &almide_ir::IrExpr) {
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(cb as *const almide_ir::IrExpr as usize);
        w.branch_open();
        w.branch_arm();
        let almide_ir::IrExprKind::Lambda { params, .. } = &cb.kind else { return };
        for (var, _) in params {
            if let Some(&(idx, ty)) = self.locals.get(var) {
                self.witness_view_local(idx, ty);
            }
        }
    }

    pub(crate) fn witness_once_arm(&mut self) {
        self.witness_branch_arm();
    }

    pub(crate) fn witness_once_close(&mut self) {
        self.witness_branch_close();
    }

    pub(crate) fn witness_payload_share(&mut self, t: SliceTy) {
        if self.witness.is_none() || !self.rc_droppable(t) {
            return;
        }
        if !self.elem_is_handle(t) {
            self.witness_decline("payload-share:flat");
            return;
        }
        if let Some(w) = self.witness.as_mut() {
            w.view_share_move();
        }
    }

    pub(crate) fn witness_guarded(&mut self, e: &almide_ir::IrExpr, t: SliceTy) {
        if self.witness.is_some() && self.rc_droppable(t) {
            self.witness_share_or_move(e, "callback-value:borrowed-temp");
        }
    }

    pub(crate) fn witness_owned_released(&mut self, e: &almide_ir::IrExpr, t: SliceTy) {
        if self.rc_droppable(t)
            && self.rc_owned_result(crate::rc_ownership::rc_tail(e))
            && let Some(w) = self.witness.as_mut()
        {
            w.temp_borrowed();
        }
    }

    pub(crate) fn witness_shared_released(&mut self, e: &almide_ir::IrExpr, t: SliceTy) {
        if self.witness.is_none() || !self.rc_droppable(t) {
            return;
        }
        let tail = crate::rc_ownership::rc_tail(e);
        let owned = self.rc_owned_result(tail);
        let src = match &tail.kind {
            almide_ir::IrExprKind::Var { id } => self.locals.get(id).map(|&(l, _)| l),
            _ => None,
        };
        let view = crate::witness_unwrap::is_extraction_view(tail);
        let Some(w) = self.witness.as_mut() else { return };
        match (owned, src) {
            (true, _) => w.temp_borrowed(),
            (false, Some(l)) => {
                if !(w.share_local(l) && w.dec_local(l)) {
                    w.poison();
                }
            }
            (false, None) if view => {
                w.view_ops("ad");
            }
            (false, None) => w.decline("callback-value:borrowed-temp"),
        }
    }

    pub(crate) fn witness_hit(&mut self, views: &[(u32, SliceTy)]) {
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_view_shares(views);
        self.witness_branch_arm();
        self.witness_branch_close();
        self.witness_loop_close();
    }

    pub(crate) fn witness_view_shares(&mut self, views: &[(u32, SliceTy)]) {
        let shared: Vec<u32> =
            views.iter().filter(|&&(_, t)| self.rc_droppable(t) && self.elem_is_handle(t)).map(|&(l, _)| l).collect();
        let Some(w) = self.witness.as_mut() else { return };
        if !shared.iter().all(|&l| w.arg_share_move(l)) {
            w.poison();
        }
    }

    pub(crate) fn witness_member_step(&mut self, body: &almide_ir::IrExpr, t: SliceTy, owned: bool) {
        if self.witness.is_none() {
            return;
        }
        let droppable = self.rc_droppable(t);
        let c = if droppable && owned { self.witness.as_mut().map(|w| w.temp_born()) } else { None };
        self.witness_branch_open();
        self.witness_branch_arm();
        if let (Some(o), Some(w)) = (c, self.witness.as_mut()) {
            w.temp_ops(o, "d");
        }
        self.witness_branch_arm();
        match c {
            Some(o) => {
                if let Some(w) = self.witness.as_mut() {
                    w.temp_ops(o, "m");
                }
            }
            None if droppable && self.elem_is_handle(t) => self.witness_share_or_move(body, "set-member:borrowed-temp"),
            None if droppable => self.witness_decline("set-member:flat"),
            None => {}
        }
        self.witness_branch_close();
        self.witness_loop_close();
    }

    pub(crate) fn witness_group_step(&mut self, body: &almide_ir::IrExpr, kt: SliceTy, owned: bool, elem: (u32, SliceTy)) {
        if self.witness.is_none() {
            return;
        }
        if self.rc_droppable(elem.1) && !self.elem_is_handle(elem.1) {
            self.witness_decline("group-elem:flat");
            return;
        }
        let droppable = self.rc_droppable(kt);
        let c = if droppable && owned { self.witness.as_mut().map(|w| w.temp_born()) } else { None };
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_view_shares(&[elem]);
        if let (Some(o), Some(w)) = (c, self.witness.as_mut()) {
            w.temp_ops(o, "d");
        }
        self.witness_branch_arm();
        self.witness_view_shares(&[elem]);
        if let Some(w) = self.witness.as_mut() {
            w.temp_move();
        }
        match c {
            Some(o) => {
                if let Some(w) = self.witness.as_mut() {
                    w.temp_ops(o, "m");
                }
            }
            None if droppable && self.elem_is_handle(kt) => self.witness_share_or_move(body, "group-key:borrowed-temp"),
            None if droppable => self.witness_decline("group-key:flat"),
            None => {}
        }
        self.witness_branch_close();
        self.witness_loop_close();
    }

    pub(crate) fn witness_fused_open(&mut self, chain: &almide_ir::IrExpr, cb: Option<&almide_ir::IrExpr>, acc: u32, t: SliceTy) {
        let carried = self.rc_droppable(t);
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(chain as *const almide_ir::IrExpr as usize);
        if let Some(cb) = cb {
            w.note_arg(cb as *const almide_ir::IrExpr as usize);
        }
        w.loop_open();
        w.fused_open();
        if carried {
            w.carried_owned(acc);
        }
    }

    pub(crate) fn witness_fused_close(&mut self) {
        let Some(w) = self.witness.as_mut() else { return };
        w.iteration_releases();
        w.fused_close();
        w.loop_close();
    }

    pub(crate) fn witness_stage_param(&mut self, local: u32, t: SliceTy, owned: bool) {
        if !self.rc_droppable(t) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        if owned {
            w.iteration_owner(local);
        } else {
            w.param_borrowed(local);
        }
    }

    pub(crate) fn witness_filter_skip(&mut self) {
        let Some(w) = self.witness.as_mut() else { return };
        w.branch_open();
        w.branch_arm();
        w.iteration_releases();
        w.loop_jump();
        w.branch_arm();
        w.branch_close();
    }

    pub(crate) fn witness_credit_take(&mut self, e: &almide_ir::IrExpr, t: SliceTy) -> Option<WCredit> {
        if self.witness.is_none() || !self.rc_droppable(t) {
            return None;
        }
        let tail = crate::rc_ownership::rc_tail(e);
        let owned = self.rc_owned_result(tail);
        let src = match &tail.kind {
            almide_ir::IrExprKind::Var { id } => self.locals.get(id).map(|&(l, _)| l),
            _ => None,
        };
        let view = crate::witness_unwrap::is_extraction_view(tail);
        let w = self.witness.as_mut()?;
        match (owned, src) {
            (true, _) => Some(WCredit::Obj(w.temp_born())),
            (false, Some(l)) if w.share_local(l) => Some(WCredit::Local(l)),
            (false, Some(_)) => {
                w.poison();
                None
            }
            (false, None) if view => Some(WCredit::Obj(w.view_ops("a"))),
            (false, None) => {
                w.decline("callback-value:borrowed-temp");
                None
            }
        }
    }

    pub(crate) fn witness_credit_ops(&mut self, c: Option<WCredit>, ops: &str) {
        let (Some(c), Some(w)) = (c, self.witness.as_mut()) else { return };
        let ok = match c {
            WCredit::Obj(o) => {
                w.temp_ops(o, ops);
                true
            }
            WCredit::Local(l) => ops.chars().all(|op| if op == 'm' { w.move_local(l) } else { w.dec_local(l) }),
        };
        if !ok {
            w.poison();
        }
    }

    pub(crate) fn witness_seen_key(&mut self, c: Option<WCredit>) {
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_credit_ops(c, "m");
        self.witness_branch_arm();
        self.witness_credit_ops(c, "d");
        self.witness_branch_close();
        self.witness_loop_close();
    }

    pub(crate) fn witness_abort_site(&mut self) {
        let Some(w) = self.witness.as_mut() else { return };
        w.branch_open();
        w.branch_arm();
        w.abort_end();
        w.branch_arm();
        w.branch_close();
    }

    pub(crate) fn witness_to_option(&mut self, owned_carrier: bool, payload: SliceTy) {
        if owned_carrier {
            let Some(w) = self.witness.as_mut() else { return };
            let o = w.temp_born();
            w.branch_open();
            w.branch_arm();
            w.temp_ops(o, "d");
            w.branch_arm();
            w.temp_ops(o, "d");
            w.branch_close();
            return;
        }
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_arm();
        self.witness_payload_share(payload);
        self.witness_branch_close();
    }

    pub(crate) fn witness_main_carrier(&mut self, owned: bool, fresh: bool) {
        let Some(w) = self.witness.as_mut() else { return };
        let c = owned.then(|| w.temp_born());
        w.branch_open();
        w.branch_arm();
        if fresh {
            w.temp_born();
        }
        w.abort_end();
        w.branch_arm();
        if let Some(o) = c {
            w.temp_ops(o, "d");
        }
        w.branch_close();
    }

    pub(crate) fn witness_exit_value(&mut self, e: &almide_ir::IrExpr, t: SliceTy) {
        if self.witness.is_none() || !self.rc_droppable(t) {
            return;
        }
        let tail = crate::rc_ownership::rc_tail(e);
        if self.rc_owned_result(tail) {
            self.witness_tail_owned();
        } else {
            self.witness_tail_var(tail);
        }
    }
}

impl Emitter<'_> {
    pub(super) fn witness_tail_src(&self, tail: &almide_ir::IrExpr) -> Option<u32> {
        use almide_ir::IrExprKind;
        let arms: Vec<&almide_ir::IrExpr> = match &crate::rc_ownership::rc_tail(tail).kind {
            IrExprKind::If { then, else_, .. } => vec![then, else_],
            IrExprKind::Match { arms, .. } => arms.iter().map(|a| &a.body).collect(),
            _ => return self.witness_src_local(tail),
        };
        let mut srcs = arms.into_iter().map(|a| self.witness_tail_src(a));
        let first = srcs.next()??;
        srcs.all(|s| s == Some(first)).then_some(first)
    }
}
