use std::collections::HashMap;
use std::sync::Arc;

use almide_base::intern::{sym, Sym};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, IrTopLet, Mutability, Span, VarTable};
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
    pub unjudged: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LegGuards {
    pub calls: HashMap<(Sym, Sym), Vec<CallGuard>>,
    pub root: Vec<Option<String>>,
    pub packages: HashMap<Sym, Vec<Option<String>>>,
}

impl LegGuards {
    pub fn holds(&self, kind: usize) -> bool {
        let held = |grants: &Vec<Option<String>>| grants.get(kind).is_some_and(|g| g.is_some());
        held(&self.root) || self.packages.values().any(held)
    }

    fn fingerprint(&self) -> String {
        let shown = |grants: &[Option<String>]| grants.iter().map(|g| g.as_deref().unwrap_or("\u{1d}")).collect::<Vec<_>>().join("\u{1c}");
        let mut packages: Vec<String> = self.packages.iter().map(|(key, grants)| format!("{key}\u{1c}{}", shown(grants))).collect();
        packages.sort();
        format!("{}\n{}", shown(&self.root), packages.join("\n"))
    }

    fn inserted_fns(&self, module: &str, out: &mut std::collections::BTreeSet<String>) {
        for ((declared, _), found) in &self.calls {
            for guard in found.iter().filter(|g| self.holds(g.kind)) {
                match guard.twin {
                    Some(twin) if declared.as_str() == module => out.insert(twin.to_string()),
                    None if guard.judge.0.as_str() == module => out.insert(guard.judge.1.to_string()),
                    _ => false,
                };
                if let Some((carrier, func)) = guard.carry.filter(|_| guard.twin.is_none())
                    && carrier.as_str() == module
                {
                    out.insert(func.to_string());
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PlaceGuards {
    pub stamp: String,
    pub native: LegGuards,
    pub wasm: LegGuards,
}

thread_local! {
    static INSTALLED: std::cell::RefCell<Option<Arc<PlaceGuards>>> = const { std::cell::RefCell::new(None) };
    static ERRORS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static WASM_LEG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct WasmLeg(bool);

pub fn wasm_leg() -> impl Sized {
    WasmLeg(WASM_LEG.with(|leg| leg.replace(true)))
}

impl Drop for WasmLeg {
    fn drop(&mut self) {
        WASM_LEG.with(|leg| leg.set(self.0));
    }
}

fn installed() -> Option<Arc<PlaceGuards>> {
    INSTALLED.with(|held| held.borrow().clone())
}

pub fn install(guards: Option<PlaceGuards>) {
    INSTALLED.with(|held| *held.borrow_mut() = guards.map(Arc::new));
    ERRORS.with(|errors| errors.borrow_mut().clear());
}

pub fn installed_stamp() -> Option<String> {
    installed().map(|g| g.stamp.clone())
}

pub fn wasm_leg_holds(kind: usize) -> bool {
    installed().is_some_and(|g| g.wasm.holds(kind))
}

pub fn fingerprint() -> String {
    let Some(guards) = installed() else { return String::new() };
    format!("{}\n{}\n\u{1b}\n{}", guards.stamp, guards.native.fingerprint(), guards.wasm.fingerprint())
}

pub(crate) fn inserted_fns(module: &str) -> Vec<String> {
    let Some(guards) = installed() else { return Vec::new() };
    let mut out = std::collections::BTreeSet::new();
    guards.native.inserted_fns(module, &mut out);
    guards.wasm.inserted_fns(module, &mut out);
    out.into_iter().collect()
}

/// The modules that judge a place for a function of a `loaded` one and are not
/// loaded themselves: the guard calls them, and no source names them
/// (`process.spawn_detached`'s log is judged by `fs`).
pub fn judges_to_load(loaded: &dyn Fn(&str) -> bool) -> Vec<String> {
    let Some(guards) = installed() else { return Vec::new() };
    let mut out = std::collections::BTreeSet::new();
    for leg in [&guards.native, &guards.wasm] {
        for ((declared, _), found) in leg.calls.iter().filter(|((declared, _), _)| loaded(declared.as_str())) {
            let called = found.iter().filter(|g| leg.holds(g.kind) && g.twin.is_none()).map(|g| g.judge.0);
            out.extend(called.filter(|judge| judge != declared && !loaded(judge.as_str())).map(|judge| judge.to_string()));
        }
    }
    out.into_iter().collect()
}

pub fn refuse(error: String) {
    ERRORS.with(|errors| errors.borrow_mut().push(error));
}

pub fn take_errors() -> Vec<String> {
    let mut errors = ERRORS.with(|errors| std::mem::take(&mut *errors.borrow_mut()));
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

fn refused_at_run_time(ty: &Ty, message: IrExpr, span: Option<Span>) -> IrExpr {
    refusal_value(ty, message.clone(), span).unwrap_or_else(|| {
        expr(
            IrExprKind::Call { target: CallTarget::Named { name: sym("panic") }, args: vec![message], type_args: Vec::new() },
            Ty::Never,
            span,
        )
    })
}

struct Guard<'a> {
    vars: &'a mut VarTable,
    guards: &'a LegGuards,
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

    fn judged(guard: &CallGuard, grant: &str, callee: &str, place: IrExpr, also: Option<IrExpr>, span: Option<Span>) -> IrExpr {
        let call = |ty: Ty| {
            expr(
                IrExprKind::Call {
                    target: CallTarget::Module { module: guard.judge.0, func: guard.judge.1, def_id: None },
                    args: [text(grant, span), text(callee, span), place.clone()].into_iter().chain(also.clone()).collect(),
                    type_args: vec![],
                },
                ty,
                span,
            )
        };
        match &guard.unjudged {
            None => call(Ty::String),
            Some(unjudged) => expr(
                IrExprKind::UnwrapOr { expr: Box::new(call(Ty::result(Ty::String, Ty::String))), fallback: Box::new(text(unjudged, span)) },
                Ty::String,
                span,
            ),
        }
    }

    fn wrap(&mut self, e: &mut IrExpr, held: &[(&CallGuard, usize, &str)], callee: &str) {
        let (span, ty) = (e.span, e.ty.clone());
        let IrExprKind::Call { args, .. } = &mut e.kind else { return };
        let held: Vec<(&CallGuard, usize, &str)> = held
            .iter()
            .copied()
            .filter(|(guard, at, _)| args.get(*at).is_some_and(|place| !(guard.literal_is_final && matches!(place.kind, IrExprKind::LitStr { .. }))))
            .collect();
        if held.is_empty() {
            return;
        }
        let read = |id, ty: &Ty| expr(IrExprKind::Var { id }, ty.clone(), span);
        let mut stmts: Vec<IrStmt> = Vec::new();
        let last = held.iter().map(|(guard, at, _)| guard.also.map_or(*at, |also| also.max(*at))).max().unwrap_or(0);
        for arg in args.iter_mut().take(last + 1) {
            if matches!(arg.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. }) {
                continue;
            }
            let arg_ty = arg.ty.clone();
            let id = self.vars.alloc_fresh("__place_arg", arg_ty.clone(), Mutability::Let, span);
            let value = std::mem::replace(arg, read(id, &arg_ty));
            stmts.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty: arg_ty.clone(), value }, span: None });
        }
        let places: Vec<(IrExpr, Option<IrExpr>)> =
            held.iter().map(|(guard, at, _)| (args[*at].clone(), guard.also.and_then(|also| args.get(also).cloned()))).collect();
        for ((guard, at, grant), (place, _)) in held.iter().zip(&places) {
            if let Some((module, func)) = guard.carry {
                args[*at] = expr(
                    IrExprKind::Call {
                        target: CallTarget::Module { module, func, def_id: None },
                        args: vec![text(grant, span), place.clone()],
                        type_args: vec![],
                    },
                    Ty::String,
                    span,
                );
            }
        }
        let mut body = std::mem::replace(e, expr(IrExprKind::Unit, Ty::Unit, span));
        for ((guard, _, grant), (place, also)) in held.iter().zip(places).rev() {
            let message = self.vars.alloc_fresh("__place_message", Ty::String, Mutability::Let, span);
            let judged = Self::judged(guard, grant, callee, place, also, span);
            let refused = refused_at_run_time(&ty, read(message, &Ty::String), span);
            let admitted = expr(
                IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(read(message, &Ty::String)), right: Box::new(text("", span)) },
                Ty::Bool,
                span,
            );
            let chosen = expr(IrExprKind::If { cond: Box::new(admitted), then: Box::new(body), else_: Box::new(refused) }, ty.clone(), span);
            let bind = IrStmt { kind: IrStmtKind::Bind { var: message, mutability: Mutability::Let, ty: Ty::String, value: judged }, span: None };
            body = expr(IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(chosen)) }, ty.clone(), span);
        }
        *e = if stmts.is_empty() { body } else { expr(IrExprKind::Block { stmts, expr: Some(Box::new(body)) }, ty, span) };
    }

    fn call(&mut self, e: &mut IrExpr, module: Sym, func: Sym) {
        let guards = self.guards;
        let Some(found) = guards.calls.get(&(module, func)) else { return };
        let callee = format!("{module}.{func}");
        let mut held: Vec<(&CallGuard, usize, &str)> = Vec::new();
        for guard in found {
            let Some(grant) = self.grant(guard.kind) else { continue };
            match (guard.twin, guard.at) {
                (Some(twin), _) => self.twin(e, twin, grant),
                (None, Some(at)) => held.push((guard, at, grant)),
                (None, None) => self.errors.push(format!(
                    "{callee}: the place it reaches cannot be traced to an argument, so [permissions] {} cannot bound it",
                    guard.shown
                )),
            }
        }
        if !held.is_empty() {
            self.wrap(e, &held, &callee);
        }
    }

    fn value(&mut self, e: &mut IrExpr, module: &str, func: &str) {
        let Some(found) = self.guards.calls.get(&(sym(module), sym(func))) else { return };
        let Some(guard) = found.iter().find(|guard| self.grant(guard.kind).is_some()) else { return };
        let span = e.span;
        let Ty::Fn { params: param_tys, ret, .. } = &e.ty else {
            self.errors.push(format!(
                "{module}.{func} passed as a value: its type is not a function's, so [permissions] {} cannot bound the call it makes later",
                guard.shown
            ));
            return;
        };
        let params: Vec<(almide_ir::VarId, Ty)> =
            param_tys.iter().map(|t| (self.vars.alloc_fresh("__place_param", t.clone(), Mutability::Let, span), t.clone())).collect();
        let args: Vec<IrExpr> = params.iter().map(|(v, t)| expr(IrExprKind::Var { id: *v }, t.clone(), span)).collect();
        let mut body = expr(
            IrExprKind::Call { target: CallTarget::Module { module: sym(module), func: sym(func), def_id: None }, args, type_args: vec![] },
            ret.as_ref().clone(),
            span,
        );
        self.call(&mut body, sym(module), sym(func));
        let ty = e.ty.clone();
        *e = expr(IrExprKind::Lambda { params, body: Box::new(body), lambda_id: None }, ty, span);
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
                    self.value(e, &module, &func);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn apply_to_entry(mut program: IrProgram, entry_is_bundled: bool) -> IrProgram {
    if !entry_is_bundled {
        apply(&mut program.functions, &mut program.top_lets, &mut program.var_table, None);
    }
    program
}

pub(super) fn apply(functions: &mut [IrFunction], top_lets: &mut [IrTopLet], vars: &mut VarTable, package: Option<Sym>) {
    let Some(guards) = installed() else { return };
    let leg = if WASM_LEG.with(|leg| leg.get()) { &guards.wasm } else { &guards.native };
    let grants: &[Option<String>] = match package {
        Some(key) => leg.packages.get(&key).map_or(&[][..], |g| g.as_slice()),
        None => leg.root.as_slice(),
    };
    if grants.iter().all(|g| g.is_none()) {
        return;
    }
    let mut guard = Guard { vars, guards: leg, grants, errors: Vec::new() };
    for f in functions.iter_mut() {
        guard.visit_expr_mut(&mut f.body);
    }
    for t in top_lets.iter_mut() {
        guard.visit_expr_mut(&mut t.value);
    }
    let found = guard.errors;
    if !found.is_empty() {
        ERRORS.with(|errors| errors.borrow_mut().extend(found));
    }
}
