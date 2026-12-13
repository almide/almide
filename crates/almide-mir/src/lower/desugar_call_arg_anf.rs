pub(crate) fn desugar_mutable_global_projection_args(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{IrStmt, IrStmtKind, Mutability, VarId};

    fn projection_root(e: &IrExpr) -> Option<VarId> {
        match &e.kind {
            IrExprKind::Member { object, .. } => projection_root(object),
            IrExprKind::IndexAccess { object, .. } => projection_root(object),
            IrExprKind::Var { id } => Some(*id),
            _ => None,
        }
    }
    fn qualifies(a: &IrExpr) -> bool {
        matches!(a.kind, IrExprKind::Member { .. } | IrExprKind::IndexAccess { .. })
            && crate::lower::is_heap_ty(&a.ty)
            && projection_root(a).is_some_and(crate::lower::is_mutable_global)
    }
    fn is_projection(e: &IrExpr) -> bool {
        matches!(e.kind, IrExprKind::Member { .. } | IrExprKind::IndexAccess { .. })
    }
    fn bind_chain(e: &IrExpr, next: &mut u32, binds: &mut Vec<IrStmt>) -> IrExpr {
        let rebuilt = match &e.kind {
            IrExprKind::Member { object, field } if is_projection(object) => IrExpr {
                kind: IrExprKind::Member {
                    object: Box::new(bind_chain(object, next, binds)),
                    field: *field,
                },
                ty: e.ty.clone(),
                span: e.span.clone(),
                def_id: e.def_id,
            },
            IrExprKind::IndexAccess { object, index } if is_projection(object) => IrExpr {
                kind: IrExprKind::IndexAccess {
                    object: Box::new(bind_chain(object, next, binds)),
                    index: index.clone(),
                },
                ty: e.ty.clone(),
                span: e.span.clone(),
                def_id: e.def_id,
            },
            _ => e.clone(),
        };
        let tmp = VarId(*next);
        *next += 1;
        binds.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: tmp,
                mutability: Mutability::Let,
                ty: e.ty.clone(),
                value: rebuilt,
            },
            span: e.span.clone(),
        });
        IrExpr { kind: IrExprKind::Var { id: tmp }, ty: e.ty.clone(), span: e.span.clone(), def_id: None }
    }

    fn hoist_qualifying(a: &mut IrExpr, next: &mut u32, binds: &mut Vec<IrStmt>) -> bool {
        if qualifies(a) {
            let bound = bind_chain(a, next, binds);
            *a = bound;
            return true;
        }
        match &mut a.kind {
            IrExprKind::Member { object, .. } | IrExprKind::IndexAccess { object, .. } => {
                hoist_qualifying(object, next, binds)
            }
            _ => false,
        }
    }

    fn hoist(e: &mut IrExpr, binds: &mut Vec<IrStmt>, post: &mut Vec<IrStmt>, next: &mut u32, changed: &mut bool) {
        if let IrExprKind::Lambda { body, .. } = &mut e.kind {
            if let Some(new_body) = desugar_mutable_global_projection_args(body) {
                **body = new_body;
                *changed = true;
            }
            return;
        }
        if let IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } = &mut e.kind {
            hoist_stmt_list(body, next, changed);
            return;
        }
        almide_ir::visit_mut::walk_expr_mut(&mut HoistWalk { binds, post, next, changed }, e);
        let rebinds = rewrite_inplace_mutation(e).is_some();
        let in_place = !rebinds && mutates_its_receiver(e);
        let IrExprKind::Call { args, .. } = &mut e.kind else { return };
        for (k, a) in args.iter_mut().enumerate() {
            if k == 0 && rebinds {
                continue;
            }
            let place = a.clone();
            if hoist_qualifying(a, next, binds) {
                *changed = true;
                if k == 0 && in_place {
                    post.extend(place_rebind(&place, a.clone()));
                }
            }
        }
    }
    fn hoist_stmt_list(stmts: &mut Vec<IrStmt>, next: &mut u32, changed: &mut bool) {
        let mut out: Vec<IrStmt> = Vec::with_capacity(stmts.len());
        for mut s in stmts.drain(..) {
            let (mut binds, mut post) = (Vec::new(), Vec::new());
            match &mut s.kind {
                IrStmtKind::Bind { value, .. }
                | IrStmtKind::Assign { value, .. }
                | IrStmtKind::Expr { expr: value }
                | IrStmtKind::BindDestructure { value, .. } => {
                    hoist(value, &mut binds, &mut post, next, changed)
                }
                IrStmtKind::IndexAssign { index, value, .. } => {
                    hoist(index, &mut binds, &mut post, next, changed);
                    hoist(value, &mut binds, &mut post, next, changed);
                }
                IrStmtKind::MapInsert { key, value, .. } => {
                    hoist(key, &mut binds, &mut post, next, changed);
                    hoist(value, &mut binds, &mut post, next, changed);
                }
                IrStmtKind::FieldAssign { value, .. } => hoist(value, &mut binds, &mut post, next, changed),
                _ => {}
            }
            out.extend(binds);
            out.push(s);
            out.extend(post);
        }
        *stmts = out;
    }
    struct HoistWalk<'a> {
        binds: &'a mut Vec<IrStmt>,
        post: &'a mut Vec<IrStmt>,
        next: &'a mut u32,
        changed: &'a mut bool,
    }
    impl almide_ir::IrMutVisitor for HoistWalk<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            hoist(e, self.binds, self.post, self.next, self.changed);
        }
    }
    fn rewrite_block(
        stmts: &mut Vec<IrStmt>,
        tail: &mut Option<Box<IrExpr>>,
        next: &mut u32,
        changed: &mut bool,
    ) {
        let mut out: Vec<IrStmt> = Vec::with_capacity(stmts.len());
        for mut s in stmts.drain(..) {
            let (mut binds, mut post) = (Vec::new(), Vec::new());
            match &mut s.kind {
                IrStmtKind::Bind { value, .. }
                | IrStmtKind::Assign { value, .. }
                | IrStmtKind::Expr { expr: value }
                | IrStmtKind::BindDestructure { value, .. } => {
                    hoist(value, &mut binds, &mut post, next, changed)
                }
                IrStmtKind::IndexAssign { index, value, .. } => {
                    hoist(index, &mut binds, &mut post, next, changed);
                    hoist(value, &mut binds, &mut post, next, changed);
                }
                IrStmtKind::MapInsert { key, value, .. } => {
                    hoist(key, &mut binds, &mut post, next, changed);
                    hoist(value, &mut binds, &mut post, next, changed);
                }
                IrStmtKind::FieldAssign { value, .. } => hoist(value, &mut binds, &mut post, next, changed),
                _ => {}
            }
            out.extend(binds);
            out.push(s);
            out.extend(post);
        }
        *stmts = out;
        if let Some(t) = tail {
            let (mut binds, mut post) = (Vec::new(), Vec::new());
            hoist(t, &mut binds, &mut post, next, changed);
            stmts.extend(binds);
            if !post.is_empty() {
                let r = VarId(*next);
                *next += 1;
                let ty = t.ty.clone();
                let value = std::mem::replace(&mut **t, IrExpr { kind: IrExprKind::Var { id: r }, ty, span: None, def_id: None });
                stmts.push(IrStmt { kind: IrStmtKind::Bind { var: r, mutability: Mutability::Let, ty: value.ty.clone(), value }, span: None });
                stmts.extend(post);
            }
        }
    }
    struct BlockWalk<'a> {
        next: &'a mut u32,
        changed: &'a mut bool,
    }
    impl almide_ir::IrMutVisitor for BlockWalk<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            almide_ir::visit_mut::walk_expr_mut(self, e);
            if let IrExprKind::Block { stmts, expr } = &mut e.kind {
                rewrite_block(stmts, expr, self.next, self.changed);
            }
        }
    }

    let mut changed = false;
    let mut next = crate::lower::desugar_var_seed();
    let mut out = body.clone();
    almide_ir::IrMutVisitor::visit_expr_mut(
        &mut BlockWalk { next: &mut next, changed: &mut changed },
        &mut out,
    );
    if !matches!(out.kind, IrExprKind::Block { .. }) {
        let (mut binds, mut post) = (Vec::new(), Vec::new());
        hoist(&mut out, &mut binds, &mut post, &mut next, &mut changed);
        if !post.is_empty() {
            let r = VarId(next);
            let ty = out.ty.clone();
            let value = std::mem::replace(&mut out, IrExpr { kind: IrExprKind::Var { id: r }, ty: ty.clone(), span: None, def_id: None });
            binds.push(IrStmt { kind: IrStmtKind::Bind { var: r, mutability: Mutability::Let, ty, value }, span: None });
            binds.extend(post);
        }
        if !binds.is_empty() {
            let ty = out.ty.clone();
            let span = out.span.clone();
            out = IrExpr {
                kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(out)) },
                ty,
                span,
                def_id: None,
            };
        }
    }
    changed.then_some(out)
}

pub(crate) fn desugar_heap_if_call_args(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{IrStmt, IrStmtKind, Mutability, VarId};

    fn qualifies(a: &IrExpr) -> bool {
        matches!(a.kind, IrExprKind::If { .. })
            && crate::lower::is_heap_ty(&a.ty)
            && !matches!(a.ty, Ty::String)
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

    fn hoist(e: &mut IrExpr, binds: &mut Vec<IrStmt>, next: &mut u32, changed: &mut bool) {
        if let IrExprKind::Lambda { body, .. } = &mut e.kind {
            if let Some(new_body) = desugar_heap_if_call_args(body) {
                **body = new_body;
                *changed = true;
            }
            return;
        }
        if let IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } = &mut e.kind {
            hoist_stmt_list_heap_if(body, next, changed);
            return;
        }
        match &mut e.kind {
            IrExprKind::If { cond, then, else_ } => {
                hoist(cond, binds, next, changed);
                hoist_root(then, next, changed);
                hoist_root(else_, next, changed);
                return;
            }
            IrExprKind::Match { subject, arms } => {
                hoist(subject, binds, next, changed);
                for arm in arms.iter_mut() {
                    if let Some(guard) = arm.guard.as_mut() {
                        hoist_root(guard, next, changed);
                    }
                    hoist_root(&mut arm.body, next, changed);
                }
                return;
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::And | almide_ir::BinOp::Or, left, right } => {
                hoist(left, binds, next, changed);
                hoist_root(right, next, changed);
                return;
            }
            IrExprKind::UnwrapOr { expr, fallback } => {
                hoist(expr, binds, next, changed);
                hoist_root(fallback, next, changed);
                return;
            }
            _ => {}
        }
        almide_ir::visit_mut::walk_expr_mut(
            &mut HoistWalk { binds, next, changed },
            e,
        );
        let IrExprKind::Call { args, .. } = &mut e.kind else { return };
        if !args.iter().any(qualifies) {
            return;
        }
        *changed = true;
        for a in args.iter_mut() {
            if is_atom(a) {
                continue;
            }
            let tmp = VarId(*next);
            *next += 1;
            let bound = std::mem::replace(
                a,
                IrExpr {
                    kind: IrExprKind::Var { id: tmp },
                    ty: a.ty.clone(),
                    span: a.span.clone(),
                    def_id: None,
                },
            );
            binds.push(IrStmt {
                kind: IrStmtKind::Bind {
                    var: tmp,
                    mutability: Mutability::Let,
                    ty: bound.ty.clone(),
                    value: bound,
                },
                span: a.span.clone(),
            });
        }
    }
    fn hoist_root(e: &mut IrExpr, next: &mut u32, changed: &mut bool) {
        let mut binds = Vec::new();
        hoist(e, &mut binds, next, changed);
        if binds.is_empty() {
            return;
        }
        let (ty, span) = (e.ty.clone(), e.span);
        let inner = std::mem::replace(e, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None });
        *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(inner)) }, ty, span, def_id: None };
    }
    struct HoistWalk<'a> {
        binds: &'a mut Vec<IrStmt>,
        next: &'a mut u32,
        changed: &'a mut bool,
    }
    impl almide_ir::IrMutVisitor for HoistWalk<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            hoist(e, self.binds, self.next, self.changed);
        }
    }

    fn hoist_stmt_list_heap_if(stmts: &mut Vec<IrStmt>, next: &mut u32, changed: &mut bool) {
        let mut out: Vec<IrStmt> = Vec::with_capacity(stmts.len());
        for mut s in stmts.drain(..) {
            let mut binds = Vec::new();
            match &mut s.kind {
                IrStmtKind::Bind { value, .. }
                | IrStmtKind::Assign { value, .. }
                | IrStmtKind::Expr { expr: value }
                | IrStmtKind::BindDestructure { value, .. } => {
                    hoist(value, &mut binds, next, changed)
                }
                IrStmtKind::IndexAssign { index, value, .. } => {
                    hoist(index, &mut binds, next, changed);
                    hoist(value, &mut binds, next, changed);
                }
                IrStmtKind::MapInsert { key, value, .. } => {
                    hoist(key, &mut binds, next, changed);
                    hoist(value, &mut binds, next, changed);
                }
                IrStmtKind::FieldAssign { value, .. } => hoist(value, &mut binds, next, changed),
                _ => {}
            }
            out.extend(binds);
            out.push(s);
        }
        *stmts = out;
    }
    fn rewrite_block(stmts: &mut Vec<IrStmt>, tail: &mut Option<Box<IrExpr>>, next: &mut u32, changed: &mut bool) {
        let mut out: Vec<IrStmt> = Vec::with_capacity(stmts.len());
        for mut s in stmts.drain(..) {
            let mut binds = Vec::new();
            match &mut s.kind {
                IrStmtKind::Bind { value, .. }
                | IrStmtKind::Assign { value, .. }
                | IrStmtKind::Expr { expr: value }
                | IrStmtKind::BindDestructure { value, .. } => {
                    hoist(value, &mut binds, next, changed)
                }
                IrStmtKind::IndexAssign { index, value, .. } => {
                    hoist(index, &mut binds, next, changed);
                    hoist(value, &mut binds, next, changed);
                }
                IrStmtKind::MapInsert { key, value, .. } => {
                    hoist(key, &mut binds, next, changed);
                    hoist(value, &mut binds, next, changed);
                }
                IrStmtKind::FieldAssign { value, .. } => hoist(value, &mut binds, next, changed),
                _ => {}
            }
            out.extend(binds);
            out.push(s);
        }
        *stmts = out;
        if let Some(t) = tail {
            let mut binds = Vec::new();
            hoist(t, &mut binds, next, changed);
            if !binds.is_empty() {
                stmts.extend(binds);
            }
        }
    }

    struct BlockWalk<'a> {
        next: &'a mut u32,
        changed: &'a mut bool,
    }
    impl almide_ir::IrMutVisitor for BlockWalk<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            almide_ir::visit_mut::walk_expr_mut(self, e);
            if let IrExprKind::Block { stmts, expr } = &mut e.kind {
                rewrite_block(stmts, expr, self.next, self.changed);
            }
        }
    }

    let mut changed = false;
    let mut next = crate::lower::desugar_var_seed();
    let mut out = body.clone();
    almide_ir::IrMutVisitor::visit_expr_mut(&mut BlockWalk { next: &mut next, changed: &mut changed }, &mut out);
    if !matches!(out.kind, IrExprKind::Block { .. }) {
        let mut binds = Vec::new();
        hoist(&mut out, &mut binds, &mut next, &mut changed);
        if !binds.is_empty() {
            let ty = out.ty.clone();
            let span = out.span.clone();
            out = IrExpr {
                kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(out)) },
                ty,
                span,
                def_id: None,
            };
        }
    }
    changed.then_some(out)
}

fn absorb_interp_block_parts(e: &mut IrExpr, vt: &mut almide_ir::VarTable) -> bool {
    let IrExprKind::StringInterp { parts } = &mut e.kind else { return false };
    let mut hoisted: Vec<almide_ir::IrStmt> = Vec::new();
    while let Some(bi) = first_interp_block_part(parts) {
        let Some(mut binds) = bind_earlier_interp_parts(parts, bi, vt) else { break };
        let almide_ir::IrStringPart::Expr { expr } = &mut parts[bi] else { unreachable!() };
        let IrExprKind::Block { stmts, expr: Some(tail) } = &mut expr.kind else { unreachable!() };
        binds.append(stmts);
        let tail = (**tail).clone();
        *expr = tail;
        hoisted.append(&mut binds);
    }
    if hoisted.is_empty() {
        return false;
    }
    let interp = std::mem::replace(
        e,
        IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
    );
    *e = IrExpr {
        ty: interp.ty.clone(),
        span: interp.span.clone(),
        def_id: None,
        kind: IrExprKind::Block { stmts: hoisted, expr: Some(Box::new(interp)) },
    };
    true
}

fn first_interp_block_part(parts: &[almide_ir::IrStringPart]) -> Option<usize> {
    parts.iter().position(|p| {
        matches!(p, almide_ir::IrStringPart::Expr { expr }
            if matches!(&expr.kind, IrExprKind::Block { stmts, expr: Some(_) } if !stmts.is_empty()))
    })
}

fn bind_earlier_interp_parts(
    parts: &mut [almide_ir::IrStringPart],
    bi: usize,
    vt: &mut almide_ir::VarTable,
) -> Option<Vec<almide_ir::IrStmt>> {
    use almide_ir::{IrStmt, IrStmtKind, IrStringPart, Mutability};
    let (earlier, rest) = parts.split_at_mut(bi);
    let IrStringPart::Expr { expr: block } = &rest[0] else { return None };
    let written = stmts_written_vars(block);
    let mut plan = Vec::with_capacity(earlier.len());
    for p in earlier.iter() {
        let IrStringPart::Expr { expr: a } = p else {
            plan.push(None);
            continue;
        };
        let (reads_written, calls) = part_reads_and_calls(a, &written);
        let bind = match (reads_written || calls, crate::lower::is_heap_ty(&a.ty)) {
            (false, _) => None,
            (true, false) => Some(false),
            (true, true) => Some(!matches!(a.kind, IrExprKind::Call { .. })),
        };
        plan.push(bind);
    }
    let mut binds = Vec::new();
    for (p, bind) in earlier.iter_mut().zip(plan) {
        let IrStringPart::Expr { expr: a } = p else { continue };
        let Some(render) = bind else { continue };
        let span = a.span;
        let ty = if render { Ty::String } else { a.ty.clone() };
        let var = vt.alloc(almide_base::intern::sym("__part"), ty.clone(), Mutability::Let, None);
        let part = std::mem::replace(
            a,
            IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None },
        );
        let value = if render {
            IrExpr {
                kind: IrExprKind::StringInterp { parts: vec![IrStringPart::Expr { expr: part }] },
                ty: Ty::String,
                span,
                def_id: None,
            }
        } else {
            part
        };
        binds.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span });
    }
    Some(binds)
}

fn part_reads_and_calls(
    e: &IrExpr,
    written: &std::collections::HashSet<almide_ir::VarId>,
) -> (bool, bool) {
    struct R<'a> {
        written: &'a std::collections::HashSet<almide_ir::VarId>,
        reads: bool,
        calls: bool,
    }
    impl almide_ir::visit::IrVisitor for R<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Var { id } if self.written.contains(id) => self.reads = true,
                IrExprKind::Call { .. } => self.calls = true,
                _ => {}
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut r = R { written, reads: false, calls: false };
    almide_ir::visit::IrVisitor::visit_expr(&mut r, e);
    (r.reads, r.calls)
}

fn stmts_written_vars(block: &IrExpr) -> std::collections::HashSet<almide_ir::VarId> {
    use almide_ir::IrStmtKind;
    struct W(std::collections::HashSet<almide_ir::VarId>);
    impl almide_ir::visit::IrVisitor for W {
        fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
            match &s.kind {
                IrStmtKind::Assign { var, .. } => {
                    self.0.insert(*var);
                }
                IrStmtKind::IndexAssign { target, .. }
                | IrStmtKind::FieldAssign { target, .. }
                | IrStmtKind::MapInsert { target, .. } => {
                    self.0.insert(*target);
                }
                _ => {}
            }
            almide_ir::visit::walk_stmt(self, s);
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            if let Some(v) = crate::lower::inplace_mutated_receiver(e) {
                self.0.insert(v);
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut w = W(std::collections::HashSet::new());
    almide_ir::visit::IrVisitor::visit_expr(&mut w, block);
    w.0
}

fn mutates_its_receiver(call: &IrExpr) -> bool {
    if rewrite_inplace_mutation(call).is_some() {
        return true;
    }
    match &call.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
            let (module, func) = (module.as_str(), func.as_str());
            crate::lower::is_inplace_mutator(module, func)
                || matches!((module, func), ("list" | "string" | "bytes", "push") | (_, "clear"))
        }
        _ => false,
    }
}

fn place_rebind(place: &IrExpr, value: IrExpr) -> Option<IrStmt> {
    let kind = match &place.kind {
        IrExprKind::Var { id } => IrStmtKind::Assign { var: *id, value },
        IrExprKind::Member { object, field } => match &object.kind {
            IrExprKind::Var { id } => IrStmtKind::FieldAssign { target: *id, field: *field, value },
            IrExprKind::Member { .. } if member_root(object).is_some_and(crate::lower::is_mutable_global) => {
                let spread = IrExpr {
                    kind: IrExprKind::SpreadRecord { base: object.clone(), fields: vec![(*field, value)] },
                    ty: object.ty.clone(),
                    span: None,
                    def_id: None,
                };
                return place_rebind(object, spread);
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(IrStmt { kind, span: None })
}

fn member_root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Member { object, .. } => member_root(object),
        IrExprKind::Var { id } => Some(*id),
        _ => None,
    }
}
