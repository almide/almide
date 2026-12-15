use almide_base::intern::sym;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_types::types::Ty;

use almide_ir::meter_plan::INLINED_CALLBACK_MODULES as HOF_MODULES;

pub(crate) fn eta_expand_callbacks(ir: &IrProgram) -> Option<IrProgram> {
    let mut out = ir.clone();
    let mut changed = false;
    {
        let mut v = Eta { vars: &mut out.var_table, changed: &mut changed };
        for f in out.functions.iter_mut() {
            v.visit_expr_mut(&mut f.body);
        }
        for tl in out.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    for m in out.modules.iter_mut() {
        let mut v = Eta { vars: &mut m.var_table, changed: &mut changed };
        for f in m.functions.iter_mut() {
            v.visit_expr_mut(&mut f.body);
        }
        for tl in m.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    changed.then_some(out)
}

struct Eta<'a> {
    vars: &'a mut VarTable,
    changed: &'a mut bool,
}

impl Eta<'_> {
    fn expand(&mut self, v: IrExpr) -> IrExpr {
        let Ty::Fn { params, ret, .. } = v.ty.clone() else { return v };
        let span = v.span;
        let ps: Vec<_> = params
            .iter()
            .enumerate()
            .map(|(i, pt)| {
                let id = self.vars.alloc(sym(&format!("__eta_cb{i}")), pt.clone(), Mutability::Let, span);
                (id, pt.clone())
            })
            .collect();
        let args = ps
            .iter()
            .map(|(id, pt)| IrExpr { kind: IrExprKind::Var { id: *id }, ty: pt.clone(), span, def_id: None })
            .collect();
        let lambda_ty = v.ty.clone();
        let target = match &v.kind {
            IrExprKind::FnRef { name } => CallTarget::Named { name: *name },
            _ => CallTarget::Computed { callee: Box::new(v) },
        };
        let body = IrExpr {
            kind: IrExprKind::Call { target, args, type_args: vec![] },
            ty: *ret,
            span,
            def_id: None,
        };
        IrExpr { kind: IrExprKind::Lambda { params: ps, body: Box::new(body), lambda_id: None }, ty: lambda_ty, span, def_id: None }
    }
}

impl IrMutVisitor for Eta<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &mut e.kind else {
            return;
        };
        if !HOF_MODULES.contains(&module.as_str()) {
            return;
        }
        let declared = almide_types::callback_params::callback_params(
            module.as_str(),
            almide_ir::mono_base_or_self(func.as_str()),
        )
        .filter(|ps| ps.len() == args.len());
        let callback_at = |k: usize, a: &IrExpr| {
            declared.as_ref().is_none_or(|ps| ps[k]) && matches!(a.ty, Ty::Fn { is_effect: false, .. })
        };
        let computed = |a: &IrExpr| {
            !matches!(
                a.kind,
                IrExprKind::Var { .. } | IrExprKind::FnRef { .. } | IrExprKind::Lambda { .. } | IrExprKind::ClosureCreate { .. }
            )
        };
        let last_computed = args.iter().enumerate().rposition(|(k, a)| callback_at(k, a) && computed(a));
        let mut binds = Vec::new();
        if let Some(last) = last_computed {
            for a in args.iter_mut().take(last + 1) {
                if matches!(a.kind, IrExprKind::Var { .. } | IrExprKind::FnRef { .. } | IrExprKind::Lambda { .. })
                    || is_literal(a)
                {
                    continue;
                }
                let (ty, span) = (a.ty.clone(), a.span);
                let id = self.vars.alloc(sym("__cb_tmp"), ty.clone(), Mutability::Let, span);
                let value = std::mem::replace(a, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
                binds.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
            }
        }
        for (k, a) in args.iter_mut().enumerate() {
            let value_shape = matches!(a.kind, IrExprKind::Var { .. } | IrExprKind::FnRef { .. });
            if value_shape && callback_at(k, a) {
                let v = std::mem::take(a);
                *a = self.expand(v);
                *self.changed = true;
            }
        }
        if !binds.is_empty() {
            let (ty, span) = (e.ty.clone(), e.span);
            let call = std::mem::take(e);
            *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(call)) }, ty, span, def_id: None };
        }
    }
}

fn is_literal(e: &IrExpr) -> bool {
    matches!(
        e.kind,
        IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::Unit
    )
}
