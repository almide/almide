//! The surface of `bytes` after Bytes 2.0 (#5509), see `crate::bytes_forms`.
//!
//! - E138: a call to a function `bytes` no longer has: one named for its width
//!   (`bytes.get_u32_le(b, at)`, now `bytes.try_get_int(b, at, U32Le)`), or one of
//!   the list-shaped functions (`bytes.filter(b, f)`, now
//!   `bytes.from_list(list.filter(bytes.to_list(b), f))`). Each carries the
//!   rewrite `almide fix` applies.
//! - E138 too: `bytes.try_get_bool(..)` taken apart as an Option (`??`, a
//!   `match` on `some` / `none`). It answered `Bool?`; it now stops outside
//!   the bytes, and `try_get_bool` is the read that answers none.
//! - E139: a form not written at the call. The form picks the function the
//!   call compiles to, so it is a constant: a form chosen at run time would be
//!   a dispatch on every read, which nothing in the source would show.

use super::{err, Checker};
use crate::ast::{Decl, Expr, ExprKind, Span};
use crate::bytes_forms::{folded, form_fn, form_suffix, list_shaped, reads_from_back};
use std::collections::HashSet;

/// A call on `bytes`: where its callee is written, the field, the spans of
/// the arguments written in the parentheses, the constructor-like name of the
/// last one, and whether the call is the right of `|>`.
struct BytesCall {
    id: crate::ast::ExprId,
    callee: Option<Span>,
    field: String,
    args: Vec<Option<Span>>,
    last_form: Option<String>,
    piped: bool,
    /// `x |> bytes.f`, with no parentheses.
    bare: bool,
}

fn bytes_call(e: &Expr, piped: bool) -> Option<BytesCall> {
    let ExprKind::Call { callee, args, .. } = &e.kind else { return None };
    let ExprKind::Member { object, field, .. } = &callee.kind else { return None };
    let ExprKind::Ident { name } = &object.kind else { return None };
    if name.as_str() != "bytes" {
        return None;
    }
    let last_form = args.last().and_then(|a| match &a.kind {
        ExprKind::TypeName { name, .. } | ExprKind::Ident { name } => Some(name.as_str().to_string()),
        ExprKind::Member { object, field, .. } if matches!(&object.kind, ExprKind::Ident { name } if name.as_str() == "bytes") => Some(field.as_str().to_string()),
        _ => None,
    });
    Some(BytesCall {
        id: e.id,
        callee: callee.span,
        field: field.as_str().to_string(),
        args: args.iter().map(|a| a.span).collect(),
        last_form,
        piped,
        bare: false,
    })
}

fn calls_of(body: &Expr) -> Vec<BytesCall> {
    let mut piped: HashSet<crate::ast::ExprId> = HashSet::new();
    let mut out = Vec::new();
    crate::ast::visit_expr(body, &mut |e| {
        if let ExprKind::Pipe { right, .. } = &e.kind {
            if let Some(c) = bytes_call(right, true) {
                piped.insert(right.id);
                out.push(c);
            } else if let ExprKind::Member { object, field, .. } = &right.kind
                && matches!(&object.kind, ExprKind::Ident { name } if name.as_str() == "bytes")
            {
                out.push(BytesCall { id: right.id, callee: right.span, field: field.as_str().to_string(), args: Vec::new(), last_form: None, piped: true, bare: true });
            }
        }
    });
    crate::ast::visit_expr(body, &mut |e| {
        if !piped.contains(&e.id)
            && let Some(c) = bytes_call(e, false)
        {
            out.push(c);
        }
    });
    out
}

/// The expressions whose value is taken apart as an Option: the left of
/// `??`, and the subject of a `match` with a `some` or `none` arm.
fn read_as_option(body: &Expr) -> HashSet<crate::ast::ExprId> {
    use crate::ast::Pattern;
    let mut out = HashSet::new();
    crate::ast::visit_expr(body, &mut |e| match &e.kind {
        ExprKind::UnwrapOr { expr, .. } => {
            out.insert(expr.id);
        }
        ExprKind::Match { subject, arms } if arms.iter().any(|a| matches!(a.pattern, Pattern::Some { .. } | Pattern::None)) => {
            out.insert(subject.id);
        }
        _ => {}
    });
    out
}

/// Positions in the source as (line, column), both from 1, columns in chars.
struct Text<'s> {
    lines: Vec<&'s str>,
}

impl<'s> Text<'s> {
    fn new(source: &'s str) -> Self {
        Text { lines: source.split('\n').collect() }
    }

    fn char_at(&self, line: usize, col: usize) -> Option<char> {
        self.lines.get(line.checked_sub(1)?)?.chars().nth(col.checked_sub(1)?)
    }

    /// The position after (line, col), across line ends; empty lines are passed over.
    fn next(&self, line: usize, col: usize) -> Option<(usize, usize)> {
        if col < self.lines.get(line.checked_sub(1)?)?.chars().count() {
            return Some((line, col + 1));
        }
        let mut l = line + 1;
        while l <= self.lines.len() {
            if !self.lines[l - 1].is_empty() {
                return Some((l, 1));
            }
            l += 1;
        }
        None
    }

    /// The `)` that closes the `(` at (line, col), skipping strings.
    fn closing(&self, mut at: (usize, usize)) -> Option<(usize, usize)> {
        let mut depth = 0i32;
        let mut quote = false;
        loop {
            let c = self.char_at(at.0, at.1)?;
            if quote {
                if c == '\\' {
                    at = self.next(at.0, at.1)?;
                } else if c == '"' {
                    quote = false;
                }
            } else {
                match c {
                    '"' => quote = true,
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return (c == ')').then_some(at);
                        }
                    }
                    _ => {}
                }
            }
            at = self.next(at.0, at.1)?;
        }
    }

    /// The last character before (line, col) that is not white space, and where.
    fn before(&self, (mut line, mut col): (usize, usize)) -> Option<(char, usize, usize)> {
        loop {
            if col > 1 {
                col -= 1;
            } else {
                line = line.checked_sub(1).filter(|l| *l >= 1)?;
                col = self.lines.get(line - 1)?.chars().count() + 1;
                continue;
            }
            let c = self.char_at(line, col)?;
            if !c.is_whitespace() {
                return Some((c, line, col));
            }
        }
    }

    /// The first `(` at or after (line, col).
    fn open_paren(&self, mut at: (usize, usize)) -> Option<(usize, usize)> {
        loop {
            match self.char_at(at.0, at.1)? {
                '(' => return Some(at),
                c if c.is_whitespace() => at = self.next(at.0, at.1)?,
                _ => return None,
            }
        }
    }

    /// The text from `from` up to, not including, `to`, on one line.
    fn slice(&self, line: usize, from: usize, to: usize) -> Option<String> {
        let l = self.lines.get(line.checked_sub(1)?)?;
        Some(l.chars().skip(from.checked_sub(1)?).take(to.checked_sub(from)?).collect())
    }
}

/// Where `bytes.<field>` is written for this callee: (line, column of
/// `bytes`, column of the field, column past the field).
fn callee_text(text: &Text, callee: Option<Span>, field: &str) -> Option<(usize, usize, usize, usize)> {
    let sp = callee?;
    let whole = format!("bytes.{field}");
    let line = text.lines.get(sp.line.checked_sub(1)?)?;
    let from: String = line.chars().skip(sp.col.checked_sub(1)?).collect();
    if !from.starts_with(&whole) {
        return None;
    }
    let field_col = sp.col + "bytes.".len();
    Some((sp.line, sp.col, field_col, field_col + field.chars().count()))
}

impl Checker {
    pub(super) fn check_bytes_surface(&mut self, program: &crate::ast::Program) {
        if self.in_byte_owner_module() {
            return;
        }
        let source = self.source_text.clone().unwrap_or_default();
        let text = Text::new(&source);
        let mut found: Vec<(&'static str, String, String, Option<Span>, Option<(Span, String)>)> = Vec::new();
        let mut reported: HashSet<usize> = HashSet::new();
        for decl in &program.decls {
            let body = match decl {
                Decl::Fn { body: Some(b), .. } => b,
                Decl::Test { body, .. } => body,
                Decl::TopLet { value, .. } => value,
                _ => continue,
            };
            let as_option = read_as_option(body);
            for call in calls_of(body) {
                let at = call.callee;
                // `bytes.get_bool` answered `Bool?` before #5509; it now stops
                // outside the bytes, and the read that answers none is
                // `try_get_bool`. A call taken apart as an Option is the old one.
                if call.field == "get_bool" && as_option.contains(&call.id) {
                    reported.extend(at.map(|s| s.line));
                    let fix = callee_text(&text, call.callee, &call.field).map(|(l, _, f, end)| (Span { line: l, col: f, end_col: end }, "try_get_bool".to_string()));
                    found.push((
                        "E138",
                        "`bytes.get_bool` stops outside the bytes now; the read that answers none is `bytes.try_get_bool`".to_string(),
                        "`get_bool(b, pos)` answers a Bool and stops when pos is outside 0..len; `try_get_bool(b, pos)` answers `Bool?` as `get_bool` did".to_string(),
                        at,
                        fix,
                    ));
                    continue;
                }
                if let Some((new, form)) = folded(&call.field) {
                    reported.extend(at.map(|s| s.line));
                    let place = callee_text(&text, call.callee, &call.field);
                    let close = place.and_then(|(l, _, _, end)| text.open_paren((l, end))).and_then(|p| text.closing(p));
                    let rename = place.map(|(l, _, f, end)| (Span { line: l, col: f, end_col: end }, new.clone()));
                    // After `(` the form goes in as it is; after a trailing `,`
                    // it goes right after that comma, with its own.
                    let insert = close.map(|(cl, cc)| match text.before((cl, cc)) {
                        Some(('(', _, _)) => (Span { line: cl, col: cc, end_col: cc }, form.to_string()),
                        Some((',', l, c)) => (Span { line: l, col: c + 1, end_col: c + 1 }, format!(" {form},")),
                        _ => (Span { line: cl, col: cc, end_col: cc }, format!(", {form}")),
                    });
                    let message = format!("`bytes.{}` is now `bytes.{new}` with the form `{form}`", call.field);
                    let hint = format!("the width and the byte order are an argument now: `bytes.{new}(.., {form})`; the call compiles to the same read or write");
                    // A call on one line is rewritten in one edit, from the
                    // field to the `)`; one over several lines in two, the
                    // name and the form, which `almide fix` applies together.
                    let one_line = place.zip(close).and_then(|((l, _, f, end), (cl, cc))| {
                        let (ol, oc) = text.open_paren((l, end))?;
                        if cl != l || ol != l {
                            return None;
                        }
                        let inside = text.slice(l, oc + 1, cc)?;
                        let trimmed = inside.trim_end();
                        let args = if trimmed.trim().is_empty() {
                            form.to_string()
                        } else if trimmed.ends_with(',') {
                            format!("{trimmed} {form}")
                        } else {
                            format!("{trimmed}, {form}")
                        };
                        Some((Span { line: l, col: f, end_col: cc + 1 }, format!("{new}({args})")))
                    });
                    if let Some(fix) = one_line {
                        found.push(("E138", message, hint, at, Some(fix)));
                    } else {
                        found.push(("E138", message, hint.clone(), at, rename.clone().filter(|_| insert.is_some())));
                        if rename.is_some() && insert.is_some() {
                            found.push((
                                "E138",
                                format!("the form `{form}` for `bytes.{new}`"),
                                format!("the call is written over several lines: the form goes in as the last argument; {hint}"),
                                insert.as_ref().map(|(s, _)| *s),
                                insert,
                            ));
                        }
                    }
                    continue;
                }
                if let Some(answers_bytes) = list_shaped(&call.field) {
                    reported.extend(at.map(|s| s.line));
                    let f = call.field.as_str();
                    let fix = self.list_shaped_fix(&text, &call, answers_bytes);
                    let shown = if reads_from_back(f) {
                        format!("list.{f}(list.reverse(bytes.to_list(b)), ..), which keeps the last of equal largest bytes as `bytes.{f}` did")
                    } else if answers_bytes {
                        format!("bytes.from_list(list.{f}(bytes.to_list(b), ..))")
                    } else {
                        format!("list.{f}(bytes.to_list(b), ..)")
                    };
                    found.push((
                        "E138",
                        format!("`bytes` has no `{f}`: write `{shown}`"),
                        format!("`bytes.{f}` made a list of the bytes and called `list.{f}`; the list is now written where it is made"),
                        at,
                        fix,
                    ));
                    continue;
                }
                if let Some((_, float, array)) = form_fn(&call.field) {
                    let ok = call.last_form.as_deref().is_some_and(|n| form_suffix(n, float, array).is_some());
                    if !ok {
                        let kind = if float { "FloatForm" } else { "IntForm" };
                        let one_byte = if array { " (an array read has no `U8` or `I8`: use `bytes.slice`)" } else { "" };
                        found.push((
                            "E139",
                            format!("the form of `bytes.{}` is written at the call{one_byte}", call.field),
                            format!("name one `{kind}` constructor, such as `{}`: the form picks the read or write the call compiles to, so it is not chosen at run time", if float { "F64Le" } else { "U32Le" }),
                            call.args.last().copied().flatten().or(at),
                            None,
                        ));
                    }
                }
            }
        }
        // The call to a function `bytes` no longer offers is said once, here.
        if !reported.is_empty() {
            self.diagnostics.retain(|d| {
                let same_line = d.line.is_some_and(|l| reported.contains(&l));
                !(same_line && matches!(d.code, Some("E420") | Some("E002") | Some("E001") | Some("E005") | Some("E034")))
            });
        }
        for (code, msg, hint, at, fix) in found {
            let d = err(msg, hint, "bytes".to_string());
            let mut d = match code {
                "E138" => d.with_code("E138"),
                _ => d.with_code("E139"),
            };
            if let Some((sp, t)) = fix {
                d = d.with_machine_fix(sp.line, sp.col, sp.end_col, t);
            }
            if let Some(sp) = at {
                d.file = self.source_file.clone();
                d.line = Some(sp.line);
                d.col = Some(sp.col);
            }
            self.emit(d);
        }
    }

    /// `bytes.f(b, rest)` → `list.f(bytes.to_list(b), rest)`, and `b |>
    /// bytes.f(rest)` → `b |> bytes.to_list |> list.f(rest)`, each followed by
    /// `bytes.from_list` when f answered Bytes. Only a call written on one
    /// line is rewritten.
    fn list_shaped_fix(&self, text: &Text, call: &BytesCall, answers_bytes: bool) -> Option<(Span, String)> {
        let f = call.field.as_str();
        let (line, start, _, end) = callee_text(text, call.callee, f)?;
        let tail = if answers_bytes { " |> bytes.from_list" } else { "" };
        let back = reads_from_back(f);
        let piped_list = if back { "bytes.to_list |> list.reverse" } else { "bytes.to_list" };
        if call.bare {
            return Some((Span { line, col: start, end_col: end }, format!("{piped_list} |> list.{f}{tail}")));
        }
        let open = text.open_paren((line, end))?;
        let close = text.closing(open)?;
        if open.0 != line || close.0 != line {
            return None;
        }
        let inside = text.slice(line, open.1 + 1, close.1)?;
        let span = Span { line, col: start, end_col: close.1 + 1 };
        if call.piped {
            return Some((span, format!("{piped_list} |> list.{f}({inside}){tail}")));
        }
        call.args.first()?;
        let rest_from = call.args.get(1).copied().flatten().map(|s| s.col);
        let (first_text, rest) = match rest_from {
            Some(col) => {
                let head = text.slice(line, open.1 + 1, col)?;
                let head = head.trim_end().strip_suffix(',')?.trim().to_string();
                (head, format!(", {}", text.slice(line, col, close.1)?.trim_end()))
            }
            None => (inside.trim().to_string(), String::new()),
        };
        let source = if back { format!("list.reverse(bytes.to_list({first_text}))") } else { format!("bytes.to_list({first_text})") };
        let inner = format!("list.{f}({source}{rest})");
        Some((span, if answers_bytes { format!("bytes.from_list({inner})") } else { inner }))
    }
}
