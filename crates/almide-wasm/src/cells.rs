use std::collections::{HashMap, HashSet};

use crate::SliceTy;

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};

#[derive(Default)]
struct Scan {
    own: Vec<HashSet<VarId>>,
    captured: HashSet<VarId>,
    mutated: HashSet<VarId>,
}

impl Scan {
    fn capture(&mut self, v: VarId) {
        if self.own.last().is_some_and(|own| !own.contains(&v)) {
            self.captured.insert(v);
        }
    }
}

impl IrVisitor for Scan {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Lambda { params, body, .. } => {
                let mut own = bound_within(body);
                own.extend(params.iter().map(|(v, _)| *v));
                self.own.push(own);
                walk_expr(self, e);
                self.own.pop();
                return;
            }
            IrExprKind::Var { id } => self.capture(*id),
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                for k in almide_ir::mut_args::stdlib_mut_positions(module.as_str(), func.as_str()).unwrap_or_default() {
                    if let Some(id) = args.get(k).and_then(place_root) {
                        self.mutated.insert(id);
                    }
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if let Some(v) = write_target(s) {
            self.mutated.insert(v);
            self.capture(v);
        }
        walk_stmt(self, s);
    }
}

fn place_root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => place_root(object),
        _ => None,
    }
}

fn write_target(s: &IrStmt) -> Option<VarId> {
    match &s.kind {
        IrStmtKind::Assign { var, .. } => Some(*var),
        IrStmtKind::IndexAssign { target, .. }
        | IrStmtKind::MapInsert { target, .. }
        | IrStmtKind::FieldAssign { target, .. } => Some(*target),
        _ => None,
    }
}

pub(crate) fn cell_vars_of(body: &IrExpr) -> HashSet<VarId> {
    let mut s = Scan::default();
    s.visit_expr(body);
    s.captured.intersection(&s.mutated).copied().collect()
}

/// A PARAMETER in a fn's cell set (#3154: a `mut` param a closure captures
/// and the fn writes) has no bind to allocate its cell at, so its local held
/// the bare value while every read and write went through it as a cell
/// address — garbage reads, and an invalid module for a scalar. Each one is
/// rebound onto a `var` local at entry (`almide_ir::param_rebind`), which the
/// bind path allocates as a cell; the C-132 exits read that local back, so
/// the caller's place receives the final value. Runs after the move-mode
/// rewrite, whose write-backs are the writes a captured callee call makes.
pub fn rebind_cell_params(program: &mut almide_ir::IrProgram) {
    fn each(funcs: &mut [almide_ir::IrFunction], vt: &mut almide_ir::VarTable) {
        for func in funcs {
            let cells = cell_vars_of(&func.body);
            let params: Vec<VarId> = func.params.iter().map(|p| p.var).filter(|v| cells.contains(v)).collect();
            for p in params {
                almide_ir::param_rebind::rebind_param_as_var(&mut func.body, vt, p);
            }
        }
    }
    each(&mut program.functions, &mut program.var_table);
    for m in &mut program.modules {
        each(&mut m.functions, &mut m.var_table);
    }
}

pub(crate) fn linked_param_mut(module: &str, func: &str, arity: usize, linked: &[bool]) -> Vec<bool> {
    if almide_types::stdlib_info::is_bundled_module(module) {
        let muts = almide_ir::mut_args::stdlib_mut_positions(module, func).unwrap_or_default();
        (0..arity).map(|k| muts.contains(&k)).collect()
    } else {
        linked.to_vec()
    }
}

impl crate::emitter::Emitter<'_> {
    pub(crate) fn captured_vars(
        &self,
        params: &std::collections::HashSet<VarId>,
        body: &IrExpr,
    ) -> Vec<(VarId, SliceTy)> {
        struct Scan<'x> {
            locals: &'x HashMap<VarId, (u32, SliceTy)>,
            params: &'x std::collections::HashSet<VarId>,
            out: Vec<(VarId, SliceTy)>,
        }
        impl almide_ir::visit::IrVisitor for Scan<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                if let IrExprKind::Var { id } = &e.kind
                    && !self.params.contains(id)
                    && let Some(&(_, ty)) = self.locals.get(id)
                    && !self.out.iter().any(|(v, _)| v == id)
                {
                    self.out.push((*id, ty));
                }
                almide_ir::visit::walk_expr(self, e);
            }
            fn visit_stmt(&mut self, s: &IrStmt) {
                if let Some(id) = write_target(s)
                    && !self.params.contains(&id)
                    && let Some(&(_, ty)) = self.locals.get(&id)
                    && !self.out.iter().any(|(v, _)| *v == id)
                {
                    self.out.push((id, ty));
                }
                almide_ir::visit::walk_stmt(self, s);
            }
        }
        let mut sc = Scan { locals: self.locals, params, out: Vec::new() };
        almide_ir::visit::IrVisitor::visit_expr(&mut sc, body);
        let inner = bound_within(body);
        sc.out.retain(|(v, _)| !inner.contains(v));
        sc.out
    }
}

fn bound_within(body: &IrExpr) -> HashSet<VarId> {
    #[derive(Default)]
    struct Bound(HashSet<VarId>);
    impl IrVisitor for Bound {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::ForIn { var, var_tuple, .. } => {
                    self.0.insert(*var);
                    self.0.extend(var_tuple.iter().flatten().copied());
                }
                IrExprKind::Lambda { params, .. } => self.0.extend(params.iter().map(|(v, _)| *v)),
                _ => {}
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, .. } = &s.kind {
                self.0.insert(*var);
            }
            walk_stmt(self, s);
        }
        fn visit_pattern(&mut self, p: &almide_ir::IrPattern) {
            if let almide_ir::IrPattern::Bind { var, .. } | almide_ir::IrPattern::As { var, .. } = p {
                self.0.insert(*var);
            }
            almide_ir::visit::walk_pattern(self, p);
        }
    }
    let mut b = Bound::default();
    b.visit_expr(body);
    b.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use almide_types::types::Ty;

    fn e(kind: IrExprKind) -> IrExpr {
        IrExpr { kind, ty: Ty::Unknown, span: None, def_id: None }
    }

    #[test]
    fn every_stdlib_mut_write_to_a_captured_var_makes_a_cell() {
        let mut missed = Vec::new();
        for (module, func, idxs) in almide_ir::mut_args::stdlib_mut_fns() {
            let arity = idxs.iter().max().copied().unwrap_or(0) + 1;
            let args: Vec<IrExpr> = (0..arity)
                .map(|i| if i == idxs[0] { e(IrExprKind::Var { id: VarId(0) }) } else { e(IrExprKind::LitInt { value: 0 }) })
                .collect();
            let call = e(IrExprKind::Call {
                target: CallTarget::Module { module: almide_base::intern::sym(module), func: almide_base::intern::sym(&func), def_id: None },
                args,
                type_args: vec![],
            });
            let lambda = e(IrExprKind::Lambda { params: vec![], body: Box::new(e(IrExprKind::Var { id: VarId(0) })), lambda_id: None });
            let body = e(IrExprKind::Block {
                stmts: vec![
                    IrStmt { kind: IrStmtKind::Expr { expr: lambda }, span: None },
                    IrStmt { kind: IrStmtKind::Expr { expr: call }, span: None },
                ],
                expr: None,
            });
            if !cell_vars_of(&body).contains(&VarId(0)) {
                missed.push(format!("{module}.{func}"));
            }
        }
        assert!(missed.is_empty(), "a captured var written through these got no cell: {missed:?}");
    }
}
