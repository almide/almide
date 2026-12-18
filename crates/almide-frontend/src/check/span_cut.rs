//! A span cut from bytes (#5509, the third of the three reads).
//!
//! `let s = bytes.span(b, at, 16)` and `let s = bytes.need(r, 16)` check once
//! that 16 bytes are there. After that, `bytes.get_int(s, 4, U32Le)` names a
//! constant position, and the compiler checks it against the 16 here, so the
//! read asks no question of its own when it runs (lowering turns it into a
//! read of the bytes the span was cut from). E140 holds a cut to that shape:
//!
//! - the cut is the whole value of a `let`, and its length is a number;
//! - the span is only read: the first argument of `bytes.get_int`,
//!   `get_float` or `get_bool` at a constant position inside the length, of
//!   `bytes.len`, or of `bytes.to_bytes`; not passed on, not captured;
//! - the bytes a `span` was cut from are not assigned, written or handed over
//!   while the span is still read, so what it reads stays where it was cut.

use super::buf_owner::ArgMode;
use super::{err, Checker};
use crate::ast::{visit_expr, Decl, Expr, ExprKind, Span, Stmt};
use crate::bytes_forms::form_suffix;
use almide_base::intern::Sym;
use std::collections::HashSet;

/// `bytes.span(..)` or `bytes.need(..)`: which, and its arguments.
fn cut_call(e: &Expr) -> Option<(&'static str, &[Expr])> {
    let ExprKind::Call { callee, args, .. } = &e.kind else { return None };
    let ExprKind::Member { object, field } = &callee.kind else { return None };
    if !matches!(&object.kind, ExprKind::Ident { name } if name.as_str() == "bytes") {
        return None;
    }
    match field.as_str() {
        "span" => Some(("span", args.as_slice())),
        "need" => Some(("need", args.as_slice())),
        _ => None,
    }
}

fn int_literal(e: &Expr) -> Option<i64> {
    match &e.kind {
        ExprKind::Int { raw, .. } => Some(crate::literals::int_value(raw)),
        ExprKind::Paren { expr } => int_literal(expr),
        _ => None,
    }
}

fn ident(e: &Expr) -> Option<Sym> {
    match &e.kind {
        ExprKind::Ident { name } => Some(*name),
        ExprKind::Paren { expr } => ident(expr),
        _ => None,
    }
}

/// How many bytes a read of a span takes: `bytes.get_int(s, k, U32Le)` is 4.
fn read_width(field: &str, args: &[Expr]) -> Option<i64> {
    let form = |float: bool| {
        let last = args.get(2)?;
        let name = match &last.kind {
            ExprKind::TypeName { name } | ExprKind::Ident { name } => name.as_str().to_string(),
            ExprKind::Member { field, .. } => field.as_str().to_string(),
            _ => return None,
        };
        let suffix = form_suffix(&name, float, false)?;
        Some(if matches!(suffix, "u8" | "i8") {
            1
        } else if suffix.contains("16") {
            2
        } else if suffix.contains("32") {
            4
        } else {
            8
        })
    };
    match field {
        "get_int" => form(false),
        "get_float" => form(true),
        "get_bool" => Some(1),
        _ => None,
    }
}

type Found = Vec<(String, String, Option<Span>)>;

struct Cut {
    name: Sym,
    len: i64,
    /// The variable a `span` was cut from; a `need` reads a Reader's bytes,
    /// which no write reaches.
    base: Option<Sym>,
    at: Option<Span>,
}

impl Checker {
    pub(super) fn check_span_cuts(&mut self, program: &crate::ast::Program) {
        let mut found: Found = Vec::new();
        for decl in &program.decls {
            let body = match decl {
                Decl::Fn { body: Some(b), .. } => b,
                Decl::Test { body, .. } => body,
                Decl::TopLet { value, .. } => value,
                _ => continue,
            };
            let mut bound: HashSet<crate::ast::ExprId> = HashSet::new();
            visit_expr(body, &mut |e| {
                let stmts = match &e.kind {
                    ExprKind::Block { stmts, .. } => stmts,
                    ExprKind::ForIn { body, .. } | ExprKind::While { body, .. } => body,
                    _ => return,
                };
                let tail = match &e.kind {
                    ExprKind::Block { expr, .. } => expr.as_deref(),
                    _ => None,
                };
                for (i, st) in stmts.iter().enumerate() {
                    let Stmt::Let { name, value, .. } = st else { continue };
                    let Some((which, args)) = cut_call(value) else { continue };
                    bound.insert(value.id);
                    let len = args.get(if which == "span" { 2 } else { 1 }).and_then(int_literal);
                    let Some(len) = len.filter(|n| *n >= 0) else {
                        found.push((
                            format!("the length of `bytes.{which}` is written as a number"),
                            format!("the reads of the span are checked against its length when they are compiled; for a length known only when the program runs, read with `bytes.get_int` / `try_get_int`, or copy with `bytes.read_bytes`"),
                            value.span,
                        ));
                        continue;
                    };
                    let base = if which == "span" { args.first().and_then(ident) } else { None };
                    let cut = Cut { name: *name, len, base, at: value.span };
                    self.check_cut_uses(&cut, &stmts[i + 1..], tail, &mut found);
                }
            });
            visit_expr(body, &mut |e| {
                if let Some((which, _)) = cut_call(e)
                    && !bound.contains(&e.id)
                {
                    found.push((
                        format!("`bytes.{which}` is the whole value of a `let`"),
                        format!("write `let s = bytes.{which}(..)` and read `s` at constant positions; the span exists only as that name"),
                        e.span,
                    ));
                }
            });
        }
        for (msg, hint, at) in found {
            let mut d = err(msg, hint, "Span".to_string()).with_code("E140");
            if let Some(sp) = at {
                d.file = self.source_file.clone();
                d.line = Some(sp.line);
                d.col = Some(sp.col);
            }
            self.emit(d);
        }
    }

    /// Every use of the span after its `let`, up to a new binding of its name.
    fn check_cut_uses(&self, cut: &Cut, rest: &[Stmt], tail: Option<&Expr>, found: &mut Found) {
        let name = cut.name;
        let mentions = |e: &Expr| {
            let mut uses = false;
            visit_expr(e, &mut |x| {
                if ident(x) == Some(name) {
                    uses = true;
                }
            });
            uses
        };
        let mut roots: Vec<&Expr> = Vec::new();
        let mut last_use: Option<usize> = None;
        let mut shadowed = false;
        for (k, st) in rest.iter().enumerate() {
            let here = stmt_roots(st);
            if here.iter().any(|e| mentions(e)) {
                last_use = Some(k);
            }
            roots.extend(here);
            if matches!(st, Stmt::Let { name: n, .. } | Stmt::Var { name: n, .. } if *n == name) {
                shadowed = true;
                break;
            }
        }
        let tail = if shadowed { None } else { tail };
        let tail_uses = tail.is_some_and(mentions);
        roots.extend(tail);
        // The reads of the span: the first argument of a reading call.
        let mut allowed: HashSet<crate::ast::ExprId> = HashSet::new();
        let mut in_lambda: HashSet<crate::ast::ExprId> = HashSet::new();
        for root in &roots {
            visit_expr(root, &mut |e| {
                if let ExprKind::Lambda { body, .. } = &e.kind {
                    visit_expr(body, &mut |x| {
                        in_lambda.insert(x.id);
                    });
                }
                let ExprKind::Call { callee, args, .. } = &e.kind else { return };
                let ExprKind::Member { object, field } = &callee.kind else { return };
                if !matches!(&object.kind, ExprKind::Ident { name } if name.as_str() == "bytes") {
                    return;
                }
                let Some(first) = args.first() else { return };
                if ident(first) != Some(name) {
                    return;
                }
                let field = field.as_str();
                match field {
                    "len" | "to_bytes" => {
                        allowed.insert(first.id);
                    }
                    "get_int" | "get_float" | "get_bool" => {
                        // Said once: a read that breaks a rule here is not also
                        // a use of the span outside a read.
                        allowed.insert(first.id);
                        let at = args.get(1).and_then(int_literal);
                        let w = read_width(field, args);
                        match (at, w) {
                            (Some(k), Some(w)) if k >= 0 && k + w <= cut.len => {}
                            (Some(k), Some(w)) => found.push((
                                format!("`bytes.{field}` reads {w} bytes at {k} of a span of {} bytes", cut.len),
                                format!("a read of a span stays inside its length: positions 0 to {} for {w} bytes", cut.len - w),
                                e.span,
                            )),
                            _ => found.push((
                                format!("`bytes.{field}` reads the span `{}` at a position written as a number", name.as_str()),
                                "a span is read at constant positions, each checked when it is compiled; for a position computed at run time, read the bytes the span was cut from".to_string(),
                                e.span,
                            )),
                        }
                    }
                    _ => {}
                }
            });
        }
        for root in &roots {
            visit_expr(root, &mut |e| {
                if ident(e) == Some(name) && (!allowed.contains(&e.id) || in_lambda.contains(&e.id)) {
                    found.push((
                        format!("the span `{}` is only read where it was cut", name.as_str()),
                        "read it with `bytes.get_int` / `get_float` / `get_bool` at a constant position, `bytes.len`, or copy it with `bytes.to_bytes`; it is not passed on, kept or captured".to_string(),
                        e.span,
                    ));
                }
            });
        }
        // The bytes a span was cut from stay as they are while it is read.
        let Some(base) = cut.base else { return };
        let written_in = |e: &Expr| {
            let mut w = false;
            visit_expr(e, &mut |x| {
                if ident(x) == Some(base) && self.arg_modes.get(&x.id).is_some_and(|m| matches!(m, ArgMode::Mut | ArgMode::Own)) {
                    w = true;
                }
            });
            w
        };
        let end = if tail_uses { rest.len() } else { last_use.map_or(0, |k| k + 1) };
        let changed = rest[..end.min(rest.len())].iter().any(|st| {
            let assigned = match st {
                Stmt::Assign { name, .. } | Stmt::IndexAssign { target: name, .. } | Stmt::FieldAssign { target: name, .. } => *name == base,
                _ => false,
            };
            assigned || stmt_roots(st).iter().any(|e| written_in(e))
        }) || (tail_uses && tail.is_some_and(written_in));
        if changed {
            found.push((
                format!("`{}` is changed while the span `{}` cut from it is still read", base.as_str(), name.as_str()),
                format!("read what you need from `{}` first, or cut the span after the change", name.as_str()),
                cut.at,
            ));
        }
    }
}

/// The expressions a statement holds at its top.
fn stmt_roots(st: &Stmt) -> Vec<&Expr> {
    match st {
        Stmt::Let { value, .. } | Stmt::Var { value, .. } | Stmt::Assign { value, .. } | Stmt::LetDestructure { value, .. } => vec![value],
        Stmt::IndexAssign { index, value, .. } => vec![index.as_ref(), value],
        Stmt::FieldAssign { value, .. } => vec![value],
        Stmt::Guard { cond, else_, .. } => vec![cond, else_],
        Stmt::GuardLet { scrutinee, else_, .. } => vec![scrutinee, else_],
        Stmt::Expr { expr, .. } => vec![expr],
        Stmt::Comment { .. } | Stmt::Error { .. } => Vec::new(),
    }
}
