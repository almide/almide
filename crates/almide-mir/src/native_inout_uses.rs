fn body_uses_ok(body: &IrExpr, p: VarId, cands: &Cands, writes: &HashMap<String, Vec<usize>>) -> bool {
    uses_ok(body, p, cands, writes, false)
}

fn uses_ok(body: &IrExpr, p: VarId, cands: &Cands, writes: &HashMap<String, Vec<usize>>, read_only: bool) -> bool {
    struct C<'a> {
        p: VarId,
        cands: &'a Cands,
        writes: &'a HashMap<String, Vec<usize>>,
        read_only: bool,
        ok: bool,
    }
    impl C<'_> {
        fn no(&mut self, why: &str) {
            if self.ok && !self.read_only {
                crate::trace::trace("ALMIDE_DBG_INOUT", || format!("[inout] {:?} stays move-mode: {why}", self.p));
            }
            self.ok = false;
        }
        fn read(&mut self, e: &IrExpr) {
            if !is_var(e, self.p) {
                self.visit_expr(e);
            }
        }
        fn call(&mut self, target: &CallTarget, args: &[IrExpr], ty: &Ty) {
            let captured = args.iter().any(|a| matches!(&a.kind, IrExprKind::Lambda { body, .. } if mentions(body, self.p)));
            if captured {
                if !scoped_read(target, args, ty, self.p, self.writes) {
                    self.no("closure outlives or writes");
                }
                return;
            }
            for (i, a) in args.iter().enumerate() {
                if !is_var(a, self.p) {
                    self.visit_expr(a);
                    continue;
                }
                let lent = match target {
                    CallTarget::Named { name } => match self.cands.get(name.as_str()) {
                        Some(ks) if ks.contains(&i) => {
                            !args.iter().enumerate().any(|(j, b)| j != i && (mentions(b, self.p) || !simple_operand(b)))
                        }
                        Some(ks) => !ks.iter().any(|&k| args.get(k).is_some_and(|b| mentions(b, self.p))),
                        None => !self.writes.get(name.as_str()).is_some_and(|ks| ks.contains(&i)),
                    },
                    CallTarget::Module { module, func, .. } => {
                        (module.as_str() == "list" && func.as_str() == "pop" && i == 0)
                            || !almide_ir::mut_args::stdlib_mut_positions(module.as_str(), func.as_str())
                                .is_some_and(|ks| ks.contains(&i))
                    }
                    _ => false,
                };
                if !lent {
                    let callee = match target {
                        CallTarget::Named { name } => name.to_string(),
                        CallTarget::Module { module, func, .. } => format!("{module}.{func}"),
                        _ => "a computed callee".into(),
                    };
                    self.no(&format!("lend position {i} of {callee}"));
                }
            }
        }
    }
    impl IrVisitor for C<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if !self.ok {
                return;
            }
            match &e.kind {
                IrExprKind::Var { id } if *id == self.p => self.no("bare value"),
                IrExprKind::Block { stmts, expr } => self.block(stmts, expr.as_deref()),
                IrExprKind::Lambda { body, .. } => {
                    if mentions(body, self.p) {
                        self.no("closure");
                    }
                }
                IrExprKind::Call { .. } if self.read_only && rebinds(e, self.p) => self.no("read-only rebind"),
                IrExprKind::Call { target: CallTarget::Module { .. }, args, .. } if rebinds(e, self.p) => {
                    self.mutator_operands(&args[1..])
                }
                IrExprKind::Call { target, args, .. } => self.call(target, args, &e.ty),
                IrExprKind::BinOp { left, right, .. } => {
                    self.read(left);
                    self.read(right);
                }
                IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => self.read(object),
                IrExprKind::IndexAccess { object, index } | IrExprKind::MapAccess { object, key: index } => {
                    self.read(object);
                    self.read(index);
                }
                IrExprKind::StringInterp { parts } => self.interp(parts),
                IrExprKind::ForIn { iterable, body, .. } if is_var(iterable, self.p) => {
                    let inner = IrExpr { kind: IrExprKind::Block { stmts: body.clone(), expr: None }, ty: Ty::Unit, span: None, def_id: None };
                    if mentions(&inner, self.p) {
                        self.no("iterated while named in the loop");
                    } else {
                        self.visit_expr(&inner)
                    }
                }
                IrExprKind::TailCall { .. } => {
                    if mentions(e, self.p) {
                        self.no("tail call");
                    }
                }
                _ => walk_expr(self, e),
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if !self.ok {
                return;
            }
            match &s.kind {
                IrStmtKind::Assign { var, .. } | IrStmtKind::FieldAssign { target: var, .. } if self.read_only && *var == self.p => {
                    self.no("read-only write")
                }
                IrStmtKind::Bind { value, .. } if is_var(value, self.p) => {}
                IrStmtKind::Assign { value, .. } => self.read_assign(value),
                IrStmtKind::FieldAssign { target, value, .. } if *target == self.p && field_write_ok(value) => {
                    self.visit_expr(value)
                }
                IrStmtKind::IndexAssign { target, index: at, value } | IrStmtKind::MapInsert { target, key: at, value }
                    if *target == self.p && !self.read_only =>
                {
                    self.visit_expr(at);
                    self.visit_expr(value);
                }
                IrStmtKind::FieldAssign { target, .. }
                | IrStmtKind::IndexAssign { target, .. }
                | IrStmtKind::MapInsert { target, .. }
                    if *target == self.p =>
                {
                    self.no("read-only field, index or map write")
                }
                _ => walk_stmt(self, s),
            }
        }
    }
    impl C<'_> {
        fn block(&mut self, stmts: &[IrStmt], expr: Option<&IrExpr>) {
            for (i, st) in stmts.iter().enumerate() {
                if !scoped_let_closure(stmts, expr, i, self.p, self.writes) {
                    self.visit_stmt(st);
                }
            }
            if let Some(t) = expr {
                self.visit_expr(t);
            }
        }
        fn mutator_operands(&mut self, operands: &[IrExpr]) {
            for a in operands {
                if mentions(a, self.p) || !simple_operand(a) {
                    self.no("mutator operand");
                }
                self.visit_expr(a);
            }
        }
        fn interp(&mut self, parts: &[almide_ir::IrStringPart]) {
            for part in parts {
                if let almide_ir::IrStringPart::Expr { expr } = part {
                    self.read(expr);
                }
            }
        }
        fn read_assign(&mut self, value: &IrExpr) {
            if is_var(value, self.p) {
                self.no("assign alias");
            } else {
                self.visit_expr(value);
            }
        }
    }
    let mut c = C { p, cands, writes, read_only, ok: true };
    c.visit_expr(body);
    c.ok
}

fn bind_operands_before_lends(ir: &mut IrProgram, cands: &Cands) {
    struct B<'a> {
        cands: &'a Cands,
        vars: &'a mut almide_ir::VarTable,
        places: Vec<VarId>,
    }
    impl B<'_> {
        fn bind_mutator_operands(&mut self, e: &mut IrExpr) {
            let Some(p) = crate::lower::inplace_rebind_target(e).filter(|p| self.places.contains(p)) else { return };
            let IrExprKind::Call { target: CallTarget::Module { .. }, args, .. } = &mut e.kind else { return };
            if args.len() < 2 || !args[1..].iter().all(|a| !mentions(a, p)) || args[1..].iter().all(simple_operand) {
                return;
            }
            let mut binds = Vec::new();
            for a in args[1..].iter_mut().filter(|a| !simple_operand(a)) {
                let (ty, span) = (a.ty.clone(), a.span);
                let id = self.vars.alloc(almide_base::intern::sym("__arg_before_lend"), ty.clone(), Mutability::Let, span);
                let value = std::mem::replace(a, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
                binds.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
            }
            let (ty, span) = (e.ty.clone(), e.span);
            let node = std::mem::take(e);
            *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(node)) }, ty, span, def_id: None };
        }
    }
    impl IrMutVisitor for B<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            self.bind_mutator_operands(e);
            let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind else { return };
            let Some(ks) = self.cands.get(name.as_str()) else { return };
            let roots: Vec<VarId> = ks.iter().filter_map(|&k| args.get(k).and_then(place_root)).collect();
            let plain = |a: &IrExpr| {
                matches!(
                    a.kind,
                    IrExprKind::Var { .. }
                        | IrExprKind::LitInt { .. }
                        | IrExprKind::LitFloat { .. }
                        | IrExprKind::LitBool { .. }
                        | IrExprKind::LitStr { .. }
                        | IrExprKind::Unit
                        | IrExprKind::OptionNone
                        | IrExprKind::EmptyMap
                        | IrExprKind::FnRef { .. }
                        | IrExprKind::Lambda { .. }
                )
            };
            let needs = args.iter().enumerate().any(|(j, a)| {
                !ks.contains(&j) && !plain(a) && (!simple_operand(a) || roots.iter().any(|&r| mentions(a, r)))
            });
            if roots.is_empty() || !needs {
                return;
            }
            let ks = ks.clone();
            let IrExprKind::Call { args, .. } = &mut e.kind else { return };
            let mut binds = Vec::new();
            for (j, a) in args.iter_mut().enumerate() {
                if ks.contains(&j) || plain(a) {
                    continue;
                }
                let (ty, span) = (a.ty.clone(), a.span);
                let id = self.vars.alloc(almide_base::intern::sym("__arg_before_lend"), ty.clone(), Mutability::Let, span);
                let value = std::mem::replace(a, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
                binds.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
            }
            let (ty, span) = (e.ty.clone(), e.span);
            let node = std::mem::take(e);
            *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(node)) }, ty, span, def_id: None };
        }
    }
    let mut b = B { cands, vars: &mut ir.var_table, places: Vec::new() };
    for f in ir.functions.iter_mut() {
        b.places = cands.get(f.name.as_str()).map_or_else(Vec::new, |ks| ks.iter().filter_map(|&k| f.params.get(k).map(|p| p.var)).collect());
        b.visit_expr_mut(&mut f.body);
    }
}

fn scoped_let_closure(stmts: &[IrStmt], tail: Option<&IrExpr>, i: usize, p: VarId, writes: &HashMap<String, Vec<usize>>) -> bool {
    let IrStmtKind::Bind { var: v, value, .. } = &stmts[i].kind else { return false };
    let IrExprKind::Lambda { body, .. } = &value.kind else { return false };
    let none = Cands::new();
    if !mentions(body, p) {
        return false;
    }
    let why = |w: &str| crate::trace::trace("ALMIDE_DBG_INOUT", || format!("[inout] let closure {v:?} over {p:?}: {w}"));
    if !uses_ok(body, p, &none, writes, true) {
        why("its body writes");
        return false;
    }
    let as_expr = |s: &IrStmt| match &s.kind {
        IrStmtKind::Expr { expr } => Some(expr.clone()),
        _ => None,
    };
    let wrap = |s: &IrStmt| IrExpr {
        kind: IrExprKind::Block { stmts: vec![s.clone()], expr: None },
        ty: Ty::Unit,
        span: None,
        def_id: None,
    };
    let rest: Vec<IrExpr> = stmts[i + 1..].iter().map(|s| as_expr(s).unwrap_or_else(|| wrap(s))).chain(tail.cloned()).collect();
    let Some(last) = rest.iter().rposition(|e| mentions(e, *v)) else { return false };
    if !rest[..=last].iter().all(|e| only_called_with(e, *v, writes)) {
        why("a use that may keep it");
        return false;
    }
    let read_only = |e: &IrExpr| !mentions(e, p) || uses_ok(e, p, &none, writes, true);
    let reading_bind = |k: usize| {
        stmts.get(i + 1 + k).is_some_and(|s| matches!(&s.kind,
            IrStmtKind::Bind { value, .. } if matches!(&value.kind, IrExprKind::Lambda { body, .. } if uses_ok(body, p, &none, writes, true))))
    };
    if !rest[..last].iter().enumerate().all(|(k, e)| reading_bind(k) || read_only(e)) {
        why("a write before its last use");
        return false;
    }
    let ok = match &rest[last].kind {
        IrExprKind::ForIn { iterable, body, .. } => {
            read_only(iterable) && !body.iter().any(|s| mentions(&wrap(s), *v))
        }
        _ => read_only(&rest[last]),
    };
    if !ok {
        why("a write beside its last use");
    }
    ok
}

fn only_called_with(e: &IrExpr, v: VarId, writes: &HashMap<String, Vec<usize>>) -> bool {
    struct U<'a>(VarId, &'a HashMap<String, Vec<usize>>, bool);
    impl IrVisitor for U<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Var { id } if *id == self.0 => self.2 = false,
                IrExprKind::Call { target, args, .. } if args.iter().any(|a| is_var(a, self.0)) => {
                    if !keeps_nothing(target, args, &e.ty, self.1) {
                        self.2 = false;
                    }
                    let v = self.0;
                    for a in args.iter().filter(|a| !is_var(a, v)) {
                        self.visit_expr(a);
                    }
                    if let CallTarget::Computed { callee } = target {
                        self.visit_expr(callee);
                    }
                }
                _ => walk_expr(self, e),
            }
        }
    }
    let mut u = U(v, writes, true);
    u.visit_expr(e);
    u.2
}

fn has_fn(ty: &Ty) -> bool {
    let declared = |n: &str| FN_TYPES.with(|s| s.borrow().contains(n));
    match ty {
        Ty::Fn { .. } | Ty::TypeVar(_) | Ty::Unknown => true,
        Ty::Named(n, _) if declared(n.as_str()) => true,
        Ty::Applied(TypeConstructorId::UserDefined(n), _) if declared(n.as_str()) => true,
        _ => ty.children().into_iter().any(has_fn),
    }
}

fn keeps_nothing(target: &CallTarget, args: &[IrExpr], ty: &Ty, writes: &HashMap<String, Vec<usize>>) -> bool {
    let written = |k: usize| args.get(k).is_none_or(|a| has_fn(&a.ty));
    let callee = match target {
        CallTarget::Module { module, func, .. } => {
            !almide_ir::mut_args::stdlib_mut_positions(module.as_str(), func.as_str()).into_iter().flatten().any(written)
        }
        CallTarget::Named { name } => {
            !FN_GLOBAL.with(|g| g.get()) && !writes.get(name.as_str()).is_some_and(|ks| ks.iter().any(|&k| written(k)))
        }
        _ => false,
    };
    let hands_on = |a: &IrExpr| matches!(&a.ty, Ty::Fn { params, .. } if params.iter().any(has_fn));
    callee && !has_fn(ty) && !args.iter().any(hands_on)
}

fn scoped_read(target: &CallTarget, args: &[IrExpr], ty: &Ty, p: VarId, writes: &HashMap<String, Vec<usize>>) -> bool {
    let none = Cands::new();
    keeps_nothing(target, args, ty, writes)
        && args.iter().all(|a| match &a.kind {
            IrExprKind::Lambda { body, .. } => uses_ok(body, p, &none, writes, true),
            _ => !mentions(a, p) || uses_ok(a, p, &none, writes, true),
        })
}

fn lendable_vars(f: &IrFunction, writes: &HashMap<String, Vec<usize>>) -> HashSet<VarId> {
    struct Vars<'a>(HashSet<VarId>, HashSet<VarId>, &'a HashMap<String, Vec<usize>>, HashSet<VarId>);
    impl IrVisitor for Vars<'_> {
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, mutability: Mutability::Var, ty, .. } = &s.kind {
                if lendable(ty) {
                    self.0.insert(*var);
                }
            }
            walk_stmt(self, s);
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Call { target, args, .. } if args.iter().any(|a| matches!(a.kind, IrExprKind::Lambda { .. })) => {
                    for a in args {
                        let IrExprKind::Lambda { params, body, .. } = &a.kind else {
                            self.visit_expr(a);
                            continue;
                        };
                        let bound = params.iter().map(|(v, _)| *v).collect();
                        for v in almide_ir::free_vars::free_vars(body, &bound) {
                            self.3.insert(v);
                            if !scoped_read(target, args, &e.ty, v, self.2) {
                                self.1.insert(v);
                            }
                        }
                        self.visit_expr(body);
                    }
                    if let CallTarget::Computed { callee } = target {
                        self.visit_expr(callee);
                    }
                }
                IrExprKind::Lambda { params, body, .. } => {
                    let bound = params.iter().map(|(v, _)| *v).collect();
                    let free = almide_ir::free_vars::free_vars(body, &bound);
                    self.3.extend(free.iter().copied());
                    self.1.extend(free);
                    walk_expr(self, e);
                }
                _ => walk_expr(self, e),
            }
        }
    }
    let mut v = Vars(HashSet::new(), HashSet::new(), writes, HashSet::new());
    v.visit_expr(&f.body);
    let mut out: HashSet<VarId> = v.0.difference(&v.1).copied().collect();
    out.extend(f.params.iter().filter(|p| p.is_mut && lendable(&p.ty) && !v.3.contains(&p.var)).map(|p| p.var));
    out
}

fn reads_besides_lends(e: &IrExpr, r: VarId, cands: &Cands) -> bool {
    struct R<'a>(VarId, &'a Cands, bool);
    impl IrVisitor for R<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::IndexAccess { .. }
                    if place_root(e) == Some(self.0) && !crate::lower::is_heap_ty(&e.ty) =>
                {
                    if let IrExprKind::IndexAccess { index, .. } = &e.kind {
                        self.visit_expr(index);
                    }
                }
                IrExprKind::Var { id } if *id == self.0 => self.2 = true,
                IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if self.1.contains_key(name.as_str()) => {
                    let ks = &self.1[name.as_str()];
                    for (k, a) in args.iter().enumerate() {
                        if !(ks.contains(&k) && is_var(a, self.0)) {
                            self.visit_expr(a);
                        }
                    }
                }
                _ => walk_expr(self, e),
            }
        }
    }
    let mut v = R(r, cands, false);
    v.visit_expr(e);
    v.2
}

fn nested_lends(e: &IrExpr, cands: &Cands) -> Vec<(String, VarId)> {
    struct N<'a>(&'a Cands, Vec<(String, VarId)>);
    impl IrVisitor for N<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Lambda { .. } => return,
                IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                    for &k in self.0.get(name.as_str()).into_iter().flatten() {
                        if let Some(r) = args.get(k).and_then(place_root) {
                            self.1.push((name.to_string(), r));
                        }
                    }
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut n = N(cands, Vec::new());
    n.visit_expr(e);
    n.1
}
