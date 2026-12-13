fn is_scalar_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Float | Ty::Bool)
}

fn reduce_expr(
    e: &IrExpr,
    env: &HashMap<VarId, IrExpr>,
    budget: &mut i64,
) -> Option<IrExpr> {
    use almide_ir::IrStmtKind;
    *budget -= 1;
    if *budget < 0 {
        return None;
    }
    if !is_scalar_ty(&e.ty) && !matches!(e.kind, IrExprKind::Block { .. }) {
        return None;
    }
    match &e.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } => {
            Some(e.clone())
        }
        IrExprKind::Var { id } => env.get(id).cloned(),
        IrExprKind::BinOp { op, left, right } => {
            let l = reduce_expr(left, env, budget)?;
            let r = reduce_expr(right, env, budget)?;
            Some(IrExpr {
                kind: IrExprKind::BinOp { op: *op, left: Box::new(l), right: Box::new(r) },
                ..e.clone()
            })
        }
        IrExprKind::UnOp { op, operand } => {
            let o = reduce_expr(operand, env, budget)?;
            Some(IrExpr { kind: IrExprKind::UnOp { op: *op, operand: Box::new(o) }, ..e.clone() })
        }
        IrExprKind::If { cond, then, else_ } => {
            let c = reduce_expr(cond, env, budget)?;
            let t = reduce_expr(then, env, budget)?;
            let el = reduce_expr(else_, env, budget)?;
            Some(IrExpr {
                kind: IrExprKind::If {
                    cond: Box::new(c),
                    then: Box::new(t),
                    else_: Box::new(el),
                },
                ..e.clone()
            })
        }
        IrExprKind::Call { target: CallTarget::Module { module, func, def_id }, args, type_args } => {
            if !crate::purity::is_pure(module.as_str(), func.as_str()) {
                return None;
            }
            let mut new_args = Vec::with_capacity(args.len());
            for a in args {
                new_args.push(reduce_expr(a, env, budget)?);
            }
            Some(IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module {
                        module: *module,
                        func: *func,
                        def_id: *def_id,
                    },
                    args: new_args,
                    type_args: type_args.clone(),
                },
                ..e.clone()
            })
        }
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let mut env = env.clone();
            for s in stmts {
                let IrStmtKind::Bind { var, ty, value, .. } = &s.kind else { return None };
                if !is_scalar_ty(ty) {
                    return None;
                }
                let init = reduce_expr(value, &env, budget)?;
                if !almide_ir::speculation::is_speculation_safe(&init) {
                    return None;
                }
                env.insert(*var, init);
            }
            reduce_expr(tail, &env, budget)
        }
        _ => None,
    }
}

fn is_inlinable_shape(f: &almide_ir::IrFunction) -> bool {
    if f.is_effect
        || !f.extern_attrs.is_empty()
        || f.is_test
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
        || f.name.as_str() == "main"
    {
        return false;
    }
    if !is_scalar_ty(&f.ret_ty) || !f.params.iter().all(|p| is_scalar_ty(&p.ty)) {
        return false;
    }
    let bound: std::collections::HashSet<VarId> = f.params.iter().map(|p| p.var).collect();
    if !almide_ir::free_vars::free_vars(&f.body, &bound).is_empty() {
        return false;
    }
    let env: HashMap<VarId, IrExpr> = f
        .params
        .iter()
        .map(|p| {
            (
                p.var,
                IrExpr {
                    kind: IrExprKind::Var { id: p.var },
                    ty: p.ty.clone(),
                    span: None,
                    def_id: None,
                },
            )
        })
        .collect();
    let mut budget: i64 = 64;
    reduce_expr(&f.body, &env, &mut budget).is_some()
}

struct Callee {
    params: Vec<VarId>,
    body: IrExpr,
}

struct Scope<'a> {
    entry: &'a HashMap<&'a str, usize>,
    own: Option<std::collections::HashSet<&'a str>>,
    this: Option<usize>,
}

impl Scope<'_> {
    fn entry_fn(&self, name: &str) -> Option<usize> {
        if self.own.as_ref().is_some_and(|own| own.contains(name)) {
            return None;
        }
        self.entry.get(name).copied().filter(|&i| Some(i) != self.this)
    }
}

/// Inline every call to a small pure-scalar MAIN-PROGRAM function as the
/// reduced expression (#806 step 2). Shared with classify (desugar-before-both).
/// Candidates are keyed by DEFINITION (the entry fn's index) and every call
/// site resolves its callee through [`Scope`], so a module's or a stdlib
/// body's call of its own same-spelled fn is never taken for an entry fn.
pub fn inline_small_scalar_fns(program: &mut almide_ir::IrProgram) {
    let mut spelled: HashMap<&str, usize> = HashMap::new();
    for f in &program.functions {
        *spelled.entry(f.name.as_str()).or_insert(0) += 1;
    }
    let mut entry_names: HashMap<String, usize> = HashMap::new();
    let mut inlinable: HashMap<usize, Callee> = HashMap::new();
    for (i, f) in program.functions.iter().enumerate() {
        if spelled[f.name.as_str()] != 1 {
            continue;
        }
        entry_names.insert(f.name.as_str().to_string(), i);
        if is_inlinable_shape(f) {
            inlinable.insert(
                i,
                Callee { params: f.params.iter().map(|p| p.var).collect(), body: f.body.clone() },
            );
        }
    }
    if inlinable.is_empty() {
        return;
    }
    let entry: HashMap<&str, usize> = entry_names.iter().map(|(n, &i)| (n.as_str(), i)).collect();
    let module_names: Vec<Vec<String>> = program
        .modules
        .iter()
        .map(|m| m.functions.iter().map(|f| f.name.as_str().to_string()).collect())
        .collect();
    struct Inliner<'a> {
        inlinable: &'a HashMap<usize, Callee>,
        scope: Scope<'a>,
    }
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    impl IrMutVisitor for Inliner<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind
            else {
                return;
            };
            let Some(Callee { params, body }) =
                self.scope.entry_fn(name.as_str()).and_then(|i| self.inlinable.get(&i))
            else {
                return;
            };
            if args.len() != params.len() {
                return;
            }
            if !args.iter().all(almide_ir::speculation::is_speculation_safe) {
                return;
            }
            let env: HashMap<VarId, IrExpr> =
                params.iter().copied().zip(args.iter().cloned()).collect();
            let mut budget: i64 = 64;
            if let Some(reduced) = reduce_expr(body, &env, &mut budget) {
                *e = IrExpr { span: e.span, ..reduced };
            }
        }
    }
    for i in 0..program.functions.len() {
        let mut inl = Inliner {
            inlinable: &inlinable,
            scope: Scope { entry: &entry, own: None, this: Some(i) },
        };
        inl.visit_expr_mut(&mut program.functions[i].body);
    }
    for (mi, names) in module_names.iter().enumerate() {
        let own: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
        let mut inl = Inliner {
            inlinable: &inlinable,
            scope: Scope { entry: &entry, own: Some(own), this: None },
        };
        for f in program.modules[mi].functions.iter_mut() {
            inl.visit_expr_mut(&mut f.body);
        }
    }
}
