use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use almide_base::intern::sym;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrPattern, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_types::types::Ty;

use crate::EmitError;

thread_local! {
    static ON: Cell<u8> = const { Cell::new(0) };
}

/// Builds under this guard give every module-level `var` Buf a wasm memory
/// of its own (#5598): its header stays in the first memory, and its bytes
/// sit at the same address in a memory exported as `buf:NAME`, 32-bit or,
/// with `bits` 64, 64-bit with its length in the global `buf:NAME.len`
/// (#5599).
pub struct BufMemoryGuard(u8);

impl BufMemoryGuard {
    pub fn set(bits: u8) -> Self {
        let prev = ON.with(|c| c.replace(bits));
        Self(prev)
    }
}

impl Drop for BufMemoryGuard {
    fn drop(&mut self) {
        ON.with(|c| c.set(self.0));
    }
}

pub(crate) fn enabled() -> bool {
    ON.with(|c| c.get()) != 0
}

pub(crate) fn wide() -> bool {
    ON.with(|c| c.get()) == 64
}

pub(crate) const LEN_SUFFIX: &str = ".len";

pub(crate) const EXPORT_PREFIX: &str = "buf:";

pub(crate) const MAX_PAGES: u64 = 65536;

pub(crate) const MAX_LEN: i64 = 0xFFFF_0000;

pub(crate) const WIDE_MAX_LEN: i64 = 1 << 48;

pub(crate) fn max_len() -> i64 {
    if wide() {
        WIDE_MAX_LEN
    } else {
        MAX_LEN
    }
}

struct Ceiling;

impl IrMutVisitor for Ceiling {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind {
            if module.as_str() == "bytes" && func.as_str() == "max_len" && args.is_empty() {
                e.kind = IrExprKind::LitInt { value: max_len() };
                return;
            }
        }
        walk_expr_mut(self, e);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub space: Option<usize>,
    pub var: VarId,
    pub name: String,
    pub sites: Vec<(Option<usize>, VarId)>,
}

pub(crate) fn placed_of(ir: &IrProgram) -> Vec<Placed> {
    if !enabled() {
        return Vec::new();
    }
    let declared: HashSet<(&str, &str)> = (0..ir.def_table.len())
        .map(|k| ir.def_table.get(almide_ir::DefId(k as u32)))
        .filter(|d| matches!(d.kind, almide_ir::DefKind::TopLet) && matches!(d.ty, Ty::Buf))
        .map(|d| (d.module.as_str(), d.name.as_str()))
        .collect();
    let mut out = Vec::new();
    let spaces = std::iter::once((None, &ir.top_lets, &ir.var_table))
        .chain(ir.modules.iter().enumerate().map(|(k, m)| (Some(k), &m.top_lets, &m.var_table)));
    for (space, lets, vars) in spaces {
        let module = space.map_or("", |k: usize| ir.modules[k].name.as_str());
        let is_buf = |t: &almide_ir::IrTopLet| match t.def_id {
            Some(d) => matches!(ir.def_table.get(d).ty, Ty::Buf),
            None => declared.contains(&(module, vars.get(t.var).name.as_str())),
        };
        for t in lets.iter().filter(|t| t.mutable && is_buf(t)) {
            out.push(Placed { space, var: t.var, name: vars.get(t.var).name.as_str().to_string(), sites: vec![(space, t.var)] });
        }
    }
    if !out.is_empty() {
        let (_, alias, _) = almide_ir::top_let_storage::build_global_tables_spaced(ir);
        let space_of = |s: u32| if s == 0 { None } else { Some(s as usize - 1) };
        for p in &mut out {
            let decl = (p.space.map_or(0, |k| k as u32 + 1), p.var);
            let mut more: Vec<(Option<usize>, VarId)> =
                alias.iter().filter(|(_, d)| **d == decl).map(|(g, _)| (space_of(g.0), g.1)).collect();
            more.sort_by_key(|(s, v)| (s.map_or(0, |k| k + 1), v.0));
            p.sites.extend(more);
        }
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for p in &out {
        *seen.entry(p.name.clone()).or_default() += 1;
    }
    for p in &mut out {
        if seen[&p.name] > 1 {
            if let Some(k) = p.space {
                p.name = format!("{}.{}", ir.modules[k].name.as_str(), p.name);
            }
        }
    }
    out
}

fn refuse(msg: String) -> EmitError {
    EmitError::Unsupported(format!("buf-memory: {msg}"))
}

enum Callee<'p> {
    Body(&'p IrFunction, Option<usize>),
    Leaf,
    Extern(&'p IrFunction),
    Builtin,
}

fn functions_of(ir: &IrProgram, space: Option<usize>) -> &[IrFunction] {
    match space {
        None => &ir.functions,
        Some(k) => &ir.modules[k].functions,
    }
}

fn module_index(ir: &IrProgram, name: &str) -> Option<usize> {
    ir.modules
        .iter()
        .position(|m| m.name.as_str() == name || m.versioned_name.is_some_and(|v| v.as_str() == name))
}

fn classify<'p>(ir: &'p IrProgram, space: Option<usize>, target: &CallTarget) -> Result<Callee<'p>, EmitError> {
    let (space, func) = match target {
        CallTarget::Named { name } => (space, name.as_str()),
        CallTarget::Module { module, func, .. } => match module_index(ir, module.as_str()) {
            Some(k) => (Some(k), func.as_str()),
            None if module.as_str() == "bytes" && !almide_ir::mut_args::stdlib_fn_has_almide_body("bytes", func.as_str()) => {
                return Ok(Callee::Leaf)
            }
            None => return Err(refuse(format!("`{}.{}` is not in the program", module.as_str(), func.as_str()))),
        },
        _ => return Err(refuse("a placed Buf is passed to a computed or method call".into())),
    };
    let found = functions_of(ir, space).iter().find(|f| f.name.as_str() == func);
    Ok(match found {
        Some(f) if !f.extern_attrs.is_empty() => Callee::Extern(f),
        Some(f) if matches!(f.body.kind, IrExprKind::Hole) || f.attrs.iter().any(|a| a.name.as_str() == "intrinsic") => Callee::Leaf,
        Some(f) => Callee::Body(f, space),
        None if matches!(target, CallTarget::Module { module, .. } if module.as_str() == "bytes") => Callee::Leaf,
        None if matches!(target, CallTarget::Named { .. }) => Callee::Builtin,
        None => return Err(refuse(format!("`{func}` is not in the program"))),
    })
}

struct Uses {
    binds: Vec<VarId>,
    reads: HashSet<VarId>,
    refused: Option<&'static str>,
}

impl IrVisitor for Uses {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } => {
                self.reads.insert(*id);
            }
            IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => self.refused = Some("`?` or `!`"),
            IrExprKind::TailCall { .. } => self.refused = Some("a tail call"),
            IrExprKind::Lambda { .. } | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. } => {
                self.refused = Some("a closure")
            }
            IrExprKind::IterChain { .. } | IrExprKind::Fan { .. } => self.refused = Some("an iterator or fan"),
            IrExprKind::InlineRust { .. } | IrExprKind::RenderedCall { .. } | IrExprKind::Todo { .. } | IrExprKind::Hole => {
                self.refused = Some("a body the inliner cannot copy")
            }
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.binds.push(*var);
                self.binds.extend(var_tuple.iter().flatten());
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Guard { .. } => self.refused = Some("a guard"),
            IrStmtKind::Bind { var, .. } => self.binds.push(*var),
            _ => {}
        }
        almide_ir::visit::walk_stmt(self, s);
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.binds.push(*var);
        }
        almide_ir::visit::walk_pattern(self, p);
    }
}

struct Retarget<'n> {
    module: &'n str,
    local: HashSet<&'n str>,
}

impl IrMutVisitor for Retarget<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if let IrExprKind::Call { target, .. } = &mut e.kind {
            if let CallTarget::Named { name } = target {
                if self.local.contains(name.as_str()) {
                    *target = CallTarget::Module { module: sym(self.module), func: *name, def_id: None };
                }
            }
        }
        walk_expr_mut(self, e);
    }
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(&e.kind, IrExprKind::Var { id } if *id == v)
}

fn stmt(kind: IrStmtKind, like: &IrExpr) -> IrStmt {
    IrStmt { kind, span: like.span }
}

struct Inliner<'p> {
    ir: &'p IrProgram,
    space: Option<usize>,
    placed: VarId,
    name: &'p str,
    vars: VarTable,
    stack: Vec<String>,
    changed: bool,
}

const DEPTH: usize = 24;

impl<'p> Inliner<'p> {
    fn holds(&self, args: &[IrExpr]) -> bool {
        args.iter().any(|a| is_var(a, self.placed))
    }

    fn expand(&mut self, f: &'p IrFunction, from: Option<usize>, args: &[IrExpr], like: &IrExpr) -> Result<(IrExpr, Option<usize>), EmitError> {
        let fname = f.name.as_str().to_string();
        if self.stack.contains(&fname) || self.stack.len() >= DEPTH {
            return Err(refuse(format!("`{}` reaches `{fname}` recursively", self.name)));
        }
        if f.generics.as_ref().is_some_and(|g| !g.is_empty()) {
            return Err(refuse(format!("`{fname}` is generic and takes `{}`", self.name)));
        }
        if f.params.len() != args.len() {
            return Err(refuse(format!("`{fname}` takes {} arguments", f.params.len())));
        }
        let mut uses = Uses { binds: Vec::new(), reads: HashSet::new(), refused: None };
        uses.visit_expr(&f.body);
        if let Some(why) = uses.refused {
            return Err(refuse(format!("`{fname}` takes `{}` and holds {why}", self.name)));
        }
        let table = match from {
            None => &self.ir.var_table,
            Some(k) => &self.ir.modules[k].var_table,
        };
        let mut names: HashMap<VarId, VarId> = HashMap::new();
        let mut pre = Vec::new();
        let mut mut_at = None;
        for (k, (p, a)) in f.params.iter().zip(args).enumerate() {
            if is_var(a, self.placed) {
                if p.is_mut {
                    mut_at = Some(k);
                }
                names.insert(p.var, self.placed);
                continue;
            }
            if p.is_mut {
                return Err(refuse(format!("`{fname}` takes `{}` with a second `mut` argument", self.name)));
            }
            let fresh = self.vars.alloc(p.name, p.ty.clone(), Mutability::Let, a.span);
            names.insert(p.var, fresh);
            pre.push(stmt(IrStmtKind::Bind { var: fresh, mutability: Mutability::Let, ty: p.ty.clone(), value: a.clone() }, like));
        }
        for v in &uses.binds {
            if names.contains_key(v) {
                continue;
            }
            let info = table.get(*v).clone();
            let fresh = self.vars.alloc(info.name, info.ty, info.mutability, info.span);
            names.insert(*v, fresh);
        }
        if let Some(stray) = uses.reads.iter().find(|r| !names.contains_key(r)) {
            return Err(refuse(format!("`{fname}` reads `{}`, which is not its own", table.get(*stray).name.as_str())));
        }
        let mut body = f.body.clone();
        crate::mut_inline::rename(&mut body, names);
        if from != self.space {
            match from {
                Some(k) => {
                    let m = &self.ir.modules[k];
                    let local = m.functions.iter().map(|g| g.name.as_str()).collect();
                    Retarget { module: m.name.as_str(), local }.visit_expr_mut(&mut body);
                }
                None => return Err(refuse(format!("`{fname}` is a program fn reached from a module"))),
            }
        }
        Ceiling.visit_expr_mut(&mut body);
        let ty = body.ty.clone();
        let block = IrExpr { kind: IrExprKind::Block { stmts: pre, expr: Some(Box::new(body)) }, ty, span: like.span, def_id: None };
        Ok((block, mut_at))
    }

    fn unyield_mut(&mut self, f: &IrFunction, at: usize, body: IrExpr) -> Result<(IrExpr, bool), EmitError> {
        let p = &f.params[at];
        if let Some(v) = tuple_value(&body, self.placed) {
            return Ok((v, true));
        }
        if f.ret_ty == p.ty {
            let out = crate::mut_inline::unyield(&body, self.placed, &p.ty, &mut self.vars)
                .ok_or_else(|| refuse(format!("`{}` hands `{}` back in a shape the inliner cannot follow", f.name.as_str(), self.name)))?;
            return Ok((out, false));
        }
        Err(refuse(format!("`{}` takes `{}` mut and returns something else", f.name.as_str(), self.name)))
    }

    fn call_mut(&mut self, value: &IrExpr) -> Result<Option<(IrExpr, bool)>, EmitError> {
        let IrExprKind::Call { target, args, .. } = &value.kind else { return Ok(None) };
        if !self.holds(args) {
            return Ok(None);
        }
        let Callee::Body(f, from) = classify(self.ir, self.space_of_call(), target)? else { return Ok(None) };
        let (block, at) = self.expand(f, from, args, value)?;
        let Some(at) = at else {
            return Err(refuse(format!("`{}` is written back from `{}`, which does not take it mut", self.name, f.name.as_str())));
        };
        let IrExprKind::Block { stmts, expr: Some(body) } = block.kind else { unreachable!() };
        let (body, valued) = self.unyield_mut(f, at, *body)?;
        self.stack.push(f.name.as_str().to_string());
        let body = self.expr(body, self.space_of_call());
        self.stack.pop();
        let body = body?;
        let ty = body.ty.clone();
        Ok(Some((IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(body)) }, ty, span: value.span, def_id: None }, valued)))
    }

    fn space_of_call(&self) -> Option<usize> {
        self.space
    }

    fn stmts(&mut self, list: Vec<IrStmt>, here: Option<usize>) -> Result<Vec<IrStmt>, EmitError> {
        let saved = self.space;
        self.space = here;
        let mut out = Vec::with_capacity(list.len());
        let mut it = list.into_iter().peekable();
        while let Some(s) = it.next() {
            let back = matches!(it.peek(), Some(IrStmt { kind: IrStmtKind::Assign { var, value }, .. }) if *var == self.placed && matches!(value.kind, IrExprKind::Var { .. }));
            let back_from = |t: VarId, n: &Option<&IrStmt>| matches!(n, Some(IrStmt { kind: IrStmtKind::Assign { value, .. }, .. }) if is_var(value, t));
            match &s.kind {
                IrStmtKind::Bind { var, value, .. } if back && back_from(*var, &it.peek()) => {
                    if let Some((expanded, valued)) = self.call_mut(value)? {
                        if valued {
                            return Err(refuse(format!("a value from `{}` is dropped", self.name)));
                        }
                        it.next();
                        self.changed = true;
                        out.push(IrStmt { kind: IrStmtKind::Expr { expr: expanded }, span: s.span });
                        continue;
                    }
                }
                IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value } if back => {
                    if let [IrPattern::Bind { var: r, ty }, IrPattern::Bind { var: t, .. }] = elements.as_slice() {
                        if back_from(*t, &it.peek()) {
                            if let Some((expanded, valued)) = self.call_mut(value)? {
                                if !valued {
                                    return Err(refuse(format!("a call on `{}` has no value to bind", self.name)));
                                }
                                it.next();
                                self.changed = true;
                                let kind = IrStmtKind::Bind { var: *r, mutability: Mutability::Let, ty: ty.clone(), value: expanded };
                                out.push(IrStmt { kind, span: s.span });
                                continue;
                            }
                        }
                    }
                }
                IrStmtKind::Assign { var, value } if *var == self.placed && !matches!(value.kind, IrExprKind::Var { .. }) => {
                    let ty = value.ty.clone();
                    if let Some(effects) = crate::mut_inline::unyield(value, self.placed, &ty, &mut self.vars) {
                        let here = self.space;
                        let effects = self.expr(effects, here)?;
                        self.changed = true;
                        out.push(IrStmt { kind: IrStmtKind::Expr { expr: effects }, span: s.span });
                        continue;
                    }
                }
                _ => {}
            }
            out.push(self.stmt(s)?);
        }
        self.space = saved;
        Ok(out)
    }

    fn stmt(&mut self, s: IrStmt) -> Result<IrStmt, EmitError> {
        let here = self.space;
        let kind = match s.kind {
            IrStmtKind::Bind { var, mutability, ty, value } => IrStmtKind::Bind { var, mutability, ty, value: self.expr(value, here)? },
            IrStmtKind::BindDestructure { pattern, value } => IrStmtKind::BindDestructure { pattern, value: self.expr(value, here)? },
            IrStmtKind::Assign { var, value } => IrStmtKind::Assign { var, value: self.expr(value, here)? },
            IrStmtKind::Expr { expr } => IrStmtKind::Expr { expr: self.expr(expr, here)? },
            IrStmtKind::Guard { cond, else_ } => IrStmtKind::Guard { cond: self.expr(cond, here)?, else_: self.expr(else_, here)? },
            IrStmtKind::IndexAssign { target, index, value } => {
                IrStmtKind::IndexAssign { target, index: self.expr(index, here)?, value: self.expr(value, here)? }
            }
            IrStmtKind::MapInsert { target, key, value } => {
                IrStmtKind::MapInsert { target, key: self.expr(key, here)?, value: self.expr(value, here)? }
            }
            IrStmtKind::FieldAssign { target, field, value } => IrStmtKind::FieldAssign { target, field, value: self.expr(value, here)? },
            other => other,
        };
        Ok(IrStmt { kind, span: s.span })
    }

    fn expr(&mut self, mut e: IrExpr, here: Option<usize>) -> Result<IrExpr, EmitError> {
        let saved = self.space;
        self.space = here;
        let out = self.expr_in(&mut e).map(|()| e);
        self.space = saved;
        out
    }

    fn expr_in(&mut self, e: &mut IrExpr) -> Result<(), EmitError> {
        if let IrExprKind::Block { stmts, .. } = &mut e.kind {
            let taken = std::mem::take(stmts);
            *stmts = self.stmts(taken, self.space)?;
        }
        let mut err = None;
        {
            let mut inner = Children { inliner: self, err: &mut err };
            inner.descend(e);
        }
        if let Some(e) = err {
            return Err(e);
        }
        let IrExprKind::Call { target, args, .. } = &e.kind else { return Ok(()) };
        if !self.holds(args) {
            return Ok(());
        }
        match classify(self.ir, self.space, target)? {
            Callee::Body(f, from) => {
                let (block, at) = self.expand(f, from, args, e)?;
                if at.is_some() {
                    return Err(refuse(format!("`{}` takes `{}` mut outside a write-back", f.name.as_str(), self.name)));
                }
                self.stack.push(f.name.as_str().to_string());
                let block = self.expr(block, self.space);
                self.stack.pop();
                *e = block?;
                self.changed = true;
            }
            Callee::Extern(f) => {
                for (p, a) in f.params.iter().zip(args.iter()) {
                    if is_var(a, self.placed) && (p.is_mut || !matches!(p.ty, Ty::Bytes | Ty::Span)) {
                        return Err(refuse(format!("`{}` is lent to `{}` other than as Bytes", self.name, f.name.as_str())));
                    }
                }
            }
            Callee::Leaf => {}
            Callee::Builtin => return Err(refuse(format!("`{}` is passed to a builtin", self.name))),
        }
        Ok(())
    }
}

fn tuple_value(body: &IrExpr, placed: VarId) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: Some(tail) } = &body.kind else { return None };
    let [IrStmt { kind: IrStmtKind::Bind { var, value, .. }, .. }] = stmts.as_slice() else { return None };
    let IrExprKind::Tuple { elements } = &tail.kind else { return None };
    match elements.as_slice() {
        [r, b] if is_var(r, *var) && is_var(b, placed) => Some(value.clone()),
        _ => None,
    }
}

struct Children<'a, 'p> {
    inliner: &'a mut Inliner<'p>,
    err: &'a mut Option<EmitError>,
}

impl Children<'_, '_> {
    fn descend(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Block { expr, .. } => {
                if let Some(t) = expr {
                    self.one(t);
                }
                return;
            }
            IrExprKind::While { cond, body } => {
                self.one(cond);
                self.list(body);
                return;
            }
            IrExprKind::ForIn { iterable, body, .. } => {
                self.one(iterable);
                self.list(body);
                return;
            }
            _ => {}
        }
        let mut v = Shallow { outer: self };
        walk_expr_mut(&mut v, e);
    }

    fn list(&mut self, body: &mut Vec<IrStmt>) {
        if self.err.is_some() {
            return;
        }
        let here = self.inliner.space;
        match self.inliner.stmts(std::mem::take(body), here) {
            Ok(x) => *body = x,
            Err(x) => *self.err = Some(x),
        }
    }

    fn one(&mut self, e: &mut IrExpr) {
        if self.err.is_some() {
            return;
        }
        let here = self.inliner.space;
        let taken = std::mem::replace(e, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None });
        match self.inliner.expr(taken, here) {
            Ok(x) => *e = x,
            Err(x) => *self.err = Some(x),
        }
    }
}

struct Shallow<'b, 'a, 'p> {
    outer: &'b mut Children<'a, 'p>,
}

impl IrMutVisitor for Shallow<'_, '_, '_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        self.outer.one(e);
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        if self.outer.err.is_some() {
            return;
        }
        let taken = std::mem::replace(s, IrStmt { kind: IrStmtKind::Comment { text: String::new() }, span: s.span });
        match self.outer.inliner.stmt(taken) {
            Ok(x) => *s = x,
            Err(x) => *self.outer.err = Some(x),
        }
    }
}

/// Inlines every call that takes a placed Buf until only leaf `bytes`
/// intrinsics and `@extern` lends receive it.
pub(crate) fn inline_placed(ir: &IrProgram) -> Result<Option<IrProgram>, EmitError> {
    let placed = placed_of(ir);
    if placed.is_empty() {
        return Ok(None);
    }
    let mut out = ir.clone();
    let mut changed = false;
    for p in &placed {
        for &(space, var) in &p.sites {
            let vars = match space {
                None => std::mem::take(&mut out.var_table),
                Some(k) => std::mem::take(&mut out.modules[k].var_table),
            };
            let mut inl = Inliner { ir, space, placed: var, name: &p.name, vars, stack: Vec::new(), changed: false };
            let count = functions_of(ir, space).len();
            let mut bodies = Vec::with_capacity(count);
            let mut failed = None;
            for k in 0..count {
                let body = functions_of(&out, space)[k].body.clone();
                match inl.expr(body, space) {
                    Ok(b) => bodies.push(b),
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
            }
            changed |= inl.changed;
            match space {
                None => out.var_table = inl.vars,
                Some(k) => out.modules[k].var_table = inl.vars,
            }
            if let Some(e) = failed {
                return Err(e);
            }
            let fns = match space {
                None => &mut out.functions,
                Some(k) => &mut out.modules[k].functions,
            };
            for (f, b) in fns.iter_mut().zip(bodies) {
                f.body = b;
            }
        }
    }
    Ok(changed.then_some(out))
}

fn int_access(name: &str, prefix: &str) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else { return false };
    let (sign, rest) = rest.split_at(rest.len().min(1));
    let order_ok = |w: &str, tail: &str| match w {
        "8" => tail.is_empty(),
        "16" | "32" | "64" => tail == "_le" || tail == "_be",
        _ => false,
    };
    (sign == "u" || sign == "i")
        && ["8", "16", "32", "64"].iter().any(|w| rest.strip_prefix(w).is_some_and(|tail| order_ok(w, tail)))
}

/// The leaf `bytes` functions that may read a placed Buf.
pub(crate) fn is_leaf(name: &str) -> bool {
    matches!(name, "len" | "get" | "copy_from") || int_access(name, "__read_")
}

/// The leaf `bytes` functions that may write a placed Buf in place.
pub(crate) fn is_mut_leaf(name: &str) -> bool {
    matches!(name, "copy_from" | "copy_within" | "append_zeros") || int_access(name, "__set_")
}

struct Audit<'p> {
    ir: &'p IrProgram,
    space: Option<usize>,
    placed: VarId,
    binds: HashMap<VarId, IrExpr>,
    seen: usize,
    allowed: usize,
    first: Option<String>,
}

impl Audit<'_> {
    fn leaf_name(target: &CallTarget) -> Option<&str> {
        match target {
            CallTarget::Module { module, func, .. } if module.as_str() == "bytes" => Some(func.as_str()),
            _ => None,
        }
    }

    fn note(&mut self, what: String) {
        if self.first.is_none() {
            self.first = Some(what);
        }
    }
}

impl IrVisitor for Audit<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } if *id == self.placed => self.seen += 1,
            IrExprKind::Call { target, args, .. } if args.iter().any(|a| is_var(a, self.placed)) => {
                let n = args.iter().filter(|a| is_var(a, self.placed)).count();
                match (Self::leaf_name(target), classify(self.ir, self.space, target)) {
                    (Some(f), _) if is_leaf(f) || is_mut_leaf(f) => self.allowed += n,
                    (_, Ok(Callee::Extern(_))) => self.allowed += n,
                    (Some(f), _) => self.note(format!("bytes.{f}")),
                    (None, _) => self.note(format!("{target:?}")),
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Bind { var, value, .. } => {
                self.binds.insert(*var, value.clone());
            }
            IrStmtKind::Assign { var, value } if *var == self.placed => {
                let from_leaf = match &value.kind {
                    IrExprKind::Var { id } => matches!(
                        self.binds.get(id).map(|v| &v.kind),
                        Some(IrExprKind::Call { target, args, .. })
                            if Self::leaf_name(target).is_some_and(is_mut_leaf) && args.iter().any(|a| is_var(a, self.placed))
                    ),
                    _ => false,
                };
                if !from_leaf {
                    self.note("an assignment".into());
                }
            }
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. }
                if *target == self.placed =>
            {
                self.note("an in-place list or record write".into())
            }
            IrStmtKind::RcInc { var } | IrStmtKind::RcDec { var } if *var == self.placed => {}
            _ => {}
        }
        almide_ir::visit::walk_stmt(self, s);
    }
}

/// Refuses every use of a placed Buf the emitter does not lower into its
/// own memory: what is left after [`inline_placed`] must be a leaf of
/// [`is_leaf`] or [`is_mut_leaf`], a write-back from one, or a lend to an
/// `@extern` fn as `Bytes`.
pub(crate) fn audit(ir: &IrProgram) -> Result<(), EmitError> {
    for p in placed_of(ir) {
        for f in p.sites.iter().flat_map(|&(space, var)| functions_of(ir, space).iter().map(move |f| (space, var, f))) {
            let (space, var, f) = f;
            let mut a = Audit { ir, space, placed: var, binds: HashMap::new(), seen: 0, allowed: 0, first: None };
            a.visit_expr(&f.body);
            if a.first.is_none() && a.seen != a.allowed {
                a.first = Some("a use as a value".into());
            }
            if let Some(what) = a.first {
                return Err(refuse(format!(
                    "`{}` lives in its own memory under --buf-memory, and `{}` passes it to {what}; it can reach only the bytes functions that read, write, copy or grow it in place, and @extern fns as Bytes",
                    p.name,
                    f.name.as_str()
                )));
            }
        }
    }
    Ok(())
}
