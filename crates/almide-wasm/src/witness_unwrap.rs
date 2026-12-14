use crate::emitter::Emitter;

#[derive(Clone, Copy)]
pub(crate) enum WCarrier {
    None,
    Local(u32),
    Temp(u32),
    Frozen,
    Unnamed,
}

pub(crate) enum Leaves {
    Carrier,
    Fresh,
    Nothing,
}

pub(crate) fn slot_read_of_var(e: &almide_ir::IrExpr) -> bool {
    use almide_ir::IrExprKind as K;
    match &crate::rc_ownership::rc_tail(e).kind {
        K::Var { .. } => true,
        K::Try { expr } | K::Unwrap { expr } => matches!(expr.kind, K::Var { .. }),
        K::IndexAccess { object, .. } => slot_read_of_var(object),
        K::Member { object, .. } | K::TupleIndex { object, .. } => slot_read_of_var(object) || borrowed_join(object),
        _ => false,
    }
}

fn borrowed_join(e: &almide_ir::IrExpr) -> bool {
    use almide_ir::IrExprKind as K;
    matches!(&crate::rc_ownership::rc_tail(e).kind,
        K::UnwrapOr { expr, fallback } if slot_read_of_var(expr) && matches!(fallback.kind, K::Var { .. }))
}

pub(crate) fn owned_carrier_leaves(e: &almide_ir::IrExpr) -> bool {
    use almide_ir::IrExprKind as K;
    match &e.kind {
        K::Block { expr: Some(t), .. } => owned_carrier_leaves(t),
        K::If { then, else_, .. } => owned_carrier_leaves(then) && owned_carrier_leaves(else_),
        K::Match { arms, .. } => !arms.is_empty() && arms.iter().all(|a| owned_carrier_leaves(&a.body)),
        K::ResultOk { .. } | K::ResultErr { .. } | K::OptionSome { .. } | K::OptionNone => true,
        K::Call { target: almide_ir::CallTarget::Named { .. }, .. } => true,
        _ => false,
    }
}

pub(crate) fn is_extraction_view(e: &almide_ir::IrExpr) -> bool {
    use almide_ir::IrExprKind as K;
    match &crate::rc_ownership::rc_tail(e).kind {
        K::Try { expr } | K::Unwrap { expr } => matches!(expr.kind, K::Var { .. }),
        K::IndexAccess { .. } | K::Member { .. } | K::TupleIndex { .. } => slot_read_of_var(e),
        K::UnwrapOr { expr, .. } => slot_read_of_var(expr),
        K::Call { target: almide_ir::CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "option" && func.as_str() == "flatten" =>
        {
            matches!(args.as_slice(), [a] if slot_read_of_var(a))
        }
        _ => false,
    }
}

impl Emitter<'_> {
    pub(crate) fn witness_frozen_top_let(&self, e: &almide_ir::IrExpr) -> bool {
        let almide_ir::IrExprKind::Var { id } = &e.kind else { return false };
        self.witness_top_let_ty(e).is_some() && self.work.frozen_globals.contains(&(self.var_space, *id))
    }

    pub(crate) fn witness_unwrap_open(
        &mut self,
        operand: &almide_ir::IrExpr,
        owned_carrier: bool,
        is_result: bool,
    ) -> WCarrier {
        let src = match &operand.kind {
            almide_ir::IrExprKind::Var { id } => self.locals.get(id).map(|&(l, _)| l),
            _ => None,
        };
        let frozen = self.witness_frozen_top_let(operand);
        let Some(w) = self.witness.as_mut() else { return WCarrier::None };
        let c = match (owned_carrier, src) {
            (true, _) if !is_result => WCarrier::None,
            (true, _) => WCarrier::Temp(w.temp_born()),
            (false, Some(l)) => WCarrier::Local(l),
            (false, None) if frozen => WCarrier::Frozen,
            (false, None) => {
                w.decline("unwrap:borrowed-temp");
                WCarrier::Unnamed
            }
        };
        w.branch_open();
        w.branch_arm();
        c
    }

    pub(crate) fn witness_unwrap_propagate(&mut self, c: WCarrier, shared: bool) {
        let Some(w) = self.witness.as_mut() else { return };
        if shared {
            match c {
                WCarrier::Local(l) if w.share_local(l) => {}
                WCarrier::Frozen => w.view_share_move(),
                WCarrier::Unnamed => {}
                _ => w.poison(),
            }
        }
        w.arm_err_exit();
    }

    pub(crate) fn witness_unwrap_exit(&mut self, c: WCarrier, leaves: Leaves) {
        let Some(w) = self.witness.as_mut() else { return };
        match (leaves, c) {
            (Leaves::Carrier, WCarrier::Local(l)) => {
                if !w.move_local(l) {
                    w.poison();
                }
            }
            (Leaves::Carrier, WCarrier::Temp(o)) => w.temp_ops(o, "m"),
            (Leaves::Carrier, WCarrier::Frozen | WCarrier::Unnamed) => {}
            (Leaves::Carrier, WCarrier::None) => w.poison(),
            (Leaves::Fresh, _) => w.temp_move(),
            (Leaves::Nothing, _) => {}
        }
        w.frame_replaced();
    }

    pub(crate) fn witness_repr_built(&mut self, c: WCarrier) {
        let Some(w) = self.witness.as_mut() else { return };
        w.temp_move();
        if let WCarrier::Temp(o) = c {
            w.temp_ops(o, "d");
        }
        w.arm_err_exit();
    }

    pub(crate) fn witness_unwrap_close(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.branch_arm();
            w.branch_close();
        }
    }

    pub(crate) fn witness_unwrap_ok(&mut self, c: WCarrier, owned_carrier: bool) {
        if !owned_carrier {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        match c {
            WCarrier::Temp(o) => w.temp_ops(o, "d"),
            _ => w.temp_discarded(),
        }
    }

    pub(crate) fn witness_abort_message(&mut self, m: &almide_ir::IrExpr) {
        if self.rc_owned_result(m)
            && let Some(w) = self.witness.as_mut()
        {
            w.temp_born();
        }
    }

    pub(crate) fn witness_abort_built(&mut self, fresh: bool) {
        if fresh && let Some(w) = self.witness.as_mut() {
            w.temp_born();
        }
    }

    pub(crate) fn witness_panic(&mut self, line: &almide_ir::IrExpr) {
        let almide_ir::IrExprKind::BinOp { right, .. } = &line.kind else { return };
        let owned = self.rc_owned_result(right) && !matches!(right.kind, almide_ir::IrExprKind::LitStr { .. });
        let Some(w) = self.witness.as_mut() else { return };
        if owned {
            w.temp_born();
        }
        w.abort_end();
    }

    pub(crate) fn witness_err_raise_arm(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.arm_err_exit();
        }
    }

    pub(crate) fn witness_err_raise_leave(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.temp_move();
            w.frame_replaced();
        }
    }

    pub(crate) fn witness_take_open(&mut self, carrier: u32, probe: u64) -> Option<u32> {
        let w = self.witness.as_mut()?;
        if !w.dead() {
            crate::witness::rc::event_at('u', Some(carrier), probe);
        }
        Some(w.taken_obj())
    }

    pub(crate) fn witness_take_arm(&mut self, taken: Option<u32>, payload: u32, window: u64) {
        let (Some(w), Some(o)) = (self.witness.as_mut(), taken) else { return };
        if !w.dead() {
            crate::witness::rc::event_at('k', Some(payload), window);
        }
        w.temp_ops(o, "k");
    }

    pub(crate) fn witness_share_arm(&mut self, taken: Option<u32>) {
        if let (Some(w), Some(o)) = (self.witness.as_mut(), taken) {
            w.temp_ops(o, "a");
        }
    }

    pub(crate) fn witness_take_close(&mut self, c: WCarrier, taken: Option<u32>) {
        let (Some(w), Some(o)) = (self.witness.as_mut(), taken) else { return };
        match c {
            WCarrier::Temp(t) => w.temp_ops(t, "d"),
            _ => w.temp_discarded(),
        }
        w.adopt_next(o);
    }
}
