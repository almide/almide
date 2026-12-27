use almide_base::intern::sym;
use almide_ir::meter_plan::{program_has_regions, MeterPlan};
use almide_ir::runtime_use::is_metered_region;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_types::types::Ty;
use std::collections::{HashMap, HashSet};

/// Leaves the frame when the region it runs in was cut (#5683).
pub(crate) const CUT_CHECK: &str = "almide_rt_prim_budget_cut_check";

pub(crate) fn is_cut_check(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::RuntimeCall { symbol, .. } if symbol.as_str() == CUT_CHECK)
}

/// Checks for a cut after every call that can be cut, in each function a
/// metered region or a function value can reach: the value such a call hands
/// back is made up, and nothing may read it.
pub(crate) fn check_after_calls(ir: &IrProgram) -> Option<IrProgram> {
    if !program_has_regions(ir) {
        return None;
    }
    let reach = Reach::of(ir, &crate::fuel::meter_plan(ir, crate::registry_impl_names()));
    let mut out = ir.clone();
    let IrProgram { functions, modules, var_table, .. } = &mut out;
    rewrite(functions, var_table, &reach);
    for m in modules.iter_mut() {
        rewrite(&mut m.functions, &mut m.var_table, &reach);
    }
    Some(out)
}

/// The fns that can run inside a region: the only ones that charge.
pub(crate) fn fns_inside_regions(ir: &IrProgram, plan: &MeterPlan) -> HashSet<String> {
    if plan.user.is_empty() { HashSet::new() } else { Reach::of(ir, plan).inside }
}

#[derive(Default)]
struct Mentions {
    names: HashSet<String>,
    from_values: HashSet<String>,
    charges: bool,
    in_lambda: bool,
}

impl Mentions {
    fn name(&mut self, name: &str) {
        self.names.insert(name.to_string());
        if self.in_lambda {
            self.from_values.insert(name.to_string());
        }
    }
}

impl IrVisitor for Mentions {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::While { .. } | IrExprKind::ForIn { .. } | IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => self.charges = true,
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => match target {
                CallTarget::Named { name } => self.name(name.as_str()),
                CallTarget::Module { func, .. } => self.name(func.as_str()),
                CallTarget::Computed { .. } | CallTarget::Method { .. } => self.charges = true,
            },
            IrExprKind::FnRef { name } => {
                self.name(name.as_str());
                self.from_values.insert(name.as_str().to_string());
            }
            IrExprKind::Lambda { .. } => {
                let outer = std::mem::replace(&mut self.in_lambda, true);
                walk_expr(self, e);
                self.in_lambda = outer;
                return;
            }
            _ => {}
        }
        walk_expr(self, e);
    }
}

struct Reach {
    cut: HashSet<String>,
    inside: HashSet<String>,
}

impl Reach {
    fn of(ir: &IrProgram, plan: &MeterPlan) -> Self {
        let mut mentions: HashMap<&str, Mentions> = HashMap::new();
        for f in ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter())) {
            mentions.entry(f.name.as_str()).or_default().visit_expr(&f.body);
        }
        let mut cut: HashSet<String> = plan.user.iter()
            .filter(|n| !plan.exempt.contains(*n) || mentions.get(n.as_str()).is_some_and(|m| m.charges))
            .cloned()
            .collect();
        loop {
            let more: Vec<String> = plan.user.iter()
                .filter(|n| !cut.contains(*n) && mentions.get(n.as_str()).is_some_and(|m| m.names.iter().any(|c| cut.contains(c))))
                .cloned()
                .collect();
            if more.is_empty() {
                break;
            }
            cut.extend(more);
        }
        cut.retain(|n| !is_metered_region(n));
        let mut todo: Vec<&str> = mentions.iter()
            .flat_map(|(name, m)| is_metered_region(name).then_some(*name).into_iter().chain(m.from_values.iter().map(String::as_str)))
            .collect();
        let mut inside = HashSet::new();
        while let Some(name) = todo.pop() {
            if plan.user.contains(name) && inside.insert(name.to_string()) {
                todo.extend(mentions.get(name).into_iter().flat_map(|m| m.names.iter().map(String::as_str)));
            }
        }
        Reach { cut, inside }
    }

    fn may_be_cut(&self, target: &CallTarget, args: &[IrExpr]) -> bool {
        match target {
            CallTarget::Named { name } => self.cut.contains(name.as_str()),
            CallTarget::Module { func, .. } => self.cut.contains(func.as_str()) || args.iter().any(|a| matches!(a.ty, Ty::Fn { .. })),
            CallTarget::Computed { .. } | CallTarget::Method { .. } => true,
        }
    }
}

fn rewrite(functions: &mut [IrFunction], vars: &mut VarTable, reach: &Reach) {
    for f in functions.iter_mut() {
        let on = reach.inside.contains(f.name.as_str());
        let mut v = Checks { vars, reach, on, operand: false, tail: true };
        match &mut f.body.kind {
            IrExprKind::Block { stmts, .. } if is_metered_region(f.name.as_str()) => v.region_body(stmts),
            _ => v.visit_expr_mut(&mut f.body),
        }
    }
}

struct Checks<'a> {
    vars: &'a mut VarTable,
    reach: &'a Reach,
    on: bool,
    operand: bool,
    tail: bool,
}

fn block(stmts: Vec<IrStmt>, value: IrExpr) -> IrExpr {
    let (ty, span) = (value.ty.clone(), value.span);
    IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(value)) }, ty, span, def_id: None }
}

impl Checks<'_> {
    fn region_body(&mut self, stmts: &mut [IrStmt]) {
        for s in stmts {
            if let IrStmtKind::Bind { value, .. } = &mut s.kind {
                self.under(value, false, true);
            }
        }
    }

    fn under(&mut self, e: &mut IrExpr, operand: bool, tail: bool) {
        let outer = (std::mem::replace(&mut self.operand, operand), std::mem::replace(&mut self.tail, tail));
        self.visit_expr_mut(e);
        (self.operand, self.tail) = outer;
    }

    fn held(&mut self, e: &mut IrExpr) -> IrStmt {
        let value = std::mem::take(e);
        let (ty, span) = (value.ty.clone(), value.span);
        let var = self.vars.alloc(sym("__cut_tmp"), ty.clone(), Mutability::Let, span);
        *e = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None };
        IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span }
    }

    fn then_check(&mut self, e: &mut IrExpr) {
        let span = e.span;
        let first = if e.ty == Ty::Unit {
            let done = IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None };
            IrStmt { kind: IrStmtKind::Expr { expr: std::mem::replace(e, done) }, span }
        } else {
            self.held(e)
        };
        let check = self.check(span);
        *e = block(vec![first, check], std::mem::take(e));
    }

    fn check(&mut self, span: Option<almide_ir::Span>) -> IrStmt {
        let kind = IrExprKind::RuntimeCall { symbol: sym(CUT_CHECK), args: Vec::new() };
        self.held(&mut IrExpr { kind, ty: Ty::Int, span, def_id: None })
    }

    fn lambda(&mut self, e: &mut IrExpr) {
        let IrExprKind::Lambda { body, .. } = &mut e.kind else { return };
        let outer = std::mem::replace(&mut self.on, true);
        self.under(body, false, false);
        self.on = outer;
    }
}

impl IrMutVisitor for Checks<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        let (operand, tail) = (self.operand, self.tail);
        match &mut e.kind {
            IrExprKind::Lambda { .. } => return self.lambda(e),
            IrExprKind::Block { stmts, expr } => {
                self.tail = false;
                stmts.iter_mut().for_each(|s| self.visit_stmt_mut(s));
                self.tail = tail;
                if let Some(value) = expr {
                    self.visit_expr_mut(value);
                }
                return;
            }
            IrExprKind::If { cond, then, else_ } => {
                self.under(cond, operand, false);
                self.visit_expr_mut(then);
                return self.visit_expr_mut(else_);
            }
            IrExprKind::Match { subject, arms } => {
                self.under(subject, true, false);
                for arm in arms {
                    if let Some(guard) = &mut arm.guard {
                        self.under(guard, true, false);
                    }
                    self.visit_expr_mut(&mut arm.body);
                }
                return;
            }
            IrExprKind::While { .. } | IrExprKind::ForIn { .. } => {
                self.tail = false;
                walk_expr_mut(self, e);
            }
            _ => {
                (self.operand, self.tail) = (true, false);
                walk_expr_mut(self, e);
            }
        }
        (self.operand, self.tail) = (operand, tail);
        if !self.on {
            return;
        }
        let checked = match &mut e.kind {
            IrExprKind::Call { target, args, .. } => !tail && self.reach.may_be_cut(target, args),
            IrExprKind::While { .. } | IrExprKind::ForIn { .. } => operand,
            IrExprKind::BinOp { op, left, right } => {
                let held = !matches!(op, BinOp::And | BinOp::Or) && crate::arg_temps::leaves_this_frame(right)
                    && crate::arg_temps::bindable_ty(&left.ty) && !matches!(left.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. });
                let (concat, first) = (*op == BinOp::ConcatStr, held.then(|| self.held(left)));
                if let Some(first) = first {
                    *e = block(vec![first], std::mem::take(e));
                }
                concat && operand
            }
            _ => false,
        };
        if checked {
            self.then_check(e);
        }
    }
}
