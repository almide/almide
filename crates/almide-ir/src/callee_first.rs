use crate::visit::{walk_expr, IrVisitor};
use crate::visit_mut::{walk_expr_mut, IrMutVisitor};
use crate::{CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};

fn names_a_value(callee: &IrExpr) -> bool {
    match &callee.kind {
        IrExprKind::Var { .. } | IrExprKind::FnRef { .. } | IrExprKind::Lambda { .. } | IrExprKind::ClosureCreate { .. } => true,
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => names_a_value(object),
        _ => false,
    }
}

fn holds_steps(arg: &IrExpr) -> bool {
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                _ if self.0 => {}
                IrExprKind::Lambda { .. } => {}
                IrExprKind::Unwrap { .. }
                | IrExprKind::Try { .. }
                | IrExprKind::UnwrapOr { .. }
                | IrExprKind::Block { .. }
                | IrExprKind::If { .. }
                | IrExprKind::Match { .. } => self.0 = true,
                _ => walk_expr(self, e),
            }
        }
    }
    let mut scan = Scan(false);
    scan.visit_expr(arg);
    scan.0
}

struct Binder<'a> {
    vars: &'a mut VarTable,
    bound: usize,
}

impl IrMutVisitor for Binder<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } = &mut e.kind else { return };
        if names_a_value(callee) || !args.iter().any(holds_steps) {
            return;
        }
        let (ty, span) = (callee.ty.clone(), callee.span);
        let var = self.vars.alloc(almide_base::intern::sym("__callee"), ty.clone(), Mutability::Let, span);
        let read = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None };
        let value = std::mem::replace(&mut **callee, read);
        let bind = IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span };
        let (ty, span) = (e.ty.clone(), e.span);
        let call = std::mem::take(e);
        *e = IrExpr { kind: IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(call)) }, ty, span, def_id: None };
        self.bound += 1;
    }
}

pub fn bind_computed_callees(program: &mut IrProgram) -> usize {
    let IrProgram { functions, modules, top_lets, var_table, .. } = program;
    let mut binder = Binder { vars: var_table, bound: 0 };
    for f in functions.iter_mut() {
        binder.visit_expr_mut(&mut f.body);
    }
    for t in top_lets.iter_mut() {
        binder.visit_expr_mut(&mut t.value);
    }
    let mut bound = binder.bound;
    for m in modules.iter_mut() {
        let mut binder = Binder { vars: &mut m.var_table, bound: 0 };
        for f in m.functions.iter_mut() {
            binder.visit_expr_mut(&mut f.body);
        }
        for t in m.top_lets.iter_mut() {
            binder.visit_expr_mut(&mut t.value);
        }
        bound += binder.bound;
    }
    bound
}
