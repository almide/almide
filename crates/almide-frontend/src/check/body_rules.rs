struct HeaderWrite {
    fields: Vec<Sym>,
    owned: Vec<String>,
}

const HEADER_WRITE_ATTR: &str = "header_write";
const LITERAL_MEDIA_ATTR: &str = "literal_media";
const MEDIA_TABLE_ATTR: &str = "media_table";

fn stdlib_fn_decl(module: &str, func: &str) -> Option<&'static ast::Decl> {
    if !almide_lang::stdlib_info::is_bundled_module(module) {
        return None;
    }
    let program = almide_lang::parse_cached(almide_lang::stdlib_info::bundled_source(module)?)?;
    program.decls.iter().find(|d| matches!(d, ast::Decl::Fn { name, .. } if name.as_str() == func))
}

fn fn_attr<'a>(decl: &'a ast::Decl, name: &str) -> Option<&'a ast::Attribute> {
    let ast::Decl::Fn { attrs, .. } = decl else { return None };
    attrs.iter().find(|a| a.name.as_str() == name)
}

fn positional_idents(attr: &ast::Attribute) -> Vec<Sym> {
    attr.args.iter()
        .filter(|a| a.name.is_none())
        .filter_map(|a| match &a.value { ast::AttrValue::Ident { name } => Some(*name), _ => None })
        .collect()
}

fn listed_strings(module: &str, list_fn: &str) -> Vec<String> {
    let Some(ast::Decl::Fn { body: Some(body), .. }) = stdlib_fn_decl(module, list_fn) else { return Vec::new() };
    let ast::ExprKind::List { elements } = &body.kind else { return Vec::new() };
    elements.iter()
        .filter_map(|e| match &e.kind { ast::ExprKind::String { value, .. } => Some(value.clone()), _ => None })
        .collect()
}

fn literal_media_table(module: &str, decl: &ast::Decl) -> Vec<String> {
    let simple = |t: &ast::TypeExpr| match t { ast::TypeExpr::Simple { name } => Some(*name), _ => None };
    let ast::Decl::Fn { return_type, .. } = decl else { return Vec::new() };
    let Some(built) = simple(return_type) else { return Vec::new() };
    let Some(program) = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached) else { return Vec::new() };
    program.decls.iter()
        .filter(|d| matches!(d, ast::Decl::Fn { params, .. } if params.first().and_then(|p| simple(&p.ty)) == Some(built)))
        .filter_map(|d| fn_attr(d, MEDIA_TABLE_ATTR))
        .flat_map(|a| a.args.iter().filter_map(|x| match &x.value { ast::AttrValue::String { value } => Some(value.to_ascii_lowercase()), _ => None }))
        .collect()
}

fn typed_table() -> Vec<String> {
    stdlib_fn_decl("http", "typed").map(|d| literal_media_table("http", d)).unwrap_or_default()
}

fn header_write_of(module: &str, func: &str) -> Option<HeaderWrite> {
    let attr = fn_attr(stdlib_fn_decl(module, func)?, HEADER_WRITE_ATTR)?;
    let owned_fn = attr.args.iter()
        .filter(|a| a.name.is_some_and(|n| n.as_str() == "owned"))
        .find_map(|a| match &a.value { ast::AttrValue::String { value } => Some(value.clone()), _ => None })?;
    let fields = positional_idents(attr);
    let owned = listed_strings(module, &owned_fn);
    (!fields.is_empty() && !owned.is_empty()).then_some(HeaderWrite { fields, owned })
}

fn is_tchar(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)
}

fn media_refusal(value: &str, table: &[String], granted: &[String]) -> Option<String> {
    let essence = value.split(';').next().unwrap_or("").trim();
    let Some((ty, sub)) = essence.split_once('/') else {
        return Some(format!("`{value}` is not a media type: write `type/subtype`, as `text/csv`"));
    };
    if ty.is_empty() || sub.is_empty() || !ty.chars().all(is_tchar) || !sub.chars().all(is_tchar) || value.contains(',') {
        return Some(format!("`{value}` is not a media type: write one `type/subtype`, as `text/csv`, with `; name=value` parameters after it"));
    }
    let t = essence.to_ascii_lowercase();
    if granted.iter().any(|g| g == media_owners::ANY) {
        return None;
    }
    if let Some((_, owner)) = media_owners::stdlib_owners().iter().find(|(p, _)| media_owners::matches(&t, p)) {
        let module = owner.split('.').next().unwrap_or(owner);
        return Some(format!("`{essence}` runs script in a browser and is owned by `{module}`: build the body with the `{module}` builders, whose type serves it"));
    }
    if media_owners::script_capable().iter().any(|p| media_owners::matches(&t, p)) {
        if granted.contains(&t) {
            return None;
        }
        return Some(format!(
            "`{essence}` runs script in a browser, so it is served only by a type that owns it (a package's safe type) or when the application names this exact type in almide.toml: `[trust] media = {{ \"self\" = [\"{t}\"] }}` (ADR-0032 D7)"
        ));
    }
    if table.contains(&t) || granted.iter().any(|g| media_owners::matches(&t, g)) {
        return None;
    }
    Some(format!(
        "`{essence}` is not one of the non-script media types it serves ({}); a type the application serves itself is granted in almide.toml: `[trust] media = {{ \"self\" = [\"{t}\"] }}`",
        if table.is_empty() { "none listed".to_string() } else { table.join(", ") },
    ))
}

use crate::media_owners;

impl Checker {
    pub(crate) fn check_body_rules(&mut self, program: &ast::Program) {
        let mut piped: std::collections::HashSet<ast::ExprId> = std::collections::HashSet::new();
        let mut callees: std::collections::HashSet<ast::ExprId> = std::collections::HashSet::new();
        let mut collect = |e: &ast::Expr| match &e.kind {
            ast::ExprKind::Pipe { right, .. } => {
                piped.insert(right.id);
            }
            ast::ExprKind::Call { callee, .. } => {
                callees.insert(callee.id);
            }
            _ => {}
        };
        for_each_body(program, &mut collect);
        let mut found: Vec<Diagnostic> = Vec::new();
        let mut on = |e: &ast::Expr| {
            if matches!(e.kind, ast::ExprKind::Member { .. } | ast::ExprKind::Ident { .. }) && !callees.contains(&e.id) {
                if let Some((module, func)) = self.stdlib_callee(e)
                    && let Some(decl) = stdlib_fn_decl(&module, &func)
                    && fn_attr(decl, LITERAL_MEDIA_ATTR).is_some()
                {
                    found.push(self.e117(&format!("{module}.{func}"), "it is named as a value here, so its media type is never a literal the checker can read; call it with the media type written in place", e.span));
                }
                return;
            }
            let (call, first) = match &e.kind {
                ast::ExprKind::Pipe { left, right } => (&**right, Some(&**left)),
                ast::ExprKind::Call { .. } if !piped.contains(&e.id) => (e, None),
                _ => return,
            };
            let ast::ExprKind::Call { callee, args, named_args, .. } = &call.kind else { return };
            let Some((module, func)) = self.stdlib_callee(callee) else { return };
            let Some(decl @ ast::Decl::Fn { params, .. }) = stdlib_fn_decl(&module, &func) else { return };
            let bound: Vec<Option<&ast::Expr>> = params.iter().enumerate().map(|(i, p)| {
                if let Some((_, a)) = named_args.iter().find(|(n, _)| *n == p.name) {
                    return Some(a);
                }
                match first {
                    Some(l) if i == 0 => Some(l),
                    Some(_) => args.get(i - 1),
                    None => args.get(i),
                }
            }).collect();
            let arg_named = |n: Sym| params.iter().position(|p| p.name == n).and_then(|i| bound[i]);
            let callee_name = format!("{module}.{func}");
            if let Some(attr) = fn_attr(decl, LITERAL_MEDIA_ATTR) {
                let table = literal_media_table(&module, decl);
                for p in positional_idents(attr) {
                    match arg_named(p).map(|a| (&a.kind, a.span)) {
                        Some((ast::ExprKind::String { value, .. }, span)) => {
                            if let Some(why) = media_refusal(value, &table, &self.own_media_grants()) {
                                found.push(self.e117(&callee_name, &why, span.or(call.span)));
                            }
                        }
                        Some(_) if self.own_media_grants().iter().any(|g| g == media_owners::ANY) => {}
                        Some((_, span)) => found.push(self.e117(&callee_name, "its media type must be a string literal: the checker reads it to refuse a type only a safe module may serve; pick the type with a `match` over literals, or, in an application that answers for every type it serves (a CGI host, a proxy), grant it any: `[trust] media = { \"self\" = [\"*/*\"] }`", span.or(call.span))),
                        None => {}
                    }
                }
            }
            let Some(hw) = header_write_of(&module, &func).or_else(|| self.dispatched_header_write(&module, &func, &bound)) else {
                return;
            };
            let owned = |n: &ast::Expr| match &n.kind {
                ast::ExprKind::String { value, .. } => hw.owned.iter().find(|o| o.eq_ignore_ascii_case(value)).map(|_| value.clone()),
                _ => None,
            };
            let hit = match hw.fields.as_slice() {
                [name, _value] => arg_named(*name).and_then(owned),
                [pairs] => match arg_named(*pairs).map(|a| &a.kind) {
                    Some(ast::ExprKind::List { elements }) => elements.iter().find_map(|p| match &p.kind {
                        ast::ExprKind::Tuple { elements: kv } if kv.len() == 2 => owned(&kv[0]),
                        _ => None,
                    }),
                    _ => None,
                },
                _ => None,
            };
            if let Some(header) = hit {
                let fix = self.owned_header_fix(callee, call, first, &bound, params, &hw);
                found.push(self.e116(&callee_name, &header, call.span.or(e.span), fix));
            }
        };
        for_each_body(program, &mut on);
        for d in found {
            self.diagnostics.push(d);
        }
    }

    fn own_media_grants(&self) -> Vec<String> {
        let of_a_dependency = self.current_module_prefix.as_deref().is_some_and(|m| {
            let root = m.split('.').next().unwrap_or(m);
            self.env.dep_root_modules.contains(&almide_base::intern::sym(root))
        });
        if of_a_dependency { Vec::new() } else { media_owners::self_grants(self.source_file.as_deref()) }
    }

    fn located(&self, mut d: Diagnostic, span: Option<ast::Span>) -> Diagnostic {
        d.file = self.source_file.clone();
        if let Some(s) = span {
            d.line = Some(s.line);
            d.col = Some(s.col);
            d.end_col = Some(s.end_col);
        }
        d
    }

    fn e117(&self, callee: &str, why: &str, span: Option<ast::Span>) -> Diagnostic {
        let d = Diagnostic::error(
            format!("`{callee}`: {why}"),
            "a body of another media type is `http.typed(\"text/csv\", bytes)` with the type written as a literal; HTML is `html.*`, and SVG or another script-capable type is the safe type of the package that owns it, granted in almide.toml `[trust] media`; serve either with `http.response(status, body)`".to_string(),
            format!("the media type passed to {callee}"),
        )
        .with_code("E117");
        self.located(d, span)
    }

    fn e116(&self, callee: &str, header: &str, span: Option<ast::Span>, fix: Option<(ast::Span, String)>) -> Diagnostic {
        let mut d = Diagnostic::error(
            format!("`{callee}` writes `{header}` by name, and a response's `{header}` is written from its body's type"),
            "pass the body as its type: a String is text/plain; charset=utf-8, `html.*` builds text/html, a package's safe type its own type, a `Value` application/json, and any other type is `http.typed(\"text/csv\", bytes)`; `http.response(status, body)` and `http.with_body(resp, body)` write it".to_string(),
            format!("the {header} header written by {callee}"),
        )
        .with_code("E116");
        if let Some((s, text)) = fix {
            d = self.located(d, Some(s));
            return d.with_machine_fix(s.line, s.col, s.end_col, text);
        }
        self.located(d, span)
    }

    #[allow(clippy::too_many_arguments)]
    fn owned_header_fix(
        &self,
        callee: &ast::Expr,
        call: &ast::Expr,
        first: Option<&ast::Expr>,
        bound: &[Option<&ast::Expr>],
        params: &[ast::Param],
        hw: &HeaderWrite,
    ) -> Option<(ast::Span, String)> {
        if first.is_some() {
            return None;
        }
        let ast::ExprKind::Member { object, .. } = &callee.kind else { return None };
        let ast::ExprKind::Ident { name: alias } = &object.kind else { return None };
        let span = call.span?;
        let text = self.source_slice(span)?;
        let callee_text = self.source_slice(callee.span?)?;
        if !text.starts_with(&callee_text) || !text.ends_with(')') {
            return None;
        }
        let lit = |e: &ast::Expr| match &e.kind { ast::ExprKind::String { value, .. } => Some(value.clone()), _ => None };
        let slice = |e: &ast::Expr| e.span.and_then(|s| (s.line == span.line).then_some(s)).and_then(|s| self.source_slice(s));
        let is_owned = |n: &str| hw.owned.iter().any(|o| o.eq_ignore_ascii_case(n));
        match hw.fields.as_slice() {
            [pairs] => {
                let pos = params.iter().position(|p| p.name == *pairs)?;
                if pos != 2 || params.len() != 3 {
                    return None;
                }
                let (status, body, list) = (bound[0]?, bound[1]?, bound[2]?);
                if resolve_ty(self.type_map.get(&body.id)?, &self.uf) != Ty::String || !single_token(status) || !single_token(body) {
                    return None;
                }
                let ast::ExprKind::List { elements } = &list.kind else { return None };
                let [p] = elements.as_slice() else { return None };
                let ast::ExprKind::Tuple { elements: kv } = &p.kind else { return None };
                if kv.len() != 2 || !lit(&kv[0]).is_some_and(|n| is_owned(&n)) {
                    return None;
                }
                let media = lit(&kv[1])?;
                if media_refusal(&media, &typed_table(), &self.own_media_grants()).is_some() {
                    return None;
                }
                Some((span, format!(
                    "{callee_text}({}, {alias}.typed(\"{media}\", bytes.from_string({})), [])",
                    slice(status)?, slice(body)?,
                )))
            }
            [_name, value] => {
                let resp = bound[0]?;
                if !single_token(resp) {
                    return None;
                }
                let pos = params.iter().position(|p| p.name == *value)?;
                let media = lit(bound.get(pos).copied().flatten()?)?;
                if media_refusal(&media, &typed_table(), &self.own_media_grants()).is_some() {
                    return None;
                }
                let r = slice(resp)?;
                Some((span, format!("{alias}.with_body({r}, {alias}.typed(\"{media}\", {alias}.body_bytes({r})))")))
            }
            _ => None,
        }
    }

    fn stdlib_callee(&self, callee: &ast::Expr) -> Option<(String, String)> {
        match &callee.kind {
            ast::ExprKind::Member { object, field } => {
                let ast::ExprKind::Ident { name } = &object.kind else { return None };
                let table = &self.env.import_table;
                let module = table.aliases.get(name).copied()
                    .or_else(|| table.stdlib.contains(name).then_some(*name))?;
                Some((module.to_string(), field.to_string()))
            }
            ast::ExprKind::Ident { name } => {
                if self.env.lookup_var(name.as_str()).is_some() {
                    return None;
                }
                let q = self.env.import_table.resolve_direct(name.as_str())?;
                let (m, f) = q.rsplit_once('.')?;
                Some((m.to_string(), f.to_string()))
            }
            _ => None,
        }
    }

    fn dispatched_header_write(&self, module: &str, func: &str, bound: &[Option<&ast::Expr>]) -> Option<HeaderWrite> {
        let ast::Decl::Fn { params, body: Some(body), .. } = stdlib_fn_decl(module, func)? else { return None };
        let prefix = almide_lang::stdlib_info::PER_TYPE_REQUIREMENT_PREFIX;
        let mut dispatch: Option<(Sym, Sym)> = None;
        ast::visit_expr(body, &mut |e: &ast::Expr| {
            if dispatch.is_none()
                && let ast::ExprKind::Member { object, field } = &e.kind
                && field.as_str().starts_with(prefix)
                && let ast::ExprKind::Ident { name } = &object.kind
            {
                dispatch = Some((*name, *field));
            }
        });
        let (receiver, method) = dispatch?;
        let pos = params.iter().position(|p| p.name == receiver)?;
        let arg = (*bound.get(pos)?)?;
        let ty = resolve_ty(self.type_map.get(&arg.id)?, &self.uf);
        let Ty::Named(type_name, _) = ty else { return None };
        let impl_fn = almide_lang::stdlib_info::requirement_fn_name(type_name.as_str(), method.as_str());
        header_write_of(module, &impl_fn)
    }
}

fn single_token(e: &ast::Expr) -> bool {
    matches!(e.kind, ast::ExprKind::Ident { .. } | ast::ExprKind::Int { .. } | ast::ExprKind::String { .. })
}

fn for_each_body(program: &ast::Program, f: &mut impl FnMut(&ast::Expr)) {
    for decl in &program.decls {
        match decl {
            ast::Decl::Fn { params, body, .. } => {
                for p in params {
                    if let Some(d) = &p.default {
                        ast::visit_expr(d, f);
                    }
                }
                if let Some(b) = body {
                    ast::visit_expr(b, f);
                }
            }
            ast::Decl::TopLet { value, .. } => ast::visit_expr(value, f),
            ast::Decl::Test { body, .. } => ast::visit_expr(body, f),
            _ => {}
        }
    }
}
