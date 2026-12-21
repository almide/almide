use super::{err, Checker};
use crate::ast::{Decl, Expr, ExprKind, Span, Stmt};
use crate::types::Ty;
use almide_base::intern::Sym;
use std::collections::{HashMap, HashSet};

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
                if own_params.contains(&i) {
                    self.arg_modes.insert(arg.id, ArgMode::Own);
                }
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
        if self.in_byte_owner_module() {
            self.buf_crossings.clear();
            self.buf_generic_lends.clear();
            self.arg_modes.clear();
            return;
        }
        self.reject_nested_buf_types(program);
        self.report_generic_lends(program);
        self.report_buf_crossings(program);
        self.report_buf_results(program);
        self.report_buf_assignments(program);
        let reach = var_reach(program);
        for decl in &program.decls {
            let (params, body) = match decl {
                Decl::Fn { params, body: Some(body), .. } => (params.as_slice(), body),
                Decl::Test { body, .. } => (&[][..], body),
                _ => continue,
            };
            let mut locals: HashSet<Sym> = params.iter().map(|p| p.name).collect();
            collect_binders(body, &mut locals);
            let lent: HashSet<Sym> = params.iter().filter(|p| !p.is_own).map(|p| p.name).collect();
            let mut walk = Walk { ck: self, locals: &locals, lent: &lent, moved: HashMap::new(), found: Vec::new(), seen: HashSet::new(), eager_call: false, callee: None, reach: &reach, body, loops: 0 };
            walk.expr(body, Use::HandOver);
            let found = std::mem::take(&mut walk.found);
            for (code, msg, hint, at, fix) in found {
                self.emit_buf_error(code, msg, hint, at, fix);
            }
        }
        self.drop_mismatches_reported_as_buf();
        self.check_span_cuts(program);
        self.arg_modes.clear();
    }

    fn emit_buf_error(&mut self, code: &'static str, msg: String, hint: String, at: Option<Span>, fix: Option<(Span, String)>) {
        if let Some(sp) = at {
            self.buf_reported.insert((sp.line, sp.col));
        }
        let d = err(msg, hint, "Buf".to_string());
        let mut d = match code {
            "E132" => d.with_code("E132"),
            "E133" => d.with_code("E133"),
            "E134" => d.with_code("E134"),
            "E135" => d.with_code("E135"),
            "E136" => d.with_code("E136"),
            _ => d.with_code("E137"),
        };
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
        self.type_map.get(&e.id).is_some_and(|t| self.head_is(t, |h| matches!(h, Ty::Buf)))
    }

    fn is_span(&self, e: &Expr) -> bool {
        self.type_map.get(&e.id).is_some_and(|t| self.head_is(t, |h| matches!(h, Ty::Span)))
    }

    fn head_is(&self, t: &Ty, test: impl Fn(&Ty) -> bool) -> bool {
        match t {
            Ty::TypeVar(_) => test(&super::resolve_ty(t, &self.uf)),
            _ => test(t),
        }
    }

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
                    if buf_inside(&r) || matches!(r, Ty::Span) {
                        found.push((*span, format!("fn '{name}' returns {}", r.display())));
                    }
                    if let Some(body) = body {
                        crate::ast::visit_expr(body, &mut |e| {
                            if let Some(t) = self.type_map.get(&e.id) {
                                let resolved;
                                let t = if t.has_infer_var() {
                                    resolved = super::resolve_ty(t, &self.uf);
                                    &resolved
                                } else {
                                    t
                                };
                                if buf_inside(t) {
                                    found.push((e.span, format!("this expression has the type {}", t.display())));
                                }
                            }
                        });
                    }
                }
                Decl::Type { name, ty, span, .. } => {
                    let t = self.resolve_type_expr(ty);
                    if matches!(t, Ty::Buf | Ty::Span) || buf_inside(&t) {
                        found.push((*span, format!("type '{name}' holds a Buf or a Span")));
                    }
                }
                Decl::TopLet { name, ty: Some(ty), span, .. } => {
                    if matches!(self.resolve_type_expr(ty), Ty::Span) {
                        found.push((*span, format!("the module-level `{name}` is a Span, which lives only in the call it was lent to")));
                    }
                }
                _ => {}
            }
        }
        for (at, what) in found {
            self.emit_buf_error(
                "E134",
                format!("a Buf can only be held by a variable or a parameter, or returned on its own, and a Span only by a parameter or a local: {what}"),
                "keep the Buf in a variable and lend it to the calls that need it; to store the bytes, store `bytes.freeze(b)` or `bytes.to_bytes(b)`".to_string(),
                at,
                None,
            );
        }
    }
}

fn buf_inside(t: &Ty) -> bool {
    t.children().into_iter().any(crate::lower::buf_erase::has_buf)
}

fn callee_name(callee: &Expr) -> Option<Sym> {
    match &callee.kind {
        ExprKind::Ident { name } => Some(*name),
        _ => None,
    }
}

fn var_reach(program: &crate::ast::Program) -> HashMap<Sym, HashSet<Sym>> {
    let vars: HashSet<Sym> = program.decls.iter().filter_map(|d| match d { Decl::TopLet { name, .. } => Some(*name), _ => None }).collect();
    let mut direct: HashMap<Sym, (HashSet<Sym>, HashSet<Sym>)> = HashMap::new();
    for d in &program.decls {
        let Decl::Fn { name, body: Some(body), .. } = d else { continue };
        let mut named = HashSet::new();
        let mut calls = HashSet::new();
        crate::ast::visit_expr(body, &mut |e| match &e.kind {
            ExprKind::Ident { name } if vars.contains(name) => {
                named.insert(*name);
            }
            ExprKind::Call { callee, .. } => {
                if let Some(c) = callee_name(callee) {
                    calls.insert(c);
                }
            }
            _ => {}
        });
        direct.insert(*name, (named, calls));
    }
    let mut reach: HashMap<Sym, HashSet<Sym>> = direct.iter().map(|(f, (n, _))| (*f, n.clone())).collect();
    loop {
        let mut grew = false;
        for (f, (_, calls)) in &direct {
            let more: HashSet<Sym> = calls.iter().filter_map(|c| reach.get(c)).flatten().copied().collect();
            let mine = reach.get_mut(f).expect("every fn has a row");
            let before = mine.len();
            mine.extend(more);
            grew |= mine.len() != before;
        }
        if !grew {
            return reach;
        }
    }
}

fn unparen(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren { expr } => unparen(expr),
        _ => e,
    }
}

fn stmt_list(e: &Expr) -> &[Stmt] {
    match &e.kind {
        ExprKind::Block { stmts, .. } | ExprKind::While { body: stmts, .. } | ExprKind::ForIn { body: stmts, .. } => stmts,
        _ => &[],
    }
}

fn collect_binders(body: &Expr, out: &mut HashSet<Sym>) {
    crate::ast::visit_expr(body, &mut |e| {
        for s in stmt_list(e) {
            match s {
                Stmt::Let { name, .. } | Stmt::Var { name, .. } | Stmt::GuardLet { name, .. } => { out.insert(*name); }
                Stmt::LetDestructure { pattern, .. } => out.extend(crate::concurrent_reach::pattern_binders(pattern)),
                _ => {}
            }
        }
        binders_of(e, out);
    });
}

fn binders_of(e: &Expr, out: &mut HashSet<Sym>) {
    match &e.kind {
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
    }
}

type Found = (&'static str, String, String, Option<Span>, Option<(Span, String)>);

struct Walk<'a> {
    ck: &'a Checker,
    locals: &'a HashSet<Sym>,
    lent: &'a HashSet<Sym>,
    moved: HashMap<Sym, Option<Span>>,
    found: Vec<Found>,
    seen: HashSet<(u32, u32, &'static str)>,
    eager_call: bool,
    callee: Option<Sym>,
    reach: &'a HashMap<Sym, HashSet<Sym>>,
    body: &'a Expr,
    loops: usize,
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
                if self.lent.contains(&name) {
                    self.report(
                        "E132",
                        format!("the Buf `{name}` is lent to this function, so it cannot be handed over"),
                        format!("the caller keeps a lent Buf: hand over a copy, `bytes.copy({name})`, or declare the parameter `own {name}: Buf`"),
                        at,
                        Some(format!("bytes.copy({name})")),
                    );
                    return;
                }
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

    fn lambda(&mut self, e: &Expr, eager: bool) {
        let ExprKind::Lambda { params, body } = &e.kind else { return };
        let mut own: HashSet<Sym> = params.iter().map(|p| p.name).collect();
        collect_binders(body, &mut own);
        let none = HashSet::new();
        let mut inner = Walk { ck: self.ck, locals: &own, lent: &none, moved: HashMap::new(), found: Vec::new(), seen: HashSet::new(), eager_call: false, callee: None, reach: self.reach, body, loops: 0 };
        inner.expr(body, Use::HandOver);
        for (code, msg, hint, at, fix) in inner.found {
            let fix = fix.map(|(_, f)| f);
            self.report(code, msg, hint, at, fix);
        }
        let mut captured: Vec<(Sym, Option<Span>)> = Vec::new();
        crate::ast::visit_expr(body, &mut |x| {
            if let ExprKind::Ident { name } = &x.kind
                && self.locals.contains(name)
                && !own.contains(name)
                && (self.ck.is_buf(x) || self.ck.is_span(x))
            {
                captured.push((*name, x.span));
            }
        });
        let read_only = |name: Sym| {
            let mut writes = false;
            crate::ast::visit_expr(body, &mut |x| {
                if matches!(&x.kind, ExprKind::Ident { name: n } if *n == name) && self.ck.arg_modes.contains_key(&x.id) {
                    writes = true;
                }
            });
            !writes && lend_only(body, name)
        };
        for (name, at) in captured {
            if eager && read_only(name) {
                continue;
            }
            self.report(
                "E132",
                format!("`{name}` is captured by a closure, and a Buf or a Span cannot be"),
                format!("a closure would keep a second name for the block; pass the bytes in instead, or capture `bytes.to_bytes({name})`"),
                at,
                None,
            );
        }
    }

    fn arg_use(&self, arg: &Expr) -> Use {
        match self.ck.arg_modes.get(&arg.id) {
            Some(ArgMode::Own) => Use::HandOver,
            Some(m) => Use::Lend(Some(*m)),
            None => Use::Lend(None),
        }
    }

    fn args<'e>(&mut self, args: impl Iterator<Item = &'e Expr>) {
        let mut direct: Vec<(&Expr, Sym, Use)> = Vec::new();
        let eager = std::mem::replace(&mut self.eager_call, false);
        let callee = self.callee.take();
        for a in args {
            let a = unparen(a);
            if let ExprKind::Ident { name } = &a.kind
                && self.ck.is_buf(a)
            {
                direct.push((a, *name, self.arg_use(a)));
            } else if matches!(a.kind, ExprKind::Lambda { .. }) {
                self.lambda(a, eager);
            } else if self.arg_use(a) == Use::HandOver {
                self.expr(a, Use::HandOver);
            } else {
                self.expr(a, Use::Plain);
            }
        }
        let reached = callee.and_then(|c| self.reach.get(&c));
        for (a, name, u) in &direct {
            if matches!(u, Use::Lend(_)) && !self.locals.contains(name) && reached.is_some_and(|vars| vars.contains(name)) {
                let callee = callee.map(|c| c.to_string()).unwrap_or_default();
                self.report(
                    "E132",
                    format!("the module-level Buf `{name}` is lent to `{callee}`, which also reaches `{name}` by name"),
                    format!("inside `{callee}` the parameter and `{name}` would be two names for one block; let `{callee}` use `{name}` by name and drop the parameter, or lend it a local Buf"),
                    a.span,
                    None,
                );
            }
        }
        let strong = |u: &Use| matches!(u, Use::HandOver | Use::Lend(Some(ArgMode::Mut)));
        for (i, (a, name, u)) in direct.iter().enumerate() {
            let clash = direct.iter().enumerate().any(|(j, (_, n, v))| j != i && n == name && (strong(u) || strong(v)));
            if clash && !strong(u) {
                self.report(
                    "E135",
                    format!("the Buf `{name}` is passed twice to one call, and one of them writes it or takes it"),
                    format!("a Buf lent for writing or handed over cannot also be read in the same call; read what you need into a `let` first, or pass `bytes.copy({name})`"),
                    a.span,
                    Some(format!("bytes.copy({name})")),
                );
                continue;
            }
            if clash && direct.iter().enumerate().any(|(j, (_, n, v))| j < i && n == name && strong(v)) {
                self.report(
                    "E135",
                    format!("the Buf `{name}` is passed twice to one call, and both write it or take it"),
                    format!("pass a second buffer for one of them: `bytes.copy({name})`"),
                    a.span,
                    None,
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
        self.loops += 1;
        f(self);
        f(self);
        self.loops -= 1;
    }

    fn named_again(&self, name: Sym, at: Option<Span>) -> bool {
        let Some(at) = at else { return true };
        if self.loops > 0 {
            return true;
        }
        let mut later = false;
        crate::ast::visit_expr(self.body, &mut |e| {
            if let ExprKind::Ident { name: n } = &e.kind
                && *n == name
                && e.span.is_some_and(|s| (s.line, s.col) > (at.line, at.col))
            {
                later = true;
            }
        });
        later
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
            ExprKind::Ok { expr } | ExprKind::Some { expr } | ExprKind::Err { expr } if use_ == Use::HandOver => {
                self.expr(expr, Use::HandOver)
            }
            ExprKind::Record { .. } | ExprKind::SpreadRecord { .. } | ExprKind::List { .. } | ExprKind::Tuple { .. } if use_ == Use::HandOver => {
                for k in children(e) {
                    let k = unparen(k);
                    match &k.kind {
                        ExprKind::Ident { name } if self.ck.is_buf(k) && self.locals.contains(name) && !self.lent.contains(name) && !self.moved.contains_key(name) && !self.named_again(*name, k.span) => {
                            self.report(
                                "E132",
                                format!("the Buf `{name}` can only be lent to a call, handed over, or returned"),
                                format!("the value is the result, so `bytes.freeze({name})` hands the bytes over without a copy"),
                                k.span,
                                Some(format!("bytes.freeze({name})")),
                            );
                            self.moved.insert(*name, k.span);
                        }
                        ExprKind::Record { .. } | ExprKind::SpreadRecord { .. } | ExprKind::List { .. } | ExprKind::Tuple { .. }
                        | ExprKind::Some { .. } | ExprKind::Ok { .. } | ExprKind::Err { .. } => self.expr(k, Use::HandOver),
                        _ => self.expr(k, Use::Plain),
                    }
                }
            }
            ExprKind::Binary { op, left, right } if op.as_str() == "+" && (self.ck.is_buf(left) || self.ck.is_span(left) || self.ck.is_buf(right) || self.ck.is_span(right)) => {
                self.expr(left, Use::Lend(None));
                self.expr(right, Use::Lend(None));
            }
            ExprKind::IndexAccess { object, index } => {
                self.expr(index, Use::Plain);
                self.expr(object, Use::Lend(None));
            }
            ExprKind::Call { callee, args, named_args, .. } => {
                match &callee.kind {
                    ExprKind::Member { object, field, .. } if self.ck.is_buf(object) => {
                        self.callee = Some(*field);
                        self.args(std::iter::once(object.as_ref()).chain(args.iter()).chain(named_args.iter().map(|(_, a)| a)));
                    }
                    ExprKind::Ident { .. } | ExprKind::Member { .. } | ExprKind::TypeName { .. } => {
                        self.eager_call = runs_closures_in_place(callee);
                        self.callee = callee_name(callee);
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
                    ExprKind::Call { callee, args, named_args, .. } => {
                        self.eager_call = runs_closures_in_place(callee);
                        self.callee = callee_name(callee);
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
                self.expr(iterable, Use::Lend(None));
                self.looped(&mut |w| w.stmts(body));
            }
            ExprKind::While { cond, body } => {
                self.looped(&mut |w| {
                    w.expr(cond, Use::Plain);
                    w.stmts(body);
                });
            }
            ExprKind::Lambda { .. } => self.lambda(e, false),
            _ => {
                for k in children(e) {
                    self.expr(k, Use::Plain);
                }
            }
        }
    }
}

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

fn buf_init_fix(source: &str, init: Span) -> Option<(Span, String)> {
    buf_init_fixes(source, init).and_then(|f| f.into_iter().next())
}

fn buf_init_fixes(source: &str, init: Span) -> Option<Vec<(Span, String)>> {
    let line = source.lines().nth(init.line.checked_sub(1)?)?;
    let eq = line.find(" = ")?;
    let start_col = line[..eq + 3].chars().count() + 1 + line[eq + 3..].chars().take_while(|c| c.is_whitespace()).count();
    let before: String = line.chars().take(start_col - 1).collect();
    let annotated = before.trim_end().strip_suffix('=').map(str::trim_end).and_then(|b| b.strip_suffix("Bytes")).map(str::trim_end).and_then(|b| b.strip_suffix(':'));
    let from = annotated.map_or(start_col, |h| h.chars().count() + 1);
    let lead = if annotated.is_some() { ": Buf = " } else { "" };
    let (end_line, end_col) = expr_end(source, init.line, start_col)?;
    if end_line == init.line {
        let text: String = line.chars().skip(start_col - 1).take(end_col - start_col).collect();
        return Some(vec![(Span { line: init.line, col: from, end_col }, format!("{lead}{}", as_buf_init(&text)))]);
    }
    Some(vec![
        (Span { line: init.line, col: from, end_col: start_col }, format!("{lead}bytes.thaw(")),
        (Span { line: end_line, col: end_col, end_col }, ")".to_string()),
    ])
}

fn expr_end(source: &str, line: usize, col: usize) -> Option<(usize, usize)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut l = line - 1;
    let mut c = col - 1;
    loop {
        let chars: Vec<char> = lines.get(l)?.chars().collect();
        let mut last = None;
        let mut i = c;
        while i < chars.len() {
            let ch = chars[i];
            if in_str {
                if ch == '\\' { i += 1; } else if ch == '"' { in_str = false; }
            } else if ch == '"' {
                in_str = true;
            } else if ch == '/' && chars.get(i + 1) == Some(&'/') {
                break;
            } else if matches!(ch, '(' | '[' | '{') {
                depth += 1;
            } else if matches!(ch, ')' | ']' | '}') {
                depth -= 1;
                if depth < 0 { return None; }
            }
            if !ch.is_whitespace() { last = Some(i); }
            i += 1;
        }
        if depth == 0 && !in_str {
            return last.map(|i| (l + 1, i + 2));
        }
        l += 1;
        c = 0;
    }
}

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
    fn report_buf_crossings(&mut self, program: &crate::ast::Program) {
        let crossings = std::mem::take(&mut self.buf_crossings);
        if crossings.is_empty() {
            return;
        }
        let mut idents: HashMap<(usize, usize, usize), (usize, Sym)> = HashMap::new();
        let mut inits: HashMap<(usize, Sym), Vec<Span>> = HashMap::new();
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
                        idents.insert((sp.line, sp.col, sp.end_col), (k, *name));
                    }
                }
                _ => {
                    for st in stmt_list(e) {
                        if let Stmt::Var { name, value, .. } = st
                            && let Some(sp) = value.span
                        {
                            inits.entry((k, *name)).or_default().push(sp);
                        }
                    }
                }
            });
        }
        let nearest = |k: usize, n: Sym, at: Option<Span>| -> Option<Span> {
            let at = at?;
            inits.get(&(k, n))?.iter().filter(|s| (s.line, s.col) < (at.line, at.col)).max_by_key(|s| (s.line, s.col)).copied()
        };
        let source = self.source_text.clone().unwrap_or_default();
        let fn_decls: HashMap<Sym, Span> = program.decls.iter().filter_map(|d| match d {
            Decl::Fn { name, span: Some(sp), .. } => Some((*name, *sp)),
            _ => None,
        }).collect();
        let bodies: HashMap<Sym, &Expr> = program.decls.iter().filter_map(|d| match d {
            Decl::Fn { name, body: Some(b), .. } => Some((*name, b)),
            _ => None,
        }).collect();
        for (at, wants_buf, callee, to_mut) in crossings {
            let found = at.and_then(|sp| idents.get(&(sp.line, sp.col, sp.end_col)).copied());
            let name = found.map(|(_, n)| n);
            if wants_buf {
                let fix = found.and_then(|(k, n)| {
                    if let Some(sp) = nearest(k, n, at).or_else(|| (!params.contains_key(&(k, n))).then(|| globals.get(&n).copied()).flatten()) {
                        return buf_init_fix(&source, sp);
                    }
                    let decl = params.get(&(k, n))?;
                    let written = format!("mut {n}: Bytes");
                    let (at, line) = source.lines().enumerate().skip(decl.line.checked_sub(1)?).take(24).find(|(_, l)| l.contains(&written))?;
                    let byte = line.find(&written)?;
                    let col = line[..byte].chars().count() + 1;
                    let end = col + written.chars().count();
                    Some((Span { line: at + 1, col, end_col: end }, format!("mut {n}: Buf")))
                });
                let shown = name.map_or("this value".to_string(), |n| format!("`{n}`"));
                let closing = found.and_then(|(k, n)| nearest(k, n, at).or_else(|| globals.get(&n).copied()))
                    .and_then(|sp| buf_init_fixes(&source, sp)).filter(|f| f.len() == 2).map(|f| f[1].clone());
                if let Some((sp, text)) = closing {
                    self.emit_buf_error(
                        "E136",
                        format!("{shown} is Bytes, which cannot be written in place (the end of its initializer)"),
                        "the rewrite wraps the initializer in `bytes.thaw(..)`".to_string(),
                        Some(sp),
                        Some((sp, text)),
                    );
                }
                self.emit_buf_error(
                    "E136",
                    format!("{shown} is Bytes, which cannot be written in place"),
                    "only a Buf is written in place: make the variable a Buf (`bytes.buf(n)`, `bytes.thaw(x)`), or declare the parameter `mut b: Buf`".to_string(),
                    at,
                    fix,
                );
            } else {
                let foreign = callee.as_ref().filter(|_| !to_mut).and_then(|(f, p)| {
                    let (module, func) = f.rsplit_once('.')?;
                    let module = module.rsplit('.').next().unwrap_or(module);
                    let key = (module.to_string(), almide_base::intern::sym(func), *p);
                    self.foreign_span_params.get(&key).map(|(file, sp)| (f.clone(), *p, file.clone(), *sp))
                });
                if let Some((f, p, file, sp)) = foreign {
                    let shown = name.map_or("a Buf or a Span".to_string(), |n| format!("`{n}`"));
                    let mut d = err(
                        format!("parameter `{p}` of `{f}` is Bytes, and {shown} is lent to it{}", at.map_or(String::new(), |a| format!(" at {}:{}", self.source_file.as_deref().unwrap_or("?"), a.line))),
                        format!("`{f}` only reads `{p}`: declare it `{p}: Span`, which takes any bytes without a copy"),
                        "Buf".to_string(),
                    ).with_code("E137").with_machine_fix(sp.line, sp.col, sp.end_col, format!("{p}: Span"));
                    d.file = Some(file);
                    d.line = Some(sp.line);
                    d.col = Some(sp.col);
                    if let Some(a) = at {
                        self.buf_reported.insert((a.line, a.col));
                    }
                    self.emit(d);
                    continue;
                }
                let param_fix = callee.as_ref().and_then(|(f, p)| {
                    let key = almide_base::intern::sym(f.rsplit('.').next().unwrap_or(f));
                    let decl = fn_decls.get(&key)?;
                    if !to_mut && !bodies.get(&key).is_some_and(|b| lend_only(b, *p)) {
                        return None;
                    }
                    let written = format!("{p}: Bytes");
                    let (at, line) = source.lines().enumerate().skip(decl.line.checked_sub(1)?).take(24).find(|(_, l)| l.contains(&written))?;
                    let byte = line.find(&written)?;
                    if line[..byte].ends_with("own ") {
                        return None;
                    }
                    let (byte, written, to) = if line[..byte].ends_with("mut ") {
                        (byte - 4, format!("mut {written}"), format!("mut {p}: Buf"))
                    } else {
                        (byte, written, format!("{p}: Span"))
                    };
                    let col = line[..byte].chars().count() + 1;
                    Some((Span { line: at + 1, col, end_col: col + written.chars().count() }, to))
                });
                let fix = param_fix.or_else(|| if to_mut { None } else { name.zip(at).map(|(n, sp)| (sp, format!("bytes.to_bytes({n})"))) });
                let shown = name.map_or("this value".to_string(), |n| format!("`{n}`"));
                self.emit_buf_error(
                    "E137",
                    format!("{shown} is lent where Bytes is kept"),
                    "a Buf or a Span is lent only to calls that keep none of it: declare the parameter `p: Span` to read without a copy, or pass `bytes.to_bytes(b)` for a copy, or `bytes.freeze(b)` when b is done".to_string(),
                    at,
                    fix,
                );
            }
        }
    }

    fn report_buf_results(&mut self, program: &crate::ast::Program) {
        let mut found: Vec<(Sym, Option<Span>, bool)> = Vec::new();
        for decl in &program.decls {
            let Decl::Fn { params, return_type, body: Some(body), .. } = decl else { continue };
            let lent: HashSet<Sym> = params.iter().filter(|p| !p.is_own).map(|p| p.name).collect();
            fn holds_bytes(t: &Ty) -> bool {
                matches!(t, Ty::Bytes) || t.children().into_iter().any(holds_bytes)
            }
            if !holds_bytes(&self.resolve_type_expr(return_type)) {
                continue;
            }
            let mut tails: Vec<&Expr> = Vec::new();
            tail_exprs(body, &mut tails);
            for t in tails {
                if let ExprKind::Ident { name } = &t.kind
                    && (self.is_buf(t) || self.is_span(t))
                {
                    found.push((*name, t.span, self.is_buf(t) && !lent.contains(name)));
                }
            }
            crate::ast::visit_expr(body, &mut |e| {
                for st in stmt_list(e) {
                    if let Stmt::Guard { else_, .. } = st {
                        let mut left: Vec<&Expr> = Vec::new();
                        tail_exprs(else_, &mut left);
                        for t in left {
                            if let ExprKind::Ident { name } = &t.kind
                                && (self.is_buf(t) || self.is_span(t))
                            {
                                found.push((*name, t.span, self.is_buf(t) && !lent.contains(name)));
                            }
                        }
                    }
                }
            });
        }
        for (name, at, buf) in found {
            let (how, rewrite) = if buf {
                (format!("hand the buffer over as Bytes with `bytes.freeze({name})`"), format!("bytes.freeze({name})"))
            } else {
                (format!("`{name}` is lent to this function: return a copy, `bytes.to_bytes({name})`"), format!("bytes.to_bytes({name})"))
            };
            self.emit_buf_error(
                "E137",
                format!("`{name}` is the result of a fn that returns Bytes"),
                how,
                at,
                at.map(|sp| (sp, rewrite)),
            );
        }
    }
}

fn tail_exprs<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Block { expr: Some(t), .. } => tail_exprs(t, out),
        ExprKind::Paren { expr } | ExprKind::Scoped { body: expr, .. }
        | ExprKind::Ok { expr } | ExprKind::Some { expr } | ExprKind::Err { expr } => tail_exprs(expr, out),
        ExprKind::If { then, else_, .. } | ExprKind::IfLet { then, else_, .. } => {
            tail_exprs(then, out);
            tail_exprs(else_, out);
        }
        ExprKind::Match { arms, .. } => arms.iter().for_each(|a| tail_exprs(&a.body, out)),
        _ => out.push(e),
    }
}

impl Checker {
    fn drop_mismatches_reported_as_buf(&mut self) {
        let reported = std::mem::take(&mut self.buf_reported);
        if reported.is_empty() {
            return;
        }
        self.diagnostics.retain(|d| {
            let same_place = d.line.is_some_and(|l| reported.iter().any(|&(rl, _)| rl == l));
            let bytes_buf = d.code == Some("E001") && d.message.contains("Buf") && d.message.contains("Bytes");
            let written = d.code == Some("E131") && d.message == "Bytes cannot be written in place";
            !(same_place && (bytes_buf || written))
        });
    }

    fn report_buf_assignments(&mut self, program: &crate::ast::Program) {
        let source = self.source_text.clone().unwrap_or_default();
        let mut found: Vec<(Sym, Span)> = Vec::new();
        let mut index_writes: Vec<(Sym, Span, Option<Span>)> = Vec::new();
        let mut kept: Vec<(Sym, Span, bool)> = Vec::new();
        let globals: HashMap<Sym, Span> = program.decls.iter().filter_map(|d| match d {
            Decl::TopLet { name, value, mutable: true, .. } => value.span.map(|sp| (*name, sp)),
            _ => None,
        }).collect();
        let module_bytes: HashSet<Sym> = self.env.scopes.first().into_iter().flatten()
            .filter(|(_, t)| self.head_is(t, |h| matches!(h, Ty::Bytes)))
            .map(|(n, _)| *n)
            .collect();
        for decl in &program.decls {
            let (body, lent_params): (&Expr, HashSet<Sym>) = match decl {
                Decl::Fn { body: Some(body), params, .. } => (body, params.iter().filter(|p| !p.is_own).map(|p| p.name).collect()),
                Decl::Test { body, .. } => (body, HashSet::new()),
                _ => continue,
            };
            let mut inits: HashMap<Sym, Span> = HashMap::new();
            let mut bytes_vars: HashSet<Sym> = HashSet::new();
            crate::ast::visit_expr(body, &mut |e| {
                if let ExprKind::Ident { name } = &e.kind
                    && self.type_map.get(&e.id).is_some_and(|t| self.head_is(t, |h| matches!(h, Ty::Bytes)))
                {
                    bytes_vars.insert(*name);
                }
                for st in stmt_list(e) {
                    if let Stmt::Var { name, value, .. } = st
                        && let Some(sp) = value.span
                    {
                        inits.insert(*name, sp);
                    }
                }
            });
            crate::ast::visit_expr(body, &mut |e| {
                for st in stmt_list(e) {
                    if let Stmt::IndexAssign { target, path, span: Some(sp), .. } = st
                        && path.is_empty()
                        && bytes_vars.contains(target)
                    {
                        index_writes.push((*target, *sp, inits.get(target).or_else(|| globals.get(target)).copied()));
                    }
                    if let Stmt::Assign { name, value, .. } = st
                        && (bytes_vars.contains(name) || module_bytes.contains(name))
                        && let ExprKind::Ident { name: from } = &value.kind
                        && self.is_buf(value)
                        && let Some(sp) = value.span
                    {
                        kept.push((*from, sp, !lent_params.contains(from)));
                    }
                }
            });
            let mut bufs: HashSet<Sym> = HashSet::new();
            crate::ast::visit_expr(body, &mut |e| {
                if let ExprKind::Ident { name } = &e.kind
                    && self.is_buf(e)
                {
                    bufs.insert(*name);
                }
            });
            for (name, ty) in self.env.scopes.first().into_iter().flatten() {
                if self.head_is(ty, |h| matches!(h, Ty::Buf)) {
                    bufs.insert(*name);
                }
            }
            crate::ast::visit_expr(body, &mut |e| {
                for st in stmt_list(e) {
                    if let Stmt::Assign { name, value, .. } = st
                        && bufs.contains(name)
                        && let Some(sp) = value.span
                        && self.type_map.get(&value.id).is_some_and(|t| self.head_is(t, |h| matches!(h, Ty::Bytes)))
                    {
                        found.push((*name, sp));
                    }
                }
            });
        }
        for (name, at, init) in index_writes {
            self.diagnostics.retain(|d| !(d.code == Some("E131") && d.line == Some(at.line) && d.message == "Bytes cannot be written in place"));
            let fix = init.and_then(|sp| buf_init_fix(&source, sp));
            self.emit_buf_error(
                "E136",
                format!("`{name}` is Bytes, which cannot be written in place"),
                "only a Buf is written in place: make the variable a Buf (`bytes.buf(n)`, `bytes.thaw(x)`)".to_string(),
                Some(at),
                fix,
            );
        }
        for (name, sp, owned) in kept {
            let rewrite = if owned { format!("bytes.freeze({name})") } else { format!("bytes.to_bytes({name})") };
            self.emit_buf_error(
                "E137",
                format!("the Buf `{name}` is assigned where Bytes is kept"),
                format!("hand the buffer over as Bytes, `bytes.freeze({name})`, or keep a copy, `bytes.to_bytes({name})`"),
                Some(sp),
                Some((sp, rewrite)),
            );
        }
        for (name, sp) in found {
            let fix = buf_init_fix(&source, sp);
            self.emit_buf_error(
                "E136",
                format!("Bytes is assigned to the Buf `{name}`"),
                "a Buf holds bytes no other name holds: assign `bytes.thaw(x)` for a buffer with x's bytes".to_string(),
                Some(sp),
                fix,
            );
        }
    }
}

impl Checker {
    fn report_generic_lends(&mut self, program: &crate::ast::Program) {
        let lends = std::mem::take(&mut self.buf_generic_lends);
        if lends.is_empty() {
            return;
        }
        let mut idents: HashMap<(usize, usize, usize), Sym> = HashMap::new();
        for decl in &program.decls {
            let body = match decl {
                Decl::Fn { body: Some(body), .. } | Decl::Test { body, .. } => body,
                _ => continue,
            };
            crate::ast::visit_expr(body, &mut |e| {
                if let ExprKind::Ident { name } = &e.kind
                    && let Some(sp) = e.span
                {
                    idents.insert((sp.line, sp.col, sp.end_col), *name);
                }
            });
        }
        for at in lends {
            let name = at.and_then(|sp| idents.get(&(sp.line, sp.col, sp.end_col)).copied());
            let shown = name.map_or("this value".to_string(), |n| format!("`{n}`"));
            self.emit_buf_error(
                "E132",
                format!("{shown} is passed to a parameter of a type parameter, which a Buf or a Span cannot be"),
                "a generic function may return or keep its argument, which would give the block a second name; pass `bytes.to_bytes(b)` for a copy".to_string(),
                at,
                name.zip(at).map(|(n, sp)| (sp, format!("bytes.to_bytes({n})"))),
            );
        }
    }
}

fn lend_only(body: &Expr, p: Sym) -> bool {
    let is_p = |e: &Expr| matches!(&unparen(e).kind, ExprKind::Ident { name } if *name == p);
    let mut all = 0usize;
    let mut lent = 0usize;
    crate::ast::visit_expr(body, &mut |e| {
        if is_p(e) && matches!(e.kind, ExprKind::Ident { .. }) {
            all += 1;
        }
        match &e.kind {
            ExprKind::Call { callee, args, named_args, .. } => {
                lent += args.iter().chain(named_args.iter().map(|(_, a)| a)).filter(|a| is_p(a)).count();
                if let ExprKind::Member { object, .. } = &callee.kind && is_p(object) {
                    lent += 1;
                }
            }
            ExprKind::IndexAccess { object, .. } if is_p(object) => lent += 1,
            ExprKind::ForIn { iterable, .. } if is_p(iterable) => lent += 1,
            ExprKind::Pipe { left, .. } if is_p(left) => lent += 1,
            _ => {}
        }
    });
    all == lent
}

fn bytes_param_text(source: &str, decl: Span, p: Sym) -> Option<Span> {
    let written = format!("{p}: Bytes");
    let (at, line) = source.lines().enumerate().skip(decl.line.checked_sub(1)?).take(24).find(|(_, l)| l.contains(&written))?;
    let byte = line.find(&written)?;
    if line[..byte].ends_with("own ") || line[..byte].ends_with("mut ") {
        return None;
    }
    let col = line[..byte].chars().count() + 1;
    Some(Span { line: at + 1, col, end_col: col + written.chars().count() })
}

/// The `Bytes` parameters of `program`'s functions that each body only lends
/// (reads, or passes to calls), with where `p: Bytes` is written: a `Span`
/// takes them as they are, a `Buf` included, without a copy.
pub fn lend_only_byte_params(program: &crate::ast::Program, source: &str) -> Vec<(Sym, Sym, Span)> {
    let mut out = Vec::new();
    for d in &program.decls {
        let Decl::Fn { name, params, body: Some(body), span: Some(decl), .. } = d else { continue };
        for p in params {
            if p.is_mut || p.is_own || !lend_only(body, p.name) {
                continue;
            }
            if let Some(sp) = bytes_param_text(source, *decl, p.name) {
                out.push((*name, p.name, sp));
            }
        }
    }
    out
}

fn runs_closures_in_place(callee: &Expr) -> bool {
    matches!(&callee.kind, ExprKind::Member { object, .. }
        if matches!(&object.kind, ExprKind::Ident { name } if matches!(name.as_str(), "list" | "option" | "result" | "map" | "set" | "string")))
}
