use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_while(&mut self, cond: &IrExpr, body: &[IrStmt]) -> Result<(), EmitError> {
        let entry = self.ranges_enter_loop(cond, body);
        if self.try_mirror_swap(cond, body, &entry)? {
            self.ranges_leave_loop(cond, body);
            return Ok(());
        }
        let flags = self.hoist_cow_flags(Some(cond), body)?;
        let pre = if crate::cow_hoist::inert_cond(cond) {
            self.prejudge_first_stores(Some(cond), body, &|e: &mut Self| e.lower(cond, Some(BOOL)).map(|_| ()))?
        } else {
            Vec::new()
        };
        let ptrs = self.hoist_payload_ptrs(Some(cond), body, &pre)?;
        let _ = self.try_unroll_while(cond, body)?;
        let hoisted = self.hoist_invariant_counts(Some(cond), body)?;
        let limits = self.hoist_room_limits(Some(cond), body)?;
        let induction = self.induction_ranges(cond, body, &entry);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.emit_det_charge_const(1);
        self.witness_loop_open();
        for &(v, head, _) in &induction {
            self.int_ranges.insert(v, head);
        }
        let mut tests = Vec::new();
        crate::equal_run::flatten(cond, &mut tests);
        for test in &tests {
            self.lower(test, Some(BOOL))?;
            self.f.instructions().i32_eqz().br_if(1);
            self.witness_branch_open();
            self.witness_branch_arm();
            self.witness_loop_jump();
            self.witness_branch_arm();
        }
        for &(v, _, in_body) in &induction {
            self.int_ranges.insert(v, in_body);
        }
        self.lower_loop_body(body, false)?;
        for _ in &tests {
            self.witness_branch_close();
        }
        self.witness_loop_close();
        self.f.instructions().br(0).end().end();
        self.ranges_leave_loop(cond, body);
        self.drop_room_limits(limits);
        self.drop_hoisted_counts(hoisted);
        self.drop_payload_ptrs(ptrs);
        self.drop_prejudged(pre);
        self.drop_cow_flags(flags);
        Ok(())
    }

    pub(crate) fn lower_loop_body(&mut self, body: &[IrStmt], for_in: bool) -> Result<(), EmitError> {
        let saved = self.loop_ctl.take();
        let _in_loop = crate::carrier_release::InLoop::enter(body);
        let rest_floor = self.open_loop_rests();
        if for_in {
            self.f.instructions().block(BlockType::Empty);
            self.loop_ctl = Some((0, 2));
        } else {
            self.loop_ctl = Some((0, 1));
        }
        let outer_facts = self.bounds_facts.replace(Vec::new());
        let fixed_floor = self.fixed_facts.len();
        let carried = self.carry_loop_body_binds(body);
        crate::witness::bounds::open();
        let lowered = self.lower_stmts_moving(body, None, Self::lower_stmt_with_facts);
        crate::witness::bounds::close();
        (self.loop_carried, self.loop_carried_raw) = carried;
        self.loop_ctl = saved;
        self.fixed_facts.truncate(fixed_floor);
        lowered?;
        self.bounds_facts = outer_facts;
        if for_in {
            self.f.instructions().end();
        }
        self.close_loop_rests(rest_floor);
        Ok(())
    }

    pub(crate) fn lower_loop_jump(&mut self, brk: bool) -> Result<(), EmitError> {
        let Some((extra, delta)) = self.loop_ctl else {
            return unsup(if brk { "expr:Break" } else { "expr:Continue" });
        };
        self.release_jumped_rests();
        self.f.instructions().br(if brk { extra + delta } else { extra });
        self.witness_loop_jump();
        Ok(())
    }

    pub(crate) fn lower_stmt_in_label(&mut self, e: &IrExpr) -> Result<(), EmitError> {
        self.shift_loop_labels(1);
        self.branch_depth += 1;
        let r = self.lower_stmt_expr(e);
        self.branch_depth -= 1;
        self.shift_loop_labels(-1);
        r
    }

    pub(crate) fn shift_loop_labels(&mut self, by: i32) {
        if let Some((extra, _)) = self.loop_ctl.as_mut() {
            *extra = extra.checked_add_signed(by).expect("loop label depth underflow");
        }
    }

    pub(crate) fn try_lower_guard_loop_ctl(&mut self, cond: &IrExpr, else_: &IrExpr) -> Result<bool, EmitError> {
        if self.loop_ctl.is_none() || !ends_in_loop_ctl(else_) {
            return Ok(false);
        }
        self.lower(cond, Some(BOOL))?;
        self.f.instructions().i32_eqz().if_(BlockType::Empty);
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        self.lower_stmt_in_label(else_)?;
        let through_at = self.arm_anchor();
        self.witness_branch_arm();
        self.witness_branch_anchor(through_at);
        self.witness_branch_close();
        self.f.instructions().end();
        self.arm_anchor_bind(through_at);
        Ok(true)
    }
}

fn ends_in_loop_ctl(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Break | IrExprKind::Continue => true,
        IrExprKind::Block { expr: Some(tail), .. } => ends_in_loop_ctl(tail),
        IrExprKind::Block { stmts, expr: None } => matches!(
            stmts.last().map(|s| &s.kind),
            Some(IrStmtKind::Expr { expr }) if ends_in_loop_ctl(expr)
        ),
        _ => false,
    }
}
