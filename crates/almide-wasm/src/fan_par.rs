use std::collections::HashSet;

#[path = "fan_par_lower.rs"]
pub(crate) mod lower;

use almide_base::intern::sym;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::*;
use almide_types::types::constructor::TypeConstructorId as TC;
use almide_types::types::Ty;

use crate::fan_shape::crosses;
use crate::types_table::TypeTable;

pub(crate) use crate::fan_shape::SITE_PREFIX;
pub(crate) const PAR_PREFIX: &str = "__par_";

const PURE_MODULES: &[&str] = &["list", "int", "float", "math", "string", "option", "result", "bool", "map", "set"];

pub(crate) fn route(ir: &IrProgram) -> Option<IrProgram> {
    if almide_base::env::flag("ALMIDE_FAN_PAR_OFF") || !has_fan(ir) || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let types = &TypeTable::build(ir);
    let mut out = ir.clone();
    let mut next = 0usize;
    {
        let tl: HashSet<VarId> = out.top_lets.iter().map(|t| t.var).collect();
        let mut fns = std::mem::take(&mut out.functions);
        let mut sites = Vec::new();
        for f in fns.iter_mut().filter(|f| !f.is_test) {
            let mut rw = Rewriter { ir, types, space: None, vt: &mut out.var_table, tl: &tl, next: &mut next, sites: &mut sites };
            rw.visit_expr_mut(&mut f.body);
        }
        fns.extend(sites);
        out.functions = fns;
    }
    for mi in 0..out.modules.len() {
        let m = &mut out.modules[mi];
        let tl: HashSet<VarId> = m.top_lets.iter().map(|t| t.var).collect();
        let mut fns = std::mem::take(&mut m.functions);
        let mut sites = Vec::new();
        for f in fns.iter_mut().filter(|f| !f.is_test) {
            let mut rw = Rewriter { ir, types, space: Some(mi), vt: &mut m.var_table, tl: &tl, next: &mut next, sites: &mut sites };
            rw.visit_expr_mut(&mut f.body);
        }
        fns.extend(sites);
        m.functions = fns;
    }
    (next > 0).then_some(out)
}

pub(crate) fn site_exports(
    program_fns: &[(&IrFunction, Option<String>, u32)],
    visited: &HashSet<usize>,
    table: &crate::FnTable,
) -> Vec<(String, u32)> {
    program_fns
        .iter()
        .enumerate()
        .filter(|(i, (f, _, _))| f.name.as_str().starts_with(SITE_PREFIX) && visited.contains(i))
        .map(|(i, (f, _, _))| (f.name.as_str().to_string(), table.infos[i].wasm_index))
        .collect()
}

pub(crate) fn needs_alloc_export(program_fns: &[(&IrFunction, Option<String>, u32)], visited: &HashSet<usize>) -> bool {
    program_fns.iter().enumerate().any(|(i, (f, _, _))| f.name.as_str().starts_with(SITE_PREFIX) && visited.contains(&i))
}

fn has_fan(ir: &IrProgram) -> bool {
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::Fan { .. }) || crate::fan_requests::is_module_call(e, "fan", "map") {
                self.0 = true;
            } else if !self.0 {
                walk_expr(self, e);
            }
        }
    }
    let mut s = Scan(false);
    let bodies = ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter()));
    for f in bodies {
        s.visit_expr(&f.body);
    }
    s.0
}

struct Rewriter<'a> {
    ir: &'a IrProgram,
    types: &'a TypeTable,
    space: Option<usize>,
    vt: &'a mut VarTable,
    tl: &'a HashSet<VarId>,
    next: &'a mut usize,
    sites: &'a mut Vec<IrFunction>,
}

impl IrMutVisitor for Rewriter<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if let Some(new) = self.try_arms(e) {
            *e = new;
            return;
        }
        if let IrExprKind::Fan { exprs } = &mut e.kind {
            for arm in exprs.iter_mut() {
                if let Some(new) = self.try_site(arm, "list", None) {
                    *arm = new;
                }
            }
        }
        if let Some(new) = self.try_site(e, "fan", None) {
            *e = new;
            return;
        }
        walk_expr_mut(self, e);
        lift_binding(e);
    }
}

/// `{ let __fan_xs = xs; offer }!` as `{ let __fan_xs = xs; offer! }`: an
/// unwrap reads its operand first either way, and the witness follows it only
/// around a call.
fn lift_binding(e: &mut IrExpr) {
    let (IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } | IrExprKind::UnwrapOr { expr, .. } | IrExprKind::ToOption { expr }) = &mut e.kind
    else {
        return;
    };
    let IrExprKind::Block { stmts, expr: Some(offer) } = &mut expr.kind else { return };
    let offers = |t: &CallTarget| matches!(t, CallTarget::Module { module, func, .. } if module.as_str() == "fan" && func.as_str().starts_with(PAR_PREFIX));
    if !matches!(&offer.kind, IrExprKind::Call { target, .. } if offers(target)) {
        return;
    }
    let stmts = std::mem::take(stmts);
    **expr = std::mem::take(&mut **offer);
    let (ty, span) = (e.ty.clone(), e.span);
    let inner = std::mem::take(e);
    *e = IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(inner)) }, ty, span, def_id: None };
}

impl Rewriter<'_> {
    fn try_arms(&mut self, e: &IrExpr) -> Option<IrExpr> {
        let IrExprKind::Fan { exprs } = &e.kind else { return None };
        let is_map = |a: &IrExpr| crate::fan_requests::is_module_call(a, "list", "map") || crate::fan_requests::is_module_call(a, "fan", "map");
        if exprs.iter().any(is_map) {
            return None;
        }
        let (ir, space) = (self.ir, self.space);
        let numbered = crate::fan_arms::number(exprs, self.vt, |t| calls_program(ir, space, t))?;
        let served = self.try_site(&numbered.map, "list", Some(&numbered.unserved))?;
        Some(numbered.block(exprs, &e.ty, served, self.vt))
    }

    fn try_site(&mut self, arm: &IrExpr, home: &str, unserved: Option<&IrExpr>) -> Option<IrExpr> {
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &arm.kind else {
            return None;
        };
        if module.as_str() != home || func.as_str() != "map" || args.len() != 2 {
            return None;
        }
        let IrExprKind::Lambda { params, body, .. } = &args[1].kind else { return None };
        let [(p, pty)] = params.as_slice() else { return None };
        if !crosses(pty, self.types) || !crosses(&arm.ty, self.types) || !maps_to(&arm.ty, &body.ty, home) {
            return None;
        }
        let bound: HashSet<VarId> = [*p].into_iter().collect();
        let caps = almide_ir::free_vars::free_vars(body, &bound);
        for c in &caps {
            let info = self.vt.get(*c);
            if self.tl.contains(c) || info.module_origin.is_some() || info.mutability != Mutability::Let || !crosses(&info.ty, self.types) {
                return None;
            }
        }
        let mut purity = Purity { ir: self.ir, visited: HashSet::new(), ok: true, space: self.space };
        if !purity.body_is_pure(body, self.space) {
            return None;
        }
        let k = *self.next;
        *self.next += 1;
        let site_name = format!("{SITE_PREFIX}{k}");
        let span = arm.span;
        let mk = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span, def_id: None };

        let xs = &args[0];
        let mut lambda_body = (**body).clone();
        let site_xs = self.vt.alloc_fresh("__fan_xs", xs.ty.clone(), Mutability::Let, span);
        let mut site_params = vec![param(site_xs, xs.ty.clone(), self.vt.get(site_xs).name)];
        for c in &caps {
            let info = self.vt.get(*c).clone();
            let pv = self.vt.alloc(info.name, info.ty.clone(), Mutability::Let, span);
            lambda_body = almide_ir::substitute::substitute_var_in_expr(&lambda_body, *c, &mk(IrExprKind::Var { id: pv }, info.ty.clone()));
            site_params.push(param(pv, info.ty, info.name));
        }
        let site_body = mk(
            IrExprKind::Call {
                target: CallTarget::Module { module: *module, func: *func, def_id: None },
                args: vec![
                    mk(IrExprKind::Var { id: site_xs }, xs.ty.clone()),
                    mk(IrExprKind::Lambda { params: vec![(*p, pty.clone())], body: Box::new(lambda_body), lambda_id: None }, args[1].ty.clone()),
                ],
                type_args: vec![],
            },
            arm.ty.clone(),
        );
        self.sites.push(IrFunction {
            name: sym(&site_name),
            params: site_params,
            ret_ty: arm.ty.clone(),
            body: site_body,
            is_effect: false,
            is_test: false,
            generics: None,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Private,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: Vec::new(), // fresh-fn: a synthesized pure chunk export; its list and captures are read, never written back
            module_origin: None,
        });

        let xs_var = self.vt.alloc_fresh("__fan_xs", xs.ty.clone(), Mutability::Let, span);
        let cap_args: Vec<IrExpr> = caps.iter().map(|c| mk(IrExprKind::Var { id: *c }, self.vt.get(*c).ty.clone())).collect();
        let mut site_args = vec![mk(IrExprKind::Var { id: xs_var }, xs.ty.clone())];
        site_args.extend(cap_args.iter().cloned());
        let in_place = IrExprKind::Call { target: CallTarget::Named { name: sym(&site_name) }, args: site_args, type_args: vec![] };
        let fallback = unserved.cloned().unwrap_or_else(|| mk(in_place, arm.ty.clone()));
        let mut par_args = vec![mk(IrExprKind::Var { id: xs_var }, xs.ty.clone()), fallback];
        par_args.extend(cap_args);
        let par = mk(
            IrExprKind::Call {
                target: CallTarget::Module { module: sym("fan"), func: sym(&format!("{PAR_PREFIX}{k}")), def_id: None },
                args: par_args,
                type_args: vec![],
            },
            arm.ty.clone(),
        );
        Some(mk(
            IrExprKind::Block {
                stmts: vec![IrStmt {
                    kind: IrStmtKind::Bind { var: xs_var, mutability: Mutability::Let, ty: xs.ty.clone(), value: xs.clone() },
                    span,
                }],
                expr: Some(Box::new(par)),
            },
            arm.ty.clone(),
        ))
    }
}

fn calls_program(ir: &IrProgram, space: Option<usize>, target: &CallTarget) -> bool {
    let has = |fns: &[IrFunction], name| fns.iter().any(|f| f.name == name);
    match target {
        CallTarget::Named { name } => has(space.map_or(&ir.functions, |m| &ir.modules[m].functions), *name),
        CallTarget::Module { module, func, .. } => {
            !PURE_MODULES.contains(&module.as_str()) && ir.modules.iter().any(|m| m.name == *module && has(&m.functions, *func))
        }
        _ => false,
    }
}

/// `list.map` answers the callback's values as they are; `fan.map` answers one
/// Result over the ok values, whose callback may hold a `!` of its own.
fn maps_to(out: &Ty, body: &Ty, home: &str) -> bool {
    match out {
        Ty::Applied(TC::List, ts) => home == "list" && ts.first() == Some(body),
        Ty::Applied(TC::Result, ts) => home == "fan" && matches!(ts.first(), Some(Ty::Applied(TC::List, _))),
        _ => false,
    }
}

fn param(var: VarId, ty: Ty, name: almide_base::intern::Sym) -> IrParam {
    IrParam { var, ty, name, borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] }
}

struct Purity<'a> {
    ir: &'a IrProgram,
    visited: HashSet<(Option<usize>, almide_base::intern::Sym)>,
    ok: bool,
    space: Option<usize>,
}

impl Purity<'_> {
    fn body_is_pure(&mut self, body: &IrExpr, space: Option<usize>) -> bool {
        let saved = self.space;
        self.space = space;
        self.visit_expr(body);
        self.space = saved;
        self.ok
    }

    fn top_lets(&self, space: Option<usize>) -> &[IrTopLet] {
        match space {
            None => &self.ir.top_lets,
            Some(i) => &self.ir.modules[i].top_lets,
        }
    }

    fn var_table(&self, space: Option<usize>) -> &VarTable {
        match space {
            None => &self.ir.var_table,
            Some(i) => &self.ir.modules[i].var_table,
        }
    }

    fn is_global(&self, id: VarId) -> bool {
        self.top_lets(self.space).iter().any(|t| t.var == id)
            || self.var_table(self.space).entries.get(id.0 as usize).is_some_and(|v| v.module_origin.is_some())
    }

    fn is_ctor(&self, name: &str) -> bool {
        let decls = self.ir.type_decls.iter().chain(self.ir.modules.iter().flat_map(|m| m.type_decls.iter()));
        decls.into_iter().any(|d| matches!(&d.kind, IrTypeDeclKind::Variant { cases, .. } if cases.iter().any(|c| c.name.as_str() == name)))
    }

    fn user_fn(&mut self, space: Option<usize>, name: almide_base::intern::Sym) -> bool {
        let fns = match space {
            None => &self.ir.functions,
            Some(i) => &self.ir.modules[i].functions,
        };
        let Some(f) = fns.iter().find(|f| f.name == name) else { return false };
        if f.is_effect || !f.extern_attrs.is_empty() {
            self.ok = false;
            return true;
        }
        if self.visited.insert((space, name)) {
            let body = f.body.clone();
            self.body_is_pure(&body, space);
        }
        true
    }

    fn judge_target(&mut self, target: &CallTarget) {
        match target {
            CallTarget::Named { name } => {
                if !self.user_fn(self.space, *name) && !self.is_ctor(name.as_str()) {
                    self.ok = false;
                }
            }
            CallTarget::Module { module, func, .. } => {
                if let Some(mi) = self.ir.modules.iter().position(|m| m.name == *module)
                    && !PURE_MODULES.contains(&module.as_str())
                {
                    if !self.user_fn(Some(mi), *func) {
                        self.ok = false;
                    }
                } else if !PURE_MODULES.contains(&module.as_str()) {
                    self.ok = false;
                }
            }
            CallTarget::Method { .. } | CallTarget::Computed { .. } => self.ok = false,
        }
    }
}

impl IrVisitor for Purity<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if !self.ok {
            return;
        }
        match &e.kind {
            IrExprKind::Var { id } if self.is_global(*id) => self.ok = false,
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => self.judge_target(target),
            IrExprKind::Fan { .. }
            | IrExprKind::FnRef { .. }
            | IrExprKind::RuntimeCall { .. }
            | IrExprKind::RustMacro { .. }
            | IrExprKind::RenderedCall { .. }
            | IrExprKind::InlineRust { .. }
            | IrExprKind::ClosureCreate { .. }
            | IrExprKind::EnvLoad { .. }
            | IrExprKind::Hole
            | IrExprKind::Todo { .. } => self.ok = false,
            _ => {}
        }
        if self.ok {
            walk_expr(self, e);
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if !self.ok {
            return;
        }
        let written = match &s.kind {
            IrStmtKind::Assign { var, .. } => Some(*var),
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. } => Some(*target),
            _ => None,
        };
        if written.is_some_and(|v| self.is_global(v)) {
            self.ok = false;
            return;
        }
        walk_stmt(self, s);
    }
}
