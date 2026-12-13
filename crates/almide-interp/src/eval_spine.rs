impl<'a> Interpreter<'a> {
    fn eval_block(
        &mut self,
        stmts: &[IrStmt],
        tail: Option<&IrExpr>,
        scope: &Scope,
    ) -> Flow {
        let frame = scope.child();
        for stmt in stmts {
            if let Err(f) = self.exec_stmt(stmt, &frame) {
                return f;
            }
        }
        match tail {
            Some(e) => self.eval_expr(e, &frame),
            None => Flow::val(Value::Unit),
        }
    }

    pub(crate) fn eval_body_spine(
        &mut self,
        body: &IrExpr,
        frame: &Scope,
    ) -> crate::SpineOutcome<'a> {
        use crate::SpineOutcome;
        let mut scope = frame.clone();
        let mut cur = body;
        loop {
            match &cur.kind {
                IrExprKind::Block { stmts, expr: Some(tail) } => {
                    let child = scope.child();
                    for s in stmts {
                        if let Err(f) = self.exec_stmt(s, &child) {
                            return SpineOutcome::Done(f);
                        }
                    }
                    scope = child;
                    cur = tail;
                }
                IrExprKind::If { cond, then, else_ } => match self.eval_expr(cond, &scope) {
                    Flow::Value(Value::Bool(true)) => cur = then,
                    Flow::Value(Value::Bool(false)) => cur = else_,
                    Flow::Value(other) => {
                        return SpineOutcome::Done(Flow::Abort(format!(
                            "internal: if-condition is {} not Bool",
                            other.type_name()
                        )))
                    }
                    other => return SpineOutcome::Done(other),
                },
                IrExprKind::Try { expr: inner } | IrExprKind::Unwrap { expr: inner } => {
                    return match self.spine_tail_call(inner, &scope) {
                        Some(SpineOutcome::Transfer { next, next_args, try_marker: None }) => {
                            SpineOutcome::Transfer {
                                next,
                                next_args,
                                try_marker: Some(self.try_mark(&cur.ty, &inner.ty)),
                            }
                        }
                        Some(out) => out,
                        None => SpineOutcome::Done(self.eval_expr(cur, &scope)),
                    };
                }
                IrExprKind::Call { .. } => {
                    return match self.spine_tail_call(cur, &scope) {
                        Some(out) => out,
                        None => SpineOutcome::Done(self.eval_expr(cur, &scope)),
                    };
                }
                _ => return SpineOutcome::Done(self.eval_expr(cur, &scope)),
            }
        }
    }

    fn spine_tail_call(
        &mut self,
        expr: &IrExpr,
        scope: &Scope,
    ) -> Option<crate::SpineOutcome<'a>> {
        use crate::{SpineOutcome, TailCallee};
        let IrExprKind::Call { target, args, .. } = &expr.kind else {
            return None;
        };
        match target {
            CallTarget::Named { name } => {
                if let Some(flow) = self.eval_builtin_call(name.as_str(), args, scope) {
                    return Some(SpineOutcome::Done(flow));
                }
                if self.variant_ctor(*name).is_some() {
                    return None;
                }
                let func = self.own_module_sibling(*name).or_else(|| self.resolve_named_fn(*name))?;
                if func.params.iter().any(|p| p.is_mut) {
                    return None;
                }
                let mut evaled = Vec::with_capacity(args.len());
                let mut pushes = Vec::new();
                for (k, a) in args.iter().enumerate() {
                    if let Some((acc, x)) = self.tail_push_operands(a, scope) {
                        match self.eval_expr(x, scope) {
                            Flow::Value(x) => {
                                evaled.push(acc);
                                pushes.push((k, x));
                                continue;
                            }
                            other => return Some(SpineOutcome::Done(other)),
                        }
                    }
                    match self.eval_expr(a, scope) {
                        Flow::Value(v) => evaled.push(v),
                        other => return Some(SpineOutcome::Done(other)),
                    }
                }
                self.tail_pushes = pushes;
                Some(SpineOutcome::Transfer {
                    next: TailCallee::Fn(func),
                    next_args: evaled,
                    try_marker: None,
                })
            }
            CallTarget::Computed { callee } => {
                let f = match self.eval_expr(callee, scope) {
                    Flow::Value(v) => v,
                    other => return Some(SpineOutcome::Done(other)),
                };
                let Value::Closure(clo) = f else {
                    return Some(SpineOutcome::Done(Flow::Abort(format!(
                        "internal: call of non-closure {}",
                        f.type_name()
                    ))));
                };
                let mut evaled = Vec::with_capacity(args.len());
                for a in args {
                    match self.eval_expr(a, scope) {
                        Flow::Value(v) => evaled.push(v),
                        other => return Some(SpineOutcome::Done(other)),
                    }
                }
                Some(SpineOutcome::Transfer {
                    next: TailCallee::Clo(clo),
                    next_args: evaled,
                    try_marker: None,
                })
            }
            _ => None,
        }
    }

    fn tail_push_operands<'e>(&self, a: &'e IrExpr, scope: &Scope) -> Option<(Value, &'e IrExpr)> {
        if self.pool_depth == 0 || self.det_in_user.get() {
            return None;
        }
        let IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, left, right } = &a.kind else {
            return None;
        };
        let (IrExprKind::Var { id }, IrExprKind::List { elements }) = (&left.kind, &right.kind) else {
            return None;
        };
        let [x] = &elements[..] else { return None };
        match scope.get(*id)? {
            acc @ Value::List(_) => Some((acc, x)),
            _ => None,
        }
    }
}
