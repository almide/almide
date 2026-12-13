use almide_lang::intern::sym as __die_sym;
fn die_expr(msg: &str) -> IrExpr {
    die_on(IrExpr {
        kind: IrExprKind::LitStr { value: msg.to_string() },
        ty: Ty::String,
        span: None,
        def_id: None,
    })
}
fn die_on(lit: IrExpr) -> IrExpr {
    let handle = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: __die_sym("prim"), func: __die_sym("handle"), def_id: None },
            args: vec![lit],
            type_args: Vec::new(),
        },
        ty: Ty::Int,
        span: None,
        def_id: None,
    };
    IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: __die_sym("prim"), func: __die_sym("die"), def_id: None },
            args: vec![handle],
            type_args: Vec::new(),
        },
        ty: Ty::Unit,
        span: None,
        def_id: None,
    }
}
fn desugar_assert_calls(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    
    struct S {
        changed: bool,
        next_var: u32,
    }

    fn contains_unwrap(e: &IrExpr) -> bool {
        use almide_ir::visit::{walk_expr, IrVisitor};
        struct C(bool);
        impl IrVisitor for C {
            fn visit_expr(&mut self, e: &IrExpr) {
                if matches!(e.kind, IrExprKind::Unwrap { .. }) {
                    self.0 = true;
                }
                walk_expr(self, e);
            }
        }
        let mut c = C(false);
        c.visit_expr(e);
        c.0
    }

    fn is_atom(a: &IrExpr) -> bool {
        matches!(
            a.kind,
            IrExprKind::Var { .. }
                | IrExprKind::LitInt { .. }
                | IrExprKind::LitFloat { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::LitStr { .. }
                | IrExprKind::Unit
        )
    }

    fn hoist_assert(
        name: &str,
        args: &[IrExpr],
        next_var: &mut u32,
    ) -> Option<(Vec<almide_ir::IrStmt>, IrExpr)> {
        use almide_ir::{IrStmt, IrStmtKind, Mutability, VarId};
        let is_assert_shape = matches!(
            (name, args.len()),
            ("assert", 1 | 2) | ("assert_eq", 2) | ("assert_ne", 2)
        );
        if !is_assert_shape || !args.iter().any(contains_unwrap) {
            return None;
        }
        let mut binds: Vec<IrStmt> = Vec::new();
        let mut new_args: Vec<IrExpr> = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            if is_atom(a) || (name == "assert" && i == 1) {
                new_args.push(a.clone());
                continue;
            }
            let tmp = VarId(*next_var);
            *next_var += 1;
            binds.push(IrStmt {
                kind: IrStmtKind::Bind {
                    var: tmp,
                    mutability: Mutability::Let,
                    ty: a.ty.clone(),
                    value: a.clone(),
                },
                span: a.span.clone(),
            });
            new_args.push(IrExpr {
                kind: IrExprKind::Var { id: tmp },
                ty: a.ty.clone(),
                span: a.span.clone(),
                def_id: None,
            });
        }
        let (cond, die) = assert_die_expr(name, &new_args)?;
        let unit = IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None };
        let iff = IrExpr {
            kind: IrExprKind::If {
                cond: Box::new(cond),
                then: Box::new(unit),
                else_: Box::new(die),
            },
            ty: Ty::Unit,
            span: None,
            def_id: None,
        };
        Some((binds, iff))
    }

    fn splice_assert_stmts(
        stmts: &mut Vec<almide_ir::IrStmt>,
        tail: Option<&mut Option<Box<IrExpr>>>,
        next_var: &mut u32,
    ) -> bool {
        use almide_ir::IrStmtKind;
        let mut changed = false;
        let mut out: Vec<almide_ir::IrStmt> = Vec::with_capacity(stmts.len());
        for s in stmts.drain(..) {
            let hoisted = match &s.kind {
                IrStmtKind::Expr { expr } => match &expr.kind {
                    IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                        hoist_assert(name.as_str(), args, next_var)
                    }
                    _ => None,
                },
                _ => None,
            };
            match hoisted {
                Some((binds, iff)) => {
                    out.extend(binds);
                    out.push(almide_ir::IrStmt {
                        kind: IrStmtKind::Expr { expr: iff },
                        span: s.span.clone(),
                    });
                    changed = true;
                }
                None => out.push(s),
            }
        }
        *stmts = out;
        if let Some(tail) = tail {
            let hoisted = match tail.as_deref() {
                Some(t) if matches!(t.ty, Ty::Unit) => match &t.kind {
                    IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                        hoist_assert(name.as_str(), args, next_var)
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some((binds, iff)) = hoisted {
                stmts.extend(binds);
                stmts.push(almide_ir::IrStmt {
                    kind: IrStmtKind::Expr { expr: iff },
                    span: None,
                });
                *tail = None;
                changed = true;
            }
        }
        changed
    }

    fn is_harness_assert_block(e: &IrExpr) -> bool {
        use almide_ir::IrStmtKind;
        let IrExprKind::Block { stmts, expr: Some(tail) } = &e.kind else { return false };
        let Some((last, binds)) = stmts.split_last() else { return false };
        matches!(tail.kind, IrExprKind::Unit)
            && binds.iter().all(|s| matches!(s.kind, IrStmtKind::Bind { .. }))
            && matches!(&last.kind, IrStmtKind::Expr { expr } if matches!(&expr.kind,
                IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
                    if name.as_str() == "assert" && args.len() == 2))
    }

    fn flatten_harness_asserts(
        stmts: &mut Vec<almide_ir::IrStmt>,
        tail: Option<&mut Option<Box<IrExpr>>>,
    ) -> bool {
        use almide_ir::IrStmtKind;
        let mut changed = false;
        let nested = |s: &almide_ir::IrStmt| {
            matches!(&s.kind, IrStmtKind::Expr { expr } if is_harness_assert_block(expr))
        };
        if stmts.iter().any(nested) {
            let mut out: Vec<almide_ir::IrStmt> = Vec::with_capacity(stmts.len());
            for s in stmts.drain(..) {
                match s.kind {
                    IrStmtKind::Expr { expr } if is_harness_assert_block(&expr) => {
                        let IrExprKind::Block { stmts: inner, .. } = expr.kind else { unreachable!() };
                        out.extend(inner);
                    }
                    kind => out.push(almide_ir::IrStmt { kind, span: s.span }),
                }
            }
            *stmts = out;
            changed = true;
        }
        if let Some(tail) = tail {
            if tail.as_deref().is_some_and(is_harness_assert_block) {
                let b = tail.take().expect("checked Some above");
                let IrExprKind::Block { stmts: inner, expr } = b.kind else { unreachable!() };
                stmts.extend(inner);
                *tail = expr;
                changed = true;
            }
        }
        changed
    }
fn panic_die_expr(name: &str, args: &[IrExpr]) -> Option<IrExpr> {
    if name != "panic" || args.len() != 1 || !matches!(args[0].ty, Ty::String) {
        return None;
    }
    let msg = args[0].clone();
        let text = match &msg.kind {
        IrExprKind::LitStr { value } => {
            die_expr(&format!("PANIC: {value}"))
        }
        _ => die_on(IrExpr {
            kind: IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                left: Box::new(IrExpr {
                    kind: IrExprKind::LitStr { value: "PANIC: ".to_string() },
                    ty: Ty::String,
                    span: None,
                    def_id: None,
                }),
                right: Box::new(msg),
            },
            ty: Ty::String,
            span: None,
            def_id: None,
        }),
        };
    Some(text)
}

    impl IrMutVisitor for S {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            let flattened = match &mut e.kind {
                IrExprKind::Block { stmts, expr } => flatten_harness_asserts(stmts, Some(expr)),
                IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => {
                    flatten_harness_asserts(body, None)
                }
                _ => false,
            };
            self.changed |= flattened;
            walk_expr_mut(self, e);
            match &mut e.kind {
                IrExprKind::Block { stmts, expr } => {
                    if splice_assert_stmts(stmts, Some(expr), &mut self.next_var) {
                        self.changed = true;
                    }
                }
                IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => {
                    if splice_assert_stmts(body, None, &mut self.next_var) {
                        self.changed = true;
                    }
                }
                _ => {}
            }
            let is_panic = matches!(&e.kind,
                IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
                    if name.as_str() == "panic" && args.len() == 1
                        && matches!(args[0].ty, Ty::String));
            if !is_panic && !matches!(e.ty, Ty::Unit) {
                return;
            }
            let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind
            else {
                return;
            };
            if let Some(mut text) = panic_die_expr(name.as_str(), args) {
                text.ty = e.ty.clone();
                *e = text;
                self.changed = true;
                return;
            }
            let is_assert_shape = matches!(
                (name.as_str(), args.len()),
                ("assert", 1 | 2) | ("assert_eq", 2) | ("assert_ne", 2)
            );
            if is_assert_shape && args.iter().any(contains_unwrap) {
                return;
            }
            let Some((cond, die)) = assert_die_expr(name.as_str(), args) else { return };
            let unit = IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None };
            *e = IrExpr {
                kind: IrExprKind::If {
                    cond: Box::new(cond),
                    then: Box::new(unit),
                    else_: Box::new(die),
                },
                ty: Ty::Unit,
                span: e.span.clone(),
                def_id: e.def_id,
            };
            self.changed = true;
        }
    }
    let mut s = S { changed: false, next_var: crate::lower::desugar_var_seed() };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

fn assert_die_expr(name: &str, args: &[IrExpr]) -> Option<(IrExpr, IrExpr)> {
    let (cond, msg) = match (name, args) {
        ("assert", [c]) if matches!(c.ty, Ty::Bool) => {
            (c.clone(), None)
        }
        ("assert", [c, m]) if matches!(c.ty, Ty::Bool) && matches!(m.ty, Ty::String) => {
            (c.clone(), Some(m.clone()))
        }
        ("assert_eq", [a, b]) => (
            IrExpr {
                kind: IrExprKind::BinOp {
                    op: almide_ir::BinOp::Eq,
                    left: Box::new(a.clone()),
                    right: Box::new(b.clone()),
                },
                ty: Ty::Bool,
                span: None,
                def_id: None,
            },
            None,
        ),
        ("assert_ne", [a, b]) => (
            IrExpr {
                kind: IrExprKind::BinOp {
                    op: almide_ir::BinOp::Neq,
                    left: Box::new(a.clone()),
                    right: Box::new(b.clone()),
                },
                ty: Ty::Bool,
                span: None,
                def_id: None,
            },
            None,
        ),
_ => return None,
    };
    let default_text = match name {
        "assert_eq" => "assertion failed: left == right",
        "assert_ne" => "assertion failed: left != right",
        _ => "assertion failed: assert(false)",
    };
    let die = match msg {
        None => die_expr(default_text),
        Some(m) => match &m.kind {
            IrExprKind::LitStr { value } => {
                die_expr(&format!("assertion failed: {value}"))
            }
            _ => die_on(IrExpr {
                kind: IrExprKind::BinOp {
                    op: almide_ir::BinOp::ConcatStr,
                    left: Box::new(IrExpr {
                        kind: IrExprKind::LitStr {
                            value: "assertion failed: ".to_string(),
                        },
                        ty: Ty::String,
                        span: None,
                        def_id: None,
                    }),
                    right: Box::new(m),
                },
                ty: Ty::String,
                span: None,
                def_id: None,
            }),
        },
    };

    Some((cond, die))
}

fn desugar_map_access_calls(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    use almide_lang::intern::sym;
    struct S {
        changed: bool,
    }
    impl IrMutVisitor for S {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::MapAccess { object, key } = &e.kind else {
                return;
            };
            *e = IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module {
                        module: sym("map"),
                        func: sym("get"),
                        def_id: None,
                    },
                    args: vec![(**object).clone(), (**key).clone()],
                    type_args: Vec::new(),
                },
                ty: e.ty.clone(),
                span: e.span.clone(),
                def_id: e.def_id,
            };
            self.changed = true;
        }
    }
    let mut s = S { changed: false };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

fn desugar_diverging_value_branches(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    fn diverges(e: &IrExpr) -> bool {
        matches!(e.ty, Ty::Never) && match &e.kind {
            IrExprKind::Call { .. } => true,
            IrExprKind::Block { expr: Some(tail), .. } => diverges(tail),
            IrExprKind::If { then, else_, .. } => diverges(then) && diverges(else_),
            IrExprKind::Match { arms, .. } => !arms.is_empty() && arms.iter().all(|a| a.guard.is_none() && diverges(&a.body)),
            _ => false,
        }
    }
    fn binds(p: &almide_ir::IrPattern) -> bool {
        use almide_ir::IrPattern as P;
        match p {
            P::Wildcard | P::None | P::Literal { .. } => false,
            P::Some { inner } | P::Ok { inner } | P::Err { inner } => binds(inner),
            P::Constructor { args, .. } => args.iter().any(binds),
            P::Tuple { elements } => elements.iter().any(binds),
            P::List { elements, rest } => {
                elements.iter().any(binds) || rest.as_ref().is_some_and(|r| binds(r))
            }
            P::RecordPattern { fields, .. } => {
                fields.iter().any(|f| f.pattern.as_ref().map(binds).unwrap_or(true))
            }
            P::Bind { .. } | P::As { .. } => true,
        }
    }
    fn unit() -> IrExpr {
        IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None }
    }
    fn split(branch: IrExprKind, value: IrExpr, e: &IrExpr) -> IrExpr {
        let stmt = IrExpr { kind: branch, ty: Ty::Unit, span: e.span, def_id: None };
        IrExpr {
            kind: IrExprKind::Block {
                stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: stmt }, span: e.span }],
                expr: Some(Box::new(value)),
            },
            ty: e.ty.clone(),
            span: e.span,
            def_id: e.def_id,
        }
    }
    fn several_value_arms(subject: &IrExpr, arms: &[almide_ir::IrMatchArm], e: &IrExpr) -> Option<IrExpr> {
        let last_is_value = arms.last().is_some_and(|a| !diverges(&a.body));
        if !matches!(subject.kind, IrExprKind::Var { .. }) || arms.iter().any(|a| a.guard.is_some()) || !last_is_value {
            return None;
        }
        let stmt_arms = arms
            .iter()
            .map(|a| {
                let mut a = a.clone();
                if !diverges(&a.body) {
                    a.body = unit();
                }
                a
            })
            .collect();
        let value_arms = arms.iter().filter(|a| !diverges(&a.body)).cloned().collect();
        let value = IrExpr {
            kind: IrExprKind::Match { subject: Box::new(subject.clone()), arms: value_arms },
            ty: e.ty.clone(),
            span: e.span,
            def_id: None,
        };
        Some(split(IrExprKind::Match { subject: Box::new(subject.clone()), arms: stmt_arms }, value, e))
    }
    fn rewrite(e: &IrExpr) -> Option<IrExpr> {
        if matches!(e.ty, Ty::Unit | Ty::Never) {
            return None;
        }
        match &e.kind {
            IrExprKind::If { cond, then, else_ } if diverges(then) != diverges(else_) => {
                let (then, else_, value) = if diverges(then) {
                    ((**then).clone(), unit(), (**else_).clone())
                } else {
                    (unit(), (**else_).clone(), (**then).clone())
                };
                let branch = IrExprKind::If { cond: cond.clone(), then: Box::new(then), else_: Box::new(else_) };
                Some(split(branch, value, e))
            }
            IrExprKind::Match { subject, arms } if arms.iter().any(|a| diverges(&a.body)) => {
                let mut values = arms.iter().enumerate().filter(|(_, a)| !diverges(&a.body));
                let (vi, va) = values.next()?;
                if values.next().is_some() {
                    return several_value_arms(subject, arms, e);
                }
                if va.guard.is_some() || binds(&va.pattern) {
                    return None;
                }
                let value = va.body.clone();
                let mut arms = arms.clone();
                arms[vi].body = unit();
                Some(split(IrExprKind::Match { subject: subject.clone(), arms }, value, e))
            }
            _ => None,
        }
    }
    struct S {
        changed: bool,
    }
    impl IrMutVisitor for S {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            if let Some(out) = rewrite(e) {
                *e = out;
                self.changed = true;
            }
        }
    }
    let mut s = S { changed: false };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

include!("desugar_diverging_operands.rs");
