/// Desugar `fan.race` / `fan.settle` over a LITERAL thunk list by INLINING each thunk's body — avoiding a
/// `List[funcref]` (unrepresentable in v1) entirely. On wasm the fan combinators are deterministic.
/// The `fan.race([…]) ≡ t0` rewrite below (`rewrite_race_head`) is the pre-0.42 thunk-list form and is
/// unreachable from source: that call is E027, and the live `fan.race` heads lower in the frontend to a
/// least-(spend, index) fold (docs/design/fan-semantics-audit.md §5).
/// Each `t_i` is a no-param lambda whose body is a `Result[T, String]` (an effect fn call). The inlined
/// form is a plain match-over-a-call chain, all in v1's subset. A NON-literal thunk list (`let ts =
/// […]; fan.race(ts)`) has no inlinable bodies → left for the call-site purity wall.
pub fn desugar_fan_thunk_lists(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    use almide_ir::CallTarget;
    fn collect_thunk_list_lets(body: &IrExpr) -> std::collections::HashMap<u32, Vec<IrExpr>> {
        use almide_ir::visit::{walk_stmt, IrVisitor};
        use almide_lang::types::Ty;
        #[derive(Default)]
        struct C {
            lets: std::collections::HashMap<u32, Vec<IrExpr>>,
            reassigned: std::collections::HashSet<u32>,
        }
        impl IrVisitor for C {
            fn visit_stmt(&mut self, s: &IrStmt) {
                match &s.kind {
                    IrStmtKind::Bind { var, ty, value, .. } => {
                        if let (
                            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a),
                            IrExprKind::List { elements },
                        ) = (ty, &value.kind)
                        {
                            if a.len() == 1
                                && matches!(a[0], Ty::Fn { .. })
                                && !elements.is_empty()
                                && elements.iter().all(|el| matches!(&el.kind,
                                    IrExprKind::Lambda { params, .. } if params.is_empty()))
                            {
                                self.lets.insert(var.0, elements.clone());
                            }
                        }
                    }
                    IrStmtKind::Assign { var, .. } => {
                        self.reassigned.insert(var.0);
                    }
                    _ => {}
                }
                walk_stmt(self, s);
            }
        }
        let mut c = C::default();
        c.visit_expr(body);
        for v in &c.reassigned {
            c.lets.remove(v);
        }
        c.lets
    }
    let thunk_lets = collect_thunk_list_lets(body);
    struct V {
        changed: bool,
        next_var: u32,
        thunk_lets: std::collections::HashMap<u32, Vec<IrExpr>>,
    }
    fn fan_bodies(
        e: &IrExpr,
        want: &str,
        thunk_lets: &std::collections::HashMap<u32, Vec<IrExpr>>,
    ) -> Option<Vec<IrExpr>> {
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind
        else {
            return None;
        };
        if module.as_str() != "fan" || func.as_str() != want {
            return None;
        }
        let [arg] = &args[..] else { return None };
        let resolved;
        let elements = match &arg.kind {
            IrExprKind::List { elements } => elements,
            IrExprKind::Var { id } => {
                resolved = thunk_lets.get(&id.0)?.clone();
                &resolved
            }
            _ => return None,
        };
        if elements.is_empty() {
            return None;
        }
        let mut bodies = Vec::with_capacity(elements.len());
        for el in elements {
            let IrExprKind::Lambda { params, body, .. } = &el.kind else {
                return None;
            };
            if !params.is_empty() {
                return None;
            }
            bodies.push((**body).clone());
        }
        Some(bodies)
    }
    impl IrMutVisitor for V {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            self.rewrite_settle_in_block(e);
            walk_expr_mut(self, e);
            self.rewrite_race_head(e);
            let _ = e;
        }
    }
    impl V {
        fn rewrite_settle_in_block(&mut self, e: &mut IrExpr) {
            if let IrExprKind::Block { stmts, expr } = &mut e.kind {
                for st in stmts.iter_mut() {
                    if let IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } =
                        &mut st.kind
                    {
                        self.rewrite_settle(value);
                    }
                }
                if let Some(t) = expr {
                    self.rewrite_settle(t);
                }
            }
        }
        fn rewrite_race_head(&mut self, e: &mut IrExpr) {
            if let Some(bodies) = fan_bodies(e, "race", &self.thunk_lets) {
                let orig_ty = e.ty.clone();
                let t0 = bodies.into_iter().next().expect("fan_bodies() never returns Some(bodies) with an empty bodies (elements.is_empty() is rejected internally)");
                *e = if crate::lower::is_result_ty(&orig_ty) && !crate::lower::is_result_ty(&t0.ty)
                {
                    IrExpr {
                        kind: IrExprKind::ResultOk { expr: Box::new(t0) },
                        ty: orig_ty,
                        span: e.span.clone(),
                        def_id: e.def_id,
                    }
                } else {
                    t0
                };
                self.changed = true;
            }
        }
        fn rewrite_settle(&mut self, e: &mut IrExpr) {
            if let Some(bodies) = fan_bodies(e, "settle", &self.thunk_lets) {
                use almide_lang::types::constructor::TypeConstructorId;
                use almide_lang::types::Ty;
                let elem_ty = match &e.ty {
                    Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => a[0].clone(),
                    _ => Ty::Unknown,
                };
                let elem_is_result =
                    matches!(&elem_ty, Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2);
                let elements = bodies
                    .into_iter()
                    .map(|b| {
                        if elem_is_result
                            && !matches!(&b.ty, Ty::Applied(TypeConstructorId::Result, _))
                        {
                            IrExpr {
                                span: b.span.clone(),
                                def_id: None,
                                kind: IrExprKind::ResultOk { expr: Box::new(b) },
                                ty: elem_ty.clone(),
                            }
                        } else {
                            b
                        }
                    })
                    .collect();
                e.kind = IrExprKind::List { elements };
                self.changed = true;
            }
        }
    }
    let seed = (crate::lower::desugar_var_seed()).max(*next_var);
    let mut v = V { changed: false, next_var: seed, thunk_lets };
    let mut out = body.clone();
    v.visit_expr_mut(&mut out);
    *next_var = v.next_var;
    if v.changed {
        Some(out)
    } else {
        None
    }
}

pub(crate) fn desugar_fan_block(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    struct V {
        changed: bool,
        next_var: u32,
    }
    impl IrMutVisitor for V {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Fan { exprs } = &e.kind else { return };
            if exprs.len() == 1 {
                let Some(arm) = fan_classify_arm(&exprs[0]) else { return };
                *e = fan_single_arm(arm, e);
                self.changed = true;
                return;
            }
            if exprs.len() < 2 {
                return;
            }
            let Some(classes) = exprs.iter().map(fan_classify_arm).collect::<Option<Vec<_>>>()
            else {
                return;
            };
            *e = if classes.iter().all(|c| matches!(c, FanElem::Plain(_))) {
                let elements = classes.into_iter().filter_map(|c| match c { FanElem::Plain(x) => Some(x), _ => None }).collect();
                IrExpr { kind: IrExprKind::Tuple { elements }, ty: e.ty.clone(), span: e.span, def_id: e.def_id }
            } else {
                fan_settle_block(classes, e, &mut self.next_var)
            };
            self.changed = true;
        }
    }
    let mut v = V { changed: false, next_var: crate::lower::desugar_var_seed() };
    let mut out = body.clone();
    v.visit_expr_mut(&mut out);
    v.changed.then_some(out)
}

fn fan_ok_inner(x: &IrExpr) -> Option<IrExpr> {
    match &x.kind {
        IrExprKind::ResultOk { expr } if crate::lower::is_result_ty(&x.ty) => Some((**expr).clone()),
        _ => None,
    }
}

fn fan_phantom_ok_ty(x: &IrExpr) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (&x.ty, &x.kind) {
        (
            Ty::Applied(TypeConstructorId::Result, a),
            IrExprKind::Call { target: almide_ir::CallTarget::Named { name }, .. },
        ) if a.len() == 2 => {
            let raw_abi = crate::lower::NEVER_ERR_LIFTED_FNS.with(|s| s.borrow().contains(name.as_str()))
                && !crate::lower::AUTO_WRAP_ABI_FNS.with(|s| s.borrow().contains(name.as_str()));
            raw_abi.then(|| a[0].clone())
        }
        _ if !crate::lower::is_result_ty(&x.ty) => Some(x.ty.clone()),
        _ => None,
    }
}

fn fan_real_result_ok_ty(x: &IrExpr) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (&x.ty, &x.kind) {
        (
            Ty::Applied(TypeConstructorId::Result, a),
            IrExprKind::Call { target: almide_ir::CallTarget::Named { .. }, .. },
        ) if a.len() == 2 && fan_phantom_ok_ty(x).is_none() => Some(a[0].clone()),
        _ => None,
    }
}

fn fan_thunk_body(x: &IrExpr) -> Option<(&IrExpr, Ty)> {
    use almide_lang::types::constructor::TypeConstructorId;
    let IrExprKind::Call { target: almide_ir::CallTarget::Computed { callee }, args, .. } = &x.kind else {
        return None;
    };
    let IrExprKind::Lambda { params, body, .. } = &callee.kind else { return None };
    match &x.ty {
        Ty::Applied(TypeConstructorId::Result, a) if args.is_empty() && params.is_empty() && a.len() == 2 && body.ty == x.ty => {
            Some((&**body, a[0].clone()))
        }
        _ => None,
    }
}
