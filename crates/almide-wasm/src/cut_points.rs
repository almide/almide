use crate::arg_temps::{bindable_ty, leaves_this_frame};
use almide_base::intern::{sym, Sym};
use almide_ir::meter_plan::{program_has_regions, MeterPlan};
use almide_ir::runtime_use::{is_metered_region, starts_within_a_deadline, waits_on_the_outside};
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_types::types::Ty;
use std::collections::{HashMap, HashSet};

pub(crate) const CUT_CHECK: &str = "almide_rt_prim_budget_cut_check";

pub(crate) fn is_cut_check(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::RuntimeCall { symbol, .. } if [CUT_CHECK, OP_BEFORE, OP_AFTER, WAIT_BEFORE, WAIT_AFTER].contains(&symbol.as_str()))
}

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

pub(crate) fn fns_inside_regions(ir: &IrProgram, plan: &MeterPlan) -> HashSet<String> {
    if plan.user.is_empty() { HashSet::new() } else { Reach::of(ir, plan).inside }
}

pub(crate) const OP_BEFORE: &str = "almide_rt_prim_budget_op_before";
pub(crate) const OP_AFTER: &str = "almide_rt_prim_budget_op_after";
pub(crate) const WAIT_BEFORE: &str = "almide_rt_prim_budget_wait_before";
pub(crate) const WAIT_AFTER: &str = "almide_rt_prim_budget_wait_after";

pub(crate) fn waits_in_a_region(module: &str, func: &str) -> bool {
    (module, func) == ("env", "sleep_ms") || starts_within_a_deadline(module, func)
}

fn checks_around(e: &IrExpr) -> Option<(&'static str, &'static str)> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } = &e.kind else { return None };
    let (module, func) = (module.as_str(), func.as_str());
    if waits_on_the_outside(module, func) {
        Some((WAIT_BEFORE, WAIT_AFTER))
    } else {
        starts_within_a_deadline(module, func).then_some((OP_BEFORE, OP_AFTER))
    }
}

#[derive(Default)]
struct Mentions {
    names: HashSet<String>,
    from_values: HashSet<String>,
    charges: bool,
    runs_values: bool,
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
        if let IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } = &e.kind {
            self.runs_values |= matches!(target, CallTarget::Computed { .. } | CallTarget::Method { .. })
                || args.iter().any(|a| matches!(a.ty, Ty::Fn { .. }));
        }
        match &e.kind {
            IrExprKind::While { .. } | IrExprKind::ForIn { .. } | IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => self.charges = true,
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => match target {
                CallTarget::Named { name } => self.name(name.as_str()),
                CallTarget::Module { module, func, .. } => {
                    self.charges |= waits_in_a_region(module.as_str(), func.as_str());
                    self.name(func.as_str())
                }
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

pub(crate) struct Reach {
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
            .chain(plan.library.iter().filter(|n| mentions.get(n.as_str()).is_some_and(|m| m.runs_values)))
            .cloned()
            .collect();
        loop {
            let more: Vec<String> = plan.user.iter().chain(&plan.library)
                .filter(|n| !cut.contains(*n) && mentions.get(n.as_str()).is_some_and(|m| m.names.iter().any(|c| cut.contains(c))))
                .cloned()
                .collect();
            if more.is_empty() {
                break;
            }
            cut.extend(more);
        }
        let mut todo: Vec<&str> = mentions.iter()
            .flat_map(|(name, m)| is_metered_region(name).then_some(*name).into_iter().chain(m.from_values.iter().map(String::as_str)))
            .collect();
        let mut inside = HashSet::new();
        while let Some(name) = todo.pop() {
            if (plan.user.contains(name) || plan.library.contains(name)) && inside.insert(name.to_string()) {
                todo.extend(mentions.get(name).into_iter().flat_map(|m| m.names.iter().map(String::as_str)));
            }
        }
        inside.retain(|n: &String| plan.user.contains(n) || cut.contains(n));
        Reach { cut, inside }
    }

    pub(crate) fn body_may_be_cut(&self, body: &IrExpr) -> bool {
        let mut m = Mentions::default();
        m.visit_expr(body);
        m.charges || m.names.iter().any(|n| self.cut.contains(n))
    }

    fn may_be_cut(&self, target: &CallTarget, args: &[IrExpr]) -> bool {
        match target {
            CallTarget::Named { name } => self.cut.contains(name.as_str()),
            CallTarget::Module { func, .. } => self.cut.contains(func.as_str()) || args.iter().any(|a| matches!(a.ty, Ty::Fn { .. })),
            CallTarget::Computed { .. } | CallTarget::Method { .. } => true,
        }
    }
}

fn rewrite(functions: &mut Vec<IrFunction>, vars: &mut VarTable, reach: &Reach) {
    let mut made = Vec::new();
    for f in functions.iter_mut() {
        let on = reach.inside.contains(f.name.as_str());
        let mut v = Checks { vars, reach, on, operand: false, tail: true, owner: f.name, made: &mut made };
        match &mut f.body.kind {
            IrExprKind::Block { stmts, .. } if is_metered_region(f.name.as_str()) => v.region_body(stmts),
            _ => v.visit_expr_mut(&mut f.body),
        }
    }
    while !made.is_empty() {
        let mut more = Vec::new();
        for f in made.iter_mut() {
            Checks { vars, reach, on: true, operand: false, tail: true, owner: f.name, made: &mut more }.visit_expr_mut(&mut f.body);
        }
        functions.append(&mut made);
        made = more;
    }
}

pub(crate) struct Checks<'a> {
    pub(crate) vars: &'a mut VarTable,
    pub(crate) reach: &'a Reach,
    pub(crate) on: bool,
    pub(crate) owner: Sym,
    pub(crate) made: &'a mut Vec<IrFunction>,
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

    pub(crate) fn held(&mut self, e: &mut IrExpr) -> IrStmt {
        let value = std::mem::take(e);
        let (ty, span) = (value.ty.clone(), value.span);
        let var = self.vars.alloc(sym("__cut_tmp"), ty.clone(), Mutability::Let, span);
        *e = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None };
        IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span }
    }

    fn then_check(&mut self, e: &mut IrExpr) {
        if e.ty == Ty::Never {
            return;
        }
        let span = e.span;
        let first = if e.ty == Ty::Unit {
            let done = IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None };
            IrStmt { kind: IrStmtKind::Expr { expr: std::mem::replace(e, done) }, span }
        } else {
            self.held(e)
        };
        let check = self.check(CUT_CHECK, span);
        *e = block(vec![first, check], std::mem::take(e));
    }

    fn within_the_deadline(&mut self, e: &mut IrExpr, (before, after): (&str, &str)) {
        let span = e.span;
        let mut stmts = self.waits_among_arguments(e);
        stmts.push(self.check(before, span));
        if e.ty == Ty::Never {
            *e = block(stmts, std::mem::take(e));
            return;
        }
        let first = if e.ty == Ty::Unit {
            let done = IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None };
            IrStmt { kind: IrStmtKind::Expr { expr: std::mem::replace(e, done) }, span }
        } else {
            self.held(e)
        };
        stmts.push(first);
        stmts.push(self.check(after, span));
        *e = block(stmts, std::mem::take(e));
    }

    fn waits_among_arguments(&mut self, e: &mut IrExpr) -> Vec<IrStmt> {
        let IrExprKind::Call { args, .. } = &mut e.kind else { return Vec::new() };
        let last = args.iter().rposition(leaves_this_frame).map_or(0, |at| at + 1);
        args[..last].iter_mut()
            .filter(|a| !matches!(a.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitInt { .. } | IrExprKind::Lambda { .. }))
            .map(|a| self.held(a))
            .collect()
    }

    pub(crate) fn check(&mut self, prim: &str, span: Option<almide_ir::Span>) -> IrStmt {
        let kind = IrExprKind::RuntimeCall { symbol: sym(prim), args: Vec::new() };
        self.held(&mut IrExpr { kind, ty: Ty::Int, span, def_id: None })
    }

    fn lambda(&mut self, e: &mut IrExpr) {
        let IrExprKind::Lambda { body, .. } = &mut e.kind else { return };
        let outer = std::mem::replace(&mut self.on, true);
        self.under(body, false, false);
        self.on = outer;
    }
}

impl Checks<'_> {
    fn block_parts(&mut self, stmts: &mut [IrStmt], value: Option<&mut IrExpr>) {
        let tail = std::mem::replace(&mut self.tail, false);
        stmts.iter_mut().for_each(|s| self.visit_stmt_mut(s));
        self.tail = tail;
        if let Some(value) = value {
            self.visit_expr_mut(value);
        }
    }

    fn match_parts(&mut self, subject: &mut IrExpr, arms: &mut [IrMatchArm]) {
        self.under(subject, true, false);
        for arm in arms {
            if let Some(guard) = &mut arm.guard {
                self.under(guard, true, false);
            }
            self.visit_expr_mut(&mut arm.body);
        }
    }

    fn operands(&mut self, e: &mut IrExpr) {
        let operand = self.operand || !matches!(e.kind, IrExprKind::While { .. } | IrExprKind::ForIn { .. });
        let outer = (std::mem::replace(&mut self.operand, operand), std::mem::replace(&mut self.tail, false));
        walk_expr_mut(self, e);
        (self.operand, self.tail) = outer;
    }

    fn hold_left(&mut self, e: &mut IrExpr) {
        let IrExprKind::BinOp { op, left, right } = &mut e.kind else { return };
        let built = bindable_ty(&left.ty) && !matches!(left.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. });
        if built && !matches!(op, BinOp::And | BinOp::Or) && leaves_this_frame(right) {
            let first = self.held(left);
            *e = block(vec![first], std::mem::take(e));
        }
    }

    fn leaves_unread(&self, e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Call { target, args, .. } => !self.tail && self.reach.may_be_cut(target, args),
            IrExprKind::While { .. } | IrExprKind::ForIn { .. } | IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => self.operand,
            _ => false,
        }
    }
}

impl IrMutVisitor for Checks<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Lambda { .. } => self.lambda(e),
            IrExprKind::Block { stmts, expr } => self.block_parts(stmts, expr.as_deref_mut()),
            IrExprKind::If { cond, then, else_ } => {
                self.under(cond, self.operand, false);
                self.visit_expr_mut(then);
                self.visit_expr_mut(else_);
            }
            IrExprKind::Match { subject, arms } => self.match_parts(subject, arms),
            _ => {
                self.inlined_callbacks(e);
                self.operands(e);
                if !self.on {
                    return;
                }
                if let Some(checks) = checks_around(e) {
                    self.within_the_deadline(e, checks);
                } else {
                    let checked = self.leaves_unread(e);
                    self.hold_left(e);
                    if checked {
                        self.then_check(e);
                    }
                }
            }
        }
    }
}
