use crate::visit::IrVisitor;
use crate::visit_mut::{walk_expr_mut, IrMutVisitor};
use crate::*;
use almide_lang::types::Ty;
use std::collections::HashSet;

fn never_errs(body: &IrExpr, quiet: &dyn Fn(&str) -> bool) -> bool {
    struct Raises<'q>(bool, &'q dyn Fn(&str) -> bool);
    impl IrVisitor for Raises<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::ResultErr { .. } => self.0 = true,
                IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => {
                    let quiet_call = match &expr.kind {
                        IrExprKind::Call { target, .. } => {
                            crate::mut_param::call_spelling(target).is_some_and(|n| (self.1)(&n))
                        }
                        _ => false,
                    };
                    if !quiet_call {
                        self.0 = true;
                    }
                }
                _ => {}
            }
            if !self.0 {
                crate::visit::walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Guard { else_, .. } = &s.kind
                && passes_carrier_through(else_, self.1)
            {
                self.0 = true;
            }
            if !self.0 {
                crate::visit::walk_stmt(self, s);
            }
        }
    }
    let mut r = Raises(false, quiet);
    r.visit_expr(body);
    !r.0 && !passes_carrier_through(body, quiet)
}

fn passes_carrier_through(e: &IrExpr, quiet: &dyn Fn(&str) -> bool) -> bool {
    match &e.kind {
        IrExprKind::Block { expr: Some(t), .. } => passes_carrier_through(t, quiet),
        IrExprKind::If { then, else_, .. } => {
            passes_carrier_through(then, quiet) || passes_carrier_through(else_, quiet)
        }
        IrExprKind::Match { arms, .. } => arms.iter().any(|a| passes_carrier_through(&a.body, quiet)),
        IrExprKind::ResultOk { .. } => false,
        IrExprKind::Call { target, .. }
            if crate::mut_param::call_spelling(target).is_some_and(|n| quiet(&n)) =>
        {
            false
        }
        _ => e.ty.is_result(),
    }
}

pub(crate) fn fn_spellings(module: Option<&str>, fname: &str) -> Vec<String> {
    match module {
        None => vec![crate::mut_param::scope_key("", fname)],
        Some(mname) => vec![
            format!("almide_rt_{}_{}", almide_base::names::module_ident(mname), fname.replace('.', "_")),
            format!("{mname}.{fname}"),
            fname.to_string(),
            crate::mut_param::scope_key(mname, fname),
        ],
    }
}

pub(crate) fn never_err_effect_fn_keys_among(
    program: &IrProgram,
    admit: &dyn Fn(&IrFunction) -> bool,
) -> HashSet<String> {
    let mut cands: Vec<(Option<&str>, &IrFunction)> = Vec::new();
    cands.extend(program.functions.iter().filter(|f| f.is_effect && admit(f)).map(|f| (None, f)));
    for m in &program.modules {
        cands.extend(
            m.functions.iter().filter(|f| f.is_effect && admit(f)).map(|f| (Some(m.name.as_str()), f)),
        );
    }
    let mut spelled: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for f in program.functions.iter().chain(program.modules.iter().flat_map(|m| m.functions.iter())) {
        *spelled.entry(f.name.as_str()).or_insert(0) += 1;
    }
    let spellings = |m: Option<&str>, f: &IrFunction| {
        let mut ks = fn_spellings(m, f.name.as_str());
        if m.is_some() && !(f.name.as_str().contains('.') && spelled.get(f.name.as_str()) == Some(&1)) {
            ks.retain(|k| k != f.name.as_str());
        }
        ks
    };
    loop {
        let keys: HashSet<String> = cands.iter().flat_map(|(m, f)| spellings(*m, f)).collect();
        let before = cands.len();
        cands.retain(|(m, f)| {
            let scope = m.unwrap_or("");
            let quiet = |n: &str| keys.contains(n) || keys.contains(&crate::mut_param::scope_key(scope, n));
            never_errs(&f.body, &quiet)
        });
        if cands.len() == before {
            return keys;
        }
    }
}

pub(crate) fn settle(program: &mut IrProgram, keys: &HashSet<String>) {
    if keys.is_empty() {
        return;
    }
    let mut s = Settler { keys, scope: String::new() };
    for f in program.functions.iter_mut() {
        s.visit_expr_mut(&mut f.body);
    }
    for tl in &mut program.top_lets {
        s.visit_expr_mut(&mut tl.value);
    }
    for m in &mut program.modules {
        s.scope = m.name.to_string();
        for f in m.functions.iter_mut() {
            s.visit_expr_mut(&mut f.body);
        }
        for tl in &mut m.top_lets {
            s.visit_expr_mut(&mut tl.value);
        }
    }
}

struct Settler<'a> {
    keys: &'a HashSet<String>,
    scope: String,
}

impl Settler<'_> {
    fn names_never_err_callee(&self, value: &IrExpr) -> bool {
        let IrExprKind::Call { target, .. } = &value.kind else { return false };
        let Some(name) = crate::mut_param::call_spelling(target) else { return false };
        self.keys.contains(&name) || self.keys.contains(&crate::mut_param::scope_key(&self.scope, &name))
    }
}

impl IrMutVisitor for Settler<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        let IrExprKind::Block { stmts, expr: Some(tail) } = &mut expr.kind else { return };
        let value = match stmts.first_mut().map(|s| &mut s.kind) {
            Some(IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. }) => value,
            _ => return,
        };
        if !self.names_never_err_callee(value) {
            return;
        }
        let span = value.span;
        let call = std::mem::replace(value, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None });
        let bound_ty = call.ty.clone();
        *value = IrExpr { kind: IrExprKind::Unwrap { expr: Box::new(call) }, ty: bound_ty, span, def_id: None };
        let payload = std::mem::replace(
            tail.as_mut(),
            IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
        );
        let carrier = Ty::result(payload.ty.clone(), Ty::String);
        **tail = IrExpr { kind: IrExprKind::ResultOk { expr: Box::new(payload) }, ty: carrier.clone(), span, def_id: None };
        expr.ty = carrier;
    }
}

