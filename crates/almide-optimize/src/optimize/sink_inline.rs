use std::collections::{HashMap, HashSet};

use almide_base::intern::Sym;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_pattern_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::*;

pub fn inline_list_sinks(program: &mut IrProgram) {
    let sinks: HashMap<Sym, (VarId, IrExpr)> = program.functions.iter()
        .filter_map(|f| Some((f.name, sink(f)?)))
        .collect();
    if sinks.is_empty() {
        return;
    }
    let IrProgram { functions, top_lets, var_table, .. } = program;
    let mut v = Inliner { sinks: &sinks, vt: var_table };
    for f in functions.iter_mut() { v.visit_expr_mut(&mut f.body); }
    for tl in top_lets.iter_mut() { v.visit_expr_mut(&mut tl.value); }
}

fn sink(f: &IrFunction) -> Option<(VarId, IrExpr)> {
    let [p] = f.params.as_slice() else { return None };
    if f.is_effect || !f.extern_attrs.is_empty() || f.is_test || p.is_mut || f.name.as_str() == "main"
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
    {
        return None;
    }
    let body = tail(&f.body);
    let IrExprKind::Call { args, .. } = &body.kind else { return None };
    if !is_list_call(body) || !matches!(args.first().map(|a| &a.kind), Some(IrExprKind::Var { id }) if *id == p.var) {
        return None;
    }
    if free_vars::free_vars(body, &HashSet::new()) != [p.var] || occurrences(body, p.var) != 1 || !renamable(body) {
        return None;
    }
    Some((p.var, body.clone()))
}

fn is_list_call(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::Call { target: CallTarget::Module { module, .. }, .. } if module.as_str() == "list")
}

fn tail(e: &IrExpr) -> &IrExpr {
    match &e.kind {
        IrExprKind::Block { stmts, expr: Some(t) } if stmts.is_empty() => tail(t),
        _ => e,
    }
}

fn occurrences(e: &IrExpr, var: VarId) -> usize {
    struct Count { var: VarId, n: usize }
    impl IrVisitor for Count {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::Var { id } if id == self.var) {
                self.n += 1;
            }
            walk_expr(self, e);
        }
    }
    let mut c = Count { var, n: 0 };
    c.visit_expr(e);
    c.n
}

fn renamable(e: &IrExpr) -> bool {
    struct Scan { ok: bool }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }) {
                self.ok = false;
            }
            if self.ok { walk_expr(self, e); }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if !matches!(s.kind, IrStmtKind::Bind { .. } | IrStmtKind::BindDestructure { .. }
                | IrStmtKind::Expr { .. } | IrStmtKind::Guard { .. } | IrStmtKind::Comment { .. })
            {
                self.ok = false;
            }
            if self.ok { walk_stmt(self, s); }
        }
    }
    let mut s = Scan { ok: true };
    s.visit_expr(e);
    s.ok
}

struct Inliner<'a> {
    sinks: &'a HashMap<Sym, (VarId, IrExpr)>,
    vt: &'a mut VarTable,
}

impl IrMutVisitor for Inliner<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &expr.kind else { return };
        let (Some((param, body)), [arg]) = (self.sinks.get(name), args.as_slice()) else { return };
        if !is_list_call(arg) {
            return;
        }
        let mut copy = body.clone();
        Rename { vt: self.vt, map: HashMap::new() }.visit_expr_mut(&mut copy);
        if let IrExprKind::Call { args, .. } = &mut copy.kind {
            debug_assert!(matches!(args[0].kind, IrExprKind::Var { id } if id == *param));
            args[0] = arg.clone();
        }
        copy.ty = expr.ty.clone();
        copy.span = expr.span;
        *expr = copy;
    }
}

struct Rename<'v> {
    vt: &'v mut VarTable,
    map: HashMap<VarId, VarId>,
}

impl Rename<'_> {
    fn bind(&mut self, id: &mut VarId) {
        let info = self.vt.get(*id);
        let (ty, m) = (info.ty.clone(), info.mutability);
        let fresh = self.vt.alloc_like(*id, ty, m);
        self.map.insert(*id, fresh);
        *id = fresh;
    }
    fn read(&self, id: &mut VarId) {
        if let Some(n) = self.map.get(id) {
            *id = *n;
        }
    }
}

impl IrMutVisitor for Rename<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Var { id } => self.read(id),
            IrExprKind::Lambda { params, .. } => {
                for (id, _) in params.iter_mut() { self.bind(id); }
            }
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.bind(var);
                for id in var_tuple.iter_mut().flatten() { self.bind(id); }
            }
            _ => {}
        }
        walk_expr_mut(self, e);
    }
    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
        if let IrStmtKind::Bind { var, .. } = &mut s.kind {
            self.bind(var);
        }
    }
    fn visit_pattern_mut(&mut self, p: &mut IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.bind(var);
        }
        walk_pattern_mut(self, p);
    }
}
