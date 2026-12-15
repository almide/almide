fn seed_selfhost_newtype_reps(
    map: &mut std::collections::HashMap<String, almide_lang::types::Ty>,
    declared: &std::collections::HashSet<&str>,
) {
    use almide_lang::types::Ty;
    if !declared.contains("Path") {
        map.insert(
            "Path".to_string(),
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, vec![Ty::String].into()),
        );
    }
    if !crate::lower::owned_tco_slots() && !declared.contains("HttpResponse") {
        map.insert(
            "HttpResponse".to_string(),
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, vec![Ty::String].into()),
        );
    }
    if !crate::lower::owned_tco_slots() && !declared.contains("HttpRequest") {
        map.insert(
            "HttpRequest".to_string(),
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, vec![Ty::String].into()),
        );
    }
    if !declared.contains("FileStat") {
        use almide_lang::intern::sym;
        map.insert(
            "FileStat".to_string(),
            Ty::Record {
                fields: vec![
                    (sym("size"), Ty::Int),
                    (sym("is_dir"), Ty::Bool),
                    (sym("is_file"), Ty::Bool),
                    (sym("modified"), Ty::Int),
                ],
            },
        );
    }
    for (_, time_ty) in almide_lang::time_units::TIME_MODULES {
        if !declared.contains(time_ty) {
            map.insert((*time_ty).to_string(), almide_lang::types::Ty::Int);
        }
    }
    if !declared.contains("ProcessStatus") {
        use almide_lang::intern::sym;
        map.insert(
            "ProcessStatus".to_string(),
            Ty::Record {
                fields: vec![
                    (sym("code"), Ty::Int),
                    (sym("stdout"), Ty::String),
                    (sym("stderr"), Ty::String),
                ],
            },
        );
    }
}

struct NewtypeEraser<'a> {
    map: &'a std::collections::HashMap<String, almide_lang::types::Ty>,
}
impl NewtypeEraser<'_> {
    fn subst(&self, ty: &almide_lang::types::Ty) -> almide_lang::types::Ty {
        subst(ty, self.map)
    }
}
impl almide_ir::visit_mut::IrMutVisitor for NewtypeEraser<'_> {
    fn visit_expr_mut(&mut self, e: &mut almide_ir::IrExpr) {
        if let almide_ir::IrExprKind::Match { subject, arms } = &mut e.kind {
            for arm in arms.iter_mut() {
                self.erase_newtype_pattern(&mut arm.pattern, Some(&subject.ty));
            }
        }
        almide_ir::visit_mut::walk_expr_mut(self, e);
        let declared = std::mem::replace(&mut e.ty, almide_lang::types::Ty::Unknown);
        e.ty = self.subst(&declared);
        self.subst_lambda_param_tys(e);
        self.erase_newtype_ctor_call(e, &declared);
        self.erase_unit_bind_match(e);
    }
    fn visit_stmt_mut(&mut self, s: &mut almide_ir::IrStmt) {
        use almide_ir::IrStmtKind;
        if let IrStmtKind::BindDestructure { pattern, value } = &mut s.kind {
            self.erase_newtype_pattern(pattern, Some(&value.ty));
        }
        almide_ir::visit_mut::walk_stmt_mut(self, s);
        if let IrStmtKind::Bind { ty, .. } = &mut s.kind {
            *ty = self.subst(ty);
        }
    }
    fn visit_pattern_mut(&mut self, p: &mut almide_ir::IrPattern) {
        use almide_ir::IrPattern;
        almide_ir::visit_mut::walk_pattern_mut(self, p);
        if let IrPattern::Bind { ty, .. } = p {
            *ty = self.subst(ty);
        }
    }
}
impl NewtypeEraser<'_> {
    fn is_newtype_ctor_at(&self, name: &str, ty: Option<&almide_lang::types::Ty>) -> bool {
        use almide_lang::types::Ty;
        self.map.contains_key(name)
            && match ty {
                Some(Ty::Named(n, _)) => n.as_str() == name,
                _ => true,
            }
    }

    fn erase_newtype_pattern(&self, p: &mut almide_ir::IrPattern, ty: Option<&almide_lang::types::Ty>) {
        use almide_ir::IrPattern;
        use almide_lang::types::Ty;
        let arg = |i: usize| match ty {
            Some(Ty::Applied(_, args)) => args.get(i).cloned(),
            _ => None,
        };
        match p {
            IrPattern::Constructor { name, args } if args.len() == 1 && self.is_newtype_ctor_at(name, ty) => {
                let target = self.map.get(name.as_str()).cloned();
                let mut inner = args.remove(0);
                self.erase_newtype_pattern(&mut inner, target.as_ref());
                *p = inner;
            }
            IrPattern::Constructor { args, .. } => {
                for a in args.iter_mut() { self.erase_newtype_pattern(a, None); }
            }
            IrPattern::RecordPattern { fields, .. } => {
                for f in fields.iter_mut() {
                    if let Some(fp) = &mut f.pattern { self.erase_newtype_pattern(fp, None); }
                }
            }
            IrPattern::Tuple { elements } => {
                for (i, el) in elements.iter_mut().enumerate() {
                    let et = match ty { Some(Ty::Tuple(ts)) => ts.get(i).cloned(), _ => None };
                    self.erase_newtype_pattern(el, et.as_ref());
                }
            }
            IrPattern::Some { inner } | IrPattern::Ok { inner } => self.erase_newtype_pattern(inner, arg(0).as_ref()),
            IrPattern::Err { inner } => self.erase_newtype_pattern(inner, arg(1).as_ref()),
            IrPattern::As { inner, .. } => self.erase_newtype_pattern(inner, ty),
            IrPattern::List { elements, rest } => {
                let et = arg(0);
                for el in elements.iter_mut() { self.erase_newtype_pattern(el, et.as_ref()); }
                if let Some(r) = rest { self.erase_newtype_pattern(r, ty); }
            }
            IrPattern::Wildcard | IrPattern::Bind { .. } | IrPattern::Literal { .. } | IrPattern::None => {}
        }
    }
}
impl NewtypeEraser<'_> {
    fn subst_lambda_param_tys(&self, e: &mut almide_ir::IrExpr) {
        if let almide_ir::IrExprKind::Lambda { params, .. } = &mut e.kind {
            for (_, ty) in params.iter_mut() {
                *ty = self.subst(ty);
            }
        }
    }

    fn erase_newtype_ctor_call(&self, e: &mut almide_ir::IrExpr, declared: &almide_lang::types::Ty) {
        use almide_ir::{CallTarget, IrExprKind};
        let is_newtype_ctor = matches!(&e.kind,
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
                if args.len() == 1 && self.is_newtype_ctor_at(name.as_str(), Some(declared)));
        if is_newtype_ctor {
            if let IrExprKind::Call { args, .. } = &mut e.kind {
                let payload = args.pop().expect("1-arg ctor");
                *e = payload;
            }
        }
    }

    fn erase_unit_bind_match(&self, e: &mut almide_ir::IrExpr) {
        use almide_ir::{IrExpr, IrExprKind, IrPattern, IrStmt};
        let is_unit_bind_match = matches!(&e.kind,
            IrExprKind::Match { arms, .. }
                if arms.len() == 1
                    && arms[0].guard.is_none()
                    && matches!(arms[0].pattern, IrPattern::Bind { .. }));
        if is_unit_bind_match {
            if let IrExprKind::Match { subject, arms } = &mut e.kind {
                let arm = arms.pop().expect("1 arm");
                if let IrPattern::Bind { var, ty } = arm.pattern {
                    let span = e.span.clone();
                    let bind = IrStmt {
                        kind: almide_ir::IrStmtKind::Bind {
                            var,
                            ty,
                            value: (**subject).clone(),
                            mutability: almide_ir::Mutability::Let,
                        },
                        span: span.clone(),
                    };
                    let body_ty = arm.body.ty.clone();
                    let def_id = arm.body.def_id;
                    *e = IrExpr {
                        kind: IrExprKind::Block {
                            stmts: vec![bind],
                            expr: Some(Box::new(arm.body)),
                        },
                        ty: body_ty,
                        span,
                        def_id,
                    };
                }
            }
        }
    }
}

fn rewrite_newtype_erased_fns(
    v: &mut NewtypeEraser<'_>,
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
    fns: &mut [almide_ir::IrFunction],
) {
    use almide_ir::visit_mut::IrMutVisitor;
    for f in fns.iter_mut() {
        for p in f.params.iter_mut() {
            p.ty = subst(&p.ty, map);
        }
        f.ret_ty = subst(&f.ret_ty, map);
        v.visit_expr_mut(&mut f.body);
    }
}

fn build_newtype_substitution_map(
    program: &almide_ir::IrProgram,
) -> std::collections::HashMap<String, almide_lang::types::Ty> {
    use almide_ir::IrTypeDeclKind;
    use almide_lang::types::Ty;
    use std::collections::HashMap;

    fn collect(decls: &[almide_ir::IrTypeDecl], map: &mut HashMap<String, Ty>) {
        for td in decls {
            if let IrTypeDeclKind::Alias { target } = &td.kind {
                if td.generics.is_none() {
                    map.insert(td.name.as_str().to_string(), target.clone());
                }
            }
        }
    }

    let mut map: HashMap<String, Ty> = HashMap::new();
    collect(&program.type_decls, &mut map);
    for m in &program.modules {
        collect(&m.type_decls, &mut map);
    }
    let declared: std::collections::HashSet<&str> = program
        .type_decls
        .iter()
        .map(|td| td.name.as_str())
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter().map(|td| td.name.as_str())))
        .collect();
    seed_selfhost_newtype_reps(&mut map, &declared);
    if map.is_empty() {
        return map;
    }
    for _ in 0..8 {
        let snapshot = map.clone();
        let mut changed = false;
        for t in map.values_mut() {
            let nt = subst(t, &snapshot);
            if nt != *t {
                *t = nt;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    map
}

fn erase_newtypes_in_program_body(
    v: &mut NewtypeEraser<'_>,
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
    program: &mut almide_ir::IrProgram,
) {
    use almide_ir::visit_mut::IrMutVisitor;
    for info in &mut program.var_table.entries { info.ty = subst(&info.ty, map); }
    rewrite_newtype_erased_fns(v, map, &mut program.functions);
    let mut modules = std::mem::take(&mut program.modules);
    for m in modules.iter_mut() {
        for info in &mut m.var_table.entries { info.ty = subst(&info.ty, map); }
        rewrite_newtype_erased_fns(v, map, &mut m.functions);
        for tl in m.top_lets.iter_mut() {
            tl.ty = subst(&tl.ty, map);
            v.visit_expr_mut(&mut tl.value);
        }
    }
    program.modules = modules;
    for tl in program.top_lets.iter_mut() {
        tl.ty = subst(&tl.ty, map);
        v.visit_expr_mut(&mut tl.value);
    }
}

pub fn erase_transparent_newtypes(program: &mut almide_ir::IrProgram) {
    rewrite_runtime_backed_interps(program);
    let map = build_newtype_substitution_map(program);
    if map.is_empty() {
        return;
    }
    let mut v = NewtypeEraser { map: &map };
    erase_newtypes_in_program_body(&mut v, &map, program);
    erase_newtypes_in_type_decls(&mut program.type_decls, &map);
}

fn build_purity_registry(
    program: &almide_ir::IrProgram,
) -> (
    std::collections::HashMap<String, almide_ir::IrExpr>,
    std::collections::HashSet<String>,
) {
    use std::collections::{HashMap, HashSet};
    let mut fns_by_name: HashMap<String, almide_ir::IrExpr> = HashMap::new();
    let mut effect_fns: HashSet<String> = HashSet::new();
    for f in &program.functions {
        fns_by_name.insert(f.name.as_str().to_string(), f.body.clone());
        if f.is_effect {
            effect_fns.insert(f.name.as_str().to_string());
        }
    }
    for m in &program.modules {
        for f in &m.functions {
            let qualified = format!("{}.{}", m.name.as_str(), f.name.as_str());
            fns_by_name.insert(qualified.clone(), f.body.clone());
            if f.is_effect {
                effect_fns.insert(qualified);
            }
        }
    }
    (fns_by_name, effect_fns)
}

pub fn inline_pure_call_globals(program: &mut almide_ir::IrProgram) {
    use almide_ir::{CallTarget, IrExpr, IrExprKind};
    use std::collections::{HashMap, HashSet};

    let (fns_by_name, effect_fns) = build_purity_registry(program);

    fn expr_is_pure(
        e: &IrExpr,
        fns: &HashMap<String, IrExpr>,
        effects: &HashSet<String>,
        visiting: &mut HashSet<String>,
    ) -> bool {
        use almide_ir::visit::{walk_expr, IrVisitor};
        struct V<'a> {
            ok: bool,
            fns: &'a HashMap<String, IrExpr>,
            effects: &'a HashSet<String>,
            visiting: &'a mut HashSet<String>,
        }
        impl IrVisitor for V<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                if !self.ok {
                    return;
                }
                match &e.kind {
                    IrExprKind::Lambda { .. } | IrExprKind::ClosureCreate { .. } => return,
                    IrExprKind::RuntimeCall { .. } => self.ok = false,
                    IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => {
                        match target {
                            CallTarget::Module { module, func, .. } => {
                                self.mark_impure_if_module_call_impure(
                                    module.as_str(),
                                    func.as_str(),
                                );
                            }
                            CallTarget::Named { name } => {
                                self.mark_impure_if_named_call_impure(name.as_str());
                            }
                            _ => self.ok = false,
                        }
                    }
                    _ => {}
                }
                walk_expr(self, e);
            }
        }
        impl V<'_> {
            fn mark_impure_if_module_call_impure(&mut self, module: &str, func: &str) {
                if crate::purity::is_pure(module, func) {
                    return;
                }
                let q = format!("{module}.{func}");
                if self.effects.contains(&q) {
                    self.ok = false;
                    return;
                }
                if !self.visiting.insert(q.clone()) {
                    return;
                }
                match self.fns.get(&q) {
                    Some(body) => {
                        let body = body.clone();
                        if !expr_is_pure(&body, self.fns, self.effects, self.visiting) {
                            self.ok = false;
                        }
                    }
                    None => self.ok = false,
                }
            }

            fn mark_impure_if_named_call_impure(&mut self, name: &str) {
                let n = name.to_string();
                if self.effects.contains(&n) {
                    self.ok = false;
                    return;
                }
                if !self.visiting.insert(n.clone()) {
                    return;
                }
                match self.fns.get(&n) {
                    Some(body) => {
                        let body = body.clone();
                        if !expr_is_pure(&body, self.fns, self.effects, self.visiting) {
                            self.ok = false;
                        }
                    }
                    None => {}
                }
            }
        }
        let mut v = V { ok: true, fns, effects, visiting };
        v.visit_expr(e);
        v.ok
    }

    fn run_region(
        top_lets: &mut [almide_ir::IrTopLet],
        fn_bodies: &mut [almide_ir::IrFunction],
        fns: &HashMap<String, IrExpr>,
        effects: &HashSet<String>,
        mutated: &HashSet<almide_ir::VarId>,
    ) {
        let qualifying: Vec<(almide_ir::VarId, IrExpr)> = top_lets
            .iter()
            .filter(|tl| !tl.mutable)
            .filter(|tl| !mutated.contains(&tl.var))
            .filter(|tl| crate::lower::expr_contains_call(&tl.value))
            .filter(|tl| {
                let mut visiting = HashSet::new();
                expr_is_pure(&tl.value, fns, effects, &mut visiting)
            })
            .map(|tl| (tl.var, tl.value.clone()))
            .collect();
        if qualifying.is_empty() {
            return;
        }
        for _ in 0..4 {
            let mut changed = false;
            for (var, init) in &qualifying {
                if substitute_one_global_in_region(*var, init, fn_bodies, top_lets) {
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    fn substitute_one_global_in_region(
        var: almide_ir::VarId,
        init: &IrExpr,
        fn_bodies: &mut [almide_ir::IrFunction],
        top_lets: &mut [almide_ir::IrTopLet],
    ) -> bool {
        let mut changed = false;
        for f in fn_bodies.iter_mut() {
            let nb = almide_ir::substitute_var_in_expr(&f.body, var, init);
            if !exprs_eq_shallow(&nb, &f.body) {
                f.body = nb;
                changed = true;
            }
        }
        for tl in top_lets.iter_mut() {
            if tl.var == var {
                continue;
            }
            let nv = almide_ir::substitute_var_in_expr(&tl.value, var, init);
            if !exprs_eq_shallow(&nv, &tl.value) {
                tl.value = nv;
                changed = true;
            }
        }
        changed
    }
    fn exprs_eq_shallow(a: &almide_ir::IrExpr, b: &almide_ir::IrExpr) -> bool {
        format!("{a:?}") == format!("{b:?}")
    }

    let fns_snapshot = fns_by_name;
    let effects_snapshot = effect_fns;
    let mutated = collect_inplace_mutator_receivers(program);
    let eager_abort: HashSet<almide_ir::VarId> = program
        .top_lets
        .iter()
        .filter(|tl| !tl.mutable)
        .filter(|tl| !mutated.contains(&tl.var))
        .filter(|tl| crate::lower::expr_contains_call(&tl.value))
        .filter(|tl| almide_ir::top_let_storage::init_can_abort(&tl.value))
        .filter(|tl| {
            let mut visiting = HashSet::new();
            expr_is_pure(&tl.value, &fns_snapshot, &effects_snapshot, &mut visiting)
        })
        .map(|tl| tl.var)
        .collect();
    crate::trace::trace("ALMIDE_DBG_GINIT", || {
        let rows: Vec<String> = program
            .top_lets
            .iter()
            .map(|tl| {
                let mut visiting = HashSet::new();
                format!(
                    "{:?} mutable={} mutated={} call={} abort={} pure={}",
                    tl.var,
                    tl.mutable,
                    mutated.contains(&tl.var),
                    crate::lower::expr_contains_call(&tl.value),
                    almide_ir::top_let_storage::init_can_abort(&tl.value),
                    expr_is_pure(&tl.value, &fns_snapshot, &effects_snapshot, &mut visiting)
                )
            })
            .collect();
        format!("[ginit] main top-lets: {} -> eager_abort={eager_abort:?}", rows.join("; "))
    });
    if !program.top_lets.is_empty() {
        crate::lower::EAGER_ABORT_GLOBALS.with(|s| *s.borrow_mut() = eager_abort);
    }
    run_region(
        &mut program.top_lets,
        &mut program.functions,
        &fns_snapshot,
        &effects_snapshot,
        &mutated,
    );
    let mut modules = std::mem::take(&mut program.modules);
    for m in modules.iter_mut() {
        run_region(&mut m.top_lets, &mut m.functions, &fns_snapshot, &effects_snapshot, &mutated);
    }
    program.modules = modules;

    let mut plan: Vec<(usize, almide_ir::VarId, IrExpr)> = Vec::new();
    {
        let (by_name, by_bare) = crate::lower::bridge_cross_module_toplets_build_lookup(program);
        for (mi, m) in program.modules.iter().enumerate() {
            for (i, info) in m.var_table.entries.iter().enumerate() {
                let Some(mo) = &info.module_origin else { continue };
                if *mo == crate::lower::module_origin_key(m) {
                    continue;
                }
                let looked_up = by_name
                    .get(&(mo.clone(), info.name.as_str().to_uppercase()))
                    .or_else(|| by_bare.get(&info.name.as_str().to_uppercase()));
                let Some(Some((rty, init, mutable, _))) = looked_up else { continue };
                if *mutable || expr_contains_var(init) {
                    continue;
                }
                if !crate::lower::bridged_ref_ty_agrees(rty, &info.ty) {
                    continue;
                }
                let mut visiting = HashSet::new();
                if !expr_is_pure(init, &fns_snapshot, &effects_snapshot, &mut visiting) {
                    continue;
                }
                plan.push((mi, almide_ir::VarId(i as u32), (*init).clone()));
            }
        }
    }
    for (mi, id, init) in plan {
        let m = &mut program.modules[mi];
        for f in &mut m.functions {
            f.body = almide_ir::substitute_var_in_expr(&f.body, id, &init);
        }
    }
}

include!("newtype_erase_receivers.rs");
