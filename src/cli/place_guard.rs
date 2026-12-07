use std::collections::{BTreeMap, BTreeSet};

use almide::intern::sym;
use almide::ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide::ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrModule, IrProgram, IrStmt, IrStmtKind, Mutability, Span, VarTable};
use almide_lang::types::Ty;

use super::grant_gate::{self, RunKind};
use super::place_gate::{self, PlaceKind};
use super::proc_spawn::{attributed, marked, CommandAt};
use crate::project::{Exceptions, Places, Project, EVERY_PLACE};

const ITEM: &str = "\u{1f}";
const SECTION: &str = "\u{1e}";
const TWIN: &str = "placed_by";
const REFUSAL: &str = "__place_refusal";

struct Grant {
    text: String,
    needed: bool,
}

fn listed(list: Option<&Vec<String>>) -> String {
    match list {
        Some(l) if !l.iter().any(|e| e == EVERY_PLACE) => l.join(ITEM),
        _ => EVERY_PLACE.to_string(),
    }
}

fn grant(kind: PlaceKind, program: &Places, own: Option<&(String, Places)>, except: &Exceptions) -> Grant {
    let program = listed(kind.list(program));
    let (table, package) = match own {
        Some((table, places)) => (table.clone(), listed(kind.list(places))),
        None => ("permissions".to_string(), EVERY_PLACE.to_string()),
    };
    let excepted = kind.excepted(except);
    let needed = program != EVERY_PLACE || package != EVERY_PLACE || !excepted.is_empty();
    Grant { text: [program, package, excepted.join(ITEM), table].join(SECTION), needed }
}

struct Guard<'a> {
    vars: &'a mut VarTable,
    env: &'a Grant,
    errors: &'a mut Vec<String>,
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

impl<'a> Guard<'a> {
    fn grant_of(&self, kind: PlaceKind) -> Option<&'a Grant> {
        match kind {
            PlaceKind::Env => Some(self.env),
            _ => None,
        }
    }

    fn kind_of(module: &str, func: &str) -> Option<PlaceKind> {
        almide::ir::effect::stdlib_call_effect(module, func).iter().find_map(|e| PlaceKind::of(*e))
    }

    fn twin(&mut self, e: &mut IrExpr, module: &str, func: &str, twin: &str) {
        let Some(grant) = Self::kind_of(module, func).and_then(|k| self.grant_of(k)).filter(|g| g.needed) else { return };
        let span = e.span;
        let IrExprKind::Call { target: CallTarget::Module { func: called, .. }, args, .. } = &mut e.kind else { return };
        *called = sym(twin);
        args.insert(0, text(&grant.text, span));
    }

    fn wrap(&mut self, e: &mut IrExpr, kind: PlaceKind, module: &str, func: &str, at: usize) {
        let Some(grant) = self.grant_of(kind).filter(|g| g.needed) else { return };
        let (span, ty) = (e.span, e.ty.clone());
        let IrExprKind::Call { args, .. } = &mut e.kind else { return };
        let Some(place) = args.get(at) else { return };
        if kind == PlaceKind::Env && matches!(place.kind, IrExprKind::LitStr { .. }) {
            return;
        }
        let message = self.vars.alloc_fresh("__place_message", Ty::String, Mutability::Let, span);
        let read = |id, ty: &Ty| expr(IrExprKind::Var { id }, ty.clone(), span);
        let Some(refused) = refusal_value(&ty, read(message, &Ty::String), span) else {
            self.errors.push(format!(
                "{module}.{func}: a call that returns no Result, Option or Bool cannot report a refusal, so [permissions] {} cannot bound it here",
                kind.shown()
            ));
            return;
        };
        let mut stmts: Vec<IrStmt> = Vec::new();
        let mut held = None;
        for arg in args.iter_mut().take(at + 1) {
            let arg_ty = arg.ty.clone();
            let id = self.vars.alloc_fresh("__place_arg", arg_ty.clone(), Mutability::Let, span);
            let value = std::mem::replace(arg, read(id, &arg_ty));
            stmts.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty: arg_ty.clone(), value }, span: None });
            held = Some((id, arg_ty));
        }
        let Some((place, place_ty)) = held else { return };
        let judged = expr(
            IrExprKind::Call {
                target: CallTarget::Module { module: sym(module_of(kind)), func: sym(REFUSAL), def_id: None },
                args: vec![text(&grant.text, span), text(&format!("{module}.{func}"), span), read(place, &place_ty)],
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

    fn call(&mut self, e: &mut IrExpr, module: &str, func: &str) {
        let key = (module.to_string(), func.to_string());
        if let Some(twin) = attributed(TWIN).get(&key) {
            self.twin(e, module, func, twin);
            return;
        }
        for (mark, kind) in MARKS {
            let Some(at) = marked(mark, 0).get(&key) else { continue };
            if !self.grant_of(*kind).is_some_and(|g| g.needed) {
                continue;
            }
            match at {
                Some(CommandAt::Arg(i)) => self.wrap(e, *kind, module, func, *i),
                _ => self.errors.push(format!("{module}.{func}: the place it reaches cannot be traced to an argument, so [permissions] {} cannot bound it", kind.shown())),
            }
        }
    }

    fn value(&mut self, module: &str, func: &str) {
        let key = (module.to_string(), func.to_string());
        let twin = attributed(TWIN).contains_key(&key).then(|| Self::kind_of(module, func)).flatten();
        let marks = MARKS.iter().filter(|(mark, _)| marked(mark, 0).contains_key(&key)).map(|(_, kind)| *kind);
        for kind in twin.into_iter().chain(marks) {
            if self.grant_of(kind).is_some_and(|g| g.needed) {
                self.errors.push(format!(
                    "{module}.{func} passed as a value: [permissions] {} cannot bound a place it is handed later; write the call, as in `(x) => {module}.{func}(x)`",
                    kind.shown()
                ));
            }
        }
    }
}

const MARKS: &[(&str, PlaceKind)] = &[("env_name", PlaceKind::Env)];

fn module_of(kind: PlaceKind) -> &'static str {
    match kind {
        PlaceKind::Env => "env",
        PlaceKind::Net => "net",
        PlaceKind::FsRead | PlaceKind::FsWrite => "fs",
        PlaceKind::Proc => "process",
    }
}

impl IrMutVisitor for Guard<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
                let (module, func) = (module.to_string(), func.to_string());
                self.call(e, &module, &func);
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

fn is_library(m: &IrModule) -> bool {
    m.package.is_none() && m.versioned_name.is_none() && almide::stdlib::is_any_stdlib(m.name.as_str())
}

pub(crate) fn guard(ir: &mut IrProgram, proj: &Project, kind: RunKind) -> Result<(), String> {
    let program = if kind == RunKind::Tests { place_gate::joined(&proj.test_places, &proj.places) } else { proj.places.clone() };
    let keys: BTreeSet<String> = ir.modules.iter().filter_map(|m| m.package.map(|p| p.to_string())).collect();
    let bounds: BTreeMap<String, (String, Places)> = grant_gate::dependency_bounds(proj, &keys)?;
    let mut errors = Vec::new();
    {
        let env = grant(PlaceKind::Env, &program, None, &proj.except);
        let mut guard = Guard { vars: &mut ir.var_table, env: &env, errors: &mut errors };
        for f in &mut ir.functions {
            guard.visit_expr_mut(&mut f.body);
        }
        for t in &mut ir.top_lets {
            guard.visit_expr_mut(&mut t.value);
        }
    }
    for m in ir.modules.iter_mut().filter(|m| !is_library(m)) {
        let own = m.package.and_then(|p| bounds.get(p.as_str()));
        let env = grant(PlaceKind::Env, &program, own, &proj.except);
        let mut guard = Guard { vars: &mut m.var_table, env: &env, errors: &mut errors };
        for f in &mut m.functions {
            guard.visit_expr_mut(&mut f.body);
        }
        for t in &mut m.top_lets {
            guard.visit_expr_mut(&mut t.value);
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    errors.sort();
    errors.dedup();
    for e in &errors {
        super::err(&format!("error: {e}"));
    }
    Err(format!("{} place(s) the build cannot bound", errors.len()))
}
