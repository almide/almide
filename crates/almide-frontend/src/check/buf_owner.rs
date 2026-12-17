//! A `Buf` has exactly one owner (#5509).
//!
//! Once types are solved, every place a `Buf` is named is one of:
//!
//! - lent to a call: for writing (`mut`) or for reading. The caller keeps it.
//! - handed over: to an `own` parameter, into a new `let` / `var`, by an
//!   assignment, or as the value a function returns. The old name is done.
//! - anything else: put in a list or record, captured by a closure, compared,
//!   printed. Each would leave two names holding one block, so each is an
//!   error with the way out (`bytes.copy`, `bytes.to_bytes`, `bytes.freeze`).
//!
//! A name is followed through the body in evaluation order. After it is
//! handed over, using it again is an error until it is assigned anew. A
//! branch that hands it over counts as handed over after the branch; a loop
//! body is walked twice so that a hand-over in one turn meets the use in the
//! next. The rules look at nothing outside the function, so a function's
//! cost is decided by its own declaration (promise 2 of #5509).

use super::{err, Checker};
use crate::ast::{Decl, Expr, ExprKind, Span, Stmt};
use crate::types::Ty;
use almide_base::intern::Sym;
use std::collections::{HashMap, HashSet};

/// How a plain-name argument was passed, recorded while checking the call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ArgMode {
    Mut,
    Own,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Lend(Option<ArgMode>),
    HandOver,
    Plain,
}

impl Checker {
    pub(super) fn note_arg_modes(&mut self, args: &[&crate::ast::Expr], mut_params: &[usize], own_params: &[usize]) {
        for (i, arg) in args.iter().enumerate() {
            let arg = unparen(arg);
            if !matches!(arg.kind, ExprKind::Ident { .. }) {
                continue;
            }
            if own_params.contains(&i) {
                self.arg_modes.insert(arg.id, ArgMode::Own);
            } else if mut_params.contains(&i) {
                self.arg_modes.insert(arg.id, ArgMode::Mut);
            }
        }
    }

    pub(super) fn check_buf_ownership(&mut self, program: &crate::ast::Program) {
        self.reject_nested_buf_types(program);
        self.report_buf_crossings(program);
        self.report_buf_results(program);
        for decl in &program.decls {
            let (params, body) = match decl {
                Decl::Fn { params, body: Some(body), .. } => (params.as_slice(), body),
                Decl::Test { body, .. } => (&[][..], body),
                _ => continue,
            };
            let mut locals: HashSet<Sym> = params.iter().map(|p| p.name).collect();
            collect_binders(body, &mut locals);
            let mut walk = Walk { ck: self, locals: &locals, moved: HashMap::new(), found: Vec::new(), seen: HashSet::new() };
            walk.expr(body, Use::HandOver);
            let found = std::mem::take(&mut walk.found);
            for (code, msg, hint, at, fix) in found {
                self.emit_buf_error(code, msg, hint, at, fix);
            }
        }
    }

    fn emit_buf_error(&mut self, code: &'static str, msg: String, hint: String, at: Option<Span>, fix: Option<(Span, String)>) {
        let mut d = err(msg, hint, "Buf".to_string()).with_code(code);
        if let Some((sp, text)) = fix {
            d = d.with_machine_fix(sp.line, sp.col, sp.end_col, text);
        }
        if let Some(sp) = at {
            d.file = self.source_file.clone();
            d.line = Some(sp.line);
            d.col = Some(sp.col);
        }
        self.emit(d);
    }

    fn is_buf(&self, e: &Expr) -> bool {
        self.type_map.get(&e.id).is_some_and(|t| matches!(super::resolve_ty(t, &self.uf), Ty::Buf))
    }

    /// A `Buf` may be the type of a variable, a parameter or a function's
    /// result, and nothing else: inside a list, record, option or closure it
    /// would be a second name for the block that the rules above cannot follow.
    fn reject_nested_buf_types(&mut self, program: &crate::ast::Program) {
        let mut found: Vec<(Option<Span>, String)> = Vec::new();
        for decl in &program.decls {
            match decl {
                Decl::Fn { name, params, return_type, body, span, .. } => {
                    for p in params {
                        let t = self.resolve_type_expr(&p.ty);
                        if buf_inside(&t) {
                            found.push((*span, format!("parameter `{}` of fn '{name}' has the type {}", p.name, t.display())));
                        }
                        if p.is_own && !matches!(t, Ty::Buf) {
                            found.push((*span, format!("parameter `{}` of fn '{name}' is `own`, but only a Buf can be handed over", p.name)));
                        }
                    }
                    let r = self.resolve_type_expr(return_type);
                    if buf_inside(&r) {
                        found.push((*span, format!("fn '{name}' returns {}", r.display())));
                    }
                    if let Some(body) = body {
                        crate::ast::visit_expr(body, &mut |e| {
                            if let Some(t) = self.type_map.get(&e.id) {
                                let t = super::resolve_ty(t, &self.uf);
                                if buf_inside(&t) {
                                    found.push((e.span, format!("this expression has the type {}", t.display())));
                                }
                            }
                        });
                    }
                }
                Decl::Type { name, ty, span, .. } => {
                    let t = self.resolve_type_expr(ty);
                    if matches!(t, Ty::Buf) || buf_inside(&t) {
                        found.push((*span, format!("type '{name}' holds a Buf")));
                    }
                }
                _ => {}
            }
        }
        for (at, what) in found {
            self.emit_buf_error(
                "E134",
                format!("a Buf can only be held by a variable or a parameter, or returned on its own: {what}"),
                "keep the Buf in a variable and lend it to the calls that need it; to store the bytes, store `bytes.freeze(b)` or `bytes.to_bytes(b)`".to_string(),
                at,
                None,
            );
        }
    }
}

/// `Buf` somewhere strictly inside `t`.
fn buf_inside(t: &Ty) -> bool {
    t.children().into_iter().any(|c| matches!(c, Ty::Buf) || buf_inside(c))
}

fn unparen(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren { expr } => unparen(expr),
        _ => e,
    }
}

fn collect_binders(body: &Expr, out: &mut HashSet<Sym>) {
    crate::ast::visit_expr(body, &mut |e| match &e.kind {
        ExprKind::Block { stmts, .. } => {
            for s in stmts {
                match s {
                    Stmt::Let { name, .. } | Stmt::Var { name, .. } => { out.insert(*name); }
                    Stmt::LetDestructure { pattern, .. } => out.extend(crate::concurrent_reach::pattern_binders(pattern)),
                    _ => {}
                }
            }
        }
        ExprKind::ForIn { var, var_tuple, .. } => {
            out.insert(*var);
            out.extend(var_tuple.iter().flatten().copied());
        }
        ExprKind::Lambda { params, .. } => out.extend(params.iter().map(|p| p.name)),
        ExprKind::Match { arms, .. } => {
            for a in arms {
                out.extend(crate::concurrent_reach::pattern_binders(&a.pattern));
            }
        }
        ExprKind::IfLet { name, .. } => { out.insert(*name); }
        _ => {}
    });
}

/// Code, message, hint, where, and the rewrite that keeps the meaning a
/// program written before `Buf` had (a copy where `Bytes` was copied on write).
type Found = (&'static str, String, String, Option<Span>, Option<(Span, String)>);

struct Walk<'a> {
    ck: &'a Checker,
    locals: &'a HashSet<Sym>,
    /// Names handed over on some path to here, with where.
    moved: HashMap<Sym, Option<Span>>,
    found: Vec<Found>,
    seen: HashSet<(u32, u32, &'static str)>,
}

impl Walk<'_> {
    fn report(&mut self, code: &'static str, msg: String, hint: String, at: Option<Span>, fix: Option<String>) {
        let key = at.map_or((0, 0), |s| (s.line as u32, s.col as u32));
        if self.seen.insert((key.0, key.1, code)) {
            let fix = fix.and_then(|f| at.map(|a| (a, f)));
            self.found.push((code, msg, hint, at, fix));
        }
    }

    fn name(&mut self, name: Sym, use_: Use, at: Option<Span>) {
        if let Some(prev) = self.moved.get(&name).copied() {
            let line = at.map_or(String::new(), |s| format!(" on line {}", s.line));
            self.report(
                "E133",
                format!("the Buf `{name}` is handed over here and used again{line}"),
                format!("a Buf handed over (to an `own` parameter, a new name, or as a result) belongs to its new owner; lend it instead, or hand over `bytes.copy({name})`"),
                prev,
                Some(format!("bytes.copy({name})")),
            );
            return;
        }
        match use_ {
            Use::Lend(_) => {}
            Use::HandOver => {
                if !self.locals.contains(&name) {
                    self.report(
                        "E132",
                        format!("the module-level Buf `{name}` cannot be handed over"),
                        format!("a module-level Buf stays with its module; lend it with `mut {name}` or read it, or hand over `bytes.copy({name})`"),
                        at,
                        Some(format!("bytes.copy({name})")),
                    );
                    return;
                }
                self.moved.insert(name, at);
            }
            Use::Plain => self.report(
                "E132",
                format!("the Buf `{name}` can only be lent to a call, handed over, or returned"),
                format!("naming a Buf here would give its block a second name; use `bytes.copy({name})` for a second buffer, `bytes.to_bytes({name})` for a copy of its bytes, or `bytes.freeze({name})` to turn it into Bytes"),
                at,
                Some(format!("bytes.to_bytes({name})")),
            ),
        }
    }

    fn arg_use(&self, arg: &Expr) -> Use {
        match self.ck.arg_modes.get(&arg.id) {
            Some(ArgMode::Own) => Use::HandOver,
            Some(m) => Use::Lend(Some(*m)),
            None => Use::Lend(None),
        }
    }

    /// The arguments of one call: everything nested is evaluated first, left
    /// to right; then the plain names are lent or handed over together, so a
    /// name passed twice where either pass writes or takes it is an error.
    fn args<'e>(&mut self, args: impl Iterator<Item = &'e Expr>) {
        let mut direct: Vec<(&Expr, Sym, Use)> = Vec::new();
        for a in args {
            let a = unparen(a);
            if let ExprKind::Ident { name } = &a.kind
                && self.ck.is_buf(a)
            {
                direct.push((a, *name, self.arg_use(a)));
            } else {
                self.expr(a, Use::Plain);
            }
        }
        for (i, (a, name, u)) in direct.iter().enumerate() {
            let strong = |u: &Use| matches!(u, Use::HandOver | Use::Lend(Some(ArgMode::Mut)));
            if direct[..i].iter().any(|(_, n, v)| n == name && (strong(u) || strong(v))) {
                self.report(
                    "E135",
                    format!("the Buf `{name}` is passed twice to one call, and one of them writes it or takes it"),
                    format!("a Buf lent for writing or handed over cannot also be read in the same call; read what you need into a `let` first, or pass `bytes.copy({name})`"),
                    a.span,
                    Some(format!("bytes.copy({name})")),
                );
                continue;
            }
            self.name(*name, *u, a.span);
        }
    }

    fn branch(&mut self, arms: &[&Expr], use_: Use) {
        let start = self.moved.clone();
        let mut after = start.clone();
        for a in arms {
            self.moved = start.clone();
            self.expr(a, use_);
            after.extend(self.moved.drain());
        }
        self.moved = after;
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn looped(&mut self, f: &mut dyn FnMut(&mut Self)) {
        f(self);
        f(self);
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { name, value, .. } | Stmt::Var { name, value, .. } => {
                self.expr(value, Use::HandOver);
                self.moved.remove(name);
            }
            Stmt::Assign { name, value, .. } => {
                self.expr(value, Use::HandOver);
                self.moved.remove(name);
            }
            Stmt::LetDestructure { value, .. } => self.expr(value, Use::Plain),
            Stmt::IndexAssign { index, value, .. } => {
                self.expr(index, Use::Plain);
                self.expr(value, Use::Plain);
            }
            Stmt::FieldAssign { value, .. } => self.expr(value, Use::Plain),
            Stmt::Guard { cond, else_, .. } => {
                self.expr(cond, Use::Plain);
                let keep = self.moved.clone();
                self.expr(else_, Use::HandOver);
                self.moved = keep;
            }
            Stmt::GuardLet { name, scrutinee, else_, .. } => {
                self.expr(scrutinee, Use::Plain);
                let keep = self.moved.clone();
                self.expr(else_, Use::HandOver);
                self.moved = keep;
                self.moved.remove(name);
            }
            Stmt::Expr { expr, .. } => self.expr(expr, Use::Plain),
            Stmt::Comment { .. } | Stmt::Error { .. } => {}
        }
    }

    fn expr(&mut self, e: &Expr, use_: Use) {
        match &e.kind {
            ExprKind::Ident { name } if self.ck.is_buf(e) => self.name(*name, use_, e.span),
            ExprKind::Paren { expr } => self.expr(expr, use_),
            ExprKind::Call { callee, args, named_args, .. } => {
                match &callee.kind {
                    ExprKind::Member { object, .. } if self.ck.is_buf(object) => {
                        self.args(std::iter::once(object.as_ref()).chain(args.iter()).chain(named_args.iter().map(|(_, a)| a)));
                    }
                    ExprKind::Ident { .. } | ExprKind::Member { .. } | ExprKind::TypeName { .. } => {
                        self.args(args.iter().chain(named_args.iter().map(|(_, a)| a)));
                    }
                    _ => {
                        self.expr(callee, Use::Plain);
                        self.args(args.iter().chain(named_args.iter().map(|(_, a)| a)));
                    }
                }
            }
            ExprKind::Pipe { left, right } => {
                match &right.kind {
                    ExprKind::Call { args, named_args, .. } => {
                        self.args(std::iter::once(left.as_ref()).chain(args.iter()).chain(named_args.iter().map(|(_, a)| a)));
                    }
                    _ => self.args(std::iter::once(left.as_ref())),
                }
            }
            ExprKind::Block { stmts, expr } => {
                self.stmts(stmts);
                if let Some(t) = expr {
                    self.expr(t, use_);
                }
            }
            ExprKind::Scoped { body, .. } => self.expr(body, use_),
            ExprKind::If { cond, then, else_ } => {
                self.expr(cond, Use::Plain);
                self.branch(&[then, else_], use_);
            }
            ExprKind::IfLet { scrutinee, then, else_, .. } => {
                self.expr(scrutinee, Use::Plain);
                self.branch(&[then, else_], use_);
            }
            ExprKind::Match { subject, arms } => {
                self.expr(subject, Use::Plain);
                let start = self.moved.clone();
                let mut after = start.clone();
                for a in arms {
                    self.moved = start.clone();
                    if let Some(g) = &a.guard {
                        self.expr(g, Use::Plain);
                    }
                    self.expr(&a.body, use_);
                    after.extend(self.moved.drain());
                }
                self.moved = after;
            }
            ExprKind::ForIn { iterable, body, .. } => {
                self.expr(iterable, Use::Plain);
                self.looped(&mut |w| w.stmts(body));
            }
            ExprKind::While { cond, body } => {
                self.looped(&mut |w| {
                    w.expr(cond, Use::Plain);
                    w.stmts(body);
                });
            }
            ExprKind::Lambda { body, .. } => {
                let mut captured: Vec<(Sym, Option<Span>)> = Vec::new();
                crate::ast::visit_expr(body, &mut |x| {
                    if let ExprKind::Ident { name } = &x.kind
                        && self.locals.contains(name)
                        && self.ck.is_buf(x)
                    {
                        captured.push((*name, x.span));
                    }
                });
                for (name, at) in captured {
                    self.report(
                        "E132",
                        format!("the Buf `{name}` is captured by a closure"),
                        format!("a closure would keep a second name for the block; pass the bytes in instead, or capture `bytes.to_bytes({name})`"),
                        at,
                        None,
                    );
                }
            }
            _ => {
                for k in children(e) {
                    self.expr(k, Use::Plain);
                }
            }
        }
    }
}

/// The direct sub-expressions of the forms the walk does not treat itself.
fn children(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        ExprKind::Member { object: x, .. } | ExprKind::TupleIndex { object: x, .. }
        | ExprKind::Unary { operand: x, .. } | ExprKind::Try { expr: x } | ExprKind::Unwrap { expr: x }
        | ExprKind::ToOption { expr: x } | ExprKind::Some { expr: x } | ExprKind::Ok { expr: x }
        | ExprKind::Err { expr: x } | ExprKind::OptionalChain { expr: x, .. }
        | ExprKind::TypeAscription { expr: x, .. } => vec![x.as_ref()],
        ExprKind::Binary { left: a, right: b, .. } | ExprKind::Compose { left: a, right: b }
        | ExprKind::UnwrapOr { expr: a, fallback: b } | ExprKind::IndexAccess { object: a, index: b }
        | ExprKind::Range { start: a, end: b, .. } | ExprKind::FanBounded { budget: a, body: b }
        | ExprKind::FanTimeout { deadline: a, body: b } => vec![a.as_ref(), b.as_ref()],
        ExprKind::List { elements: xs } | ExprKind::Tuple { elements: xs }
        | ExprKind::Fan { exprs: xs, .. } | ExprKind::FanSettle { arms: xs } => xs.iter().collect(),
        ExprKind::FanRace { budget, arms } => budget.iter().map(|b| b.as_ref()).chain(arms.iter()).collect(),
        ExprKind::FanRaceMap { budget, list, mapper } => budget.iter().map(|b| b.as_ref()).chain([list.as_ref(), mapper.as_ref()]).collect(),
        ExprKind::MapLiteral { entries } => entries.iter().flat_map(|(k, v)| [k, v]).collect(),
        ExprKind::Record { fields, .. } => fields.iter().map(|f| &f.value).collect(),
        ExprKind::SpreadRecord { base, fields } => std::iter::once(base.as_ref()).chain(fields.iter().map(|f| &f.value)).collect(),
        ExprKind::InterpolatedString { parts, .. } => parts
            .iter()
            .filter_map(|p| match p {
                crate::ast::StringPart::Expr { expr } => Some(expr.as_ref()),
                crate::ast::StringPart::Lit { .. } => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Where an expression starts and ends on one line, its text.
fn one_line_text<'s>(source: &'s str, sp: Span) -> Option<&'s str> {
    let line = source.lines().nth(sp.line.checked_sub(1)?)?;
    let (from, to) = (sp.col.checked_sub(1)?, sp.end_col.checked_sub(1)?);
    if to <= from {
        return None;
    }
    let start = line.char_indices().nth(from).map(|(i, _)| i)?;
    let end = line.char_indices().nth(to).map_or(line.len(), |(i, _)| i);
    let text = line.get(start..end)?;
    let rest = line.get(end..)?.trim_start();
    let balanced = text.chars().fold(0i32, |d, c| match c { '(' | '[' | '{' => d + 1, ')' | ']' | '}' => d - 1, _ => d }) == 0;
    (balanced && (rest.is_empty() || rest.starts_with("//"))).then_some(text)
}

/// The initializer that makes a variable a `Buf` with the same bytes.
fn as_buf_init(init: &str) -> String {
    if init == "bytes.new()" {
        return "bytes.new_buf()".to_string();
    }
    if let Some(n) = init.strip_prefix("bytes.zeros(") {
        return format!("bytes.buf({n}");
    }
    format!("bytes.thaw({init})")
}

impl Checker {
    /// Report each call argument on the wrong side of the `Bytes` / `Buf`
    /// line. A program written when `Bytes` was written in place gets the
    /// rewrite that keeps its meaning: the variable it writes becomes a `Buf`,
    /// and a `Buf` kept as `Bytes` is copied, as a write used to copy it.
    fn report_buf_crossings(&mut self, program: &crate::ast::Program) {
        let crossings = std::mem::take(&mut self.buf_crossings);
        if crossings.is_empty() {
            return;
        }
        // Names are looked up in the function the argument is in first (its
        // `var`s, then its `mut` parameters), then among the module's `var`s.
        let mut idents: HashMap<(usize, usize), (usize, Sym)> = HashMap::new();
        let mut inits: HashMap<(usize, Sym), Span> = HashMap::new();
        let mut params: HashMap<(usize, Sym), Span> = HashMap::new();
        let mut globals: HashMap<Sym, Span> = HashMap::new();
        for (k, decl) in program.decls.iter().enumerate() {
            let body = match decl {
                Decl::Fn { params: ps, body: Some(body), span, .. } => {
                    for p in ps {
                        if p.is_mut && let Some(sp) = span {
                            params.insert((k, p.name), *sp);
                        }
                    }
                    body
                }
                Decl::Test { body, .. } => body,
                Decl::TopLet { name, value, mutable: true, .. } => {
                    if let Some(sp) = value.span {
                        globals.insert(*name, sp);
                    }
                    continue;
                }
                _ => continue,
            };
            crate::ast::visit_expr(body, &mut |e| match &e.kind {
                ExprKind::Ident { name } => {
                    if let Some(sp) = e.span {
                        idents.insert((sp.line, sp.col), (k, *name));
                    }
                }
                ExprKind::Block { stmts, .. } => {
                    for st in stmts {
                        if let Stmt::Var { name, value, .. } = st
                            && let Some(sp) = value.span
                        {
                            inits.insert((k, *name), sp);
                        }
                    }
                }
                _ => {}
            });
        }
        let source = self.source_text.clone().unwrap_or_default();
        for (at, wants_buf) in crossings {
            let found = at.and_then(|sp| idents.get(&(sp.line, sp.col)).copied());
            let name = found.map(|(_, n)| n);
            if wants_buf {
                let fix = found.and_then(|(k, n)| {
                    if let Some(sp) = inits.get(&(k, n)).or_else(|| (!params.contains_key(&(k, n))).then(|| globals.get(&n)).flatten()) {
                        return one_line_text(&source, *sp).map(|t| (*sp, as_buf_init(t)));
                    }
                    let decl = params.get(&(k, n))?;
                    let line = source.lines().nth(decl.line.checked_sub(1)?)?;
                    let written = format!("mut {n}: Bytes");
                    let byte = line.find(&written)?;
                    let col = line[..byte].chars().count() + 1;
                    let end = col + written.chars().count();
                    Some((Span { line: decl.line, col, end_col: end }, format!("mut {n}: Buf")))
                });
                let shown = name.map_or("this value".to_string(), |n| format!("`{n}`"));
                self.emit_buf_error(
                    "E136",
                    format!("{shown} is Bytes, which cannot be written in place"),
                    "only a Buf is written in place: make the variable a Buf (`bytes.buf(n)`, `bytes.thaw(x)`), or declare the parameter `mut b: Buf`".to_string(),
                    at,
                    fix,
                );
            } else {
                let fix = name.zip(at).map(|(n, sp)| (sp, format!("bytes.to_bytes({n})")));
                let shown = name.map_or("this value".to_string(), |n| format!("the Buf `{n}`"));
                self.emit_buf_error(
                    "E137",
                    format!("{shown} is passed where Bytes is kept"),
                    "a Buf is lent only to calls that keep none of it; pass `bytes.to_bytes(b)` for a copy, or `bytes.freeze(b)` when b is done".to_string(),
                    at,
                    fix,
                );
            }
        }
    }

    /// A function declared to return `Bytes` whose result is a `Buf` it
    /// owns: the buffer is handed over as it is (`bytes.freeze`).
    fn report_buf_results(&mut self, program: &crate::ast::Program) {
        let mut found: Vec<(Sym, Option<Span>)> = Vec::new();
        for decl in &program.decls {
            let Decl::Fn { return_type, body: Some(body), .. } = decl else { continue };
            if !matches!(self.resolve_type_expr(return_type), Ty::Bytes) {
                continue;
            }
            let mut tails: Vec<&Expr> = Vec::new();
            tail_exprs(body, &mut tails);
            for t in tails {
                if let ExprKind::Ident { name } = &t.kind
                    && self.is_buf(t)
                {
                    found.push((*name, t.span));
                }
            }
        }
        for (name, at) in found {
            self.emit_buf_error(
                "E137",
                format!("the Buf `{name}` is the result of a fn that returns Bytes"),
                format!("hand the buffer over as Bytes with `bytes.freeze({name})`"),
                at,
                at.map(|sp| (sp, format!("bytes.freeze({name})"))),
            );
        }
    }
}

fn tail_exprs<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Block { expr: Some(t), .. } => tail_exprs(t, out),
        ExprKind::Paren { expr } | ExprKind::Scoped { body: expr, .. } => tail_exprs(expr, out),
        ExprKind::If { then, else_, .. } | ExprKind::IfLet { then, else_, .. } => {
            tail_exprs(then, out);
            tail_exprs(else_, out);
        }
        ExprKind::Match { arms, .. } => arms.iter().for_each(|a| tail_exprs(&a.body, out)),
        _ => out.push(e),
    }
}
