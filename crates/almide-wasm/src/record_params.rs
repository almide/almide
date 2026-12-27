use std::collections::{HashMap, HashSet};

use almide_base::intern::{sym, Sym};
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, IrVisibility, Mutability, VarId, VarTable};
use almide_types::types::Ty;

use crate::record_locals::{Forwards, Records, Scan, Split};

const MAX_FIELDS: usize = 4;

type Plans = HashMap<String, HashSet<usize>>;

fn worker_name(name: &str) -> String {
    format!("__by_field_{name}")
}

pub(crate) fn eligible(f: &IrFunction) -> bool {
    !(f.is_test || f.name.as_str() == "main" || f.is_scoped_fn() || f.is_scoped_block_entry())
        && f.generics.as_ref().is_none_or(|g| g.is_empty())
        && f.extern_attrs.is_empty()
        && f.export_attrs.is_empty()
        && f.attrs.is_empty()
}

fn plans_of(ir: &IrProgram, records: &Records) -> Plans {
    let mut copies: HashMap<&str, usize> = HashMap::new();
    for f in &ir.functions {
        *copies.entry(f.name.as_str()).or_default() += 1;
    }
    let candidates: Vec<&IrFunction> = ir
        .functions
        .iter()
        .filter(|f| eligible(f) && copies[f.name.as_str()] == 1 && !copies.contains_key(worker_name(f.name.as_str()).as_str()))
        .collect();
    let fits = |ty: &Ty| records.all_scalar(ty) && records.declared(ty).is_some_and(|fs| fs.len() <= MAX_FIELDS);
    let mut plans: Plans = candidates
        .iter()
        .map(|f| {
            let at = f.params.iter().enumerate().filter(|(_, p)| !p.is_mut && p.default.is_none() && fits(&p.ty));
            (f.name.as_str().to_string(), at.map(|(k, _)| k).collect())
        })
        .collect();
    plans.retain(|_, at: &mut HashSet<usize>| !at.is_empty());
    loop {
        let mut next = plans.clone();
        for f in &candidates {
            let Some(at) = plans.get(f.name.as_str()) else { continue };
            let vars: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
            let chosen = Scan::of(&f.body, records, &vars, Some(&plans as &dyn Forwards)).chosen();
            let kept: HashSet<usize> = at.iter().copied().filter(|&k| chosen.contains(&f.params[k].var)).collect();
            if kept.is_empty() {
                next.remove(f.name.as_str());
            } else {
                next.insert(f.name.as_str().to_string(), kept);
            }
        }
        if next == plans {
            return plans;
        }
        plans = next;
    }
}

impl Forwards for Plans {
    fn by_field(&self, callee: &str, arg: usize) -> bool {
        self.get(callee).is_some_and(|at| at.contains(&arg))
    }
}

struct Calls(bool);

impl IrVisitor for Calls {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.0 |= !matches!(
            e.kind,
            IrExprKind::Var { .. }
                | IrExprKind::LitInt { .. }
                | IrExprKind::LitFloat { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::BinOp { .. }
                | IrExprKind::UnOp { .. }
                | IrExprKind::Member { .. }
                | IrExprKind::Record { .. }
        );
        walk_expr(self, e);
    }
}

struct Sites<'a> {
    plans: &'a Plans,
    written: &'a HashMap<String, Vec<usize>>,
    records: &'a Records,
    vars: &'a mut VarTable,
    changed: bool,
}

fn fixed(a: &IrExpr) -> bool {
    matches!(a.kind, IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. })
}

impl Sites<'_> {
    fn hoist(&mut self, args: &mut [IrExpr]) -> Option<Vec<IrStmt>> {
        let is_var = |a: &IrExpr| matches!(a.kind, IrExprKind::Var { .. });
        let rebindable = args.iter().any(|a| matches!(a.kind, IrExprKind::Var { id } if self.vars.get(id).mutability == Mutability::Var));
        let calls = args.iter().any(|a| {
            let mut c = Calls(false);
            c.visit_expr(a);
            c.0
        });
        if rebindable && calls {
            return None;
        }
        let mut out = Vec::new();
        for a in args.iter_mut().filter(|a| !is_var(a) && !fixed(a)) {
            let ty = a.ty.clone();
            let var = self.vars.alloc_fresh("__field_arg", ty.clone(), Mutability::Let, a.span);
            let read = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span: a.span, def_id: None };
            let value = std::mem::replace(a, read);
            out.push(IrStmt { span: value.span, kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value } });
        }
        Some(out)
    }

    fn spread(&self, args: Vec<IrExpr>, at: &HashSet<usize>) -> Vec<IrExpr> {
        let mut out = Vec::new();
        for (k, a) in args.into_iter().enumerate() {
            match self.records.declared(&a.ty) {
                Some(fields) if at.contains(&k) => out.extend(fields.iter().map(|(field, ty)| member(&a, *field, ty))),
                _ => out.push(a),
            }
        }
        out
    }
}

impl IrMutVisitor for Sites<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let tail = matches!(e.kind, IrExprKind::TailCall { .. });
        let (IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
        | IrExprKind::TailCall { target: CallTarget::Named { name }, args }) = &mut e.kind
        else {
            return;
        };
        let Some(at) = self.plans.get(name.as_str()) else { return };
        if at.iter().any(|&k| args.get(k).is_none_or(|a| !self.records.all_scalar(&a.ty))) {
            return;
        }
        let direct = at.iter().all(|&k| matches!(args[k].kind, IrExprKind::Var { .. }));
        let binds = if direct {
            Vec::new()
        } else if tail || self.written[name.as_str()].iter().any(|&k| !matches!(args[k].kind, IrExprKind::Var { .. })) {
            return;
        } else {
            let Some(binds) = self.hoist(args) else { return };
            binds
        };
        *args = self.spread(std::mem::take(args), at);
        *name = sym(&worker_name(name.as_str()));
        self.changed = true;
        if !binds.is_empty() {
            let call = std::mem::take(e);
            let (ty, span) = (call.ty.clone(), call.span);
            *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(call)) }, ty, span, def_id: None };
        }
    }
}

fn adapter_of(f: &IrFunction, at: &HashSet<usize>, records: &Records, vars: &mut VarTable) -> IrFunction {
    let mut adapter = f.clone();
    let mut args = Vec::new();
    for (k, p) in adapter.params.iter_mut().enumerate() {
        let mutability = vars.get(p.var).mutability;
        p.var = vars.alloc_like(p.var, p.ty.clone(), mutability);
        let whole = IrExpr { kind: IrExprKind::Var { id: p.var }, ty: p.ty.clone(), span: None, def_id: None };
        match records.declared(&p.ty).filter(|_| at.contains(&k)) {
            Some(fields) => args.extend(fields.iter().map(|(field, ty)| member(&whole, *field, ty))),
            None => args.push(whole),
        }
    }
    let target = CallTarget::Named { name: sym(&worker_name(f.name.as_str())) };
    adapter.body = IrExpr { kind: IrExprKind::Call { target, args, type_args: Vec::new() }, ty: f.body.ty.clone(), span: f.body.span, def_id: None };
    adapter
}

fn member(of: &IrExpr, field: Sym, ty: &Ty) -> IrExpr {
    IrExpr { kind: IrExprKind::Member { object: Box::new(of.clone()), field }, ty: ty.clone(), span: of.span, def_id: None }
}

fn into_worker(mut w: IrFunction, at: &HashSet<usize>, records: &Records, vars: &mut VarTable) -> IrFunction {
    let mutated = std::mem::take(&mut w.mutated_params);
    w.name = sym(&worker_name(w.name.as_str()));
    w.visibility = IrVisibility::Private;
    w.def_id = None;
    w.doc = None;
    let mut params = Vec::new();
    let mut parts: HashMap<(VarId, Sym), VarId> = HashMap::new();
    let mut whole: HashMap<VarId, (Ty, Vec<(Sym, Ty)>)> = HashMap::new();
    for (k, p) in std::mem::take(&mut w.params).into_iter().enumerate() {
        if mutated.contains(&k) {
            w.mutated_params.push(params.len());
        }
        let Some(fields) = records.declared(&p.ty).filter(|_| at.contains(&k)) else {
            params.push(p);
            continue;
        };
        for (field, ty) in fields {
            let var = vars.alloc_like(p.var, ty.clone(), Mutability::Let);
            parts.insert((p.var, *field), var);
            params.push(almide_ir::IrParam { var, ty: ty.clone(), name: sym(&format!("{}_{}", p.name, field)), ..p.clone() });
        }
        whole.insert(p.var, (p.ty.clone(), fields.to_vec()));
    }
    w.params = params;
    Split::with_parts(parts, whole, vars).visit_expr_mut(&mut w.body);
    w
}

pub(crate) fn pass_records_by_field(ir: &IrProgram) -> Option<IrProgram> {
    let records = Records::of(ir);
    if records.none() || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let plans = plans_of(ir, &records);
    if plans.is_empty() {
        return None;
    }
    let mut out = ir.clone();
    let written = ir
        .functions
        .iter()
        .filter(|f| plans.contains_key(f.name.as_str()))
        .map(|f| {
            let at = (0..f.params.len()).filter(|&k| f.params[k].is_mut || f.mutated_params.contains(&k));
            (f.name.as_str().to_string(), at.collect())
        })
        .collect();
    let mut sites = Sites { plans: &plans, written: &written, records: &records, vars: &mut out.var_table, changed: false };
    for f in &mut out.functions {
        sites.visit_expr_mut(&mut f.body);
    }
    if !sites.changed {
        return None;
    }
    let mut workers = Vec::new();
    for f in &mut out.functions {
        let Some(at) = plans.get(f.name.as_str()) else { continue };
        let adapter = adapter_of(f, at, &records, &mut out.var_table);
        workers.push(into_worker(std::mem::replace(f, adapter), at, &records, &mut out.var_table));
    }
    out.functions.extend(workers);
    Some(out)
}
