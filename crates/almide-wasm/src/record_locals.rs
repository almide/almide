use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, IrTypeDeclKind, Mutability, VarId, VarTable};
use almide_base::intern::Sym;
use almide_types::types::Ty;

const ROUNDS: usize = 4;
const REBUILDS: usize = 4;

pub(crate) struct Records {
    fields: HashMap<String, Option<Vec<(Sym, Ty)>>>,
}

impl Records {
    pub(crate) fn of(ir: &IrProgram) -> Self {
        let mut fields: HashMap<String, Option<Vec<(Sym, Ty)>>> = HashMap::new();
        for d in ir.type_decls.iter().chain(ir.modules.iter().flat_map(|m| m.type_decls.iter())) {
            let shape = match &d.kind {
                IrTypeDeclKind::Record { fields } if d.generics.as_ref().is_none_or(|g| g.is_empty()) => {
                    Some(fields.iter().map(|f| (f.name, f.ty.clone())).collect())
                }
                _ => None,
            };
            fields
                .entry(d.name.as_str().to_string())
                .and_modify(|seen| if *seen != shape { *seen = None })
                .or_insert(shape);
        }
        Self { fields }
    }

    pub(crate) fn none(&self) -> bool {
        !self.fields.values().flatten().any(|fs| fs.iter().all(|(_, t)| crate::inline_calls::is_scalar(t)))
    }

    pub(crate) fn declared(&self, ty: &Ty) -> Option<&[(Sym, Ty)]> {
        let Ty::Named(name, args) = ty else { return None };
        if !args.is_empty() {
            return None;
        }
        self.fields.get(name.as_str())?.as_deref()
    }

    pub(crate) fn all_scalar(&self, ty: &Ty) -> bool {
        self.declared(ty).is_some_and(|fs| fs.iter().all(|(_, t)| crate::inline_calls::is_scalar(t)))
    }

    pub(crate) fn spells_every_field(&self, ty: &Ty, given: &[(Sym, IrExpr)]) -> bool {
        self.declared(ty).is_some_and(|fs| {
            fs.len() == given.len()
                && fs.iter().all(|(n, t)| given.iter().filter(|(g, v)| g == n && v.ty == *t).count() == 1)
        })
    }

    fn splits(&self, value: &IrExpr) -> bool {
        let IrExprKind::Record { fields, .. } = &value.kind else { return false };
        self.spells_every_field(&value.ty, fields)
            && fields.iter().all(|(_, v)| crate::inline_calls::is_scalar(&v.ty) || self.splits(v))
    }
}

pub(crate) trait Forwards {
    fn by_field(&self, callee: &str, arg: usize) -> bool;
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Depth {
    branch: usize,
    repeat: usize,
}

#[derive(Default)]
struct Seen {
    at: Depth,
    reads: usize,
    whole: usize,
    refused: bool,
}

pub(crate) struct Scan<'a> {
    records: &'a Records,
    forwards: Option<&'a dyn Forwards>,
    seen: HashMap<VarId, Seen>,
    refused: HashSet<VarId>,
    bound: HashSet<VarId>,
    depth: Depth,
}

impl<'a> Scan<'a> {
    pub(crate) fn of(body: &IrExpr, records: &'a Records, params: &[VarId], forwards: Option<&'a dyn Forwards>) -> Self {
        let seen = params.iter().map(|v| (*v, Seen::default())).collect();
        let bound = params.iter().copied().collect();
        let mut scan = Scan { records, forwards, seen, refused: HashSet::new(), bound, depth: Depth::default() };
        scan.visit_expr(body);
        scan
    }

    pub(crate) fn chosen(&self) -> HashSet<VarId> {
        let keep = |v: &VarId, s: &Seen| !s.refused && !self.refused.contains(v) && (s.whole == 0 || (s.reads > 0 && s.whole <= REBUILDS));
        self.seen.iter().filter(|(v, s)| keep(v, s)).map(|(v, _)| *v).collect()
    }

    fn whole(&mut self, v: VarId) {
        let now = self.depth;
        if let Some(s) = self.seen.get_mut(&v) {
            s.whole += 1;
            s.refused |= now.repeat != s.at.repeat || now.branch <= s.at.branch;
        }
    }

    fn branch(&mut self, e: &IrExpr) {
        self.depth.branch += 1;
        self.visit_expr(e);
        self.depth.branch -= 1;
    }

    fn repeat(&mut self, body: &[IrStmt]) {
        self.depth.repeat += 1;
        for s in body {
            self.visit_stmt(s);
        }
        self.depth.repeat -= 1;
    }

    fn call(&mut self, name: &str, args: &[IrExpr]) {
        for (k, a) in args.iter().enumerate() {
            match (&a.kind, self.forwards) {
                (IrExprKind::Var { id }, Some(f)) if f.by_field(name, k) => {
                    if let Some(s) = self.seen.get_mut(id) {
                        s.reads += 1;
                    }
                }
                _ => self.visit_expr(a),
            }
        }
    }
}

struct Named<'s>(&'s mut HashSet<VarId>);

impl IrVisitor for Named<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } => {
                self.0.insert(*id);
            }
            IrExprKind::ClosureCreate { captures, .. } => self.0.extend(captures.iter().map(|(v, _)| *v)),
            _ => walk_expr(self, e),
        }
    }
}

impl IrVisitor for Scan<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Member { object, .. } if matches!(object.kind, IrExprKind::Var { .. }) => {
                if let IrExprKind::Var { id } = object.kind
                    && let Some(s) = self.seen.get_mut(&id)
                {
                    s.reads += 1;
                }
            }
            IrExprKind::Var { id } => self.whole(*id),
            IrExprKind::SpreadRecord { base, fields } if matches!(base.kind, IrExprKind::Var { .. }) && base.ty == e.ty => {
                if let IrExprKind::Var { id } = base.kind
                    && let Some(s) = self.seen.get_mut(&id)
                {
                    s.reads += 1;
                }
                fields.iter().for_each(|(_, v)| self.visit_expr(v));
            }
            IrExprKind::ClosureCreate { .. } | IrExprKind::Lambda { .. } | IrExprKind::Fan { .. } => {
                Named(&mut self.refused).visit_expr(e);
                walk_expr(self, e);
            }
            IrExprKind::If { cond, then, else_ } => {
                self.visit_expr(cond);
                self.branch(then);
                self.branch(else_);
            }
            IrExprKind::Match { subject, arms } => {
                self.visit_expr(subject);
                self.depth.branch += 1;
                for a in arms {
                    a.guard.iter().for_each(|g| self.visit_expr(g));
                    self.visit_expr(&a.body);
                }
                self.depth.branch -= 1;
            }
            IrExprKind::While { cond, body } => {
                self.depth.repeat += 1;
                self.visit_expr(cond);
                self.depth.repeat -= 1;
                self.repeat(body);
            }
            IrExprKind::ForIn { iterable, body, .. } => {
                self.visit_expr(iterable);
                self.repeat(body);
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, args } => self.call(name.as_str(), args),
            _ => walk_expr(self, e),
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Bind { var, mutability, ty, value } => {
                if !self.bound.insert(*var) {
                    self.refused.insert(*var);
                } else if *mutability == Mutability::Let && *ty == value.ty && self.records.splits(value) {
                    self.seen.insert(*var, Seen { at: self.depth, ..Seen::default() });
                }
            }
            IrStmtKind::Assign { var: v, .. }
            | IrStmtKind::FieldAssign { target: v, .. }
            | IrStmtKind::IndexAssign { target: v, .. }
            | IrStmtKind::MapInsert { target: v, .. }
            | IrStmtKind::ListSwap { target: v, .. }
            | IrStmtKind::ListReverse { target: v, .. }
            | IrStmtKind::ListRotateLeft { target: v, .. }
            | IrStmtKind::RcInc { var: v }
            | IrStmtKind::RcDec { var: v } => {
                self.refused.insert(*v);
            }
            IrStmtKind::ListCopySlice { dst, src, .. } => self.refused.extend([*dst, *src]),
            IrStmtKind::BindDestructure { .. }
            | IrStmtKind::Guard { .. }
            | IrStmtKind::Expr { .. }
            | IrStmtKind::Comment { .. } => {}
        }
        walk_stmt(self, s);
    }
}

type Whole = HashMap<VarId, (Ty, Vec<(Sym, Ty)>)>;

pub(crate) struct Split<'a> {
    chosen: HashSet<VarId>,
    parts: HashMap<(VarId, Sym), VarId>,
    whole: Whole,
    vars: &'a mut VarTable,
}

impl<'a> Split<'a> {
    pub(crate) fn with_parts(parts: HashMap<(VarId, Sym), VarId>, whole: Whole, vars: &'a mut VarTable) -> Self {
        Self { chosen: HashSet::new(), parts, whole, vars }
    }

    fn stmts(&mut self, stmts: &mut Vec<IrStmt>) {
        let is_split = |s: &IrStmt| matches!(&s.kind, IrStmtKind::Bind { var, .. } if self.chosen.contains(var));
        if !stmts.iter().any(is_split) {
            return;
        }
        let mut out = Vec::with_capacity(stmts.len() + 1);
        for s in std::mem::take(stmts) {
            let span = s.span;
            match s.kind {
                IrStmtKind::Bind { var, value: IrExpr { kind: IrExprKind::Record { fields, .. }, ty: whole, .. }, .. }
                    if self.chosen.contains(&var) =>
                {
                    self.whole.insert(var, (whole, fields.iter().map(|(n, v)| (*n, v.ty.clone())).collect()));
                    for (field, value) in fields {
                        let part = self.vars.alloc_like(var, value.ty.clone(), Mutability::Let);
                        self.parts.insert((var, field), part);
                        let ty = value.ty.clone();
                        out.push(IrStmt { kind: IrStmtKind::Bind { var: part, mutability: Mutability::Let, ty, value }, span });
                    }
                }
                kind => out.push(IrStmt { kind, span }),
            }
        }
        *stmts = out;
    }

    fn rebuilt(&self, v: VarId) -> Option<IrExprKind> {
        let (ty, fields) = self.whole.get(&v)?;
        let Ty::Named(name, _) = ty else { return None };
        let part = |n: &Sym, t: &Ty| IrExpr { kind: IrExprKind::Var { id: self.parts[&(v, *n)] }, ty: t.clone(), span: None, def_id: None };
        Some(IrExprKind::Record { name: Some(*name), fields: fields.iter().map(|(n, t)| (*n, part(n, t))).collect() })
    }
}

impl IrMutVisitor for Split<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Block { stmts, .. } => self.stmts(stmts),
            IrExprKind::While { body, .. } | IrExprKind::ForIn { body, .. } => self.stmts(body),
            IrExprKind::Member { object, field } => {
                if let IrExprKind::Var { id } = object.kind
                    && let Some(&part) = self.parts.get(&(id, *field))
                {
                    e.kind = IrExprKind::Var { id: part };
                    return;
                }
            }
            IrExprKind::SpreadRecord { base, fields } => {
                if let IrExprKind::Var { id } = base.kind
                    && let Some(IrExprKind::Record { name, fields: kept }) = self.rebuilt(id)
                {
                    let mut given = std::mem::take(fields);
                    given.iter_mut().for_each(|(_, v)| self.visit_expr_mut(v));
                    let rest: Vec<_> = kept.into_iter().filter(|(n, _)| given.iter().all(|(g, _)| g != n)).collect();
                    given.extend(rest);
                    e.kind = IrExprKind::Record { name, fields: given };
                    return;
                }
            }
            IrExprKind::Var { id } => {
                if let Some(kind) = self.rebuilt(*id) {
                    e.kind = kind;
                }
                return;
            }
            _ => {}
        }
        walk_expr_mut(self, e);
    }
}

struct Open;

impl Open {
    fn stmts(stmts: &mut Vec<IrStmt>) {
        let opens = |s: &IrStmt| {
            matches!(&s.kind, IrStmtKind::Bind { value: IrExpr { kind: IrExprKind::Block { stmts, expr: Some(tail) }, .. }, .. }
                if matches!(tail.kind, IrExprKind::Record { .. }) && stmts.iter().all(|s| matches!(s.kind, IrStmtKind::Bind { .. })))
        };
        while let Some(k) = stmts.iter().position(opens) {
            let IrStmtKind::Bind { value, .. } = &mut stmts[k].kind else { return };
            let IrExprKind::Block { stmts: inner, expr: Some(tail) } = std::mem::take(value).kind else { return };
            *value = *tail;
            stmts.splice(k..k, inner);
        }
    }
}

impl IrMutVisitor for Open {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        if let IrExprKind::Block { stmts, .. } | IrExprKind::While { body: stmts, .. } | IrExprKind::ForIn { body: stmts, .. } = &mut e.kind {
            Self::stmts(stmts);
        }
    }
}

fn split_body(body: &mut IrExpr, vars: &mut VarTable, records: &Records) -> bool {
    let mut changed = false;
    for _ in 0..ROUNDS {
        Open.visit_expr_mut(body);
        let chosen = Scan::of(body, records, &[], None).chosen();
        if chosen.is_empty() {
            break;
        }
        Split { chosen, parts: HashMap::new(), whole: HashMap::new(), vars }.visit_expr_mut(body);
        changed = true;
    }
    changed
}

struct Builds<'a> {
    records: &'a Records,
    found: bool,
}

impl IrVisitor for Builds<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.found = self.found || self.records.splits(e);
        if !self.found {
            walk_expr(self, e);
        }
    }
}

fn builds_a_splittable_record(ir: &IrProgram, records: &Records) -> bool {
    let mut seen = Builds { records, found: false };
    let bodies = ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter())).map(|f| &f.body);
    for body in bodies {
        seen.visit_expr(body);
    }
    seen.found
}

pub(crate) fn keep_records_in_locals(ir: &IrProgram) -> Option<IrProgram> {
    let records = Records::of(ir);
    if records.none() || !builds_a_splittable_record(ir, &records) || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let mut out = ir.clone();
    let mut changed = false;
    for f in &mut out.functions {
        changed |= split_body(&mut f.body, &mut out.var_table, &records);
    }
    for m in &mut out.modules {
        for f in &mut m.functions {
            changed |= split_body(&mut f.body, &mut m.var_table, &records);
        }
    }
    changed.then_some(out)
}
