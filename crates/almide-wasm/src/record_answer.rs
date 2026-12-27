use std::collections::{BTreeSet, HashMap};

use almide_base::intern::{sym, Sym};
use almide_ir::speculation::is_speculation_safe;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_pattern_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrPattern, IrProgram, IrStmt, IrStmtKind, IrVisibility, VarId, VarTable};
use almide_types::types::Ty;

use crate::record_locals::Records;

type Wanted = BTreeSet<(String, String)>;

fn worker_name(f: &str, field: &str) -> String {
    format!("__answer_{field}_{f}")
}

struct Ask<'a> {
    fns: &'a HashMap<String, &'a IrFunction>,
    records: &'a Records,
    taken: &'a HashMap<&'a str, usize>,
}

impl Ask<'_> {
    fn field_of(&self, f: &str, field: Sym) -> Option<Ty> {
        if self.taken.contains_key(worker_name(f, field.as_str()).as_str()) {
            return None;
        }
        let ret = &self.fns.get(f)?.ret_ty;
        let ty = self.records.declared(ret)?.iter().find(|(n, _)| *n == field).map(|(_, t)| t)?;
        matches!(ty, Ty::Int | Ty::Float | Ty::Bool).then(|| ty.clone())
    }

    fn droppable(&self, e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Record { fields, .. } => fields.iter().all(|(_, v)| self.droppable(v)),
            _ => is_speculation_safe(e),
        }
    }

    fn only(&self, e: &IrExpr, field: Sym, ty: &Ty, asked: &mut Wanted, spared: &mut bool) -> Option<IrExpr> {
        let mut again = |x: &IrExpr| self.only(x, field, ty, asked, spared).map(Box::new);
        let kind = match &e.kind {
            _ if crate::read_group::never_returns(e) => return Some(e.clone()),
            IrExprKind::Record { fields, .. } => {
                let (_, kept) = fields.iter().find(|(n, _)| *n == field)?;
                if fields.iter().any(|(n, v)| *n != field && !self.droppable(v)) {
                    return None;
                }
                *spared = true;
                return Some(kept.clone());
            }
            IrExprKind::Block { stmts, expr: Some(tail) } => IrExprKind::Block { stmts: stmts.clone(), expr: Some(again(tail)?) },
            IrExprKind::If { cond, then, else_ } => IrExprKind::If { cond: cond.clone(), then: again(then)?, else_: again(else_)? },
            IrExprKind::Match { subject, arms } => {
                let mut arms = arms.clone();
                for a in &mut arms {
                    a.body = *again(&a.body)?;
                }
                IrExprKind::Match { subject: subject.clone(), arms }
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, type_args } if self.field_of(name.as_str(), field).as_ref() == Some(ty) => {
                asked.insert((name.as_str().to_string(), field.as_str().to_string()));
                *spared = true;
                let target = CallTarget::Named { name: sym(&worker_name(name.as_str(), field.as_str())) };
                IrExprKind::Call { target, args: args.clone(), type_args: type_args.clone() }
            }
            IrExprKind::Var { .. } => IrExprKind::Member { object: Box::new(e.clone()), field },
            _ => return None,
        };
        Some(IrExpr { kind, ty: ty.clone(), span: e.span, def_id: None })
    }
}

struct Plain(bool);

impl IrVisitor for Plain {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.0 &= matches!(
            e.kind,
            IrExprKind::LitInt { .. }
                | IrExprKind::LitFloat { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::LitStr { .. }
                | IrExprKind::Unit
                | IrExprKind::Var { .. }
                | IrExprKind::BinOp { .. }
                | IrExprKind::UnOp { .. }
                | IrExprKind::If { .. }
                | IrExprKind::Match { .. }
                | IrExprKind::Block { .. }
                | IrExprKind::While { .. }
                | IrExprKind::Call { .. }
                | IrExprKind::Member { .. }
                | IrExprKind::Record { .. }
                | IrExprKind::OptionSome { .. }
                | IrExprKind::OptionNone
        );
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.0 &= matches!(s.kind, IrStmtKind::Bind { .. } | IrStmtKind::Assign { .. } | IrStmtKind::Expr { .. });
        walk_stmt(self, s);
    }
}

struct Rename<'a> {
    vars: &'a mut VarTable,
    to: HashMap<VarId, VarId>,
}

impl Rename<'_> {
    fn bound(&mut self, v: &mut VarId) {
        let info = self.vars.get(*v).clone();
        let fresh = self.vars.alloc_like(*v, info.ty, info.mutability);
        self.to.insert(*v, fresh);
        *v = fresh;
    }
}

impl IrMutVisitor for Rename<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if let IrExprKind::Var { id } = &mut e.kind
            && let Some(to) = self.to.get(id)
        {
            *id = *to;
        }
        walk_expr_mut(self, e);
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
        match &mut s.kind {
            IrStmtKind::Bind { var, .. } => self.bound(var),
            IrStmtKind::Assign { var, .. } => *var = self.to.get(var).copied().unwrap_or(*var),
            _ => {}
        }
    }

    fn visit_pattern_mut(&mut self, p: &mut IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.bound(var);
        }
        walk_pattern_mut(self, p);
    }
}

struct Sites<'a> {
    ask: &'a Ask<'a>,
    found: Wanted,
}

impl IrVisitor for Sites<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let Some((name, field)) = asked_field(e)
            && self.ask.field_of(name.as_str(), field).as_ref() == Some(&e.ty)
        {
            self.found.insert((name.as_str().to_string(), field.as_str().to_string()));
        }
        walk_expr(self, e);
    }
}

fn asked_field(e: &IrExpr) -> Option<(Sym, Sym)> {
    let IrExprKind::Member { object, field } = &e.kind else { return None };
    match &object.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, .. } => Some((*name, *field)),
        _ => None,
    }
}

struct Redirect<'a>(&'a Wanted);

impl IrMutVisitor for Redirect<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let Some((name, field)) = asked_field(e) else { return };
        if !self.0.contains(&(name.as_str().to_string(), field.as_str().to_string())) {
            return;
        }
        let ty = e.ty.clone();
        let IrExprKind::Member { object, .. } = std::mem::take(e).kind else { return };
        let IrExpr { kind: IrExprKind::Call { args, type_args, .. }, span, .. } = *object else { return };
        let target = CallTarget::Named { name: sym(&worker_name(name.as_str(), field.as_str())) };
        *e = IrExpr { kind: IrExprKind::Call { target, args, type_args }, ty, span, def_id: None };
    }
}

fn settle(ask: &Ask<'_>, first: Wanted) -> HashMap<(String, String), (IrExpr, Ty, Wanted)> {
    let mut made: HashMap<(String, String), (IrExpr, Ty, Wanted)> = HashMap::new();
    let mut refused = Wanted::new();
    let mut todo: Vec<(String, String)> = first.into_iter().collect();
    while let Some(key) = todo.pop() {
        if made.contains_key(&key) || refused.contains(&key) {
            continue;
        }
        let field = sym(&key.1);
        let (mut asked, mut spared) = (Wanted::new(), false);
        let body = ask.field_of(&key.0, field).and_then(|ty| Some((ask.only(&ask.fns[&key.0].body, field, &ty, &mut asked, &mut spared)?, ty)));
        match body.filter(|_| spared) {
            Some((body, ty)) => {
                todo.extend(asked.iter().cloned());
                made.insert(key, (body, ty, asked));
            }
            None => {
                refused.insert(key);
            }
        }
    }
    loop {
        let broken: Vec<_> = made.iter().filter(|(_, (_, _, asked))| asked.iter().any(|a| !made.contains_key(a))).map(|(k, _)| k.clone()).collect();
        if broken.is_empty() {
            return made;
        }
        for k in broken {
            made.remove(&k);
        }
    }
}

pub(crate) fn answer_one_field(ir: &IrProgram) -> Option<IrProgram> {
    let records = Records::of(ir);
    if records.none() || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let mut copies: HashMap<&str, usize> = HashMap::new();
    for f in &ir.functions {
        *copies.entry(f.name.as_str()).or_default() += 1;
    }
    let plain = |f: &IrFunction| {
        let mut p = Plain(true);
        p.visit_expr(&f.body);
        p.0
    };
    let fns: HashMap<String, &IrFunction> = ir
        .functions
        .iter()
        .filter(|f| crate::record_params::eligible(f) && copies[f.name.as_str()] == 1 && records.declared(&f.ret_ty).is_some())
        .filter(|f| f.params.iter().all(|p| !p.is_mut) && f.mutated_params.is_empty() && plain(f))
        .map(|f| (f.name.as_str().to_string(), f))
        .collect();
    let ask = Ask { fns: &fns, records: &records, taken: &copies };
    let mut sites = Sites { ask: &ask, found: Wanted::new() };
    ir.functions.iter().for_each(|f| sites.visit_expr(&f.body));
    let mut made: Vec<_> = settle(&ask, sites.found).into_iter().collect();
    if made.is_empty() {
        return None;
    }
    made.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = ir.clone();
    let names: Wanted = made.iter().map(|(k, _)| k.clone()).collect();
    for ((name, field), (body, ty, _)) in made {
        let mut w = IrFunction { body, ret_ty: ty, ..fns[&name].clone() };
        w.name = sym(&worker_name(&name, &field));
        w.visibility = IrVisibility::Private;
        w.def_id = None;
        w.doc = None;
        let mut rename = Rename { vars: &mut out.var_table, to: HashMap::new() };
        w.params.iter_mut().for_each(|p| rename.bound(&mut p.var));
        rename.visit_expr_mut(&mut w.body);
        out.functions.push(w);
    }
    let mut redirect = Redirect(&names);
    out.functions.iter_mut().for_each(|f| redirect.visit_expr_mut(&mut f.body));
    Some(out)
}
