struct WithScoped<'a> {
    scope: &'a Scope<'a>,
    binders: &'a HashSet<VarId>,
}

impl SlotOracle for WithScoped<'_> {
    fn call_slot(&self, target: &CallTarget, index: usize, arg: &IrExpr) -> SlotMode {
        self.scope.call_slot(target, index, arg)
    }
    fn runtime_slot(&self, symbol: Sym, index: usize, arg: &IrExpr) -> SlotMode {
        self.scope.runtime_slot(symbol, index, arg)
    }
    fn scoped_closure(&self, binder: VarId) -> bool {
        self.binders.contains(&binder)
    }
}

struct BoundLambda {
    binder: VarId,
    captures: Vec<(VarId, bool)>,
}

fn bound_lambdas(body: &IrExpr) -> (Vec<BoundLambda>, HashSet<VarId>) {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    #[derive(Default)]
    struct Scan { found: Vec<BoundLambda>, vars: HashSet<VarId> }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) { walk_expr(self, e); }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, mutability, value, .. } = &s.kind {
                match (mutability, &value.kind) {
                    (Mutability::Var, _) => { self.vars.insert(*var); }
                    (_, IrExprKind::Lambda { params, body, .. }) => {
                        self.found.push(BoundLambda { binder: *var, captures: captures_of(params, body) });
                    }
                    _ => {}
                }
            }
            walk_stmt(self, s);
        }
    }
    let mut scan = Scan::default();
    scan.visit_expr(body);
    (scan.found, scan.vars)
}

fn captures_of(params: &[(VarId, Ty)], body: &IrExpr) -> Vec<(VarId, bool)> {
    use almide_ir::visit::{IrVisitor, walk_expr};
    struct Types(HashMap<VarId, bool>);
    impl IrVisitor for Types {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                self.0.insert(*id, almide_ir::top_let_storage::capture_clone_wrap(&e.ty));
            }
            walk_expr(self, e);
        }
    }
    let bound: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
    let mut types = Types(HashMap::new());
    types.visit_expr(body);
    almide_ir::free_vars::free_vars(body, &bound).into_iter()
        .map(|v| (v, types.0.get(&v).copied().unwrap_or(true)))
        .collect()
}

fn is_scope(lam: &BoundLambda, uses: &UseSites, written: &HashSet<VarId>, vars: &HashSet<VarId>) -> bool {
    let callable_stays = !written.contains(&lam.binder)
        && uses.of(lam.binder).all(|u| !fn_param_escapes(u) && u.fan_arm.is_none());
    callable_stays && lam.captures.iter().all(|&(c, heap)| {
        !written.contains(&c) && !vars.contains(&c)
            && uses.of(c).all(|u| u.fan_arm.is_none() && !u.in_mut && !(heap && consumes(u)))
    })
}

fn scoped_uses(func: &IrFunction, scope: &Scope) -> (HashSet<VarId>, UseSites) {
    let walk = |set: &HashSet<VarId>| UseSites::of_fn(func, &WithScoped { scope, binders: set });
    if almide_base::env::flag("ALMIDE_SCOPED_CLOSURE_OFF") || crate::pass_tco::is_tco_candidate(func) {
        return (HashSet::new(), walk(&HashSet::new()));
    }
    let (lambdas, vars) = bound_lambdas(&func.body);
    let mut scoped: HashSet<VarId> = lambdas.iter().map(|l| l.binder).collect();
    loop {
        let uses = walk(&scoped);
        if lambdas.is_empty() {
            return (scoped, uses);
        }
        let written = uses.written();
        let next: HashSet<VarId> = lambdas.iter()
            .filter(|l| scoped.contains(&l.binder) && is_scope(l, &uses, &written, &vars))
            .map(|l| l.binder)
            .collect();
        if next == scoped {
            return (scoped, uses);
        }
        scoped = next;
    }
}

/// Spell each scope lambda's verdict (#3455): `let f = λ` becomes
/// `let f = &λ`, read with the FINAL signatures — the fixed point's last
/// round saw exactly these, so the set is the one the param verdicts rest on.
pub fn commit_scoped_closures(program: &mut IrProgram, sigs: &HashMap<String, Vec<ParamBorrow>>) {
    use almide_ir::visit_mut::{walk_stmt_mut, IrMutVisitor};
    struct Commit<'a>(&'a HashSet<VarId>);
    impl IrMutVisitor for Commit<'_> {
        fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
            walk_stmt_mut(self, s);
            if let IrStmtKind::Bind { var, value, .. } = &mut s.kind
                && self.0.contains(var)
                && matches!(value.kind, IrExprKind::Lambda { .. })
            {
                let lambda = std::mem::take(value);
                *value = IrExpr { ty: lambda.ty.clone(), span: lambda.span, def_id: None,
                    kind: IrExprKind::Borrow { expr: Box::new(lambda), as_str: false, mutable: false } };
            }
        }
    }
    let records = seed_record_names(program);
    let variants = seed_variant_names(program);
    let pending = HashSet::new();
    let round = Round { snapshot: sigs, pending: &pending, records: &records, variants: &variants };
    let commit = |func: &mut IrFunction, module: Option<&str>| {
        if !is_analysed_fn(func) { return HashSet::new(); }
        let name = func.name.to_string();
        let (scoped, _) = scoped_uses(func, &Scope { round: &round, module, current_fn: &name });
        if !scoped.is_empty() {
            Commit(&scoped).visit_expr_mut(&mut func.body);
        }
        scoped
    };
    let mut binders = HashSet::new();
    for f in &mut program.functions { binders.extend(commit(f, None)); }
    for m in &mut program.modules {
        let module = m.name.to_string();
        for f in &mut m.functions { binders.extend(commit(f, Some(&module))); }
    }
    program.codegen_annotations.scope_closure_binders.extend(binders);
}
