use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_pattern_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrPattern, IrProgram, IrStmt, IrStmtKind, Mutability, VarId,
    VarTable,
};
use almide_types::types::{Ty, TypeConstructorId};

const MAX_NODES: usize = 200;

const CALLER_BUDGET: usize = 1000;

struct Callee {
    params: Vec<(VarId, Ty, bool)>,
    old: IrExpr,
    value: bool,
    binds: Vec<VarId>,
    nodes: usize,
}

struct Admit<'a> {
    me: &'a str,
    nodes: usize,
    binds: Vec<VarId>,
    ok: bool,
}

impl IrVisitor for Admit<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.nodes += 1;
        match &e.kind {
            IrExprKind::Try { .. }
            | IrExprKind::Unwrap { .. }
            | IrExprKind::TailCall { .. }
            | IrExprKind::Lambda { .. }
            | IrExprKind::ClosureCreate { .. }
            | IrExprKind::EnvLoad { .. }
            | IrExprKind::IterChain { .. }
            | IrExprKind::InlineRust { .. }
            | IrExprKind::RenderedCall { .. }
            | IrExprKind::Fan { .. }
            | IrExprKind::Hole
            | IrExprKind::Todo { .. } => self.ok = false,
            IrExprKind::Call { target: CallTarget::Named { name }, .. } if name.as_str() == self.me => self.ok = false,
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.binds.push(*var);
                self.binds.extend(var_tuple.iter().flatten());
            }
            _ => {}
        }
        if self.ok {
            walk_expr(self, e);
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.nodes += 1;
        match &s.kind {
            IrStmtKind::Guard { .. } => self.ok = false,
            IrStmtKind::Bind { var, .. } => self.binds.push(*var),
            _ => {}
        }
        if self.ok {
            walk_stmt(self, s);
        }
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        match p {
            IrPattern::Bind { var, .. } | IrPattern::As { var, .. } => self.binds.push(*var),
            IrPattern::RecordPattern { fields, .. } if fields.iter().any(|f| f.pattern.is_none()) => self.ok = false,
            _ => {}
        }
        walk_pattern(self, p);
    }
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(&e.kind, IrExprKind::Var { id } if *id == v)
}

fn unit(kind: IrExprKind, like: &IrExpr) -> IrExpr {
    IrExpr { kind, ty: Ty::Unit, span: like.span, def_id: None }
}

pub(crate) fn unyield(e: &IrExpr, p: VarId, ty: &Ty, vars: &mut VarTable) -> Option<IrExpr> {
    Some(match &e.kind {
        IrExprKind::Var { id } if *id == p => unit(IrExprKind::Unit, e),
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let mut stmts = stmts.clone();
            let tail = match unyield(tail, p, ty, vars)? {
                IrExpr { kind: IrExprKind::Unit, .. } => None,
                IrExpr { kind: IrExprKind::Block { stmts: more, expr: None }, .. } => {
                    stmts.extend(more);
                    None
                }
                other => Some(Box::new(other)),
            };
            unit(IrExprKind::Block { stmts, expr: tail }, e)
        }
        IrExprKind::If { cond, then, else_ } => {
            let (then, else_) = (Box::new(unyield(then, p, ty, vars)?), Box::new(unyield(else_, p, ty, vars)?));
            unit(IrExprKind::If { cond: cond.clone(), then, else_ }, e)
        }
        IrExprKind::Match { subject, arms } => {
            let arms = arms
                .iter()
                .map(|a| Some(IrMatchArm { pattern: a.pattern.clone(), guard: a.guard.clone(), body: unyield(&a.body, p, ty, vars)? }))
                .collect::<Option<Vec<_>>>()?;
            unit(IrExprKind::Match { subject: subject.clone(), arms }, e)
        }
        _ if e.ty == *ty => {
            let t = vars.alloc_fresh("__mp_buf", ty.clone(), Mutability::Let, e.span);
            let read = IrExpr { kind: IrExprKind::Var { id: t }, ty: ty.clone(), span: e.span, def_id: None };
            let bind = IrStmtKind::Bind { var: t, mutability: Mutability::Let, ty: ty.clone(), value: e.clone() };
            let back = IrStmtKind::Assign { var: p, value: read };
            let stmts = vec![IrStmt { kind: bind, span: e.span }, IrStmt { kind: back, span: e.span }];
            unit(IrExprKind::Block { stmts, expr: None }, e)
        }
        _ => return None,
    })
}

fn callee_of(f: &IrFunction, vars: &mut VarTable) -> Option<Callee> {
    let name = f.name.as_str();
    if f.is_effect
        || f.is_test
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
        || !f.extern_attrs.is_empty()
        || !f.attrs.is_empty()
        || name == "main"
    {
        return None;
    }
    let mut muts = f.params.iter().filter(|p| p.is_mut);
    let (Some(p), None) = (muts.next(), muts.next()) else { return None };
    if !matches!(p.ty, Ty::Bytes | Ty::Applied(TypeConstructorId::List, _)) {
        return None;
    }
    let tuple_form = match &f.body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } => match (stmts.as_slice(), &tail.kind) {
            ([IrStmt { kind: IrStmtKind::Bind { var, value, .. }, .. }], IrExprKind::Tuple { elements }) => {
                match elements.as_slice() {
                    [r, b] if is_var(r, *var) && is_var(b, p.var) => Some(value),
                    _ => return None,
                }
            }
            _ => None,
        },
        _ => None,
    };
    let (old, value) = match tuple_form {
        Some(body) => (body.clone(), true),
        None if f.ret_ty == p.ty => (unyield(&f.body, p.var, &p.ty, vars)?, false),
        None => return None,
    };
    let mut admit = Admit { me: name, nodes: 0, binds: Vec::new(), ok: true };
    admit.visit_expr(&old);
    (admit.ok && admit.nodes <= MAX_NODES).then(|| Callee {
        params: f.params.iter().map(|q| (q.var, q.ty.clone(), q.is_mut)).collect(),
        old,
        value,
        binds: admit.binds,
        nodes: admit.nodes,
    })
}

struct Rename(HashMap<VarId, VarId>);

pub(crate) fn rename(e: &mut IrExpr, names: HashMap<VarId, VarId>) {
    Rename(names).visit_expr_mut(e);
}

impl Rename {
    fn id(&self, v: &mut VarId) {
        if let Some(to) = self.0.get(v) {
            *v = *to;
        }
    }
}

impl IrMutVisitor for Rename {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Var { id } => self.id(id),
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.id(var);
                var_tuple.iter_mut().flatten().for_each(|v| self.id(v));
            }
            _ => {}
        }
        walk_expr_mut(self, e);
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        match &mut s.kind {
            IrStmtKind::Bind { var, .. }
            | IrStmtKind::Assign { var, .. }
            | IrStmtKind::RcInc { var }
            | IrStmtKind::RcDec { var }
            | IrStmtKind::IndexAssign { target: var, .. }
            | IrStmtKind::MapInsert { target: var, .. }
            | IrStmtKind::FieldAssign { target: var, .. }
            | IrStmtKind::ListSwap { target: var, .. }
            | IrStmtKind::ListReverse { target: var, .. }
            | IrStmtKind::ListRotateLeft { target: var, .. } => self.id(var),
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.id(dst);
                self.id(src);
            }
            _ => {}
        }
        walk_stmt_mut(self, s);
    }

    fn visit_pattern_mut(&mut self, p: &mut IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.id(var);
        }
        walk_pattern_mut(self, p);
    }
}

fn read_after(rest: &[IrStmt], tail: Option<&IrExpr>, var: VarId) -> bool {
    struct Finder(VarId, bool);
    impl IrVisitor for Finder {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.1 |= is_var(e, self.0);
            if !self.1 {
                walk_expr(self, e);
            }
        }
    }
    let mut f = Finder(var, false);
    rest.iter().for_each(|s| f.visit_stmt(s));
    tail.into_iter().for_each(|e| f.visit_expr(e));
    f.1
}

fn inert(e: &IrExpr) -> bool {
    matches!(
        e.kind,
        IrExprKind::Var { .. }
            | IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
    )
}

struct Site<'s> {
    name: &'s str,
    args: &'s [IrExpr],
    buffer: VarId,
    temp: VarId,
    answer: Option<(VarId, Ty)>,
}

fn site_of<'s>(call: &'s IrStmt, back: &'s IrStmt) -> Option<Site<'s>> {
    let IrStmtKind::Assign { var: buffer, value: IrExpr { kind: IrExprKind::Var { id: stored }, .. } } = &back.kind else {
        return None;
    };
    let (value, temp, answer) = match &call.kind {
        IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value } => match elements.as_slice() {
            [IrPattern::Bind { var: res, ty }, IrPattern::Bind { var: buf, .. }] => (value, *buf, Some((*res, ty.clone()))),
            _ => return None,
        },
        IrStmtKind::Bind { var, value, .. } => (value, *var, None),
        _ => return None,
    };
    let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &value.kind else { return None };
    (temp == *stored).then_some(Site { name: name.as_str(), args, buffer: *buffer, temp, answer })
}

struct Inliner<'a> {
    callees: &'a HashMap<String, Callee>,
    globals: &'a HashSet<VarId>,
    shared: HashSet<VarId>,
    me: &'a str,
    vars: &'a mut VarTable,
    assigning: Vec<VarId>,
    stack: Vec<&'a str>,
    budget: usize,
    changed: bool,
}

struct Loops<'i, 'a>(&'i mut Inliner<'a>);

impl IrMutVisitor for Loops<'_, '_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::While { cond, body } => {
                self.visit_expr_mut(cond);
                self.0.stmts(body, None, true);
            }
            IrExprKind::ForIn { iterable, body, .. } => {
                self.visit_expr_mut(iterable);
                self.0.stmts(body, None, true);
            }
            _ => walk_expr_mut(self, e),
        }
    }
}

impl<'a> Inliner<'a> {
    fn stmts(&mut self, list: &mut Vec<IrStmt>, tail: Option<&IrExpr>, looped: bool) {
        for s in list.iter_mut() {
            match &mut s.kind {
                IrStmtKind::Expr { expr } => self.tree(expr, looped),
                IrStmtKind::Bind { value, .. } => self.tree(value, looped),
                IrStmtKind::Assign { var, value } => {
                    self.assigning.push(*var);
                    self.tree(value, looped);
                    self.assigning.pop();
                }
                _ => Loops(self).visit_stmt_mut(s),
            }
        }
        if looped {
            self.pairs(list, tail);
        }
    }

    fn tree(&mut self, e: &mut IrExpr, looped: bool) {
        match &mut e.kind {
            IrExprKind::Block { stmts, expr } => {
                self.stmts(stmts, expr.as_deref(), looped);
                if let Some(t) = expr {
                    self.tree(t, looped);
                }
            }
            IrExprKind::If { cond, then, else_ } => {
                Loops(self).visit_expr_mut(cond);
                self.tree(then, looped);
                self.tree(else_, looped);
            }
            IrExprKind::Match { subject, arms } => {
                Loops(self).visit_expr_mut(subject);
                for arm in arms {
                    if let Some(g) = &mut arm.guard {
                        Loops(self).visit_expr_mut(g);
                    }
                    self.tree(&mut arm.body, looped);
                }
            }
            _ => Loops(self).visit_expr_mut(e),
        }
    }

    fn pairs(&mut self, stmts: &mut Vec<IrStmt>, tail: Option<&IrExpr>) {
        let mut k = 0;
        while k + 1 < stmts.len() {
            let Some(spliced) = self.expand(&stmts[k], &stmts[k + 1], &stmts[k + 2..], tail) else {
                k += 1;
                continue;
            };
            let n = spliced.len();
            stmts.splice(k..k + 2, spliced);
            self.changed = true;
            record(self.me);
            k += n;
        }
    }

    fn expand(&mut self, call: &IrStmt, back: &IrStmt, rest: &[IrStmt], tail: Option<&IrExpr>) -> Option<Vec<IrStmt>> {
        let site = site_of(call, back)?;
        let (name, callee) = self.callees.get_key_value(site.name)?;
        if name == self.me
            || self.stack.contains(&name.as_str())
            || callee.nodes > self.budget
            || callee.value != site.answer.is_some()
            || callee.params.len() != site.args.len()
            || self.globals.contains(&site.buffer)
            || self.shared.contains(&site.buffer)
            || self.assigning.contains(&site.buffer)
            || read_after(rest, tail, site.temp)
        {
            return None;
        }
        let quiet = site.args.iter().all(inert);
        let mut names: HashMap<VarId, VarId> = HashMap::new();
        let mut out = Vec::new();
        for ((param, ty, is_mut), arg) in callee.params.iter().zip(site.args) {
            if *is_mut {
                if !is_var(arg, site.buffer) {
                    return None;
                }
                names.insert(*param, site.buffer);
                continue;
            }
            match &arg.kind {
                IrExprKind::Var { id }
                    if *id != site.buffer
                        && !self.globals.contains(id)
                        && !self.shared.contains(id)
                        && (quiet || self.vars.get(*id).mutability == Mutability::Let) =>
                {
                    names.insert(*param, *id);
                }
                _ if matches!(ty, Ty::Int | Ty::Float | Ty::Bool) => {
                    let fresh = self.vars.alloc_like(*param, ty.clone(), Mutability::Let);
                    names.insert(*param, fresh);
                    let bind = IrStmtKind::Bind { var: fresh, mutability: Mutability::Let, ty: ty.clone(), value: arg.clone() };
                    out.push(IrStmt { kind: bind, span: call.span });
                }
                _ => return None,
            }
        }
        for v in &callee.binds {
            let info = self.vars.get(*v).clone();
            names.insert(*v, self.vars.alloc_like(*v, info.ty, info.mutability));
        }
        let mut body = callee.old.clone();
        Rename(names).visit_expr_mut(&mut body);
        let frame = IrExprKind::Block { stmts: out, expr: Some(Box::new(body)) };
        let ty = site.answer.as_ref().map_or(Ty::Unit, |(_, ty)| ty.clone());
        let frame = IrExpr { kind: frame, ty, span: call.span, def_id: None };
        let mut written = vec![IrStmt {
            kind: match site.answer {
                Some((var, ty)) => IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: frame },
                None => IrStmtKind::Expr { expr: frame },
            },
            span: call.span,
        }];
        self.budget -= callee.nodes;
        self.stack.push(name.as_str());
        self.stmts(&mut written, None, true);
        self.stack.pop();
        Some(written)
    }
}

thread_local! {
    static SITES: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
    static KEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn record(caller: &str) {
    SITES.with(|s| s.borrow_mut().as_mut().map(|v| v.push(caller.to_string())));
}

/// Test hook: emit `ir` and return the calling fn of every site this pass
/// wrote out, in order.
#[doc(hidden)]
pub fn mut_loop_sites(ir: &IrProgram) -> Vec<String> {
    SITES.with(|s| *s.borrow_mut() = Some(Vec::new()));
    let _ = crate::emit_program(ir);
    SITES.with(|s| s.borrow_mut().take()).unwrap_or_default()
}

/// Test hook: emit `ir` with this pass standing aside, so the forms a KEPT
/// call takes (scalar_answer.rs, writeback_move.rs) are still exercised
/// under a loop.
#[doc(hidden)]
pub fn emit_keeping_mut_calls(ir: &IrProgram) -> Result<Vec<u8>, crate::EmitError> {
    KEEP.with(|k| k.set(true));
    let out = crate::emit_program(ir);
    KEEP.with(|k| k.set(false));
    out
}

pub(crate) fn inline_mut_loop_sites(ir: &IrProgram) -> Option<IrProgram> {
    let one_mut = |f: &IrFunction| f.params.iter().filter(|p| p.is_mut).count() == 1;
    if !ir.functions.iter().any(one_mut) || KEEP.with(|k| k.get()) || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let mut spellings: HashMap<&str, usize> = HashMap::new();
    for f in &ir.functions {
        *spellings.entry(f.name.as_str()).or_default() += 1;
    }
    let mut vars = ir.var_table.clone();
    let callees: HashMap<String, Callee> = ir
        .functions
        .iter()
        .filter(|f| spellings[f.name.as_str()] == 1)
        .filter_map(|f| Some((f.name.as_str().to_string(), callee_of(f, &mut vars)?)))
        .collect();
    if callees.is_empty() {
        return None;
    }
    let globals: HashSet<VarId> = ir.top_lets.iter().map(|t| t.var).collect();
    let mut out = ir.clone();
    out.var_table = vars;
    let mut changed = false;
    for f in &mut out.functions {
        if !f.attrs.is_empty() {
            continue;
        }
        let me = f.name.as_str().to_string();
        let mut inliner = Inliner {
            callees: &callees,
            globals: &globals,
            shared: crate::cells::cell_vars_of(&f.body),
            me: &me,
            vars: &mut out.var_table,
            assigning: Vec::new(),
            stack: Vec::new(),
            budget: CALLER_BUDGET,
            changed: false,
        };
        inliner.tree(&mut f.body, false);
        changed |= inliner.changed;
    }
    changed.then_some(out)
}
