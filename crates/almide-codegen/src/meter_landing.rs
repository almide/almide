use almide_base::intern::{sym, Sym};
use almide_ir::runtime_use::{is_lifted_branch, is_metered_region};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::*;
use almide_lang::types::constructor::TypeConstructorId as C;
use almide_lang::types::Ty;
use std::collections::{HashMap, HashSet};

pub(crate) fn land_cuts(functions: &mut [IrFunction], vars: &mut VarTable) {
    let mut regions = HashSet::new();
    for f in functions.iter_mut().filter(|f| is_metered_region(f.name.as_str())) {
        if land(f) {
            regions.insert(f.name);
        }
    }
    if regions.is_empty() {
        return;
    }
    let (lifted, rest): (Vec<_>, Vec<_>) = functions.iter_mut().partition(|f| is_lifted_branch(f.name.as_str()));
    let lifted = lifted.into_iter().map(|f| (f.name, f)).collect();
    let mut readers = Readers { unopened_fns: regions, lifted, passed_unopened: HashMap::new(), held: HashSet::new(), vars };
    for f in rest {
        readers.visit_expr_mut(&mut f.body);
    }
}

fn land(f: &mut IrFunction) -> bool {
    let body = std::mem::take(&mut f.body);
    let span = body.span;
    let races = calls_runtime(&body, &almide_ir::runtime_use::race_prim("enter"));
    let timed = calls_runtime(&body, "almide_rt_prim_timeout_enter");
    let lands = if races { "__almd_race_region(".to_string() } else { format!("__almd_meter_region({timed}, ") };
    let mut args = vec![(sym("b"), body)];
    let is_result = matches!(f.ret_ty, Ty::Applied(C::Result, _));
    let template = if is_result {
        args.push((sym("z"), cut_err(&f.ret_ty)));
        format!("{lands}|| {{b}}).unwrap_or_else(|| {{z}})")
    } else {
        f.ret_ty = Ty::option(f.ret_ty.clone());
        format!("{lands}|| {{b}})")
    };
    f.body = inline(&template, args, f.ret_ty.clone(), span);
    !is_result
}

fn calls_runtime(body: &IrExpr, symbol: &str) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan<'a>(&'a str, bool);
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.1 |= matches!(&e.kind, IrExprKind::RuntimeCall { symbol, .. } if symbol.as_str() == self.0);
            walk_expr(self, e);
        }
    }
    let mut s = Scan(symbol, false);
    s.visit_expr(body);
    s.1
}

fn cut_err(ty: &Ty) -> IrExpr {
    let text = IrExpr { kind: IrExprKind::LitStr { value: String::new() }, ty: Ty::String, span: None, def_id: None };
    IrExpr { kind: IrExprKind::ResultErr { expr: Box::new(text) }, ty: ty.clone(), span: None, def_id: None }
}

fn inline(template: &str, args: Vec<(Sym, IrExpr)>, ty: Ty, span: Option<almide_base::Span>) -> IrExpr {
    IrExpr { kind: IrExprKind::InlineRust { template: template.to_string(), args }, ty, span, def_id: None }
}

struct Readers<'a> {
    unopened_fns: HashSet<Sym>,
    lifted: HashMap<Sym, &'a mut IrFunction>,
    passed_unopened: HashMap<Sym, Vec<usize>>,
    held: HashSet<VarId>,
    vars: &'a mut VarTable,
}

impl Readers<'_> {
    fn hold(&mut self, var: VarId, ty: &mut Ty) {
        self.held.insert(var);
        *ty = Ty::option(ty.clone());
        self.vars.entries[var.0 as usize].ty = ty.clone();
    }

    fn is_unopened(&mut self, e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                self.follow_into_lifted(*name, args);
                self.unopened_fns.contains(name)
            }
            IrExprKind::Var { id } => self.held.contains(id),
            IrExprKind::If { then, else_, .. } => self.is_unopened(then) && self.is_unopened(else_),
            _ => false,
        }
    }

    fn follow_into_lifted(&mut self, name: Sym, args: &[IrExpr]) {
        if !self.lifted.contains_key(&name) {
            return;
        }
        let unopened: Vec<usize> = (0..args.len()).filter(|i| self.is_unopened(&args[*i])).collect();
        if unopened.is_empty() {
            return;
        }
        let Some(f) = self.lifted.remove(&name) else { return };
        for i in &unopened {
            let p = &mut f.params[*i];
            self.hold(p.var, &mut p.ty);
        }
        self.passed_unopened.insert(name, unopened);
        if self.is_unopened(&f.body) {
            self.keep_unopened(&mut f.body);
            f.ret_ty = Ty::option(f.ret_ty.clone());
            self.unopened_fns.insert(name);
        } else {
            self.visit_expr_mut(&mut f.body);
        }
    }

    fn keep_unopened(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::If { cond, then, else_ } => {
                self.visit_expr_mut(cond);
                self.keep_unopened(then);
                self.keep_unopened(else_);
            }
            _ => self.walk(e),
        }
        e.ty = Ty::option(e.ty.clone());
    }

    fn walk(&mut self, e: &mut IrExpr) {
        let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &mut e.kind else {
            return walk_expr_mut(self, e);
        };
        let unopened = self.passed_unopened.get(name).cloned().unwrap_or_default();
        for (i, a) in args.iter_mut().enumerate() {
            match unopened.contains(&i) {
                true => self.keep_unopened(a),
                false => self.visit_expr_mut(a),
            }
        }
    }
}

impl IrMutVisitor for Readers<'_> {
    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        match &mut s.kind {
            IrStmtKind::Bind { var, ty, value, .. } if self.is_unopened(value) => {
                self.keep_unopened(value);
                self.hold(*var, ty);
            }
            _ => walk_stmt_mut(self, s),
        }
    }

    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if matches!(e.kind, IrExprKind::If { .. }) || !self.is_unopened(e) {
            return self.walk(e);
        }
        let (ty, span) = (e.ty.clone(), e.span);
        self.keep_unopened(e);
        *e = inline("{v}.expect(\"a cut region has no value\")", vec![(sym("v"), std::mem::take(e))], ty, span);
    }
}
