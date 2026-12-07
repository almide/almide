use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use almide_base::intern::{sym, Sym};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrStmt, IrStmtKind, IrTopLet, Mutability, Span, VarTable};
use almide_lang::types::Ty;

#[derive(Debug, Clone)]
pub struct CallGuard {
    pub kind: usize,
    pub shown: String,
    pub at: Option<usize>,
    pub also: Option<usize>,
    pub twin: Option<Sym>,
    pub judge: (Sym, Sym),
    pub carry: Option<(Sym, Sym)>,
    pub literal_is_final: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PlaceGuards {
    pub stamp: String,
    pub calls: HashMap<(Sym, Sym), Vec<CallGuard>>,
    pub root: Vec<Option<String>>,
    pub packages: HashMap<Sym, Vec<Option<String>>>,
}

static INSTALLED: RwLock<Option<Arc<PlaceGuards>>> = RwLock::new(None);
static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn install(guards: Option<PlaceGuards>) {
    *INSTALLED.write().unwrap_or_else(|p| p.into_inner()) = guards.map(Arc::new);
    ERRORS.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

pub fn installed_stamp() -> Option<String> {
    INSTALLED.read().unwrap_or_else(|p| p.into_inner()).as_ref().map(|g| g.stamp.clone())
}

pub fn fingerprint() -> String {
    let Some(guards) = INSTALLED.read().unwrap_or_else(|p| p.into_inner()).clone() else { return String::new() };
    let shown = |grants: &[Option<String>]| grants.iter().map(|g| g.as_deref().unwrap_or("\u{1d}")).collect::<Vec<_>>().join("\u{1c}");
    let mut packages: Vec<String> = guards.packages.iter().map(|(key, grants)| format!("{key}\u{1c}{}", shown(grants))).collect();
    packages.sort();
    format!("{}\n{}\n{}", guards.stamp, shown(&guards.root), packages.join("\n"))
}

pub fn inserted_fns(module: &str) -> Vec<String> {
    let Some(guards) = INSTALLED.read().unwrap_or_else(|p| p.into_inner()).clone() else { return Vec::new() };
    let needed = |kind: usize| {
        let held = |grants: &Vec<Option<String>>| grants.get(kind).is_some_and(|g| g.is_some());
        held(&guards.root) || guards.packages.values().any(held)
    };
    let mut out = std::collections::BTreeSet::new();
    for ((declared, _), found) in &guards.calls {
        for guard in found.iter().filter(|g| needed(g.kind)) {
            match guard.twin {
                Some(twin) if declared.as_str() == module => out.insert(twin.to_string()),
                None if guard.judge.0.as_str() == module => out.insert(guard.judge.1.to_string()),
                _ => false,
            };
            if let Some((carrier, func)) = guard.carry.filter(|_| guard.twin.is_none()) {
                if carrier.as_str() == module {
                    out.insert(func.to_string());
                }
            }
        }
    }
    out.into_iter().collect()
}

pub fn take_errors() -> Vec<String> {
    let mut errors = std::mem::take(&mut *ERRORS.lock().unwrap_or_else(|p| p.into_inner()));
    errors.sort();
    errors.dedup();
    errors
}

fn expr(kind: IrExprKind, ty: Ty, span: Option<Span>) -> IrExpr {
    IrExpr { kind, ty, span, def_id: None }
}

fn text(value: &str, span: Option<Span>) -> IrExpr {
    expr(IrExprKind::LitStr { value: value.to_string() }, Ty::String, span)
}

fn refusal_value(ty: &Ty, message: IrExpr, span: Option<Span>) -> Option<IrExpr> {
    match ty {
        Ty::Bool => Some(expr(IrExprKind::LitBool { value: false }, Ty::Bool, span)),
        _ if ty.is_option() => Some(expr(IrExprKind::OptionNone, ty.clone(), span)),
        Ty::Applied(_, args) if ty.is_result() && args.get(1) == Some(&Ty::String) => {
            Some(expr(IrExprKind::ResultErr { expr: Box::new(message) }, ty.clone(), span))
        }
        _ => None,
    }
}

struct Guard<'a> {
    vars: &'a mut VarTable,
    guards: &'a PlaceGuards,
    grants: &'a [Option<String>],
    errors: Vec<String>,
}

impl<'a> Guard<'a> {
    fn grant(&self, kind: usize) -> Option<&'a str> {
        self.grants.get(kind).and_then(|g| g.as_deref())
    }

    fn twin(&mut self, e: &mut IrExpr, twin: Sym, grant: &str) {
        let span = e.span;
        let IrExprKind::Call { target: CallTarget::Module { func, .. }, args, .. } = &mut e.kind else { return };
        *func = twin;
        args.insert(0, text(grant, span));
    }

    fn wrap(&mut self, e: &mut IrExpr, guard: &CallGuard, at: usize, grant: &str, callee: &str) {
        let (span, ty) = (e.span, e.ty.clone());
        let IrExprKind::Call { args, .. } = &mut e.kind else { return };
        let Some(place) = args.get(at) else { return };
        if guard.literal_is_final && matches!(place.kind, IrExprKind::LitStr { .. }) {
            return;
        }
        let message = self.vars.alloc_fresh("__place_message", Ty::String, Mutability::Let, span);
        let read = |id, ty: &Ty| expr(IrExprKind::Var { id }, ty.clone(), span);
        let Some(refused) = refusal_value(&ty, read(message, &Ty::String), span) else {
            self.errors.push(format!(
                "{callee}: a call that returns no Result, Option or Bool cannot report a refusal, so [permissions] {} cannot bound it here",
                guard.shown
            ));
            return;
        };
        let mut stmts: Vec<IrStmt> = Vec::new();
        let last = guard.also.map_or(at, |also| also.max(at));
        for arg in args.iter_mut().take(last + 1) {
            if matches!(arg.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. }) {
                continue;
            }
            let arg_ty = arg.ty.clone();
            let id = self.vars.alloc_fresh("__place_arg", arg_ty.clone(), Mutability::Let, span);
            let value = std::mem::replace(arg, read(id, &arg_ty));
            stmts.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty: arg_ty.clone(), value }, span: None });
        }
        let Some(place) = args.get(at).cloned() else { return };
        let also = guard.also.and_then(|also| args.get(also).cloned());
        if let Some((module, func)) = guard.carry {
            args[at] = expr(
                IrExprKind::Call {
                    target: CallTarget::Module { module, func, def_id: None },
                    args: vec![text(grant, span), place.clone()],
                    type_args: vec![],
                },
                Ty::String,
                span,
            );
        }
        let judged = expr(
            IrExprKind::Call {
                target: CallTarget::Module { module: guard.judge.0, func: guard.judge.1, def_id: None },
                args: [text(grant, span), text(callee, span), place].into_iter().chain(also).collect(),
                type_args: vec![],
            },
            Ty::String,
            span,
        );
        stmts.push(IrStmt { kind: IrStmtKind::Bind { var: message, mutability: Mutability::Let, ty: Ty::String, value: judged }, span: None });
        let admitted = expr(
            IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(read(message, &Ty::String)), right: Box::new(text("", span)) },
            Ty::Bool,
            span,
        );
        let call = std::mem::replace(e, expr(IrExprKind::Unit, Ty::Unit, span));
        let chosen = expr(IrExprKind::If { cond: Box::new(admitted), then: Box::new(call), else_: Box::new(refused) }, ty.clone(), span);
        *e = expr(IrExprKind::Block { stmts, expr: Some(Box::new(chosen)) }, ty, span);
    }

    fn call(&mut self, e: &mut IrExpr, module: Sym, func: Sym) {
        let guards = self.guards;
        let Some(found) = guards.calls.get(&(module, func)) else { return };
        let callee = format!("{module}.{func}");
        for guard in found {
            let Some(grant) = self.grant(guard.kind) else { continue };
            match (guard.twin, guard.at) {
                (Some(twin), _) => self.twin(e, twin, grant),
                (None, Some(at)) => self.wrap(e, guard, at, grant, &callee),
                (None, None) => self.errors.push(format!(
                    "{callee}: the place it reaches cannot be traced to an argument, so [permissions] {} cannot bound it",
                    guard.shown
                )),
            }
        }
    }

    fn value(&mut self, module: &str, func: &str) {
        let Some(found) = self.guards.calls.get(&(sym(module), sym(func))) else { return };
        for guard in found {
            if self.grant(guard.kind).is_some() {
                self.errors.push(format!(
                    "{module}.{func} passed as a value: [permissions] {} cannot bound a place it is handed later; write the call, as in `(x) => {module}.{func}(x)`",
                    guard.shown
                ));
            }
        }
    }
}

impl IrMutVisitor for Guard<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
                let (module, func) = (*module, *func);
                self.call(e, module, func);
            }
            IrExprKind::FnRef { name } => {
                if let Some((module, func)) = name.as_str().split_once('.') {
                    let (module, func) = (module.to_string(), func.to_string());
                    self.value(&module, &func);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn apply(functions: &mut [IrFunction], top_lets: &mut [IrTopLet], vars: &mut VarTable, package: Option<Sym>) {
    let Some(guards) = INSTALLED.read().unwrap_or_else(|p| p.into_inner()).clone() else { return };
    let grants: &[Option<String>] = match package {
        Some(key) => guards.packages.get(&key).map_or(&[][..], |g| g.as_slice()),
        None => guards.root.as_slice(),
    };
    if grants.iter().all(|g| g.is_none()) {
        return;
    }
    let mut guard = Guard { vars, guards: &guards, grants, errors: Vec::new() };
    for f in functions.iter_mut() {
        guard.visit_expr_mut(&mut f.body);
    }
    for t in top_lets.iter_mut() {
        guard.visit_expr_mut(&mut t.value);
    }
    let errors = guard.errors;
    if !errors.is_empty() {
        ERRORS.lock().unwrap_or_else(|p| p.into_inner()).extend(errors);
    }
}
