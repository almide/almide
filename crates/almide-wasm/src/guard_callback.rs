use almide_base::intern::sym;
use almide_ir::meter_plan::INLINED_CALLBACK_MODULES as HOF_MODULES;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_types::types::Ty;

pub(crate) fn keep_guards_in_their_lambda(ir: &IrProgram) -> Option<IrProgram> {
    let mut out = ir.clone();
    let mut changed = false;
    {
        let mut v = Callbacks { vars: &mut out.var_table, changed: &mut changed, in_test: false };
        out.functions.iter_mut().for_each(|f| v.visit_function(f));
        out.top_lets.iter_mut().for_each(|tl| v.visit_expr_mut(&mut tl.value));
    }
    for m in out.modules.iter_mut() {
        let mut v = Callbacks { vars: &mut m.var_table, changed: &mut changed, in_test: false };
        m.functions.iter_mut().for_each(|f| v.visit_function(f));
        m.top_lets.iter_mut().for_each(|tl| v.visit_expr_mut(&mut tl.value));
    }
    changed.then_some(out)
}

struct Callbacks<'a> {
    vars: &'a mut VarTable,
    changed: &'a mut bool,
    in_test: bool,
}

impl Callbacks<'_> {
    fn visit_function(&mut self, f: &mut almide_ir::IrFunction) {
        self.in_test = f.is_test;
        self.visit_expr_mut(&mut f.body);
        self.in_test = false;
    }
}

impl IrMutVisitor for Callbacks<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &mut e.kind else { return };
        if !HOF_MODULES.contains(&module.as_str()) || takes_a_closure(module.as_str(), func.as_str()) {
            return;
        }
        let keeps_errors = !self.in_test && !calls_its_callback_itself(module.as_str(), func.as_str());
        let mut binds = Vec::new();
        for a in args.iter_mut() {
            let IrExprKind::Lambda { body, .. } = &mut a.kind else { continue };
            let propagates = keeps_errors && body.ty.is_result() && propagates_itself(body);
            if !leaves_lambda(body) && !propagates {
                continue;
            }
            *self.changed = true;
            guards_to_ifs(body);
            if propagates || leaves_lambda(body) {
                let (ty, span) = (a.ty.clone(), a.span);
                let var = self.vars.alloc(sym("__guard_cb"), ty.clone(), Mutability::Let, span);
                let value = std::mem::take(a);
                *a = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None };
                binds.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span });
            }
        }
        if !binds.is_empty() {
            let call = std::mem::take(e);
            *e = IrExpr { ty: call.ty.clone(), span: call.span, def_id: None, kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(call)) } };
        }
    }
}

fn takes_a_closure(module: &str, func: &str) -> bool {
    module != "fs" && almide_ir::mono_base_or_self(func).starts_with("__fallible_")
}

fn calls_its_callback_itself(module: &str, func: &str) -> bool {
    matches!(module, "fs" | "fan" | "matrix") || (module == "list" && almide_ir::mono_base_or_self(func) == "map")
}

fn propagates_itself(body: &IrExpr) -> bool {
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            match e.kind {
                IrExprKind::Lambda { .. } => {}
                IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => self.0 = true,
                _ if !self.0 => walk_expr(self, e),
                _ => {}
            }
        }
    }
    let mut s = Scan(false);
    s.visit_expr(body);
    s.0
}

fn ends_in_loop_ctl(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Break | IrExprKind::Continue => true,
        IrExprKind::Block { expr: Some(tail), .. } => ends_in_loop_ctl(tail),
        IrExprKind::Block { stmts, expr: None } => {
            matches!(stmts.last().map(|s| &s.kind), Some(IrStmtKind::Expr { expr }) if ends_in_loop_ctl(expr))
        }
        _ => false,
    }
}

fn leaves_lambda(body: &IrExpr) -> bool {
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if !self.0 && !matches!(e.kind, IrExprKind::Lambda { .. }) {
                walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if matches!(&s.kind, IrStmtKind::Guard { else_, .. } if !ends_in_loop_ctl(else_)) {
                self.0 = true;
            }
            if !self.0 {
                walk_stmt(self, s);
            }
        }
    }
    let mut s = Scan(false);
    s.visit_expr(body);
    s.0
}

fn guards_to_ifs(e: &mut IrExpr) {
    let (ty, span) = (e.ty.clone(), e.span);
    match &mut e.kind {
        IrExprKind::Block { stmts, expr } => {
            let plain = |else_: &IrExpr| (else_.ty == ty || else_.ty == Ty::Never) && !crate::fs_meta::expr_propagates(else_);
            let at = stmts.iter().position(|s| matches!(&s.kind, IrStmtKind::Guard { else_, .. } if plain(else_) && !ends_in_loop_ctl(else_)));
            if let Some(i) = at {
                let rest = stmts.split_off(i + 1);
                let Some(IrStmt { kind: IrStmtKind::Guard { cond, else_ }, .. }) = stmts.pop() else { unreachable!() };
                let mk = |kind| IrExpr { kind, ty: ty.clone(), span, def_id: None };
                let then = mk(IrExprKind::Block { stmts: rest, expr: expr.take() });
                *expr = Some(Box::new(mk(IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) })));
            }
            if let Some(tail) = expr {
                guards_to_ifs(tail);
            }
        }
        IrExprKind::If { then, else_, .. } => {
            guards_to_ifs(then);
            guards_to_ifs(else_);
        }
        IrExprKind::Match { arms, .. } => arms.iter_mut().for_each(|a| guards_to_ifs(&mut a.body)),
        _ => {}
    }
}
