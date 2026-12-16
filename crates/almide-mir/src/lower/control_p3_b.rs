impl LowerCtx {
    pub(crate) fn drop_arm_locals(&mut self, mark: usize) {
        let mark = mark.min(self.live_heap_handles.len());
        let dropped = self.live_heap_handles.split_off(mark);
        if !dropped.is_empty() && !self.globals.is_empty() {
            let globals = &self.globals;
            self.value_of.retain(|var, v| !(globals.contains_key(var) && dropped.contains(v)));
        }
        for v in dropped.into_iter().rev() {
            let op = self.drop_op_for(v);
            self.ops.push(op);
        }
    }

    fn lower_for_in_iterable(&mut self, iterable: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if !is_heap_ty(&iterable.ty) || matches!(&iterable.kind, IrExprKind::Range { .. }) {
            self.record_elided_calls(iterable);
            return Ok(None);
        }
        let first = self.lower_call_args(std::slice::from_ref(iterable))?.into_iter().next();
        Ok(match first {
            Some(CallArg::Handle(v)) => Some(v),
            _ => None,
        })
    }

    pub(crate) fn lower_for_in(
        &mut self,
        var: VarId,
        var_tuple: &Option<Vec<VarId>>,
        iterable: &IrExpr,
        body: &[IrStmt],
    ) -> Result<(), LowerError> {
        if let IrExprKind::Var { id } = &iterable.kind {
            if let Some(range) = self.range_counting_vars.get(id).cloned() {
                if self.try_lower_scalar_for_range(var, var_tuple, &range, body) {
                    return Ok(());
                }
                let bind_var = *id;
                self.range_counting_vars.remove(&bind_var);
                self.lower_bind(bind_var, &iterable.ty, &range)?;
            }
        }
        if self.try_lower_scalar_for_range(var, var_tuple, iterable, body)
            || self.try_lower_scalar_for_list(var, var_tuple, iterable, body)
            || self.try_lower_scalar_for_map(var, var_tuple, iterable, body)
        {
            return Ok(());
        }
        let container = self.lower_for_in_iterable(iterable)?;
        self.precopy_frame_mutated_params(body);
        let mark = self.live_heap_handles.len();
        let vars: Vec<VarId> = match var_tuple {
            Some(vs) => vs.clone(),
            None => vec![var],
        };
        for v in vars {
            let elem_ty = find_var_ty(body, v);
            let elem_heap = elem_ty.as_ref().map(|t| is_heap_ty(t)).unwrap_or(false);
            if elem_heap {
                if elem_ty.as_ref().is_some_and(|t| self.aggregate_field_tys(t).is_some())
                    && body_reads_var_field(body, v)
                {
                    return Err(LowerError::Unsupported(
                        "for-in over a List of heap aggregates (tuple/record) whose element is read \
                         via a direct field/index (`for p in ps { p.0 }`) is not in this brick: the \
                         model-one-iteration fallback aliases the element to the whole container, so \
                         the projection would read the container — walled to avoid a silent \
                         miscompile (needs the heap-aggregate per-element borrow)"
                            .into(),
                    ));
                }
                let src = container.ok_or_else(|| {
                    LowerError::Unsupported(
                        "for-in heap loop variable over a non-container iterable not in this brick".into(),
                    )
                })?;
                let dst = self.fresh_value();
                self.ops.push(Op::Dup { dst, src });
                self.value_of.insert(v, dst);
                self.live_heap_handles.push(dst);
            } else {
                if crate::lower::strict_values() {
                    return Err(crate::lower::strict_const_wall("for-in loop variable"));
                }
                let dst = self.fresh_value();
                self.ops.push(Op::Const { dst });
                self.value_of.insert(v, dst);
            }
        }
        self.in_frame += 1;
        for stmt in body {
            self.lower_stmt(stmt)?;
        }
        self.in_frame -= 1;
        self.wall_break_over_heap_frame(body, "for-in", mark)?;
        self.drop_arm_locals(mark);
        Ok(())
    }

    pub(crate) fn precopy_branch_mutated_params(&mut self, body: &IrExpr) {
        self.precopy_mutated_params(branch_place_targets(body));
    }

    pub(crate) fn precopy_frame_mutated_params(&mut self, body: &[IrStmt]) {
        if !crate::lower::owned_tco_slots() {
            self.precopy_mutated_params(frame_place_targets(body));
        }
    }

    fn precopy_mutated_params(&mut self, targets: Vec<VarId>) {
        for var in targets {
            let Some(&val) = self.value_of.get(&var) else { continue };
            let Some(ty) = self.var_decl_tys.get(&var).cloned() else { continue };
            if self.param_values.contains(&val) && is_heap_ty(&ty) {
                let owned = self.fresh_value();
                self.ops.push(Op::Dup { dst: owned, src: val });
                self.value_of.insert(var, owned);
                self.live_heap_handles.push(owned);
                self.seed_call_named_heap_read_shape(owned, &ty);
            }
        }
    }

    pub(crate) fn precopy_borrowed_reassign_slots(&mut self, body: &[IrStmt]) {
        for (var, ty) in collect_field_mutator_roots(body) {
            if let Some(&val) = self.value_of.get(&var) {
                if self.param_values.contains(&val) && self.aggregate_field_tys(&ty).is_some() {
                    let owned = self.fresh_value();
                    self.ops.push(Op::Dup { dst: owned, src: val });
                    self.value_of.insert(var, owned);
                    self.live_heap_handles.push(owned);
                    self.seed_call_named_heap_read_shape(owned, &ty);
                }
            }
        }
        let mut vars: Vec<VarId> = Vec::new();
        collect_heap_reassign_vars(body, &mut vars);
        self.precopy_borrowed_vars(vars);
        self.precopy_frame_mutated_params(body);
    }

    pub(crate) fn precopy_borrowed_vars(&mut self, vars: Vec<VarId>) {
        for var in vars {
            if let Some(&val) = self.value_of.get(&var) {
                if self.param_values.contains(&val) {
                    let owned = self.fresh_value();
                    self.ops.push(Op::Dup { dst: owned, src: val });
                    self.value_of.insert(var, owned);
                    self.live_heap_handles.push(owned);
                    let ty = self.var_decl_tys.get(&var).cloned();
                    if let Some(ty) = ty.filter(|t| self.aggregate_field_tys(t).is_some()) {
                        self.seed_call_named_heap_read_shape(owned, &ty);
                    }
                }
            }
        }
    }

    pub(crate) fn try_lower_scalar_while(&mut self, cond: &IrExpr, body: &[IrStmt]) -> bool {
        if !matches!(cond.ty, Ty::Int | Ty::Bool) {
            return false;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        let value_of_snapshot = self.value_of.clone();
        self.precopy_borrowed_reassign_slots(body);
        self.precopy_native_while_condition(cond);

        self.ops.push(Op::LoopStart);
        let cond_v = match self.lower_while_condition(cond) {
            Some(v) => v,
            None => {
                self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
                return false;
            }
        };
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });

        let body_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.scalar_loop_depth += 1;
        let result = self.lower_while_body_stmts(body);
        if let Err(error) = &result {
            crate::trace::trace_for("ALMIDE_DBG_LOWER_FN", &self.fn_name,
                || format!("WHILE body declined in {}: {error:?}", self.fn_name));
        }
        let ok = result.is_ok();
        self.scalar_loop_depth -= 1;
        self.in_frame -= 1;

        if !ok {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        }
        self.drop_arm_locals(body_mark);
        self.ops.push(Op::LoopEnd);
        true
    }

    fn strip_trailing_break_expr(e: &IrExpr) -> Option<IrExpr> {
        let IrExprKind::Block { stmts, expr } = &e.kind else { return None };
        if let Some(t) = expr.as_deref() {
            if matches!(t.kind, IrExprKind::Break) && !stmts.is_empty() {
                return Some(IrExpr {
                    kind: IrExprKind::Block { stmts: stmts.clone(), expr: None },
                    ty: almide_lang::types::Ty::Unit,
                    span: e.span.clone(),
                    def_id: e.def_id,
                });
            }
            return None;
        }
        if stmts.len() >= 2 {
            if let IrStmtKind::Expr { expr: last } = &stmts[stmts.len() - 1].kind {
                if matches!(last.kind, IrExprKind::Break) {
                    return Some(IrExpr {
                        kind: IrExprKind::Block {
                            stmts: stmts[..stmts.len() - 1].to_vec(),
                            expr: None,
                        },
                        ty: almide_lang::types::Ty::Unit,
                        span: e.span.clone(),
                        def_id: e.def_id,
                    });
                }
            }
        }
        None
    }

    pub(crate) fn lower_while_body_stmts(&mut self, stmts: &[IrStmt]) -> Result<(), LowerError> {
        for (k, stmt) in stmts.iter().enumerate() {
            if let IrStmtKind::Expr { expr } = &stmt.kind {
                if while_body_is_continue(expr) {
                    return Ok(());
                }
                if let IrExprKind::If { cond, then, else_ } = &expr.kind {
                    if while_body_is_continue(then) && while_body_is_unit(else_) {
                        return self.lower_while_body_continue_guard(cond, &stmts[k + 1..]);
                    }
                }
            }
            self.lower_while_body_stmt(stmt)?;
        }
        Ok(())
    }

    fn lower_while_body_continue_guard(
        &mut self,
        cond: &IrExpr,
        rest: &[IrStmt],
    ) -> Result<(), LowerError> {
        let c = self.lower_scalar_value(cond).ok_or_else(|| {
            LowerError::Unsupported("while conditional-continue cond".into())
        })?;
        let one = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one, value: 1 });
        let nc = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: nc, op: IntOp::Sub, a: one, b: c });
        self.ops.push(Op::IfThen { cond: nc, dst: None });
        let mark = self.live_heap_handles.len();
        self.lower_while_body_stmts(rest)?;
        self.drop_arm_locals(mark);
        self.ops.push(Op::Else { val: None });
        self.ops.push(Op::EndIf { val: None });
        Ok(())
    }

    fn lower_while_body_stmt(&mut self, stmt: &IrStmt) -> Result<(), LowerError> {
        fn is_break(e: &IrExpr) -> bool {
            match &e.kind {
                IrExprKind::Break => true,
                IrExprKind::Block { stmts, expr } => {
                    (stmts.is_empty() && expr.as_deref().is_some_and(is_break))
                        || (expr.is_none()
                            && stmts.len() == 1
                            && matches!(&stmts[0].kind,
                                IrStmtKind::Expr { expr } if is_break(expr)))
                }
                _ => false,
            }
        }
        fn is_unit(e: &IrExpr) -> bool {
            match &e.kind {
                IrExprKind::Unit => true,
                IrExprKind::Block { stmts, expr } => {
                    stmts.is_empty() && expr.as_deref().map_or(true, is_unit)
                }
                _ => false,
            }
        }
        if let IrStmtKind::Expr { expr } = &stmt.kind {
            if matches!(expr.kind, IrExprKind::Break) {
                let z = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: z, value: 0 });
                self.ops.push(Op::LoopBreakUnless { cond: z });
                return Ok(());
            }
            if let IrExprKind::If { cond, then, else_ } = &expr.kind {
                if is_break(else_) {
                    let c = self.lower_scalar_value(cond).ok_or_else(|| {
                        LowerError::Unsupported("while conditional-break cond".into())
                    })?;
                    self.ops.push(Op::LoopBreakUnless { cond: c });
                    return self.lower_while_body_inline(then);
                }
                if is_break(then) && is_unit(else_) {
                    let c = self.lower_scalar_value(cond).ok_or_else(|| {
                        LowerError::Unsupported("while conditional-break cond".into())
                    })?;
                    let one = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst: one, value: 1 });
                    let nc = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: nc, op: IntOp::Sub, a: one, b: c });
                    self.ops.push(Op::LoopBreakUnless { cond: nc });
                    return Ok(());
                }
                if let Some(then_stripped) = Self::strip_trailing_break_expr(then) {
                    if !body_breaks_or_continues(std::slice::from_ref(&IrStmt {
                        kind: IrStmtKind::Expr { expr: then_stripped.clone() },
                        span: stmt.span.clone(),
                    })) && !body_breaks_or_continues(std::slice::from_ref(&IrStmt {
                        kind: IrStmtKind::Expr { expr: (**else_).clone() },
                        span: stmt.span.clone(),
                    })) && !crate::lower::expr_contains_call(cond)
                    {
                        let c = self.lower_scalar_value(cond).ok_or_else(|| {
                            LowerError::Unsupported("while conditional-break cond".into())
                        })?;
                        let unit_if = IrStmt {
                            kind: IrStmtKind::Expr {
                                expr: IrExpr {
                                    kind: IrExprKind::If {
                                        cond: cond.clone(),
                                        then: Box::new(then_stripped),
                                        else_: else_.clone(),
                                    },
                                    ty: almide_lang::types::Ty::Unit,
                                    span: expr.span.clone(),
                                    def_id: expr.def_id,
                                },
                            },
                            span: stmt.span.clone(),
                        };
                        self.lower_stmt(&unit_if)?;
                        let one = self.fresh_value();
                        self.ops.push(Op::ConstInt { dst: one, value: 1 });
                        let nc = self.fresh_value();
                        self.ops.push(Op::IntBinOp { dst: nc, op: IntOp::Sub, a: one, b: c });
                        self.ops.push(Op::LoopBreakUnless { cond: nc });
                        return Ok(());
                    }
                }
            }
        }
        if body_breaks_or_continues(std::slice::from_ref(stmt)) {
            return Err(LowerError::Unsupported(
                "unrecognized break/continue in a while body (lower_stmt would silently \
                 swallow it) not in this brick"
                    .into(),
            ));
        }
        self.lower_stmt(stmt)
    }

    fn lower_while_body_inline(&mut self, e: &IrExpr) -> Result<(), LowerError> {
        match &e.kind {
            IrExprKind::Unit => Ok(()),
            IrExprKind::Block { stmts, expr } => {
                for s in stmts {
                    self.lower_while_body_stmt(s)?;
                }
                match expr.as_deref() {
                    Some(t) => self.lower_while_body_inline(t),
                    None => Ok(()),
                }
            }
            _ => self.lower_while_body_stmt(&IrStmt {
                kind: IrStmtKind::Expr { expr: e.clone() },
                span: e.span.clone(),
            }),
        }
    }

    fn rollback_scalar_loop(
        &mut self,
        ops_mark: usize,
        lhh_mark: usize,
        lifted_mark: usize,
        value_of_snapshot: std::collections::HashMap<almide_ir::VarId, ValueId>,
    ) {
        self.ops.truncate(ops_mark);
        self.live_heap_handles.truncate(lhh_mark);
        self.lifted.truncate(lifted_mark);
        self.value_of = value_of_snapshot;
    }

    pub(crate) fn try_lower_heap_result_if(
        &mut self,
        cond: &IrExpr,
        then: &IrExpr,
        else_: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if !is_heap_ty(result_ty) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let result = self.lower_heap_result_if_inner(cond, then, else_, result_ty);
        if result.is_none() {
            self.ops.truncate(ops_mark);
            self.live_heap_handles.truncate(lhh_mark);
        }
        result
    }

    fn lower_heap_result_cond(&mut self, cond: &IrExpr) -> Option<ValueId> {
        let frame = self.live_heap_handles.len();
        if let Some(v) = self.lower_scalar_value(cond) {
            self.drop_arm_locals(frame);
            return Some(v);
        }
        if let IrExprKind::Call { .. } = &cond.kind {
            if !is_heap_ty(&cond.ty) {
                if let Some(v) = self.try_lower_scalar_call(cond, &cond.ty) {
                    self.drop_arm_locals(frame);
                    return Some(v);
                }
            }
        }
        if let IrExprKind::BinOp { op: op @ (almide_ir::BinOp::Eq | almide_ir::BinOp::Neq), left, right } = &cond.kind {
            if matches!(cond.ty, Ty::Bool) && is_heap_ty(&left.ty) {
                if let Some(v) = self.lower_heap_eq_cond(left, right, matches!(op, almide_ir::BinOp::Neq)) {
                    self.drop_arm_locals(frame);
                    return Some(v);
                }
            }
        }
        None
    }

    fn lower_heap_eq_cond(&mut self, left: &IrExpr, right: &IrExpr, negate: bool) -> Option<ValueId> {
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let ty = &left.ty;
        let eq = match self.lower_heap_eq_typed_materialized(left, right, ty) {
            Some(eq) => eq,
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
        };
        if !negate {
            return Some(eq);
        }
        let one = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one, value: 1 });
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op: IntOp::Sub, a: one, b: eq });
        Some(dst)
    }
}

fn while_body_is_continue(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Continue => true,
        IrExprKind::Block { stmts, expr } => {
            (stmts.is_empty() && expr.as_deref().is_some_and(while_body_is_continue))
                || (expr.is_none()
                    && stmts.len() == 1
                    && matches!(&stmts[0].kind,
                        IrStmtKind::Expr { expr } if while_body_is_continue(expr)))
        }
        _ => false,
    }
}

fn while_body_is_unit(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Unit => true,
        IrExprKind::Block { stmts, expr } => {
            stmts.is_empty() && expr.as_deref().map_or(true, while_body_is_unit)
        }
        _ => false,
    }
}

fn collect_field_mutator_roots(stmts: &[IrStmt]) -> Vec<(VarId, Ty)> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan(Vec<(VarId, Ty)>);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                    if crate::lower::is_inplace_mutator(module.as_str(), func.as_str()) =>
                {
                    if let Some(IrExprKind::Member { object, .. }) = args.first().map(|a| &a.kind) {
                        let mut root: &IrExpr = object;
                        while let IrExprKind::Member { object, .. } = &root.kind {
                            root = object;
                        }
                        if let IrExprKind::Var { id } = &root.kind {
                            if !self.0.iter().any(|(v, _)| v == id) {
                                self.0.push((*id, root.ty.clone()));
                            }
                        }
                    }
                    walk_expr(self, e);
                }
                IrExprKind::ForIn { .. } | IrExprKind::While { .. } => {}
                _ => walk_expr(self, e),
            }
        }
    }
    let mut s = Scan(Vec::new());
    for stmt in stmts {
        almide_ir::visit::IrVisitor::visit_stmt(&mut s, stmt);
    }
    s.0
}

struct PlaceTargets {
    depth: u32,
    out: Vec<VarId>,
}

impl almide_ir::visit::IrVisitor for PlaceTargets {
    fn visit_stmt(&mut self, stmt: &IrStmt) {
        if let IrStmtKind::IndexAssign { target, .. }
        | IrStmtKind::FieldAssign { target, .. }
        | IrStmtKind::MapInsert { target, .. }
        | IrStmtKind::Assign { var: target, .. } = &stmt.kind
        {
            if self.depth > 0 && !self.out.contains(target) {
                self.out.push(*target);
            }
        }
        almide_ir::visit::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, e: &IrExpr) {
        let arm = matches!(e.kind, IrExprKind::If { .. } | IrExprKind::Match { .. });
        self.depth += u32::from(arm);
        almide_ir::visit::walk_expr(self, e);
        self.depth -= u32::from(arm);
    }
}

fn branch_place_targets(body: &IrExpr) -> Vec<VarId> {
    use almide_ir::visit::IrVisitor;
    let mut found = PlaceTargets { depth: 0, out: Vec::new() };
    found.visit_expr(body);
    found.out
}

fn frame_place_targets(body: &[IrStmt]) -> Vec<VarId> {
    use almide_ir::visit::IrVisitor;
    let mut found = PlaceTargets { depth: 1, out: Vec::new() };
    body.iter().for_each(|stmt| found.visit_stmt(stmt));
    found.out
}
