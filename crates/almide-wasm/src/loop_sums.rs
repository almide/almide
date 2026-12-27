use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, IrExpr, IrExprKind, IrPattern, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_types::types::Ty;

const PER_LOOP: usize = 8;

#[derive(Default)]
struct Turn {
    set: HashSet<VarId>,
    nested: bool,
    opaque: bool,
}

impl IrVisitor for Turn {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::While { .. } | IrExprKind::ForIn { .. } => self.nested = true,
            k if crate::cow_hoist::is_opaque(k) => self.opaque = true,
            IrExprKind::Lambda { .. } => self.opaque = true,
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { var, .. } | IrStmtKind::Assign { var, .. } = &s.kind {
            self.set.insert(*var);
        }
        walk_stmt(self, s);
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.set.insert(*var);
        }
        walk_pattern(self, p);
    }
}

struct Lift<'a> {
    set: &'a HashSet<VarId>,
    local: &'a HashSet<VarId>,
    vars: &'a mut VarTable,
    seen: HashMap<String, VarId>,
    out: Vec<IrStmt>,
}

impl Lift<'_> {
    fn key(&self, e: &IrExpr, out: &mut String) -> bool {
        if e.ty != Ty::Float {
            return false;
        }
        match &e.kind {
            IrExprKind::Var { id } => {
                out.push_str(&format!("v{} ", id.0));
                self.local.contains(id) && !self.set.contains(id)
            }
            IrExprKind::LitFloat { value } => {
                out.push_str(&format!("f{} ", value.to_bits()));
                true
            }
            IrExprKind::BinOp { op: op @ (BinOp::AddFloat | BinOp::SubFloat | BinOp::MulFloat), left, right } => {
                out.push_str(&format!("{op:?} "));
                self.key(left, out) && self.key(right, out)
            }
            _ => false,
        }
    }
}

impl IrMutVisitor for Lift<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        let mut key = String::new();
        if matches!(e.kind, IrExprKind::BinOp { .. }) && self.key(e, &mut key) {
            let var = match self.seen.get(&key) {
                Some(v) => *v,
                None if self.out.len() < PER_LOOP => {
                    let v = self.vars.alloc_fresh("__same", Ty::Float, Mutability::Let, e.span);
                    self.out.push(IrStmt { kind: IrStmtKind::Bind { var: v, mutability: Mutability::Let, ty: Ty::Float, value: e.clone() }, span: e.span });
                    self.seen.insert(key, v);
                    v
                }
                None => return,
            };
            e.kind = IrExprKind::Var { id: var };
            return;
        }
        walk_expr_mut(self, e);
    }
}

struct Loops<'a> {
    vars: &'a mut VarTable,
    local: HashSet<VarId>,
    changed: bool,
}

impl IrMutVisitor for Loops<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let mut turn = Turn::default();
        match &e.kind {
            IrExprKind::While { cond, body } => {
                turn.visit_expr(cond);
                body.iter().for_each(|s| turn.visit_stmt(s));
            }
            IrExprKind::ForIn { var, var_tuple, body, .. } => {
                turn.set.insert(*var);
                turn.set.extend(var_tuple.iter().flatten());
                body.iter().for_each(|s| turn.visit_stmt(s));
            }
            _ => return,
        }
        if turn.nested || turn.opaque {
            return;
        }
        let mut lift = Lift { set: &turn.set, local: &self.local, vars: self.vars, seen: HashMap::new(), out: Vec::new() };
        match &mut e.kind {
            IrExprKind::While { cond, body } => {
                lift.visit_expr_mut(cond);
                body.iter_mut().for_each(|s| lift.visit_stmt_mut(s));
            }
            IrExprKind::ForIn { body, .. } => body.iter_mut().for_each(|s| lift.visit_stmt_mut(s)),
            _ => return,
        }
        let stmts = lift.out;
        if stmts.is_empty() {
            return;
        }
        self.changed = true;
        let whole = std::mem::take(e);
        let (ty, span) = (whole.ty.clone(), whole.span);
        *e = IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(whole)) }, ty, span, def_id: None };
    }
}

pub(crate) fn bound_in(body: &IrExpr) -> HashSet<VarId> {
    let mut t = Turn::default();
    t.visit_expr(body);
    t.set
}

#[derive(Default)]
struct FloatLoop {
    inside: bool,
    found: bool,
}

impl IrVisitor for FloatLoop {
    fn visit_expr(&mut self, e: &IrExpr) {
        let outer = self.inside;
        self.inside |= matches!(e.kind, IrExprKind::While { .. } | IrExprKind::ForIn { .. });
        self.found |= self.inside && matches!(e.kind, IrExprKind::BinOp { op: BinOp::AddFloat | BinOp::SubFloat | BinOp::MulFloat, .. });
        if !self.found {
            walk_expr(self, e);
        }
        self.inside = outer;
    }
}

fn loops(body: &IrExpr) -> bool {
    let mut l = FloatLoop::default();
    l.visit_expr(body);
    l.found
}

pub(crate) fn sum_once_per_loop(ir: &IrProgram) -> Option<IrProgram> {
    let mut spaces = std::iter::once(&ir.functions).chain(ir.modules.iter().map(|m| &m.functions));
    if crate::fuel::program_has_regions(ir) || !spaces.any(|fns| fns.iter().any(|f| loops(&f.body))) {
        return None;
    }
    let mut out = ir.clone();
    let mut changed = false;
    let mut each = |fns: &mut [almide_ir::IrFunction], vars: &mut VarTable| {
        for f in fns.iter_mut().filter(|f| !f.is_scoped_fn() && !f.is_scoped_block_entry() && loops(&f.body)) {
            let mut local = bound_in(&f.body);
            local.extend(f.params.iter().filter(|p| !p.is_mut).map(|p| p.var));
            let mut l = Loops { vars, local, changed: false };
            l.visit_expr_mut(&mut f.body);
            changed |= l.changed;
        }
    };
    each(&mut out.functions, &mut out.var_table);
    for m in out.modules.iter_mut() {
        each(&mut m.functions, &mut m.var_table);
    }
    changed.then_some(out)
}
