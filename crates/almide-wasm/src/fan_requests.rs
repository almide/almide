use almide_base::intern::sym;
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrMatchArm, IrPattern, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_types::types::Ty;
use std::cell::Cell;

const OVERLAP: &str = "__overlap_text";

thread_local! {
    static SERVED: Cell<bool> = const { Cell::new(false) };
}

#[must_use = "the guard restores the previous state when dropped"]
pub struct ServedGuard(bool);

impl ServedGuard {
    pub fn set() -> Self {
        Self(SERVED.with(|c| c.replace(true)))
    }
}

impl Drop for ServedGuard {
    fn drop(&mut self) {
        SERVED.with(|c| c.set(self.0));
    }
}

pub fn overlap(ir: &mut IrProgram) {
    if !SERVED.with(Cell::get) || almide_base::env::flag("ALMIDE_FAN_SEQUENTIAL") {
        return;
    }
    let mut v = Rewrite { vars: &mut ir.var_table };
    for f in ir.functions.iter_mut() {
        v.visit_expr_mut(&mut f.body);
    }
    for m in ir.modules.iter_mut() {
        let mut v = Rewrite { vars: &mut m.var_table };
        for f in m.functions.iter_mut() {
            v.visit_expr_mut(&mut f.body);
        }
    }
}

struct Rewrite<'a> {
    vars: &'a mut VarTable,
}

fn list(t: Ty) -> Ty {
    Ty::list(t)
}

fn answer_ty() -> Ty {
    Ty::result(Ty::String, Ty::String)
}

fn request_ty() -> Ty {
    Ty::Tuple(vec![Ty::String, Ty::String, Ty::String, headers_ty()].into())
}

fn headers_ty() -> Ty {
    list(Ty::Tuple(vec![Ty::String, Ty::String].into()))
}

fn text(value: &str) -> IrExpr {
    at(IrExprKind::LitStr { value: value.to_string() }, Ty::String, None)
}

fn at(kind: IrExprKind, ty: Ty, span: Option<almide_ir::Span>) -> IrExpr {
    IrExpr { kind, ty, span, def_id: None }
}

fn module_call(module: &str, func: &str, args: Vec<IrExpr>, ty: Ty, span: Option<almide_ir::Span>) -> IrExpr {
    let target = CallTarget::Module { module: sym(module), func: sym(func), def_id: None };
    at(IrExprKind::Call { target, args, type_args: Vec::new() }, ty, span)
}

fn is_module_call(e: &IrExpr, m: &str, f: &str) -> bool {
    matches!(&e.kind, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        if module.as_str() == m && func.as_str() == f)
}

fn settled(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. } => true,
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => settled(object),
        IrExprKind::StringInterp { parts } => parts.iter().all(|p| match p {
            almide_ir::IrStringPart::Lit { .. } => true,
            almide_ir::IrStringPart::Expr { expr } => matches!(expr.ty, Ty::String | Ty::Int | Ty::Bool) && settled(expr),
        }),
        IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, left, right } => settled(left) && settled(right),
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => elements.iter().all(settled),
        _ => false,
    }
}

fn request(e: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind else { return None };
    if module.as_str() != "http" || e.ty != answer_ty() || !args.iter().all(settled) {
        return None;
    }
    let no_headers = || at(IrExprKind::List { elements: Vec::new() }, headers_ty(), None);
    let parts = match (func.as_str(), args.as_slice()) {
        ("get", [url]) => vec![text("GET"), url.clone(), text(""), no_headers()],
        ("request", [method, url, body, headers]) => vec![method.clone(), url.clone(), body.clone(), headers.clone()],
        _ => return None,
    };
    Some(at(IrExprKind::Tuple { elements: parts }, request_ty(), e.span))
}

fn first_wait(e: &mut IrExpr) -> Option<&mut IrExpr> {
    if request(e).is_some() {
        return Some(e);
    }
    match &mut e.kind {
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } | IrExprKind::ToOption { expr }
        | IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } | IrExprKind::OptionSome { expr }
        | IrExprKind::UnwrapOr { expr, .. } | IrExprKind::Member { object: expr, .. }
        | IrExprKind::TupleIndex { object: expr, .. } | IrExprKind::Match { subject: expr, .. }
        | IrExprKind::If { cond: expr, .. } => first_wait(expr),
        IrExprKind::Block { stmts, expr } => match stmts.first_mut() {
            Some(IrStmt { kind: IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } | IrStmtKind::Expr { expr: value }, .. }) => first_wait(value),
            Some(_) => None,
            None => expr.as_deref_mut().and_then(first_wait),
        },
        IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } if args.is_empty() => match &mut callee.kind {
            IrExprKind::Lambda { params, body, .. } if params.is_empty() => first_wait(body),
            _ => None,
        },
        IrExprKind::Call { target: CallTarget::Module { .. } | CallTarget::Named { .. }, args, .. } => {
            let k = args.iter().position(|a| !settled(a))?;
            first_wait(&mut args[k])
        }
        _ => None,
    }
}

impl Rewrite<'_> {
    fn fresh(&mut self, name: &str, ty: &Ty) -> VarId {
        self.vars.alloc(sym(name), ty.clone(), Mutability::Let, None)
    }

    fn var(&self, id: VarId, ty: &Ty) -> IrExpr {
        at(IrExprKind::Var { id }, ty.clone(), None)
    }

    fn bind(&self, var: VarId, ty: &Ty, value: IrExpr) -> IrStmt {
        IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value }, span: None }
    }

    fn given(&mut self, answer: VarId, span: Option<almide_ir::Span>) -> IrExpr {
        let (body, message) = (self.fresh("__fan_body", &Ty::String), self.fresh("__fan_message", &Ty::String));
        let bound = |var: VarId| Box::new(IrPattern::Bind { var, ty: Ty::String });
        let arm = |pattern, kind| IrMatchArm { pattern, guard: None, body: at(kind, answer_ty(), span) };
        let arms = vec![
            arm(IrPattern::Ok { inner: bound(body) }, IrExprKind::ResultOk { expr: Box::new(self.var(body, &Ty::String)) }),
            arm(IrPattern::Err { inner: bound(message) }, IrExprKind::ResultErr { expr: Box::new(self.var(message, &Ty::String)) }),
        ];
        at(IrExprKind::Match { subject: Box::new(self.var(answer, &answer_ty())), arms }, answer_ty(), span)
    }

    fn answers(&self, asks: IrExpr, span: Option<almide_ir::Span>) -> IrExpr {
        let ty = list(answer_ty());
        let call = module_call("http", OVERLAP, vec![asks], Ty::result(ty.clone(), Ty::String), span);
        let none = at(IrExprKind::List { elements: Vec::new() }, ty.clone(), span);
        at(IrExprKind::UnwrapOr { expr: Box::new(call), fallback: Box::new(none) }, ty, span)
    }

    fn take_wait(&mut self, body: &mut IrExpr, answer: VarId) -> Option<IrExpr> {
        let wait = first_wait(body)?;
        let asked = request(wait)?;
        *wait = self.given(answer, wait.span);
        Some(asked)
    }

    fn mapper(&mut self, call: &mut IrExpr) -> Option<Vec<IrStmt>> {
        let span = call.span;
        let IrExprKind::Call { args, .. } = &mut call.kind else { return None };
        let [xs, cb] = args.as_mut_slice() else { return None };
        let xs_ty = xs.ty.clone();
        let IrExprKind::Lambda { params, body, .. } = &mut cb.kind else { return None };
        let [(x, x_ty)] = params.as_slice() else { return None };
        let (x, x_ty) = (*x, x_ty.clone());
        let answer = self.fresh("__fan_answer", &answer_ty());
        let asked = self.take_wait(body, answer)?;

        let ask_x = self.fresh("__fan_x", &x_ty);
        let mut ask = asked;
        rename(&mut ask, x, ask_x);
        let ask_ty = Ty::Fn { params: vec![x_ty.clone()], ret: Box::new(request_ty()), is_effect: false };
        let ask = at(IrExprKind::Lambda { params: vec![(ask_x, x_ty.clone())], body: Box::new(ask), lambda_id: None }, ask_ty, span);

        let held = self.fresh("__fan_xs", &xs_ty);
        let answers = self.fresh("__fan_answers", &list(answer_ty()));
        let items = std::mem::take(xs);
        let asks = module_call("list", "map", vec![self.var(held, &xs_ty), ask], list(request_ty()), span);
        let stmts = vec![
            self.bind(held, &xs_ty, items),
            self.bind(answers, &list(answer_ty()), self.answers(asks, span)),
        ];

        let pair_ty = Ty::Tuple(vec![x_ty.clone(), answer_ty()].into());
        let pair = self.fresh("__fan_pair", &pair_ty);
        let split = IrStmt {
            kind: IrStmtKind::BindDestructure {
                pattern: IrPattern::Tuple { elements: vec![
                    IrPattern::Bind { var: x, ty: x_ty.clone() },
                    IrPattern::Bind { var: answer, ty: answer_ty() },
                ] },
                value: self.var(pair, &pair_ty),
            },
            span,
        };
        let rest = std::mem::take(&mut **body);
        let ret = rest.ty.clone();
        **body = at(IrExprKind::Block { stmts: vec![split], expr: Some(Box::new(rest)) }, ret.clone(), span);
        *params = vec![(pair, pair_ty.clone())];
        if let Ty::Fn { params, .. } = &mut cb.ty {
            *params = vec![pair_ty.clone()];
        }
        *xs = module_call("list", "zip", vec![self.var(held, &xs_ty), self.var(answers, &list(answer_ty()))], list(pair_ty), span);
        Some(stmts)
    }

    fn arms(&mut self, arms: &mut [IrExpr]) -> Option<Vec<IrStmt>> {
        if arms.iter_mut().filter_map(first_wait).count() < 2 {
            return None;
        }
        let answers = self.fresh("__fan_answers", &list(answer_ty()));
        let mut asked = Vec::new();
        let mut taken = Vec::new();
        for arm in arms.iter_mut() {
            let answer = self.fresh("__fan_answer", &answer_ty());
            let Some(ask) = self.take_wait(arm, answer) else { continue };
            let index = at(IrExprKind::LitInt { value: asked.len() as i64 }, Ty::Int, None);
            let read = IrExprKind::IndexAccess { object: Box::new(self.var(answers, &list(answer_ty()))), index: Box::new(index) };
            taken.push(self.bind(answer, &answer_ty(), at(read, answer_ty(), None)));
            asked.push(ask);
        }
        let asks = at(IrExprKind::List { elements: asked }, list(request_ty()), None);
        let mut stmts = vec![self.bind(answers, &list(answer_ty()), self.answers(asks, None))];
        stmts.extend(taken);
        Some(stmts)
    }
}

fn rename(e: &mut IrExpr, from: VarId, to: VarId) {
    struct Rename(VarId, VarId);
    impl IrMutVisitor for Rename {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            if let IrExprKind::Var { id } = &mut e.kind && *id == self.0 {
                *id = self.1;
            }
            walk_expr_mut(self, e);
        }
    }
    Rename(from, to).visit_expr_mut(e);
}

impl IrMutVisitor for Rewrite<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let stmts = if is_module_call(e, "fan", "map") {
            self.mapper(e)
        } else {
            let IrExprKind::Fan { exprs } = &mut e.kind else { return };
            match exprs.as_mut_slice() {
                [one] if is_module_call(one, "list", "map") => self.mapper(one),
                [IrExpr { kind: IrExprKind::Tuple { elements }, .. }] => self.arms(elements),
                arms => self.arms(arms),
            }
        };
        let Some(stmts) = stmts else { return };
        let (ty, span) = (e.ty.clone(), e.span);
        let fan = std::mem::take(e);
        *e = at(IrExprKind::Block { stmts, expr: Some(Box::new(fan)) }, ty, span);
    }
}

