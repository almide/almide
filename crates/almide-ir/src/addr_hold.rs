use crate::visit::{walk_expr, IrVisitor};
use crate::visit_mut::{walk_expr_mut, IrMutVisitor};
use std::collections::{HashMap, HashSet};

use crate::{CallTarget, IrExpr, IrExprKind, IrParam, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_lang::types::Ty;

/// Is `target` an op that hands out the address of its operand's block?
/// The wasm leg's `is_raw_address_op` (#3420) reads this one set.
pub fn is_address_op(target: &CallTarget) -> bool {
    matches!(target, CallTarget::Module { module, func, .. }
        if module.as_str() == "ffi" && func.as_str() == "__address")
}

/// Rewrite every let-bound address of a `var` (or a `mut` parameter) into the
/// held form above, and every address of one assigned to an outer `var` into
/// the outer-held form. Returns the number of holds inserted. Each module's
/// body allocates in its own [`VarTable`] (#2374).
pub fn hold_address_blocks(program: &mut IrProgram) -> usize {
    let IrProgram { functions, modules, top_lets, var_table, .. } = program;
    let mut held = 0;
    for f in functions.iter_mut() {
        held += hold_body(&mut f.body, &f.params, var_table);
    }
    for tl in top_lets.iter_mut() {
        held += hold_body(&mut tl.value, &[], var_table);
    }
    for m in modules.iter_mut() {
        for f in m.functions.iter_mut() {
            held += hold_body(&mut f.body, &f.params, &mut m.var_table);
        }
        for tl in m.top_lets.iter_mut() {
            held += hold_body(&mut tl.value, &[], &mut m.var_table);
        }
    }
    held
}

fn hold_body(body: &mut IrExpr, params: &[IrParam], var_table: &mut VarTable) -> usize {
    let mut_params: HashSet<VarId> = params.iter().filter(|p| p.is_mut).map(|p| p.var).collect();
    let mut declared = HashSet::new();
    let mut assigned = Vec::new();
    scan_targets(body, &mut declared, &mut assigned, var_table, &mut_params);
    let mut outer = HashMap::new();
    for (p, elem) in assigned {
        if declared.contains(&p) && !outer.contains_key(&p) {
            let ty = Ty::list(elem.clone());
            let hold = var_table.alloc(
                almide_base::intern::sym(&format!("__addr_hold_{}", var_table.len())),
                ty,
                Mutability::Var,
                None,
            );
            outer.insert(p, (hold, elem));
        }
    }
    let mut h = Hold { var_table, mut_params, outer, held: 0 };
    h.visit_expr_mut(body);
    h.held
}

fn scan_targets(
    body: &IrExpr,
    declared: &mut HashSet<VarId>,
    assigned: &mut Vec<(VarId, Ty)>,
    vt: &VarTable,
    mut_params: &HashSet<VarId>,
) {
    struct Scan<'a> {
        declared: &'a mut HashSet<VarId>,
        assigned: &'a mut Vec<(VarId, Ty)>,
        vt: &'a VarTable,
        mut_params: &'a HashSet<VarId>,
    }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Lambda { .. } = &e.kind {
                return;
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            match &s.kind {
                IrStmtKind::Bind { var, .. } => {
                    self.declared.insert(*var);
                }
                IrStmtKind::Assign { var, value } => {
                    let mut sites = Vec::new();
                    collect_sites(value, self.vt, self.mut_params, &mut sites);
                    if let Some(v) = sites.first() {
                        self.assigned.push((*var, self.vt.get(*v).ty.clone()));
                    }
                }
                _ => {}
            }
            crate::visit::walk_stmt(self, s);
        }
    }
    Scan { declared, assigned, vt, mut_params }.visit_expr(body);
}

struct Hold<'a> {
    var_table: &'a mut VarTable,
    mut_params: HashSet<VarId>,
    outer: HashMap<VarId, (VarId, Ty)>,
    held: usize,
}

impl IrMutVisitor for Hold<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        match &mut expr.kind {
            IrExprKind::Block { stmts, .. } => self.hold_in(stmts),
            IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => self.hold_in(body),
            _ => {}
        }
    }
}

impl Hold<'_> {
    fn sites_of(&self, value: &IrExpr) -> Vec<VarId> {
        let mut sites = Vec::new();
        collect_sites(value, self.var_table, &self.mut_params, &mut sites);
        let mut out: Vec<VarId> = Vec::new();
        for v in sites {
            if !out.contains(&v) && mentions(value, v) == 1 {
                out.push(v);
            }
        }
        out
    }

    fn hold_in(&mut self, stmts: &mut Vec<IrStmt>) {
        let mut out = Vec::with_capacity(stmts.len());
        for st in std::mem::take(stmts) {
            let span = st.span;
            let at = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span, def_id: None };
            let mut after = Vec::new();
            match &st.kind {
                IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => {
                    for v in self.sites_of(value) {
                        let ty = self.var_table.get(v).ty.clone();
                        let hold = self.var_table.alloc(
                            almide_base::intern::sym(&format!("__addr_hold_{}", self.var_table.len())),
                            ty.clone(),
                            Mutability::Let,
                            span,
                        );
                        let value = at(IrExprKind::Var { id: v }, ty.clone());
                        after.push(IrStmt { kind: IrStmtKind::Bind { var: hold, mutability: Mutability::Let, ty, value }, span });
                        self.held += 1;
                    }
                    if let IrStmtKind::Bind { var, .. } = &st.kind
                        && let Some((hold, elem)) = self.outer.get(var)
                    {
                        let ty = Ty::list(elem.clone());
                        let value = at(IrExprKind::List { elements: vec![] }, ty.clone());
                        after.push(IrStmt { kind: IrStmtKind::Bind { var: *hold, mutability: Mutability::Var, ty, value }, span });
                    }
                }
                IrStmtKind::Assign { var, value } => {
                    if let Some((hold, elem)) = self.outer.get(var).cloned() {
                        let elements: Vec<IrExpr> = self.sites_of(value).into_iter()
                            .map(|v| at(IrExprKind::Var { id: v }, elem.clone()))
                            .collect();
                        if !elements.is_empty() {
                            let value = at(IrExprKind::List { elements }, Ty::list(elem));
                            after.push(IrStmt { kind: IrStmtKind::Assign { var: hold, value }, span });
                            self.held += 1;
                        }
                    }
                }
                _ => {}
            }
            out.push(st);
            out.extend(after);
        }
        *stmts = out;
    }
}

fn collect_sites(e: &IrExpr, vt: &VarTable, mut_params: &HashSet<VarId>, out: &mut Vec<VarId>) {
    struct Scan<'a> {
        vt: &'a VarTable,
        mut_params: &'a HashSet<VarId>,
        out: &'a mut Vec<VarId>,
    }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Lambda { .. } => return,
                IrExprKind::Call { target, args, .. } if is_address_op(target) => {
                    if let [IrExpr { kind: IrExprKind::Var { id }, .. }] = args.as_slice()
                        && (matches!(self.vt.get(*id).mutability, Mutability::Var) || self.mut_params.contains(id))
                    {
                        self.out.push(*id);
                    }
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    Scan { vt, mut_params, out }.visit_expr(e);
}

fn mentions(e: &IrExpr, v: VarId) -> usize {
    struct Count(VarId, usize);
    impl IrVisitor for Count {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::Var { id } if *id == self.0) {
                self.1 += 1;
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            match &s.kind {
                IrStmtKind::Assign { var, .. }
                | IrStmtKind::IndexAssign { target: var, .. }
                | IrStmtKind::MapInsert { target: var, .. }
                | IrStmtKind::FieldAssign { target: var, .. }
                | IrStmtKind::ListSwap { target: var, .. }
                | IrStmtKind::ListReverse { target: var, .. }
                | IrStmtKind::ListRotateLeft { target: var, .. }
                | IrStmtKind::ListCopySlice { dst: var, .. }
                    if *var == self.0 =>
                {
                    self.1 += 1;
                }
                _ => {}
            }
            crate::visit::walk_stmt(self, s);
        }
    }
    let mut c = Count(v, 0);
    c.visit_expr(e);
    c.1
}
