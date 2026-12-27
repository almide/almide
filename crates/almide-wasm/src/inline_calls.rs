use std::collections::{HashMap, HashSet};

use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_ir::visit_mut::IrMutVisitor as _;
use almide_types::types::Ty;

mod readers;
mod records;
mod shapes;
mod writers;
use shapes::{first_read, has_scalar_module_call, is_call_tree, is_forwarder, is_ordered_forwarder, is_portable};
pub use readers::reader_sites;
pub use writers::writer_sites;
use readers::{reader_body, strict_reader_body};
use crate::record_locals::Records;
use writers::writer_body;

const MAX_SIZE: usize = 12;
const TRAP_WEIGHT: usize = 16;
const ROUNDS: usize = 2;
const RECORD_ROUNDS: usize = 3;

const PURE_PRIMS: &[&str] = &[
    "ffrombits", "fbits", "band", "bor", "bxor", "bshl", "bshr", "bshr_u", "f2i", "i2f", "feq", "fne",
    "flt", "fle", "fgt", "fge", "fadd", "fsub", "fmul", "fdiv", "fabs", "fneg", "fsqrt", "ffloor", "fceil",
    "fcopysign", "fnearest", "fmin", "fmax",
];

pub(crate) fn is_scalar(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Float
            | Ty::Bool
            | Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::UInt64
    )
}

fn is_byte_view(ty: &Ty) -> bool {
    matches!(ty, Ty::Bytes)
}

fn is_byte_view_var(e: &IrExpr) -> bool {
    matches!(e.kind, IrExprKind::Var { .. }) && is_byte_view(&e.ty)
}

fn admissible_size(e: &IrExpr, fns: &HashSet<String>) -> Option<usize> {
    let sub = |x: &IrExpr| admissible_size(x, fns);
    let n = match &e.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } | IrExprKind::Var { .. } => {
            if !is_scalar(&e.ty) {
                return None;
            }
            1
        }
        IrExprKind::BinOp { op, left, right } => {
            let w = if almide_ir::speculation::binop_may_trap(*op, right) { TRAP_WEIGHT } else { 1 };
            w + sub(left)? + sub(right)?
        }
        IrExprKind::UnOp { operand, .. } => 1 + sub(operand)?,
        IrExprKind::If { cond, then, else_ } => 1 + sub(cond)? + sub(then)? + sub(else_)?,
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let mut n = 1 + sub(tail)?;
            for s in stmts {
                let IrStmtKind::Bind { mutability: Mutability::Let, ty, value, .. } = &s.kind else {
                    return None;
                };
                if !is_scalar(ty) {
                    return None;
                }
                n += 1 + sub(value)?;
            }
            n
        }
        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => call_size(e, target, args, fns)?,
        _ => return None,
    };
    if !is_scalar(&e.ty) {
        return None;
    }
    Some(n)
}

fn call_size(e: &IrExpr, target: &CallTarget, args: &[IrExpr], fns: &HashSet<String>) -> Option<usize> {
    let reads_a_view = args.iter().any(is_byte_view_var);
    let ok = match target {
        CallTarget::Named { name } => fns.contains(name.as_str()),
        CallTarget::Module { module, func, .. } if module.as_str() == "prim" => PURE_PRIMS.contains(&func.as_str()),
        CallTarget::Module { .. } => reads_a_view || args.iter().all(|a| is_scalar(&a.ty)),
        _ => false,
    };
    if !ok || !is_scalar(&e.ty) {
        return None;
    }
    let mut n = 1;
    for a in args {
        if is_byte_view_var(a) {
            n += 1;
            continue;
        }
        if !is_scalar(&a.ty) {
            return None;
        }
        n += admissible_size(a, fns)?;
    }
    Some(n)
}

fn calls_itself(e: &IrExpr, name: &str) -> bool {
    let mut found = false;
    visit(e, &mut |x| {
        if let IrExprKind::Call { target: CallTarget::Named { name: n }, .. }
        | IrExprKind::TailCall { target: CallTarget::Named { name: n }, .. } = &x.kind
            && n.as_str() == name
        {
            found = true;
        }
    });
    found
}

fn visit(e: &IrExpr, f: &mut dyn FnMut(&IrExpr)) {
    f(e);
    match &e.kind {
        IrExprKind::BinOp { left, right, .. } => {
            visit(left, f);
            visit(right, f);
        }
        IrExprKind::UnOp { operand, .. } | IrExprKind::Member { object: operand, .. } => visit(operand, f),
        IrExprKind::Record { fields, .. } => {
            for (_, v) in fields {
                visit(v, f);
            }
        }
        IrExprKind::If { cond, then, else_ } => {
            visit(cond, f);
            visit(then, f);
            visit(else_, f);
        }
        IrExprKind::Block { stmts, expr } => {
            for s in stmts {
                if let IrStmtKind::Bind { value, .. } = &s.kind {
                    visit(value, f);
                }
            }
            if let Some(t) = expr {
                visit(t, f);
            }
        }
        IrExprKind::Call { args, .. } | IrExprKind::TailCall { args, .. } => {
            for a in args {
                visit(a, f);
            }
        }
        _ => {}
    }
}

fn reads_of(body: &IrExpr, v: VarId) -> usize {
    let mut n = 0;
    visit(body, &mut |x| {
        if matches!(x.kind, IrExprKind::Var { id } if id == v) {
            n += 1;
        }
    });
    n
}

#[derive(Clone)]
struct Callee {
    params: Vec<(VarId, Ty)>,
    infos: Vec<almide_ir::VarInfo>,
    body: IrExpr,
    portable: bool,
    ordered_forwarder: bool,
    writer: Option<usize>,
    reader: bool,
}

fn instantiate(e: &IrExpr, env: &mut HashMap<VarId, IrExpr>, vt: &mut VarTable) -> IrExpr {
    let kind = match &e.kind {
        IrExprKind::Var { id } => {
            return env.get(id).map(|r| IrExpr { ty: e.ty.clone(), ..r.clone() }).unwrap_or_else(|| e.clone());
        }
        IrExprKind::BinOp { op, left, right } => IrExprKind::BinOp {
            op: *op,
            left: Box::new(instantiate(left, env, vt)),
            right: Box::new(instantiate(right, env, vt)),
        },
        IrExprKind::UnOp { op, operand } => IrExprKind::UnOp { op: *op, operand: Box::new(instantiate(operand, env, vt)) },
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: Box::new(instantiate(cond, env, vt)),
            then: Box::new(instantiate(then, env, vt)),
            else_: Box::new(instantiate(else_, env, vt)),
        },
        IrExprKind::Block { stmts, expr } => {
            let mut out = Vec::with_capacity(stmts.len());
            for s in stmts {
                if let IrStmtKind::Bind { var, mutability, ty, value } = &s.kind {
                    let value = instantiate(value, env, vt);
                    let info = vt.get(*var).clone();
                    let fresh = vt.alloc(info.name, ty.clone(), *mutability, info.span);
                    env.insert(*var, IrExpr { kind: IrExprKind::Var { id: fresh }, ty: ty.clone(), span: None, def_id: None });
                    out.push(IrStmt { kind: IrStmtKind::Bind { var: fresh, mutability: *mutability, ty: ty.clone(), value }, span: s.span });
                }
            }
            IrExprKind::Block { stmts: out, expr: expr.as_ref().map(|t| Box::new(instantiate(t, env, vt))) }
        }
        IrExprKind::Call { target, args, type_args } => IrExprKind::Call {
            target: target.clone(),
            args: args.iter().map(|a| instantiate(a, env, vt)).collect(),
            type_args: type_args.clone(),
        },
        IrExprKind::TailCall { target, args } => IrExprKind::Call {
            target: target.clone(),
            args: args.iter().map(|a| instantiate(a, env, vt)).collect(),
            type_args: Vec::new(),
        },
        IrExprKind::Member { object, field } => {
            IrExprKind::Member { object: Box::new(instantiate(object, env, vt)), field: *field }
        }
        IrExprKind::Record { name, fields } => IrExprKind::Record {
            name: *name,
            fields: fields.iter().map(|(n, v)| (*n, instantiate(v, env, vt))).collect(),
        },
        other => other.clone(),
    };
    IrExpr { kind, ..e.clone() }
}

fn inline_parts(c: &Callee, args: &[IrExpr], span: Option<almide_ir::Span>, vt: &mut VarTable) -> (Vec<IrStmt>, IrExpr) {
    let mut env = HashMap::new();
    let mut stmts = Vec::new();
    let trivial = |a: &IrExpr| {
        matches!(
            a.kind,
            IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. }
        )
    };
    let leading = match first_read(&c.body) {
        Some(v) if reads_of(&c.body, v) == 1 => c.params.iter().position(|(pv, _)| *pv == v),
        _ => None,
    }
    .filter(|&k| args[k + 1..].iter().all(trivial));
    for (k, ((pv, pty), a)) in c.params.iter().zip(args).enumerate() {
        let once = reads_of(&c.body, *pv) <= 1;
        let sinks = c.writer.is_some() && once && crate::bytes_rw::is_total_read_expr(a);
        if c.ordered_forwarder
            || trivial(a)
            || sinks
            || leading == Some(k)
            || (almide_ir::speculation::is_speculation_safe(a) && once)
        {
            env.insert(*pv, IrExpr { ty: pty.clone(), ..a.clone() });
        } else {
            let info = c.infos[k].clone();
            let fresh = vt.alloc(info.name, pty.clone(), Mutability::Let, info.span);
            env.insert(*pv, IrExpr { kind: IrExprKind::Var { id: fresh }, ty: pty.clone(), span: None, def_id: None });
            stmts.push(IrStmt {
                kind: IrStmtKind::Bind { var: fresh, mutability: Mutability::Let, ty: pty.clone(), value: a.clone() },
                span,
            });
        }
    }
    match instantiate(&c.body, &mut env, vt) {
        IrExpr { kind: IrExprKind::Block { stmts: inner, expr: Some(tail) }, .. } => {
            stmts.extend(inner);
            (stmts, *tail)
        }
        body => (stmts, body),
    }
}

fn inline_site(c: &Callee, args: &[IrExpr], site: &IrExpr, vt: &mut VarTable) -> IrExpr {
    let (stmts, tail) = inline_parts(c, args, site.span, vt);
    let tail = IrExpr { ty: site.ty.clone(), ..tail };
    if stmts.is_empty() {
        return IrExpr { span: site.span, ..tail };
    }
    IrExpr {
        kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) },
        ty: site.ty.clone(),
        span: site.span,
        def_id: None,
    }
}

struct Rewriter<'a> {
    callees: &'a HashMap<String, Callee>,
    cross: &'a HashMap<String, Callee>,
    this: &'a str,
    vt: &'a mut VarTable,
    changed: bool,
    readers_only: bool,
}

impl Rewriter<'_> {
    fn admit(&self, e: &IrExpr) -> Option<(Callee, Vec<IrExpr>)> {
        let (c, args) = match &e.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, args } => {
                if name.as_str() == self.this {
                    return None;
                }
                let c = self.callees.get(name.as_str())?;
                if c.writer.is_some() || c.reader {
                    return None;
                }
                (c, args)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Module { module, func, .. }, args } => {
                let c = self.cross.get(&format!("{}.{}", module.as_str(), func.as_str()))?;
                if c.writer.is_some() || c.reader {
                    return None;
                }
                let mut c = c.clone();
                Respan(e.span).visit_expr_mut(&mut c.body);
                return self.args_fit(&c, args).then(|| (c, args.clone()));
            }
            _ => return None,
        };
        if !self.args_fit(c, args) {
            return None;
        }
        Some((c.clone(), args.clone()))
    }

    fn args_fit(&self, c: &Callee, args: &[IrExpr]) -> bool {
        if args.len() != c.params.len() {
            return false;
        }
        if c.ordered_forwarder {
            return args.iter().any(|a| {
                matches!(&a.ty, Ty::Applied(almide_types::types::constructor::TypeConstructorId::List, _))
                    && matches!(&a.kind, IrExprKind::Call { .. })
            }) && c.params.iter().zip(args).all(|((_, ty), a)| *ty == a.ty);
        }
        c.params.iter().zip(args).all(|((_, pty), a)| {
            if is_byte_view(pty) {
                is_byte_view_var(a)
            } else {
                is_scalar(&a.ty) || (records::is_record(pty) && a.ty == *pty)
            }
        })
    }

    fn splice_binds(&mut self, stmts: &mut Vec<IrStmt>) {
        let mut out = Vec::with_capacity(stmts.len());
        for st in std::mem::take(stmts) {
            if let IrStmtKind::Bind { var, mutability, ty, value } = &st.kind
                && let Some((c, args)) = self.admit(value)
            {
                let (pre, tail) = inline_parts(&c, &args, value.span, self.vt);
                out.extend(pre);
                out.push(IrStmt {
                    kind: IrStmtKind::Bind { var: *var, mutability: *mutability, ty: ty.clone(), value: IrExpr { span: value.span, ty: value.ty.clone(), ..tail } },
                    span: st.span,
                });
                self.changed = true;
                continue;
            }
            out.push(st);
        }
        *stmts = out;
    }

    fn expr(&mut self, e: &mut IrExpr) {
        if self.readers_only {
            almide_ir::visit_mut::walk_expr_mut(self, e);
            self.changed |= self.reader_site(e);
            return;
        }
        if let IrExprKind::Block { stmts, expr } = &mut e.kind {
            self.splice_writers(stmts, expr.as_deref());
            self.splice_binds(stmts);
        }
        almide_ir::visit_mut::walk_expr_mut(self, e);
        let Some((c, args)) = self.admit(e) else { return };
        *e = inline_site(&c, &args, e, self.vt);
        self.changed = true;
    }
}

struct Respan(Option<almide_ir::Span>);

impl almide_ir::visit_mut::IrMutVisitor for Respan {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        e.span = self.0;
        almide_ir::visit_mut::walk_expr_mut(self, e);
    }
}

impl almide_ir::visit_mut::IrMutVisitor for Rewriter<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        self.expr(e);
    }
}

fn never_inlined(f: &IrFunction, copies: usize, shadowed: &HashSet<String>) -> bool {
    let name = f.name.as_str();
    f.is_effect
        || f.is_test
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
        || name == "main"
        || f.is_scoped_fn()
        || f.is_scoped_block_entry()
        || copies != 1
        || shadowed.contains(name)
}

fn callees_of(
    fns: &[IrFunction],
    shadowed: &HashSet<String>,
    vt: &VarTable,
    module: Option<&str>,
) -> HashMap<String, Callee> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for f in fns {
        *count.entry(f.name.as_str()).or_default() += 1;
    }
    let names: HashSet<String> =
        fns.iter().map(|f| f.name.as_str().to_string()).filter(|n| count[n.as_str()] == 1).collect();
    let mut out = HashMap::new();
    for f in fns {
        let name = f.name.as_str();
        if never_inlined(f, count[name], shadowed) {
            continue;
        }
        if module == Some("bytes") && name == "__cut" {
            continue;
        }
        if let Some(m) = module
            && !calls_itself(&f.body, name)
            && let Some((k, body)) = writer_body(f, &names, m, fns)
        {
            let params = f.params.iter().map(|p| (p.var, p.ty.clone())).collect();
            let infos = f.params.iter().map(|p| vt.get(p.var).clone()).collect();
            out.insert(
                name.to_string(),
                Callee { params, infos, body, portable: true, ordered_forwarder: false, writer: Some(k), reader: false },
            );
            continue;
        }
        if let Some(m) = module
            && !calls_itself(&f.body, name)
            && let Some(body) = reader_body(f, &names, m, fns)
        {
            let params = f.params.iter().map(|p| (p.var, p.ty.clone())).collect();
            let infos = f.params.iter().map(|p| vt.get(p.var).clone()).collect();
            out.insert(name.to_string(), Callee { params, infos, body, portable: true, ordered_forwarder: false, writer: None, reader: true });
            continue;
        }
        if let Some(m) = module
            && !calls_itself(&f.body, name)
            && let Some(body) = strict_reader_body(f, &names, m, fns)
        {
            let params = f.params.iter().map(|p| (p.var, p.ty.clone())).collect();
            let infos = f.params.iter().map(|p| vt.get(p.var).clone()).collect();
            out.insert(name.to_string(), Callee { params, infos, body, portable: true, ordered_forwarder: false, writer: None, reader: false });
            continue;
        }
        if !is_scalar(&f.ret_ty) {
            continue;
        }
        let ordered_forwarder = f.params.iter().any(|p| {
            matches!(&p.ty, Ty::Applied(almide_types::types::constructor::TypeConstructorId::List, _))
        }) && is_ordered_forwarder(&f.body, f.params.iter().map(|p| p.var));
        if !f.params.iter().all(|p| (ordered_forwarder || is_scalar(&p.ty) || is_byte_view(&p.ty)) && !p.is_mut)
            || calls_itself(&f.body, name)
        {
            continue;
        }
        let size = if ordered_forwarder {
            1 + f.params.len()
        } else {
            let Some(size) = admissible_size(&f.body, &names) else { continue };
            size
        };
        if size > MAX_SIZE {
            continue;
        }
        let pvars: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
        let tree = is_call_tree(&f.body)
            && module.is_some_and(|m| is_portable(&f.body, &format!("{m}.{name}"), &pvars));
        if has_scalar_module_call(&f.body) && !is_forwarder(&f.body, &pvars) && !tree {
            continue;
        }
        let params = f.params.iter().map(|p| (p.var, p.ty.clone())).collect();
        let infos = f.params.iter().map(|p| vt.get(p.var).clone()).collect();
        let portable = module.is_some_and(|m| is_portable(&f.body, &format!("{m}.{name}"), &pvars));
        out.insert(name.to_string(), Callee { params, infos, body: f.body.clone(), portable, ordered_forwarder, writer: None, reader: false });
    }
    out
}

fn record_callees(fns: &[IrFunction], shadowed: &HashSet<String>, vt: &VarTable, module: Option<&str>, records: &Records) -> HashMap<String, Callee> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for f in fns {
        *count.entry(f.name.as_str()).or_default() += 1;
    }
    let names: HashSet<String> = count.iter().filter(|(_, n)| **n == 1).map(|(f, _)| f.to_string()).collect();
    fns.iter()
        .filter(|f| {
            let name = f.name.as_str();
            !never_inlined(f, count[name], shadowed) && !calls_itself(&f.body, name) && records::is_record_helper(f, &names, records)
        })
        .map(|f| {
            let name = f.name.as_str();
            let vars: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
            let callee = Callee {
                params: f.params.iter().map(|p| (p.var, p.ty.clone())).collect(),
                infos: f.params.iter().map(|p| vt.get(p.var).clone()).collect(),
                body: f.body.clone(),
                portable: module.is_some_and(|m| is_portable(&f.body, &format!("{m}.{name}"), &vars)),
                ordered_forwarder: false,
                writer: None,
                reader: false,
            };
            (name.to_string(), callee)
        })
        .collect()
}

pub(crate) fn inline_record_helpers(ir: &IrProgram) -> Option<IrProgram> {
    let records = Records::of(ir);
    if records.none() || crate::fuel::program_has_regions(ir) || almide_base::env::flag("ALMIDE_INLINE_OFF") {
        return None;
    }
    let entry_names: HashSet<String> = ir.functions.iter().map(|f| f.name.as_str().to_string()).collect();
    let helps = |fns: &[IrFunction], shadowed: &HashSet<String>, vt: &VarTable, module: Option<&str>| {
        !record_callees(fns, shadowed, vt, module, &records).is_empty()
    };
    if !helps(&ir.functions, &HashSet::new(), &ir.var_table, None)
        && !ir.modules.iter().any(|m| helps(&m.functions, &entry_names, &m.var_table, Some(m.name.as_str())))
    {
        return None;
    }
    let mut out = ir.clone();
    let mut any = false;
    for _ in 0..RECORD_ROUNDS {
        let mut cross: HashMap<String, Callee> = HashMap::new();
        for m in &out.modules {
            let mname = m.name.as_str();
            let callees = record_callees(&m.functions, &entry_names, &m.var_table, Some(mname), &records);
            cross.extend(callees.into_iter().filter(|(_, c)| c.portable).map(|(f, c)| (format!("{mname}.{f}"), c)));
        }
        let callees = record_callees(&out.functions, &HashSet::new(), &out.var_table, None, &records);
        let mut changed = rewrite_space(&mut out.functions, &callees, &cross, &mut out.var_table, false);
        for m in out.modules.iter_mut() {
            let callees = record_callees(&m.functions, &entry_names, &m.var_table, Some(m.name.as_str()), &records);
            changed |= rewrite_space(&mut m.functions, &callees, &cross, &mut m.var_table, false);
        }
        any |= changed;
        if !changed {
            break;
        }
    }
    any.then_some(out)
}

fn linked_surfaces(impl_fn: &str) -> Vec<&'static str> {
    if !crate::whitelist::registry_impl_admitted(impl_fn) {
        return Vec::new();
    }
    almide_types::self_host_registry::self_host_runtime()
        .iter()
        .flat_map(|(_, maps)| maps.iter())
        .filter(|(f, _)| *f == impl_fn)
        .map(|(_, surface)| *surface)
        .collect()
}

fn add_linked_surfaces(cross: &mut HashMap<String, Callee>, linked: Vec<(&'static str, String, Callee)>, ir: &IrProgram) {
    for (surface, impl_fn, c) in linked {
        let Some((module, func)) = surface.split_once('.') else { continue };
        let spelled = ir
            .modules
            .iter()
            .any(|m| m.name.as_str() == module && m.functions.iter().any(|f| f.name.as_str() == func));
        let defs = ir.modules.iter().flat_map(|m| m.functions.iter()).filter(|f| f.name.as_str() == impl_fn).count();
        if spelled || defs != 1 || cross.contains_key(surface) {
            continue;
        }
        cross.insert(surface.to_string(), c);
    }
}

pub(crate) fn inline_small_scalar_calls(ir: &IrProgram) -> Option<IrProgram> {
    if crate::fuel::program_has_regions(ir) {
        return None;
    }
    if almide_base::env::flag("ALMIDE_INLINE_OFF") {
        return None;
    }
    let entry_names: HashSet<String> = ir.functions.iter().map(|f| f.name.as_str().to_string()).collect();
    let mut out = ir.clone();
    let mut any = false;
    for _ in 0..ROUNDS {
        let mut changed = false;
        let mut cross: HashMap<String, Callee> = HashMap::new();
        let mut linked: Vec<(&'static str, String, Callee)> = Vec::new();
        for m in &out.modules {
            let mname = m.name.as_str();
            for (name, c) in callees_of(&m.functions, &entry_names, &m.var_table, Some(mname)) {
                if c.portable {
                    for surface in linked_surfaces(&name) {
                        linked.push((surface, name.clone(), c.clone()));
                    }
                    cross.insert(format!("{mname}.{name}"), c);
                }
            }
        }
        add_linked_surfaces(&mut cross, linked, &out);
        let callees = callees_of(&out.functions, &HashSet::new(), &out.var_table, None);
        changed |= rewrite_space(&mut out.functions, &callees, &cross, &mut out.var_table, false);
        for m in out.modules.iter_mut() {
            let callees = callees_of(&m.functions, &entry_names, &m.var_table, Some(m.name.as_str()));
            changed |= rewrite_space(&mut m.functions, &callees, &cross, &mut m.var_table, false);
        }
        any |= changed;
        if !changed {
            break;
        }
    }
    any.then_some(out)
}

pub(crate) fn inline_checked_readers(ir: &IrProgram) -> Option<IrProgram> {
    if crate::fuel::program_has_regions(ir) || almide_base::env::flag("ALMIDE_INLINE_OFF") {
        return None;
    }
    let entry_names: HashSet<String> = ir.functions.iter().map(|f| f.name.as_str().to_string()).collect();
    let readers = |c: HashMap<String, Callee>| -> HashMap<String, Callee> { c.into_iter().filter(|(_, c)| c.reader).collect() };
    let mut cross: HashMap<String, Callee> = HashMap::new();
    for m in &ir.modules {
        let mname = m.name.as_str();
        for (name, c) in readers(callees_of(&m.functions, &entry_names, &m.var_table, Some(mname))) {
            cross.insert(format!("{mname}.{name}"), c);
        }
    }
    if cross.is_empty() {
        return None;
    }
    let mut out = ir.clone();
    let mut changed = rewrite_space(&mut out.functions, &HashMap::new(), &cross, &mut out.var_table, true);
    for m in out.modules.iter_mut() {
        let callees = readers(callees_of(&m.functions, &entry_names, &m.var_table, Some(m.name.as_str())));
        changed |= rewrite_space(&mut m.functions, &callees, &cross, &mut m.var_table, true);
    }
    changed.then_some(out)
}

fn rewrite_space(
    fns: &mut [IrFunction],
    callees: &HashMap<String, Callee>,
    cross: &HashMap<String, Callee>,
    vt: &mut VarTable,
    readers_only: bool,
) -> bool {
    if callees.is_empty() && cross.is_empty() {
        return false;
    }
    let mut changed = false;
    for f in fns.iter_mut() {
        if f.is_scoped_fn() || f.is_scoped_block_entry() {
            continue;
        }
        let this = f.name.as_str().to_string();
        let mut r = Rewriter { callees, cross, this: &this, vt, changed: false, readers_only };
        let muts: Vec<VarId> = f.params.iter().filter(|p| p.is_mut).map(|p| p.var).collect();
        if !readers_only && !muts.is_empty() {
            r.splice_tail_writers(&mut f.body, &muts);
        }
        almide_ir::visit_mut::IrMutVisitor::visit_expr_mut(&mut r, &mut f.body);
        changed |= r.changed;
    }
    changed
}

