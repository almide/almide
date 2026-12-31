use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

#[path = "stmts_loop.rs"]
mod stmts_loop;

#[path = "stmts_spend.rs"]
mod stmts_spend;

impl Emitter<'_> {
    pub(crate) fn lower_stmt_expr(&mut self, e: &IrExpr) -> Result<(), EmitError> {
        if !matches!(&e.kind, IrExprKind::Block { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. })
            && self.try_lower_main_err_carrier(e)?
        {
            return Ok(());
        }
        match &e.kind {
            IrExprKind::Block { stmts, expr } => {
                self.lower_block_stmts(stmts, expr.as_deref())?;
                if let Some(tail) = expr {
                    let outer = self.judged_global;
                    self.judged_global = self.judged_after(stmts.last(), tail).or(outer);
                    let done = self.lower_stmt_expr(tail);
                    self.judged_global = outer;
                    done?;
                }
                Ok(())
            }
            IrExprKind::Call { target, args, .. } => {
                if let Some(ty) = self.lower_call(target, args)? {
                    self.discard_result(e, ty);
                }
                Ok(())
            }
            IrExprKind::If { cond, then, else_ } => self.lower_stmt_if(cond, then, else_),
            IrExprKind::While { cond, body } => self.lower_while(cond, body),
            IrExprKind::Match { subject, arms } => self.lower_match(subject, arms, None).map(|_| ()),
            IrExprKind::Continue => self.lower_loop_jump(false),
            IrExprKind::Break => self.lower_loop_jump(true),
            IrExprKind::ForIn { var, var_tuple, iterable, body } => {
                self.lower_forin(*var, var_tuple.as_deref(), iterable, body)
            }
            IrExprKind::Unit => Ok(()),
            IrExprKind::Var { id } if matches!(self.locals.get(id), Some(&(_, SliceTy::Unit))) => Ok(()),
            IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => {
                let ty = self.lower(e, None)?;
                self.discard_result(e, ty);
                Ok(())
            }
            _ => {
                let ty = self.lower(e, None)?;
                self.discard_result(e, ty);
                Ok(())
            }
        }
    }

    pub(crate) fn discard_result(&mut self, e: &IrExpr, ty: SliceTy) {
        if self.rc_droppable(ty) && self.rc_owned_result(e) {
            let dec = self.dec_fn_of(ty);
            self.f.instructions().call(dec);
            if matches!(crate::rc_ownership::rc_tail(e).kind, IrExprKind::Var { .. }) {
                self.witness_decline("stmt:Expr:Var-owned");
            } else {
                self.witness_discard();
            }
        } else {
            self.f.instructions().drop();
        }
    }

    fn lower_stmt_if(
        &mut self,
        cond: &IrExpr,
        then: &IrExpr,
        else_: &IrExpr,
    ) -> Result<(), EmitError> {
        let mut tests = Vec::new();
        if matches!(else_.kind, IrExprKind::Unit) {
            crate::equal_run::flatten(cond, &mut tests);
        }
        match tests.split_first() {
            Some((first, rest)) => self.lower_stmt_if_tests(first, rest, cond, then, else_),
            None => self.lower_stmt_if_tests(cond, &[], cond, then, else_),
        }
    }

    fn lower_stmt_if_tests(
        &mut self,
        test: &IrExpr,
        rest: &[&IrExpr],
        cond: &IrExpr,
        then: &IrExpr,
        else_: &IrExpr,
    ) -> Result<(), EmitError> {
        self.lower(test, Some(BOOL))?;
        self.f.instructions().if_(BlockType::Empty);
        let then_at = self.arm_anchor_here();
        if let Some((extra, _)) = self.loop_ctl.as_mut() {
            *extra += 1;
        }
        self.branch_depth += 1;
        self.witness_branch_open();
        let arms = (|| {
            self.witness_branch_arm();
            self.witness_branch_anchor(then_at);
            if let Some((next, more)) = rest.split_first() {
                self.lower_stmt_if_tests(next, more, cond, then, else_)?;
            } else {
                self.room_proven = self.proven_room(cond, then);
                let then_ok = self.lower_stmt_expr(then);
                self.room_proven = None;
                then_ok?;
            }
            self.f.instructions().else_();
            let else_at = self.arm_anchor_here();
            self.witness_branch_arm();
            self.witness_branch_anchor(else_at);
            self.lower_stmt_expr(else_)
        })();
        self.witness_branch_close();
        self.branch_depth -= 1;
        arms?;
        self.f.instructions().end();
        if let Some((extra, _)) = self.loop_ctl.as_mut() {
            *extra -= 1;
        }
        Ok(())
    }

    fn lower_stmt_guard(&mut self, cond: &IrExpr, else_: &IrExpr) -> Result<(), EmitError> {
        if self.try_lower_guard_loop_ctl(cond, else_)? {
            return Ok(());
        }
        if self.region_repair.is_some() {
            return unsup("guard-in-region-arm");
        }
        let mut tests = Vec::new();
        if scalar_literal(else_) {
            crate::equal_run::flatten(cond, &mut tests);
        } else {
            tests.push(cond);
        }
        for test in tests {
            self.lower_guard_test(test, else_)?;
        }
        Ok(())
    }

    fn lower_guard_test(&mut self, cond: &IrExpr, else_: &IrExpr) -> Result<(), EmitError> {
        self.lower(cond, Some(BOOL))?;
        self.f.instructions().i32_eqz().if_(BlockType::Empty);
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        match self.fn_ret {
            Some(want) => {
                let bare = crate::data::err_channel::through_empty_blocks(else_);
                let ret_direct = match &bare.kind {
                    IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }
                        if matches!(want, SliceTy::Result(..))
                            && slice_ty_of(&expr.ty, self.types) == Some(want) =>
                    {
                        Some(&**expr)
                    }
                    _ => None,
                };
                let ret_e = ret_direct.unwrap_or(else_);
                match self.raw_effect_else(want, ret_direct, else_) {
                    Some(raw) => {
                        self.lower_raw_effect_exit(else_, raw, want)?;
                        if raw != SliceTy::Unit {
                            self.witness_exit_value(else_, raw);
                        }
                        self.witness_tail_owned();
                    }
                    None => {
                        self.lower(ret_e, Some(want))?;
                        if self.rc_droppable(want) && !self.rc_owned_result(ret_e) {
                            self.rc_inc_top();
                        }
                        self.witness_exit_value(ret_e, want);
                    }
                }
                let plan = self.exit_plan(crate::exit_plan::Continuation::GuardReturn);
                self.emit_exit(&plan);
                self.f.instructions().return_();
            }
            None => {
                if !self.try_lower_main_err_carrier(else_)? {
                    self.lower_stmt_expr(else_)?;
                }
                let plan = self.exit_plan(crate::exit_plan::Continuation::GuardReturn);
                self.emit_exit(&plan);
                self.f.instructions().return_();
            }
        }
        self.f.instructions().end();
        let through_at = self.arm_anchor_here();
        self.witness_branch_arm();
        self.witness_branch_anchor(through_at);
        self.witness_branch_close();
        Ok(())
    }

    fn lower_stmt_bind(&mut self, var: &VarId, value: &IrExpr) -> Result<(), EmitError> {
        if let Some(&(sl, el, _)) = self.deferred_ranges.get(var) {
            let IrExprKind::Range { start, end, .. } = &value.kind else {
                return unsup("bind:deferred-non-range");
            };
            self.lower(start, Some(INT))?;
            self.f.instructions().local_set(sl);
            self.lower(end, Some(INT))?;
            self.f.instructions().local_set(el);
            return Ok(());
        }
        let Some(&(idx, declared)) = self.locals.get(var) else {
            return unsup("bind:unmapped");
        };
        let moved = self.take_rebind_move(value, declared);
        self.lower(value, Some(declared))?;
        if self.rc_droppable(declared) && !self.rc_owned_result(value) && moved.is_none() {
            self.rc_inc_top();
        }
        if self.cells.contains(var) {
            let hv = self.hold_val(declared)?;
            self.f.instructions().local_set(hv);
            let dec_cell = self.dec_cell_fn(declared);
            self.f.instructions().local_get(idx).call(dec_cell);
            self.rc_own(idx, declared);
            match moved {
                Some((_, src)) => self.empty_rebound_into_cell(idx, src),
                None => self.witness_cell_bind(idx, declared, value),
            }
            self.f
                .instructions()
                .i32_const(declared.slot_size() as i32)
                .call(F_ALLOC)
                .local_tee(idx)
                .local_get(hv);
            self.store_ty_slot(declared, 0);
            self.release_val(declared);
        } else {
            if self.rc_droppable(declared) {
                if self.bind_into_null != Some(*var) {
                    let dec = self.dec_fn_of(declared);
                    self.f.instructions().local_get(idx).call(dec);
                } else {
                    self.null_temps.insert(idx);
                }
                self.rc_own(idx, declared);
                if self.witness.is_some() && moved.is_none() {
                    let into_null = self.bind_into_null == Some(*var);
                    if let Some(w) = self.witness.as_mut() {
                        w.next_bind_into_null(into_null);
                    }
                    self.witness_bind(idx, declared, value);
                    if let Some(w) = self.witness.as_mut() {
                        w.next_bind_into_null(false);
                    }
                }
            }
            self.f.instructions().local_set(idx);
            if let Some((_, src)) = moved {
                let into_null = self.rc_droppable(declared) && self.bind_into_null == Some(*var);
                if let Some(w) = self.witness.as_mut() {
                    w.next_bind_into_null(into_null);
                }
                self.empty_rebound(idx, src);
                if let Some(w) = self.witness.as_mut() {
                    w.next_bind_into_null(false);
                }
            }
        }
        Ok(())
    }

    fn lower_map_insert_writeback(&mut self, target: &VarId, key: &IrExpr, value: &IrExpr) -> Result<(), EmitError> {
        let var_expr = IrExpr { kind: IrExprKind::Var { id: *target }, ty: Ty::Unit, span: None, def_id: None };
        let args = self.owned_call_marks.pin_args(vec![var_expr, key.clone(), value.clone()]);
        self.arm_scope(|em| em.lower_map_call("insert", &args, None))?;
        Ok(())
    }

    pub(crate) fn rc_own(&mut self, idx: u32, ty: SliceTy) {
        self.rc_owned.insert(idx);
        self.owned_ty.insert(idx, ty);
    }

    pub(crate) fn lower_stmt_kind(&mut self, s: &IrStmt) -> Result<(), EmitError> {
        match &s.kind {
            IrStmtKind::Bind { var, value, .. } => self.lower_stmt_bind(var, value),
            IrStmtKind::FieldAssign { target, field, value } => {
                self.lower_field_assign(target, std::slice::from_ref(field), value)
            }
            IrStmtKind::MapInsert { target, key, value } => {
                if self.routine(|r: &bool| *r, |em| em.try_map_set_in_place(target, key, value))? {
                    return Ok(());
                }
                self.routine(|_: &()| true, |em| em.lower_map_insert_writeback(target, key, value))
            }
            IrStmtKind::Assign { var, value } => self.lower_assign(var, value),
            IrStmtKind::IndexAssign { target, index, value } => {
                self.lower_index_assign(target, index, value)
            }
            IrStmtKind::Expr { expr } => self.lower_stmt_expr(expr),
            IrStmtKind::BindDestructure { pattern, value } => {
                let ty = self.lower(value, None)?;
                let scr = self.scr_i32_local;
                self.f.instructions().local_set(scr);
                self.emit_pattern_binds(pattern, ty, scr)?;
                self.witness_pattern_views(pattern);
                Ok(())
            }
            IrStmtKind::Comment { .. } => Ok(()),
            IrStmtKind::Guard { cond, else_ } => self.lower_stmt_guard(cond, else_),
            other => unsup(&format!("stmt:{}", stmt_kind_name(other))),
        }
    }

    fn range_exit_test(&mut self, var_idx: u32, floor: u32, stop: u32, inclusive: bool) {
        let mut i = self.f.instructions();
        i.local_get(var_idx).local_get(stop);
        if inclusive {
            i.i64_gt_s();
            i.local_get(var_idx).local_get(floor).i64_lt_s();
            i.i32_or();
        } else {
            i.i64_ge_s();
        }
    }

    pub(crate) fn lower_forin(
        &mut self,
        var: VarId,
        var_tuple: Option<&[VarId]>,
        iterable: &IrExpr,
        body: &[IrStmt],
    ) -> Result<(), EmitError> {
        let Some(&(var_idx, var_ty)) = self.locals.get(&var) else {
            return unsup("bind:unmapped");
        };

                if let IrExprKind::Range { start, end, inclusive } = &iterable.kind {
                    if var_ty != INT {
                        return unsup("forin-range-nonint");
                    }
                    if var_tuple.is_none() && self.try_strided_range(var, crate::stride::Bounds::Exprs(start, end), *inclusive, body)? {
                        return Ok(());
                    }
                    self.lower(start, Some(INT))?;
                    self.f.instructions().local_set(var_idx);
                    self.lower(end, Some(INT))?;
                    let stop = self.hold_i64()?;
                    self.f.instructions().local_set(stop);
                    self.runs_before_rounds((var, var_tuple), iterable, (var_idx, stop), body)?;
                    let floor = self.hold_i64()?;
                    self.f.instructions().local_get(var_idx).local_set(floor);
                    let flags = self.hoist_cow_flags(None, body)?;
                    let incl = *inclusive;
                    let pre = self.prejudge_first_stores(None, body, &|e: &mut Self| {
                        e.range_exit_test(var_idx, floor, stop, incl);
                        e.f.instructions().i32_eqz();
                        Ok(())
                    })?;
                    let ptrs = self.hoist_payload_ptrs(None, body, &pre)?;
                    let limits = self.hoist_room_limits(None, body)?;
                    self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
                    self.emit_det_charge_const(1);
                    self.range_exit_test(var_idx, floor, stop, *inclusive);
                    self.f.instructions().br_if(1);
                    self.witness_loop_open();
                    self.lower_loop_body(body, true)?;
                    self.witness_loop_close();
                    self.f
                        .instructions()
                        .local_get(var_idx)
                        .i64_const(1)
                        .i64_add()
                        .local_set(var_idx)
                        .br(0)
                        .end()
                        .end();
                    self.drop_room_limits(limits);
                    self.drop_payload_ptrs(ptrs);
                    self.drop_prejudged(pre);
                    self.drop_cow_flags(flags);
                    self.release_i64();
                    self.release_i64();
                    return Ok(());
                }
                if let IrExprKind::Var { id } = &iterable.kind
                    && let Some(&(sl, el, inclusive)) = self.deferred_ranges.get(id)
                {
                    {
                        if var_ty != INT {
                            return unsup("forin-range-nonint");
                        }
                        if var_tuple.is_none() && self.try_strided_range(var, crate::stride::Bounds::Locals(sl, el), inclusive, body)? {
                            return Ok(());
                        }
                        self.f.instructions().local_get(sl).local_set(var_idx);
                        let flags = self.hoist_cow_flags(None, body)?;
                        let pre = self.prejudge_first_stores(None, body, &|e: &mut Self| {
                            e.range_exit_test(var_idx, sl, el, inclusive);
                            e.f.instructions().i32_eqz();
                            Ok(())
                        })?;
                        let ptrs = self.hoist_payload_ptrs(None, body, &pre)?;
                        let limits = self.hoist_room_limits(None, body)?;
                        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
                        self.emit_det_charge_const(1);
                        self.range_exit_test(var_idx, sl, el, inclusive);
                        self.f.instructions().br_if(1);
                        self.witness_loop_open();
                        self.lower_loop_body(body, true)?;
                        self.witness_loop_close();
                        self.f
                            .instructions()
                            .local_get(var_idx)
                            .i64_const(1)
                            .i64_add()
                            .local_set(var_idx)
                            .br(0)
                            .end()
                            .end();
                        self.drop_room_limits(limits);
                        self.drop_payload_ptrs(ptrs);
                    self.drop_prejudged(pre);
                        self.drop_cow_flags(flags);
                        return Ok(());
                    }
                }
                let plan = self.cursor_plan((var, var_ty), var_tuple, iterable, body);
                let iter_ty = self.lower(iterable, None)?;
                let elem = match iter_ty {
                    SliceTy::List(h) => self.types.el(h),
                    SliceTy::Map(kh, vh) => {
                        let (k, v) = (self.types.el(kh), self.types.el(vh));
                        let Some(&[tk, tv]) = var_tuple else {
                            return unsup("forin-map-nontuple");
                        };
                        let (Some(&(ki, _)), Some(&(vi, _))) =
                            (self.locals.get(&tk), self.locals.get(&tv))
                        else {
                            return unsup("bind:unmapped");
                        };
                        let (koff, voff, esz) = crate::collections::entry_layout(k, v);
                        let owned = self.rc_owned_result(iterable);
                        let drop_map = self.dec_fn_of(SliceTy::Map(kh, vh));
                        let bh = self.hold_i32()?;
                        let cur = self.hold_i32()?;
                        let end = self.hold_i32()?;
                        self.f.instructions().local_set(bh);
                        if !owned {
                            self.f.instructions().local_get(bh).call(crate::F_INC);
                        }
                        if let Some(w) = self.witness.as_mut() {
                            w.cursor_take(owned, bh);
                        }
                        self.rc_owned.insert(bh);
                        self.owned_ty.insert(bh, SliceTy::Map(kh, vh));
                        {
                            let mut i = self.f.instructions();
                            i.local_get(bh)
                                .i32_const(almide_layout::PAYLOAD as i32)
                                .i32_add()
                                .local_set(cur);
                            i.local_get(cur)
                                .local_get(bh)
                                .i32_load(len_memarg())
                                .i32_add()
                                .local_set(end);
                            i.block(BlockType::Empty).loop_(BlockType::Empty);
                            self.emit_det_charge_const(1);
                            let mut i = self.f.instructions();
                            i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
                            i.local_get(cur).i32_const(koff as i32).i32_add();
                        }
                        self.witness_loop_open();
                        self.load_ty_slot_at(k);
                        self.f.instructions().local_set(ki);
                        self.witness_view_local(ki, k);
                        self.f.instructions().local_get(cur).i32_const(voff as i32).i32_add();
                        self.load_ty_slot_at(v);
                        self.f.instructions().local_set(vi);
                        self.witness_view_local(vi, v);
                        self.lower_loop_body(body, true)?;
                        self.witness_loop_close();
                        self.f
                            .instructions()
                            .local_get(cur)
                            .i32_const(esz as i32)
                            .i32_add()
                            .local_set(cur)
                            .br(0)
                            .end()
                            .end();
                        self.rc_owned.remove(&bh);
                        self.owned_ty.remove(&bh);
                        self.f.instructions().local_get(bh).call(drop_map);
                        if let Some(w) = self.witness.as_mut() {
                            w.cursor_release(bh);
                        }
                        self.release_i32();
                        self.release_i32();
                        self.release_i32();
                        return Ok(());
                    }
                    other => return unsup(&format!("forin-iter:{other:?}")),
                };
                if var_ty != elem {
                    return unsup("forin-var-ty");
                }
                let stride = elem.slot_size();
                let owned = self.rc_owned_result(iterable);
                let drop_list = self.dec_fn_of(iter_ty);
                let base = self.hold_i32()?;
                let count = self.hold_i32()?;
                let cur = self.hold_i32()?;
                self.f.instructions().local_set(base);
                if !owned {
                    self.f.instructions().local_get(base).call(crate::F_INC);
                    crate::witness::bounds::hold(self.f);
                }
                self.cursor_holds(&plan, iterable);
                if let Some(w) = self.witness.as_mut() {
                    w.cursor_take(owned, base);
                }
                self.rc_owned.insert(base);
                self.owned_ty.insert(base, iter_ty);
                self.f
                    .instructions()
                    .local_get(base)
                    .i32_load(len_memarg())
                    .i32_const(stride as i32)
                    .i32_div_u()
                    .local_set(count)
                    .i32_const(0)
                    .local_set(cur);
                let take = self.take_cursor_open(&plan, owned, elem, (base, cur), var_idx)?;
                let limits = self.hoist_room_limits(None, body)?;
                self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
                self.emit_det_charge_const(1);
                let site = crate::witness::bounds::loop_header();
                self.f.instructions().local_get(cur).local_get(count).i32_ge_u().br_if(1);
                crate::witness::bounds::exit(site, self.f);
                self.f
                    .instructions()
                    .local_get(base)
                    .local_get(cur)
                    .i32_const(stride as i32)
                    .i32_mul()
                    .i32_add();
                self.witness_loop_open();
                self.load_ty_slot(elem, 0);
                crate::witness::bounds::access(site, false, self.f);
                if site.is_some() {
                    crate::witness::bounds::close();
                }
                self.f.instructions().local_set(var_idx);
                self.witness_view_local(var_idx, elem);
                self.take_site_enter(&take);
                if let Some(tvars) = var_tuple {
                    let SliceTy::Tuple(ti) = elem else {
                        return unsup("forin-tuple-nontuple");
                    };
                    let def = self.types.tuple_def(ti);
                    if def.fields.len() != tvars.len() {
                        return unsup("forin-tuple-arity");
                    }
                    for (tv, (fty, off)) in tvars.iter().zip(def.fields) {
                        let Some(&(tidx, _)) = self.locals.get(tv) else {
                            return unsup("bind:unmapped");
                        };
                        self.f.instructions().local_get(var_idx);
                        self.load_ty_slot(fty, off);
                        self.f.instructions().local_set(tidx);
                        self.witness_view_local(tidx, fty);
                    }
                }
                self.lower_loop_body(body, true)?;
                self.take_site_leave(&take)?;
                self.witness_loop_close();
                self.f
                    .instructions()
                    .local_get(cur)
                    .i32_const(1)
                    .i32_add()
                    .local_set(cur)
                    .br(0)
                    .end()
                    .end();
                self.drop_room_limits(limits);
                self.rc_owned.remove(&base);
                self.owned_ty.remove(&base);
                self.f.instructions().local_get(base).call(drop_list);
                if let Some(w) = self.witness.as_mut() {
                    w.cursor_release(base);
                }
                self.take_site_close(take.is_some());
                self.release_i32();
                self.release_i32();
                self.release_i32();
                Ok(())
                }

}

fn scalar_literal(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Unit | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } => true,
        IrExprKind::UnOp { operand, .. } => {
            matches!(operand.kind, IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. })
        }
        _ => false,
    }
}

#[path = "stmts_assign.rs"]
mod assign;
