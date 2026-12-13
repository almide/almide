const STORE_NAME_ATTR: &str = "store_name";
const CALLER_PACKAGE_ATTR: &str = "caller_package";
const KEY_READ_ATTR: &str = "key_read";
const KEY_OVERWRITE_ATTR: &str = "key_overwrite";

/// The attributes these rules read. Registration notes whether any loaded fn
/// carries one (`TypeEnv::has_store_rule_fns`).
pub const STORE_RULE_ATTRS: [&str; 4] = [STORE_NAME_ATTR, CALLER_PACKAGE_ATTR, KEY_READ_ATTR, KEY_OVERWRITE_ATTR];

fn store_name_refusal(value: &str) -> Option<String> {
    let label = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.');
    if !value.is_empty() && value.len() <= 64 && value.bytes().all(label) {
        return None;
    }
    Some(format!("`{value}` is not a store name: write 1 to 64 of the characters a-z, A-Z, 0-9, `_`, `-` and `.`"))
}

fn written_as(e: &ast::Expr) -> Option<String> {
    let all = |xs: &[ast::Expr]| xs.iter().map(written_as).collect::<Option<Vec<_>>>().map(|v| v.join(","));
    Some(match &e.kind {
        ast::ExprKind::Ident { name } => name.to_string(),
        ast::ExprKind::String { value, .. } => format!("{value:?}"),
        ast::ExprKind::Int { raw, .. } => raw.clone(),
        ast::ExprKind::Paren { expr } => return written_as(expr),
        ast::ExprKind::Member { object, field } => format!("{}.{field}", written_as(object)?),
        ast::ExprKind::InterpolatedString { parts, .. } => {
            let parts = parts.iter().map(|p| match p {
                ast::StringPart::Lit { value } => Some(format!("{value:?}")),
                ast::StringPart::Expr { expr } => written_as(expr).map(|t| format!("${{{t}}}")),
            });
            format!("$\"{}\"", parts.collect::<Option<Vec<_>>>()?.concat())
        }
        ast::ExprKind::Call { callee, args, named_args, .. } if named_args.is_empty() => {
            format!("{}({})", written_as(callee)?, all(args)?)
        }
        _ => return None,
    })
}

fn bound_args<'a>(params: &[ast::Param], call: &'a ast::Expr, first: Option<&'a ast::Expr>) -> Vec<Option<&'a ast::Expr>> {
    let ast::ExprKind::Call { args, named_args, .. } = &call.kind else { return Vec::new() };
    params.iter().enumerate().map(|(i, p)| {
        if let Some((_, a)) = named_args.iter().find(|(n, _)| *n == p.name) {
            return Some(a);
        }
        match first {
            Some(l) if i == 0 => Some(l),
            Some(_) => args.get(i - 1),
            None => args.get(i),
        }
    }).collect()
}

fn each_body(program: &ast::Program) -> Vec<&ast::Expr> {
    program.decls.iter().filter_map(|d| match d {
        ast::Decl::Fn { body, .. } => body.as_ref(),
        ast::Decl::TopLet { value, .. } => Some(value),
        ast::Decl::Test { body, .. } => Some(body),
        _ => None,
    }).collect()
}

fn arm_paths(body: &ast::Expr) -> std::collections::HashMap<ast::ExprId, Vec<(ast::ExprId, usize)>> {
    let mut paths: std::collections::HashMap<ast::ExprId, Vec<(ast::ExprId, usize)>> = std::collections::HashMap::new();
    ast::visit_expr(body, &mut |e: &ast::Expr| {
        let arms: Vec<Vec<&ast::Expr>> = match &e.kind {
            ast::ExprKind::If { then, else_, .. } | ast::ExprKind::IfLet { then, else_, .. } => vec![vec![&**then], vec![&**else_]],
            ast::ExprKind::Match { arms, .. } => arms.iter().map(|a| a.guard.iter().chain([&a.body]).collect()).collect(),
            _ => return,
        };
        for (i, arm) in arms.into_iter().enumerate() {
            for part in arm {
                ast::visit_expr(part, &mut |x: &ast::Expr| paths.entry(x.id).or_default().push((e.id, i)));
            }
        }
    });
    paths
}

fn kept_values(body: &ast::Expr) -> std::collections::HashSet<ast::ExprId> {
    let mut kept: std::collections::HashSet<ast::ExprId> = std::collections::HashSet::new();
    let keep = |e: &ast::Expr, kept: &mut std::collections::HashSet<ast::ExprId>| {
        ast::visit_expr(e, &mut |x: &ast::Expr| {
            kept.insert(x.id);
        });
    };
    ast::visit_expr(body, &mut |e: &ast::Expr| {
        let stmts: &[ast::Stmt] = match &e.kind {
            ast::ExprKind::If { cond: c, .. } | ast::ExprKind::IfLet { scrutinee: c, .. } | ast::ExprKind::Match { subject: c, .. } => {
                keep(c, &mut kept);
                return;
            }
            ast::ExprKind::While { cond, body } => {
                keep(cond, &mut kept);
                body
            }
            ast::ExprKind::ForIn { body, .. } => body,
            ast::ExprKind::Block { stmts, .. } => stmts,
            _ => return,
        };
        for s in stmts {
            match s {
                ast::Stmt::Let { value, .. }
                | ast::Stmt::LetDestructure { value, .. }
                | ast::Stmt::Var { value, .. }
                | ast::Stmt::Assign { value, .. }
                | ast::Stmt::IndexAssign { value, .. }
                | ast::Stmt::FieldAssign { value, .. } => keep(value, &mut kept),
                ast::Stmt::Guard { cond, .. } => keep(cond, &mut kept),
                ast::Stmt::GuardLet { scrutinee, .. } => keep(scrutinee, &mut kept),
                _ => {}
            }
        }
    });
    kept
}

struct KeyUse {
    id: ast::ExprId,
    order: usize,
    overwrite: bool,
    at: (String, String),
    callee: String,
    span: Option<ast::Span>,
    inside: std::collections::HashSet<ast::ExprId>,
}

impl Checker {
    pub(crate) fn check_store_rules(&mut self, program: &ast::Program) {
        if !self.env.has_store_rule_fns {
            return;
        }
        let mut found: Vec<Diagnostic> = Vec::new();
        self.check_store_names(program, &mut found);
        for body in each_body(program) {
            self.check_read_then_overwrite(body, &mut found);
        }
        for d in found {
            self.diagnostics.push(d);
        }
    }

    fn check_store_names(&self, program: &ast::Program, found: &mut Vec<Diagnostic>) {
        let mut piped: std::collections::HashSet<ast::ExprId> = std::collections::HashSet::new();
        let mut callees: std::collections::HashSet<ast::ExprId> = std::collections::HashSet::new();
        for_each_body(program, &mut |e: &ast::Expr| match &e.kind {
            ast::ExprKind::Pipe { right, .. } => {
                piped.insert(right.id);
            }
            ast::ExprKind::Call { callee, .. } => {
                callees.insert(callee.id);
            }
            _ => {}
        });
        let scoped = |decl: &ast::Decl| fn_attr(decl, STORE_NAME_ATTR).is_some() || fn_attr(decl, CALLER_PACKAGE_ATTR).is_some();
        for_each_body(program, &mut |e: &ast::Expr| {
            if matches!(e.kind, ast::ExprKind::Member { .. } | ast::ExprKind::Ident { .. }) && !callees.contains(&e.id) {
                if let Some((module, func)) = self.stdlib_callee(e)
                    && stdlib_fn_decl(&module, &func).is_some_and(scoped)
                {
                    found.push(self.e123(&format!("{module}.{func}"), "it is named as a value here, so the store's name is not written where the checker can read it and the call is not tied to the package that makes it; call it with the name written in place", e.span));
                }
                return;
            }
            let (call, first) = match &e.kind {
                ast::ExprKind::Pipe { left, right } => (&**right, Some(&**left)),
                ast::ExprKind::Call { .. } if !piped.contains(&e.id) => (e, None),
                _ => return,
            };
            let ast::ExprKind::Call { callee, .. } = &call.kind else { return };
            let Some((module, func)) = self.stdlib_callee(callee) else { return };
            let Some(decl @ ast::Decl::Fn { params, .. }) = stdlib_fn_decl(&module, &func) else { return };
            if !scoped(decl) {
                return;
            }
            let callee_name = format!("{module}.{func}");
            if first.is_some() {
                found.push(self.e123(&callee_name, "it is piped into here; call it directly with the name written in place", call.span.or(e.span)));
                return;
            }
            let bound = bound_args(params, call, first);
            let Some(attr) = fn_attr(decl, STORE_NAME_ATTR) else { return };
            for p in positional_idents(attr) {
                let arg = params.iter().position(|q| q.name == p).and_then(|i| bound[i]);
                match arg.map(|a| (&a.kind, a.span)) {
                    Some((ast::ExprKind::String { value, .. }, span)) => {
                        if let Some(why) = store_name_refusal(value) {
                            found.push(self.e123(&callee_name, &why, span.or(call.span)));
                        }
                    }
                    Some((_, span)) => found.push(self.e123(&callee_name, "the store's name must be a string literal: a program's stores are the ones its source names, so no input can make one", span.or(call.span))),
                    None => {}
                }
            }
        });
    }

    fn check_read_then_overwrite(&self, body: &ast::Expr, found: &mut Vec<Diagnostic>) {
        let mut piped: std::collections::HashSet<ast::ExprId> = std::collections::HashSet::new();
        ast::visit_expr(body, &mut |e: &ast::Expr| {
            if let ast::ExprKind::Pipe { right, .. } = &e.kind {
                piped.insert(right.id);
            }
        });
        let mut uses: Vec<KeyUse> = Vec::new();
        let mut order = 0usize;
        ast::visit_expr(body, &mut |e: &ast::Expr| {
            order += 1;
            let (call, first) = match &e.kind {
                ast::ExprKind::Pipe { left, right } => (&**right, Some(&**left)),
                ast::ExprKind::Call { .. } if !piped.contains(&e.id) => (e, None),
                _ => return,
            };
            let ast::ExprKind::Call { callee, .. } = &call.kind else { return };
            let Some((module, func, receiver)) = self.keyed_callee(callee) else { return };
            let first = first.or(receiver);
            let Some(decl @ ast::Decl::Fn { params, .. }) = stdlib_fn_decl(&module, &func) else { return };
            let (attr, overwrite) = match (fn_attr(decl, KEY_READ_ATTR), fn_attr(decl, KEY_OVERWRITE_ATTR)) {
                (Some(a), _) => (a, false),
                (None, Some(a)) => (a, true),
                (None, None) => return,
            };
            let named = positional_idents(attr);
            let [store, key] = named.as_slice() else { return };
            let bound = bound_args(params, call, first);
            let arg = |n: Sym| params.iter().position(|q| q.name == n).and_then(|i| bound[i]).and_then(written_as);
            let (Some(store), Some(key)) = (arg(*store), arg(*key)) else { return };
            let mut inside = std::collections::HashSet::new();
            ast::visit_expr(e, &mut |x: &ast::Expr| {
                inside.insert(x.id);
            });
            uses.push(KeyUse { id: e.id, order, overwrite, at: (store, key), callee: format!("{module}.{func}"), span: call.span.or(e.span), inside });
        });
        if !uses.iter().any(|u| u.overwrite) || !uses.iter().any(|u| !u.overwrite) {
            return;
        }
        let paths = arm_paths(body);
        let kept = kept_values(body);
        let no_path: Vec<(ast::ExprId, usize)> = Vec::new();
        let one_path = |a: ast::ExprId, b: ast::ExprId| {
            let (pa, pb) = (paths.get(&a).unwrap_or(&no_path), paths.get(&b).unwrap_or(&no_path));
            !pa.iter().any(|(node, arm)| pb.iter().any(|(n, other)| n == node && other != arm))
        };
        for w in uses.iter().filter(|u| u.overwrite) {
            let read = uses.iter().find(|r| {
                let inside = w.inside.contains(&r.id);
                !r.overwrite && r.at == w.at && (inside || (r.order < w.order && kept.contains(&r.id))) && one_path(r.id, w.id)
            });
            if let Some(r) = read {
                found.push(self.e124(&w.callee, &r.callee, r.span.map(|s| s.line.to_string()), w.span));
            }
        }
    }

    fn keyed_callee<'a>(&self, callee: &'a ast::Expr) -> Option<(String, String, Option<&'a ast::Expr>)> {
        if let Some((module, func)) = self.stdlib_callee(callee) {
            return Some((module, func, None));
        }
        let ast::ExprKind::Member { object, field } = &callee.kind else { return None };
        let Ty::Named(type_name, _) = resolve_ty(self.type_map.get(&object.id)?, &self.uf) else { return None };
        let type_name = type_name.as_str();
        let module = match type_name.rsplit_once('.') {
            Some((m, _)) => m.to_string(),
            None => {
                let suffix = format!(".{type_name}");
                let owner = self.env.types.keys().find(|k| k.as_str().len() > suffix.len() && k.as_str().ends_with(&suffix))?;
                owner.as_str()[..owner.as_str().len() - suffix.len()].to_string()
            }
        };
        self.env.functions.contains_key(&sym(&format!("{module}.{field}"))).then(|| (module, field.to_string(), Some(&**object)))
    }

    fn e123(&self, callee: &str, why: &str, span: Option<ast::Span>) -> Diagnostic {
        let d = Diagnostic::error(
            format!("`{callee}`: {why}"),
            "write the store where it is named, as `let sessions = kv.store(\"sessions\")`; a store belongs to the package whose source names it, and a function that works on another package's store takes the handle as a parameter".to_string(),
            format!("the store named by {callee}"),
        )
        .with_code("E123");
        self.located(d, span)
    }

    fn e124(&self, write: &str, read: &str, read_line: Option<String>, span: Option<ast::Span>) -> Diagnostic {
        let at = read_line.map(|l| format!(" on line {l}")).unwrap_or_default();
        let d = Diagnostic::error(
            format!("`{write}` overwrites a key whose value this function read with `{read}`{at} and kept: the value may have changed in between, and that change would be lost"),
            "decide inside one `kv.update(store, key, (cur) => ...)`: its function gets the value at the moment it is replaced. A counter is `kv.incr`, read-and-remove is `kv.take`, and to store a value whatever is there, `kv.update(store, key, (_) => some(value))`".to_string(),
            format!("the key written by {write}"),
        )
        .with_code("E124");
        self.located(d, span)
    }
}
