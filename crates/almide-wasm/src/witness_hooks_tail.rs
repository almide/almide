use super::*;

impl Emitter<'_> {
    pub(crate) fn lower_inlined_predicate(
        &mut self,
        cb: &almide_ir::IrExpr,
        body: &almide_ir::IrExpr,
    ) -> Result<(), crate::EmitError> {
        self.witness_callback_open(cb, None);
        self.lower(body, Some(crate::BOOL))?;
        self.witness_loop_close();
        Ok(())
    }

    pub(crate) fn witness_find_hit(&mut self, elem_local: u32, elem: SliceTy) {
        let shares = self.rc_droppable(elem) && self.elem_is_handle(elem);
        let Some(w) = self.witness.as_mut() else { return };
        w.branch_open();
        w.branch_arm();
        if shares && !w.arg_share_move(elem_local) {
            w.poison();
        }
        w.branch_arm();
        w.branch_close();
        w.loop_close();
    }

    pub(crate) fn witness_fan_carrier(&mut self, owned_body: bool) -> Option<u32> {
        if !owned_body {
            self.witness_decline("fan:borrowed-body");
            return None;
        }
        Some(self.witness.as_mut()?.temp_born())
    }

    pub(crate) fn witness_fan_step(&mut self, c: Option<u32>, first_ok_wins: bool, payload: SliceTy) {
        let payload_moves = !first_ok_wins && self.rc_droppable(payload);
        let (Some(w), Some(o)) = (self.witness.as_mut(), c) else { return };
        w.branch_open();
        w.branch_arm();
        w.temp_ops(o, "m");
        w.branch_arm();
        w.temp_ops(o, "d");
        if payload_moves {
            w.temp_move();
        }
        if !first_ok_wins {
            w.branch_arm();
            w.temp_ops(o, "d");
        }
        w.branch_close();
    }

    pub(crate) fn witness_fold_step(&mut self, body: &almide_ir::IrExpr, acc: u32, ty: SliceTy) {
        if self.witness.is_none() || !self.rc_droppable(ty) {
            return;
        }
        if !self.elem_is_handle(ty) {
            self.witness_decline("fold-acc:flat");
            return;
        }
        if let Some(w) = self.witness.as_mut() {
            w.iteration_release(acc);
        }
        self.witness_store(body, ty);
    }

    pub(crate) fn witness_view_local(&mut self, idx: u32, ty: SliceTy) {
        if self.rc_droppable(ty)
            && let Some(w) = self.witness.as_mut()
        {
            w.param_borrowed(idx);
        }
    }

    pub(crate) fn witness_assign(&mut self, idx: u32, released_old: bool, spends: bool, value: &almide_ir::IrExpr) {
        if self.witness.is_none() {
            return;
        }
        if spends {
            self.witness_decline("assign:spends-var");
            return;
        }
        let owned = self.rc_owned_result(value);
        let src = self.witness_src_local(value);
        let view = crate::witness_unwrap::is_extraction_view(value) || self.witness_top_let_ty(value).is_some();
        let Some(w) = self.witness.as_mut() else { return };
        let ok = match (owned, src) {
            (true, _) => w.assign(idx, released_old, None),
            (false, Some(s)) => w.assign(idx, released_old, Some(s)),
            (false, None) if view => w.assign_view(idx, released_old),
            (false, None) => {
                w.decline("assign:view-result");
                true
            }
        };
        if !ok {
            w.poison();
        }
    }

    pub(crate) fn witness_arm_value(&mut self, e: &almide_ir::IrExpr) {
        if self.settle_taken(crate::rc_ownership::rc_tail(e), 'm') {
            return;
        }
        if self.witness.as_ref().is_some_and(|w| !w.dead()) {
            self.witness_share_or_move(e, "arm-value:borrowed-temp");
        }
    }

    pub(crate) fn witness_pattern_views(&mut self, p: &almide_ir::IrPattern) {
        if self.witness.is_none() {
            return;
        }
        let (mut vars, mut rests) = (Vec::new(), Vec::new());
        pattern_binders(p, &mut vars);
        crate::patterns::named_rests(p, &mut rests);
        for v in vars.iter().map(|v| (v, false)).chain(rests.iter().map(|v| (v, true))) {
            let Some(&(idx, ty)) = self.locals.get(v.0) else { continue };
            if self.rc_droppable(ty)
                && let Some(w) = self.witness.as_mut()
            {
                if v.1 { w.rest_born(idx) } else { w.param_borrowed(idx) }
            }
        }
    }

    pub(crate) fn witness_decline(&mut self, reason: &str) {
        if let Some(w) = self.witness.as_mut() {
            w.decline(reason);
        }
    }
}

fn pattern_binders(p: &almide_ir::IrPattern, out: &mut Vec<almide_ir::VarId>) {
    use almide_ir::IrPattern as P;
    match p {
        P::Bind { var, .. } => out.push(*var),
        P::As { var, inner, .. } => {
            out.push(*var);
            pattern_binders(inner, out);
        }
        P::Constructor { args: ps, .. } | P::Tuple { elements: ps } => ps.iter().for_each(|q| pattern_binders(q, out)),
        P::Some { inner } | P::Ok { inner } | P::Err { inner } => pattern_binders(inner, out),
        P::RecordPattern { fields, .. } => {
            fields.iter().filter_map(|f| f.pattern.as_ref()).for_each(|q| pattern_binders(q, out));
        }
        P::List { elements, rest } => {
            elements.iter().for_each(|q| pattern_binders(q, out));
            if let Some(r) = rest.as_deref().filter(|r| !matches!(r, P::Bind { .. })) {
                pattern_binders(r, out);
            }
        }
        P::Wildcard | P::Literal { .. } | P::None => {}
    }
}
