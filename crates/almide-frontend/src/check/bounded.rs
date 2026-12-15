use almide_base::span::Span as BSpan;
use almide_lang::types::constructor::TypeConstructorId;

impl Checker {
    pub(crate) fn check_bounded_profile(&mut self, program: &ast::Program) {
        use std::collections::HashMap;
        let critical = self.profile_critical;
        let mut fns: HashMap<&str, (bool, Option<&ast::Expr>)> = HashMap::new();
        for decl in &program.decls {
            if let ast::Decl::Fn { name, attrs, body, .. } = decl {
                let is_bounded =
                    critical || attrs.iter().any(|a| a.name.as_str() == "bounded");
                fns.insert(name.as_str(), (is_bounded, body.as_ref()));
            }
        }
        let mut declared: HashMap<&str, Vec<almide_ir::effect::Effect>> = HashMap::new();
        if !fns.values().any(|(b, _)| *b) {
            return;
        }
        let mut diags: Vec<Diagnostic> = Vec::new();
        if critical {
            for decl in &program.decls {
                if let ast::Decl::Fn { name, extern_attrs, span, .. } = decl
                    && !extern_attrs.is_empty()
                {
                    match self.reviewed_native(decl) {
                        Some(Ok(effects)) => {
                            declared.insert(name.as_str(), effects);
                        }
                        Some(Err(distrust)) => diags.push(
                            memory_unsafe_err(
                                &format!(
                                    "the declaration on `{name}` is not trusted under `--profile critical`: {}",
                                    distrust.why
                                ),
                                name.as_str(),
                                *span,
                            )
                            .with_note(TRUSTED_DECLARATION)
                            .with_try(distrust.fix),
                        ),
                        None => {
                            let d = memory_unsafe_err(
                                "an `@extern` function is outside the memory-safety guarantee and is not admissible under `--profile critical`",
                                name.as_str(),
                                *span,
                            );
                            let native = almide_ir::native_review::binds_native_code(extern_attrs, &[]);
                            diags.push(if native { d.with_note(TRUSTED_DECLARATION) } else { d });
                        }
                    }
                }
            }
        }
        let alloc_memo: std::cell::RefCell<HashMap<String, Option<bool>>> = Default::default();
        for decl in &program.decls {
            let ast::Decl::Fn { name, attrs, body: Some(body), span, .. } = decl else {
                continue;
            };
            if !critical && !attrs.iter().any(|a| a.name.as_str() == "bounded") {
                continue;
            }
            if user_call_cycle(name.as_str(), &fns, self) {
                diags.push(bounded_err(
                    "recursion is not admissible in a @bounded function",
                    "the reachable call graph must be a DAG — replace the recursion with a counted loop",
                    "E073",
                    name.as_str(),
                    *span,
                ));
            }
            let mut cx = BoundedCx {
                checker: self,
                diags: &mut diags,
                fns: &fns,
                fn_name: name.as_str(),
                fn_span: *span,
                consts: Vec::new(),
                loop_depth: 0,
                alloc_memo: &alloc_memo,
                declared: &declared,
            };
            cx.walk_expr(body);
        }
        for mut d in diags {
            if d.file.is_none() {
                d.file = self.source_file.clone();
            }
            if critical {
                d.message = d
                    .message
                    .replace("in a @bounded function", "under `--profile critical`");
                d.context = d.context.replace("@bounded fn", "fn");
                d.hint = d
                    .hint
                    .replace("mark the callee @bounded, or use", "use")
                    .replace(
                        "the profile's declared capability is standard output only",
                        "capabilities start deny-all — grant one with --allow IO|Net|Env|Time|Rand|Process",
                    );
            }
            self.diagnostics.push(d);
        }
    }

    fn reviewed_native(
        &self,
        decl: &ast::Decl,
    ) -> Option<Result<Vec<almide_ir::effect::Effect>, almide_ir::native_review::Distrust>> {
        let ast::Decl::Fn { name, extern_attrs, attrs, params, .. } = decl else { return None };
        let file = self.source_file.as_deref()?;
        if !almide_ir::native_review::binds_native_code(extern_attrs, attrs) {
            return None;
        }
        let key = almide_ir::native_review::declaration_key(name.as_str(), params.iter().map(|p| p.name.as_str()), extern_attrs, attrs);
        match almide_ir::native_review::trust_of_source(file, name.as_str(), &key)? {
            None => Some(Ok(almide_ir::native_review::declared_effects(attrs))),
            Some(distrust) => Some(Err(distrust)),
        }
    }
}

const TRUSTED_DECLARATION: &str = "a native fn is admissible under `--profile critical` when a review record covers its declaration and that record is signed by keys your [trust] policy trusts for both floors, no_malice and contained (ADR-0046 D3, D4); its calls are then judged by the effects it declares";

const BOUNDED_PURE_MODULES: &[&str] = &[
    "int", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32", "uint64", "float",
    "float32", "float64", "bool", "string", "list", "map", "set", "math", "option", "result", "value",
    "json", "bytes", "regex", "matrix", "hex", "base64", "url", "html", "hash", "path",
];

const BOUNDED_DENIED_MODULES: &[&str] = &[
    "env", "fs", "http", "net", "unix", "process", "random", "uuid", "zlib", "datetime", "args",
    "testing", "fan", "compute", "duration", "prim", "ffi",
];

/// #4008: is `m.f` outside the memory-safety guarantee? Declared once, at the
/// functions (`@memory_unsafe` in stdlib/ffi.almd and on the deprecated
/// `bytes` raw-pointer spellings). `--profile critical` refuses such a call
/// with E100, and no `--allow` grants it back.
pub fn is_memory_unsafe_call(m: &str, f: &str) -> bool {
    almide_lang::stdlib_info::is_memory_unsafe_stdlib_fn(m, f)
}

fn memory_unsafe_err(msg: &str, fn_name: &str, span: Option<BSpan>) -> Diagnostic {
    let mut d = Diagnostic::error(
        msg.to_string(),
        "the critical profile admits only code inside the memory-safety guarantee — keep raw-address and foreign code in a module that is not checked with `--profile critical`".to_string(),
        format!("fn {}()", fn_name),
    )
    .with_code("E100");
    if let Some(s) = span {
        d.line = Some(s.line);
        d.col = Some(s.col);
        d.end_col = Some(s.end_col);
    }
    d
}

pub(crate) const CAPABILITY_GRANTS: &[(&str, &[&str])] = &[
    ("IO", &["io", "fs"]),
    ("Net", &["http", "net", "unix"]),
    ("Env", &["env", "args"]),
    ("Time", &["datetime", "duration"]),
    ("Rand", &["random", "uuid"]),
    ("Process", &["process"]),
];

fn declared_effects(m: &str) -> &'static [almide_ir::effect::Effect] {
    use almide_ir::effect::ModuleEffects;
    if m == "io" || BOUNDED_PURE_MODULES.contains(&m) || BOUNDED_DENIED_MODULES.contains(&m) {
        return &[];
    }
    match almide_ir::effect::module_effects(m) {
        Some(ModuleEffects::All(es) | ModuleEffects::EffectFns(es)) => es,
        Some(ModuleEffects::Pure) | None => &[],
    }
}

fn is_denied_module(m: &str) -> bool {
    BOUNDED_DENIED_MODULES.contains(&m) || !declared_effects(m).is_empty()
}

/// The modules `--allow <cap>` un-denies: the table's row, or, for a name the
/// table does not list, every registry module whose declared effect
/// categories that name grants (ADR-0026's `[permissions].allow` names).
/// None when the name grants nothing.
pub fn granted_modules(cap: &str) -> Option<Vec<&'static str>> {
    if let Some((_, mods)) = CAPABILITY_GRANTS.iter().find(|(c, _)| *c == cap) {
        return Some(mods.to_vec());
    }
    let grants = almide_ir::effect::Effect::granted_by(cap)?;
    let mut mods: Vec<&'static str> = Vec::new();
    for m in almide_lang::stdlib_info::STDLIB_MODULES.iter().chain(almide_lang::stdlib_info::BUNDLED_MODULES).copied() {
        let es = declared_effects(m);
        if !es.is_empty() && es.iter().all(|e| grants.contains(e)) && !mods.contains(&m) {
            mods.push(m);
        }
    }
    (!mods.is_empty()).then_some(mods)
}

/// Every name `--allow` takes: the table's, then each effect category that
/// grants a module by declaration.
pub fn capability_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = CAPABILITY_GRANTS.iter().map(|(c, _)| *c).collect();
    for e in almide_ir::effect::Effect::ALL {
        if !names.contains(&e.name()) && granted_modules(e.name()).is_some() {
            names.push(e.name());
        }
    }
    names
}

#[cfg(test)]
mod bounded_tables_tests {
    use super::{BOUNDED_DENIED_MODULES, BOUNDED_PURE_MODULES, CAPABILITY_GRANTS};
    use almide_lang::stdlib_info::{BUNDLED_MODULES, STDLIB_MODULES};
    use almide_lang::time_units::TIME_MODULES;

    fn is_nameable(m: &str) -> bool {
        STDLIB_MODULES.contains(&m)
            || BUNDLED_MODULES.contains(&m)
            || TIME_MODULES.iter().any(|(t, _)| *t == m)
            || m == "fan"
    }

    #[test]
    fn bounded_tables_name_real_modules() {
        let mut phantom = Vec::new();
        for m in BOUNDED_PURE_MODULES.iter().chain(BOUNDED_DENIED_MODULES) {
            if !is_nameable(m) {
                phantom.push(format!("profile table: {m}"));
            }
        }
        for (cap, mods) in CAPABILITY_GRANTS {
            for m in *mods {
                if !is_nameable(m) {
                    phantom.push(format!("--allow {cap}: {m}"));
                }
                if *m != "io" && !BOUNDED_DENIED_MODULES.contains(m) {
                    phantom.push(format!("--allow {cap}: {m} is never denied, so the grant is a no-op"));
                }
            }
        }
        assert!(phantom.is_empty(), "names that resolve to no module:\n{}", phantom.join("\n"));
    }

    #[test]
    fn every_registry_module_is_classified() {
        let unclassified: Vec<&str> = STDLIB_MODULES
            .iter()
            .chain(BUNDLED_MODULES)
            .copied()
            .filter(|m| {
                *m != "io"
                    && !BOUNDED_PURE_MODULES.contains(m)
                    && !super::is_denied_module(m)
                    && almide_ir::effect::module_effects(m) != Some(almide_ir::effect::ModuleEffects::Pure)
            })
            .collect();
        assert!(unclassified.is_empty(), "registry modules the profile does not classify: {unclassified:?}");
        let ungrantable: Vec<&str> = STDLIB_MODULES
            .iter()
            .chain(BUNDLED_MODULES)
            .copied()
            .filter(|m| {
                let es = super::declared_effects(m);
                !es.is_empty() && !es.iter().any(|e| super::granted_modules(e.name()).is_some_and(|ms| ms.contains(m)))
            })
            .collect();
        assert!(ungrantable.is_empty(), "modules denied by declaration that no --allow name grants: {ungrantable:?}");
        assert_eq!(super::granted_modules("KV"), Some(vec!["kv"]));
        assert!(super::capability_names().contains(&"KV"));
        assert_eq!(super::granted_modules("NoSuchCapability"), None);
        let both: Vec<&&str> = BOUNDED_PURE_MODULES
            .iter()
            .filter(|m| BOUNDED_DENIED_MODULES.contains(m))
            .collect();
        assert!(both.is_empty(), "modules both pure and denied: {both:?}");
    }

    #[test]
    fn every_bounded_pure_module_is_classified_pure() {
        let not_pure: Vec<&&str> = BOUNDED_PURE_MODULES
            .iter()
            .filter(|m| almide_ir::effect::module_effects(m) != Some(almide_ir::effect::ModuleEffects::Pure))
            .collect();
        assert!(not_pure.is_empty(), "the @bounded pure list names modules the effect classification does not call Pure: {not_pure:?}");
    }
}

fn ty_allocates(t: &Ty) -> bool {
    match t {
        Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, args) => args.iter().any(ty_allocates),
        other => almide_lang::types::is_heap_ty(other),
    }
}

pub(crate) fn ty_has_sink_writer(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int
            | Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::Bool
    )
}

type SizedByTable = (HashMap<&'static str, HashMap<String, Vec<usize>>>, Vec<String>);

fn stdlib_sized_by() -> &'static SizedByTable {
    use std::sync::OnceLock;
    static TABLE: OnceLock<SizedByTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = HashMap::new();
        let mut unknown = Vec::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(src) = crate::stdlib::get_bundled_source(module) else { continue };
            if !src.contains("@sized_by") {
                continue;
            }
            let Some(prog) = almide_lang::parse_cached(src) else { continue };
            let mut t = HashMap::new();
            for d in &prog.decls {
                let ast::Decl::Fn { name, attrs, params, .. } = d else { continue };
                for a in attrs.iter().filter(|a| a.name.as_str() == "sized_by") {
                    let slots: &mut Vec<usize> = t.entry(name.to_string()).or_default();
                    for arg in &a.args {
                        let p = match &arg.value {
                            ast::AttrValue::Ident { name } => name.to_string(),
                            ast::AttrValue::String { value } => value.clone(),
                            _ => String::new(),
                        };
                        match params.iter().position(|q| q.name.as_str() == p) {
                            Some(i) if !slots.contains(&i) => slots.push(i),
                            Some(_) => {}
                            None => unknown.push(format!("{module}.{name}: `{p}`")),
                        }
                    }
                }
            }
            if !t.is_empty() {
                out.insert(module, t);
            }
        }
        (out, unknown)
    })
}

const BOUNDED_ALLOC_CALLS: &[&str] = &[
    "list.push", "string.push", "bytes.push", "list.concat", "string.concat", "list.append",
    "map.set", "set.insert", "bytes.append",
];

const BOUNDED_FLOAT_COMPUTE_CALLS: &[&str] = &["float.pow", "float.min", "float.max"];

fn bounded_err(
    msg: &str,
    hint: &str,
    code: &'static str,
    fn_name: &str,
    span: Option<BSpan>,
) -> Diagnostic {
    let d = Diagnostic::error(
        msg.to_string(),
        hint.to_string(),
        format!("@bounded fn {}()", fn_name),
    );
    let mut d = match code {
        "E070" => d.with_code("E070"),
        "E071" => d.with_code("E071"),
        "E072" => d.with_code("E072"),
        "E073" => d.with_code("E073"),
        "E074" => d.with_code("E074"),
        "E075" => d.with_code("E075"),
        "E076" => d.with_code("E076"),
        "E077" => d.with_code("E077"),
        _ => d.with_code("E078"),
    };
    if let Some(s) = span {
        d.line = Some(s.line);
        d.col = Some(s.col);
        d.end_col = Some(s.end_col);
    }
    d
}

fn user_call_cycle<'a>(
    start: &str,
    fns: &std::collections::HashMap<&'a str, (bool, Option<&'a ast::Expr>)>,
    ck: &Checker,
) -> bool {
    fn edges<'a>(
        body: &'a ast::Expr,
        fns: &std::collections::HashMap<&'a str, (bool, Option<&'a ast::Expr>)>,
        ck: &Checker,
        out: &mut Vec<&'a str>,
    ) {
        ast::visit_expr(body, &mut |e| {
            let mut callee = match &e.kind {
                ast::ExprKind::Call { callee, .. } => &**callee,
                ast::ExprKind::Pipe { right, .. } => &**right,
                _ => return,
            };
            while let ast::ExprKind::Unwrap { expr } | ast::ExprKind::Try { expr } = &callee.kind {
                callee = &**expr;
            }
            if ck.value_callees.contains(&callee.id) {
                return;
            }
            let name = match &callee.kind {
                ast::ExprKind::Ident { name } => name.as_str(),
                ast::ExprKind::Member { object, field }
                    if matches!(object.kind, ast::ExprKind::Ident { .. })
                        && ck.type_map.contains_key(&object.id) =>
                {
                    field.as_str()
                }
                _ => return,
            };
            if let Some((k, _)) = fns.get_key_value(name) {
                out.push(k);
            }
        });
    }
    let mut stack = vec![start];
    let mut seen: Vec<&str> = Vec::new();
    let mut first = true;
    while let Some(f) = stack.pop() {
        if !first && f == start {
            return true;
        }
        first = false;
        if seen.contains(&f) {
            continue;
        }
        seen.push(f);
        if let Some((_, Some(body))) = fns.get(f) {
            let mut es = Vec::new();
            edges(body, fns, ck, &mut es);
            for e in es {
                if e == start {
                    return true;
                }
                stack.push(e);
            }
        }
    }
    false
}

struct BoundedCx<'a, 'c> {
    checker: &'c Checker,
    diags: &'a mut Vec<Diagnostic>,
    fns: &'a std::collections::HashMap<&'a str, (bool, Option<&'a ast::Expr>)>,
    fn_name: &'a str,
    fn_span: Option<BSpan>,
    consts: Vec<String>,
    loop_depth: u32,
    alloc_memo: &'a std::cell::RefCell<std::collections::HashMap<String, Option<bool>>>,
    declared: &'a std::collections::HashMap<&'a str, Vec<almide_ir::effect::Effect>>,
}

impl BoundedCx<'_, '_> {
    fn err(&mut self, msg: &str, hint: &str, code: &'static str, span: Option<BSpan>) {
        self.diags.push(bounded_err(
            msg,
            hint,
            code,
            self.fn_name,
            span.or(self.fn_span),
        ));
    }

    fn module_granted(&self, m: &str) -> bool {
        self.checker.profile_critical
            && self.checker.critical_allow.iter().any(|g| g == m)
    }

    fn is_const_int(&self, e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Int { .. } => true,
            ast::ExprKind::Unary { op, operand } if op.as_str() == "-" => self.is_const_int(operand),
            ast::ExprKind::Ident { name } => self.consts.iter().any(|c| c == name.as_str()),
            _ => false,
        }
    }

    fn expr_is_float(&self, e: &ast::Expr) -> bool {
        matches!(
            self.checker.type_map.get(&e.id),
            Some(Ty::Float | Ty::Float64 | Ty::Float32)
        )
    }

    fn expr_is_heap(&self, e: &ast::Expr) -> bool {
        matches!(
            self.checker.type_map.get(&e.id),
            Some(Ty::String)
                | Some(Ty::Applied(
                    TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Set,
                    _
                ))
        )
    }

    fn walk_stmts(&mut self, stmts: &[ast::Stmt]) {
        let const_mark = self.consts.len();
        for st in stmts {
            match st {
                ast::Stmt::Let { name, value, .. } => {
                    self.walk_expr(value);
                    self.consts.retain(|c| c != name.as_str());
                    if self.is_const_int(value) {
                        self.consts.push(name.as_str().to_string());
                    }
                }
                ast::Stmt::Var { name, value, .. } => {
                    self.walk_expr(value);
                    self.consts.retain(|c| c != name.as_str());
                }
                ast::Stmt::LetDestructure { value, .. } => self.walk_expr(value),
                ast::Stmt::Assign { name, value, span } => {
                    self.consts.retain(|c| c != name.as_str());
                    if self.loop_depth > 0 && self.expr_is_heap(value) {
                        if let ast::ExprKind::Binary { op, .. } = &value.kind {
                            if op.as_str() == "+" {
                                self.err(
                                    "allocation inside a counted loop is not admissible in a @bounded function",
                                    "allocate outside the loop and keep the loop body allocation-free",
                                    "E071",
                                    *span,
                                );
                            }
                        }
                    }
                    self.walk_expr(value);
                }
                ast::Stmt::IndexAssign { path, index, value, .. } => {
                    path.iter().filter_map(ast::PlaceStep::index).for_each(|e| self.walk_expr(e));
                    self.walk_expr(index);
                    self.walk_expr(value);
                }
                ast::Stmt::FieldAssign { path, value, .. } => {
                    path.iter().filter_map(ast::PlaceStep::index).for_each(|e| self.walk_expr(e));
                    self.walk_expr(value);
                }
                ast::Stmt::Guard { cond, else_, span } => {
                    if self.loop_depth > 0 {
                        self.err(
                            "a guard inside a counted loop is not admissible in a @bounded function",
                            "move the guard outside the loop and keep each iteration total",
                            "E078",
                            *span,
                        );
                    }
                    self.walk_expr(cond);
                    self.walk_expr(else_);
                }
                ast::Stmt::GuardLet { scrutinee, else_, span, .. } => {
                    if self.loop_depth > 0 {
                        self.err(
                            "a guard inside a counted loop is not admissible in a @bounded function",
                            "move the guard outside the loop and keep each iteration total",
                            "E078",
                            *span,
                        );
                    }
                    self.walk_expr(scrutinee);
                    self.walk_expr(else_);
                }
                ast::Stmt::Expr { expr, .. } => self.walk_expr(expr),
                ast::Stmt::Comment { .. } | ast::Stmt::Error { .. } => {}
            }
        }
        self.consts.truncate(const_mark);
    }

    fn walk_expr(&mut self, e: &ast::Expr) {
        match &e.kind {
            ast::ExprKind::While { cond, body } => {
                self.err(
                    "a `while` loop is not admissible in a @bounded function",
                    "use a counted range — `for i in a..<b` with compile-time-constant bounds (counted range)",
                    "E070",
                    e.span,
                );
                self.walk_expr(cond);
                self.loop_depth += 1;
                self.walk_stmts(body);
                self.loop_depth -= 1;
            }
            ast::ExprKind::ForIn { iterable, body, .. } => {
                let counted = match &iterable.kind {
                    ast::ExprKind::Range { start, end, .. } => {
                        self.is_const_int(start) && self.is_const_int(end)
                    }
                    _ => false,
                };
                if !counted {
                    self.err(
                        "a loop without a compile-time trip count is not admissible in a @bounded function",
                        "iterate a counted range with compile-time-constant bounds (counted range)",
                        "E070",
                        e.span,
                    );
                }
                self.walk_expr(iterable);
                self.loop_depth += 1;
                self.walk_stmts(body);
                self.loop_depth -= 1;
            }
            ast::ExprKind::Break | ast::ExprKind::Continue => {
                self.err(
                    "`break`/`continue` is not admissible in a @bounded function",
                    "a counted loop has a single exit — restructure without early exits (single exit)",
                    "E072",
                    e.span,
                );
            }
            ast::ExprKind::Unwrap { expr } => {
                self.unwrap_rule(e.span);
                self.walk_expr(expr);
            }
            ast::ExprKind::Lambda { body, .. } => {
                let code: &'static str = if self.loop_depth > 0 { "E071" } else { "E074" };
                if code == "E071" {
                    self.err(
                        "creating a closure inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                } else {
                    self.err(
                        "creating a closure is not admissible in a @bounded function",
                        "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                        "E074",
                        e.span,
                    );
                }
                self.walk_expr(body);
            }
            ast::ExprKind::List { elements } => {
                if self.loop_depth > 0 {
                    self.err(
                        "constructing a list inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                for el in elements {
                    self.walk_expr(el);
                }
            }
            ast::ExprKind::MapLiteral { entries } => {
                if self.loop_depth > 0 {
                    self.err(
                        "constructing a map inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                for (k, v) in entries {
                    self.walk_expr(k);
                    self.walk_expr(v);
                }
            }
            ast::ExprKind::InterpolatedString { parts, .. } => {
                if self.loop_depth > 0 {
                    self.err(
                        "building a string inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                for part in parts {
                    if let ast::StringPart::Expr { expr } = part {
                        self.walk_expr(expr);
                    }
                }
            }
            ast::ExprKind::Pipe { left, right } => self.walk_pipe(e, left, right),
            ast::ExprKind::Compose { left, right } => {
                self.err(
                    "composing functions is not admissible in a @bounded function",
                    "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                    "E074",
                    e.span,
                );
                self.walk_expr(left);
                self.walk_expr(right);
            }
            ast::ExprKind::Binary { op, left, right } => {
                let o = op.as_str();
                let arith_or_cmp = matches!(
                    o,
                    "+" | "-" | "*" | "/" | "%" | "^" | "<" | "<=" | ">" | ">=" | "==" | "!="
                );
                if arith_or_cmp && (self.expr_is_float(left) || self.expr_is_float(right)) {
                    self.err(
                        "a Float operation is not admissible in a @bounded function",
                        "keep to Int arithmetic — Float values may be held and passed, not computed on",
                        "E077",
                        e.span,
                    );
                }
                if self.loop_depth > 0
                    && o == "+"
                    && (self.expr_is_heap(left) || self.expr_is_heap(right))
                {
                    self.err(
                        "heap concatenation inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                self.walk_expr(left);
                self.walk_expr(right);
            }
            ast::ExprKind::Unary { op, operand } => {
                if op.as_str() == "-" && self.expr_is_float(operand) {
                    self.err(
                        "a Float operation is not admissible in a @bounded function",
                        "keep to Int arithmetic — Float values may be held and passed, not computed on",
                        "E077",
                        e.span,
                    );
                }
                self.walk_expr(operand);
            }
            ast::ExprKind::Call { callee, args, .. } => {
                self.check_call(e, callee, args);
                match self.output_line_holes(callee, args) {
                    Some(holes) => {
                        for h in holes {
                            self.walk_expr(h);
                        }
                    }
                    None => {
                        for a in args {
                            self.walk_expr(a);
                        }
                    }
                }
                if !matches!(
                    &callee.kind,
                    ast::ExprKind::Ident { .. } | ast::ExprKind::Member { .. }
                ) {
                    self.walk_expr(callee);
                }
            }
            ast::ExprKind::Fan { .. }
            | ast::ExprKind::FanBounded { .. }
            | ast::ExprKind::FanRace { .. }
            | ast::ExprKind::FanRaceMap { .. }
            | ast::ExprKind::FanTimeout { .. }
            | ast::ExprKind::FanSettle { .. } => {
                self.err(
                    "`fan.*` scheduling is not admissible in a @bounded function",
                    "the profile's declared capability is standard output only",
                    "E076",
                    e.span,
                );
            }
            ast::ExprKind::Block { stmts, expr } => {
                self.walk_stmts(stmts);
                if let Some(x) = expr {
                    self.walk_expr(x);
                }
            }
            _ => self.walk_children(e),
        }
    }

    fn unwrap_rule(&mut self, span: Option<BSpan>) {
        if self.loop_depth > 0 {
            self.err(
                "`!` propagation inside a counted loop is not admissible in a @bounded function",
                "propagate outside the loop; inside it, default with `??` instead",
                "E078",
                span,
            );
        }
    }

    fn walk_pipe(&mut self, pipe: &ast::Expr, left: &ast::Expr, right: &ast::Expr) {
        match &right.kind {
            ast::ExprKind::Unwrap { expr: stage } => {
                self.unwrap_rule(right.span);
                self.walk_pipe(pipe, left, stage);
            }
            ast::ExprKind::Try { expr: stage } => self.walk_pipe(pipe, left, stage),
            ast::ExprKind::Call { callee, args, .. } => {
                let spelled: Vec<ast::Expr> =
                    std::iter::once(left.clone()).chain(args.iter().cloned()).collect();
                self.check_call(right, callee, &spelled);
                self.walk_expr(left);
                for a in args {
                    self.walk_expr(a);
                }
                if !matches!(
                    &callee.kind,
                    ast::ExprKind::Ident { .. } | ast::ExprKind::Member { .. }
                ) {
                    self.walk_expr(callee);
                }
            }
            ast::ExprKind::Ident { .. } | ast::ExprKind::Member { .. } => {
                self.check_call(pipe, right, std::slice::from_ref(left));
                self.walk_expr(left);
            }
            _ => {
                self.check_call(pipe, right, std::slice::from_ref(left));
                self.walk_expr(left);
                self.walk_expr(right);
            }
        }
    }

    fn walk_children(&mut self, e: &ast::Expr) {
        match &e.kind {
            ast::ExprKind::If { cond, then, else_ } => {
                self.walk_expr(cond);
                self.walk_expr(then);
                self.walk_expr(else_);
            }
            ast::ExprKind::IfLet { scrutinee, then, else_, .. } => {
                self.walk_expr(scrutinee);
                self.walk_expr(then);
                self.walk_expr(else_);
            }
            ast::ExprKind::Match { subject, arms } => {
                self.walk_expr(subject);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        self.walk_expr(g);
                    }
                    self.walk_expr(&arm.body);
                }
            }
            ast::ExprKind::Member { object, .. } | ast::ExprKind::TupleIndex { object, .. } => {
                self.walk_expr(object)
            }
            ast::ExprKind::IndexAccess { object, index } => {
                self.walk_expr(object);
                self.walk_expr(index);
            }
            ast::ExprKind::Try { expr }
            | ast::ExprKind::ToOption { expr }
            | ast::ExprKind::Paren { expr }
            | ast::ExprKind::OptionalChain { expr, .. }
            | ast::ExprKind::Some { expr }
            | ast::ExprKind::Ok { expr }
            | ast::ExprKind::Err { expr }
            | ast::ExprKind::Scoped { body: expr, .. }
            | ast::ExprKind::TypeAscription { expr, .. } => self.walk_expr(expr),
            ast::ExprKind::UnwrapOr { expr, fallback } => {
                self.walk_expr(expr);
                self.walk_expr(fallback);
            }
            ast::ExprKind::Range { start, end, .. } => {
                self.walk_expr(start);
                self.walk_expr(end);
            }
            ast::ExprKind::Tuple { elements } => {
                for el in elements {
                    self.walk_expr(el);
                }
            }
            ast::ExprKind::Record { fields, .. } => {
                for f in fields {
                    self.walk_expr(&f.value);
                }
            }
            ast::ExprKind::SpreadRecord { base, fields } => {
                self.walk_expr(base);
                for f in fields {
                    self.walk_expr(&f.value);
                }
            }
            ast::ExprKind::Int { .. }
            | ast::ExprKind::Float { .. }
            | ast::ExprKind::String { .. }
            | ast::ExprKind::Bool { .. }
            | ast::ExprKind::Ident { .. }
            | ast::ExprKind::TypeName { .. }
            | ast::ExprKind::EmptyMap
            | ast::ExprKind::Hole
            | ast::ExprKind::Todo { .. }
            | ast::ExprKind::Placeholder
            | ast::ExprKind::Unit
            | ast::ExprKind::None
            | ast::ExprKind::Error => {}
            ast::ExprKind::InterpolatedString { .. }
            | ast::ExprKind::List { .. }
            | ast::ExprKind::MapLiteral { .. }
            | ast::ExprKind::Call { .. }
            | ast::ExprKind::Pipe { .. }
            | ast::ExprKind::Compose { .. }
            | ast::ExprKind::Block { .. }
            | ast::ExprKind::Fan { .. }
            | ast::ExprKind::FanBounded { .. }
            | ast::ExprKind::FanRace { .. }
            | ast::ExprKind::FanRaceMap { .. }
            | ast::ExprKind::FanTimeout { .. }
            | ast::ExprKind::FanSettle { .. }
            | ast::ExprKind::ForIn { .. }
            | ast::ExprKind::While { .. }
            | ast::ExprKind::Lambda { .. }
            | ast::ExprKind::Unwrap { .. }
            | ast::ExprKind::Binary { .. }
            | ast::ExprKind::Unary { .. }
            | ast::ExprKind::Break
            | ast::ExprKind::Continue => {}
        }
    }

    fn check_call(&mut self, call: &ast::Expr, callee: &ast::Expr, args: &[ast::Expr]) {
        match &callee.kind {
            ast::ExprKind::Ident { .. } if self.checker.value_callees.contains(&callee.id) => {
                self.err(
                    "calling a function outside the profile is not admissible in a @bounded function",
                    "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
                    "E074",
                    call.span,
                );
            }
            ast::ExprKind::Ident { name } => self.check_call_ident(call, name.as_str(), args),
            ast::ExprKind::Member { object, field } => self.check_call_member(call, object, field.as_str(), args),
            ast::ExprKind::TypeName { .. } => {}
            _ => {
                self.err(
                    "an indirect call is not admissible in a @bounded function",
                    "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                    "E074",
                    call.span,
                );
            }
        }
    }

    fn output_line_holes<'e>(&self, callee: &ast::Expr, args: &'e [ast::Expr]) -> Option<Vec<&'e ast::Expr>> {
        let ast::ExprKind::Ident { name } = &callee.kind else { return None };
        let n = name.as_str();
        if self.fns.contains_key(n) {
            return None;
        }
        let writes = crate::check::OUTPUT_ABORT_BUILTINS
            .iter()
            .any(|(b, does)| *b == n && matches!(*does, "writes to stdout" | "writes to stderr"));
        if !writes {
            return None;
        }
        let [arg] = args else { return None };
        let ast::ExprKind::InterpolatedString { parts, .. } = &arg.kind else { return None };
        let holes: Vec<&ast::Expr> = parts
            .iter()
            .filter_map(|p| match p {
                ast::StringPart::Expr { expr } => Some(expr.as_ref()),
                _ => None,
            })
            .collect();
        holes
            .iter()
            .all(|h| self.checker.type_map.get(&h.id).is_some_and(ty_has_sink_writer))
            .then_some(holes)
    }

    fn declared_effects_granted(&mut self, call: &ast::Expr, n: &str) {
        let Some(effects) = self.declared.get(n) else { return };
        let missing: Vec<&str> = effects
            .iter()
            .map(|e| e.name())
            .filter(|e| !self.checker.critical_allow.iter().any(|g| g == e))
            .collect();
        if missing.is_empty() {
            return;
        }
        let msg = format!("`{n}` declares {}, which `--allow` does not grant under `--profile critical`", missing.join(", "));
        let hint = format!("grant it with `--allow {}` (a leaf or its parent, as [permissions] allow names it), or do not call `{n}`", missing[0]);
        self.err(&msg, &hint, "E076", call.span);
    }

    fn check_call_ident(&mut self, call: &ast::Expr, n: &str, args: &[ast::Expr]) {
        if let Some((is_bounded, _)) = self.fns.get(n) {
            if *is_bounded && self.loop_depth > 0 && self.callee_allocates(n) {
                self.err(
                    "calling a function that allocates inside a counted loop is not admissible in a @bounded function",
                    "allocate outside the loop and keep the loop body allocation-free",
                    "E071",
                    call.span,
                );
            }
            if !is_bounded {
                self.err(
                    "calling a function outside the profile is not admissible in a @bounded function",
                    "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
                    "E074",
                    call.span,
                );
            }
            self.declared_effects_granted(call, n);
            return;
        }
        if let Some((_, does)) = crate::check::OUTPUT_ABORT_BUILTINS.iter().find(|(b, _)| *b == n) {
            if *does != "aborts the program" {
                return;
            }
        } else if let Some((m, f)) = self.checker.env.import_table.resolve_direct(n).as_deref().and_then(|q| q.rsplit_once('.')) {
            if !self.member_module_decided(call, m, f) {
                self.check_member_call_shape(call, m, f, args);
            }
            return;
        }
        self.err(
            "calling a function outside the profile is not admissible in a @bounded function",
            "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
            "E074",
            call.span,
        );
    }

    fn check_call_member(&mut self, call: &ast::Expr, object: &ast::Expr, f: &str, args: &[ast::Expr]) {
        let ast::ExprKind::Ident { name: module } = &object.kind else {
            self.err(
                "an indirect call is not admissible in a @bounded function",
                "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                "E074",
                call.span,
            );
            return;
        };
        if self.checker.type_map.contains_key(&object.id) {
            if self.fns.contains_key(f) {
                let mut all = Vec::with_capacity(args.len() + 1);
                all.push((*object).clone());
                all.extend(args.iter().cloned());
                self.check_call_ident(call, f, &all);
                return;
            }
            self.err(
                "an indirect call is not admissible in a @bounded function",
                "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                "E074",
                call.span,
            );
            return;
        }
        let m0 = module.as_str();
        let resolved = self
            .checker
            .env
            .import_table
            .resolve(m0)
            .map(|s| s.as_str().to_string())
            .unwrap_or_else(|| m0.to_string());
        let m = resolved.as_str();
        if self.member_module_decided(call, m, f) {
            return;
        }
        self.check_member_call_shape(call, m, f, args);
    }

    fn member_module_decided(&mut self, call: &ast::Expr, m: &str, f: &str) -> bool {
        if self.checker.profile_critical && is_memory_unsafe_call(m, f) {
            self.diags.push(memory_unsafe_err(
                &format!(
                    "`{m}.{f}` is outside the memory-safety guarantee and is not admissible under `--profile critical`"
                ),
                self.fn_name,
                call.span.or(self.fn_span),
            ));
            return true;
        }
        if self.checker.profile_critical
            && let Some(member) = almide_ir::native_review::member(m, f)
        {
            match member.distrust {
                None => {
                    let missing: Vec<&str> =
                        member.effects.iter().map(|e| e.name()).filter(|e| !self.checker.critical_allow.iter().any(|g| g == e)).collect();
                    if let Some(first) = missing.first() {
                        let msg = format!("`{m}.{f}` declares {}, which `--allow` does not grant under `--profile critical`", missing.join(", "));
                        let hint = format!("grant it with `--allow {first}` (a leaf or its parent, as [permissions] allow names it), or do not call `{m}.{f}`");
                        self.err(&msg, &hint, "E076", call.span);
                    }
                    return true;
                }
                Some(distrust) if !almide_ir::native_review::on_debt(m) => {
                    self.diags.push(
                        memory_unsafe_err(
                            &format!("the declaration on `{m}.{f}` is not trusted under `--profile critical`: {}", distrust.why),
                            self.fn_name,
                            call.span.or(self.fn_span),
                        )
                        .with_note(TRUSTED_DECLARATION)
                        .with_try(distrust.fix),
                    );
                    return true;
                }
                Some(_) => {}
            }
        }
        if self.checker.profile_critical && almide_ir::native_review::debt_refused(m) {
            self.diags.push(
                memory_unsafe_err(
                    &format!(
                        "`{m}.{f}` runs standard SDK native code that is trusted on debt, and your policy refuses that under `--profile critical`"
                    ),
                    self.fn_name,
                    call.span.or(self.fn_span),
                )
                .with_note(format!(
                    "`{m}` has rows in proofs/sdk-trust-debt.tsv: its native code is trusted without a review record (ADR-0046 D2), and [trust] sdk_debt = \"refuse\" in almide.toml refuses such code"
                )),
            );
            return true;
        }
        if m == "io" {
            if self.module_granted("io") {
                return true;
            }
            let streams = almide_ir::effect::stdlib_call_effect("io", f);
            let declared_output = !streams.is_empty() && streams.iter().all(|e| matches!(e, almide_ir::effect::Effect::IoStdout | almide_ir::effect::Effect::IoStderr));
            if !declared_output {
                self.err(
                    "an effect outside the declared capability is not admissible in a @bounded function",
                    "the profile's declared capability is standard output only",
                    "E076",
                    call.span,
                );
            }
            return true;
        }
        if is_denied_module(m) {
            if self.module_granted(m) {
                return true;
            }
            self.err(
                "an effect outside the declared capability is not admissible in a @bounded function",
                "the profile's declared capability is standard output only",
                "E076",
                call.span,
            );
            return true;
        }
        if !BOUNDED_PURE_MODULES.contains(&m) {
            self.err(
                "calling a function outside the profile is not admissible in a @bounded function",
                "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
                "E074",
                call.span,
            );
            return true;
        }
        false
    }

    fn check_member_call_shape(&mut self, call: &ast::Expr, m: &str, f: &str, args: &[ast::Expr]) {
        let full = format!("{m}.{f}");
        let higher_order = crate::stdlib::lookup_sig(m, f)
            .map(|sig| sig.params.iter().any(|(_, t)| matches!(t, Ty::Fn { .. })))
            .unwrap_or(false)
            || args
                .iter()
                .any(|a| matches!(a.kind, ast::ExprKind::Lambda { .. }));
        if higher_order {
            self.err(
                "a higher-order call is not admissible in a @bounded function",
                "iterate with a counted loop and first-order calls (@bounded callee)",
                "E074",
                call.span,
            );
            return;
        }
        if self.sizes_at_run_time(call, m, f, args) {
            self.err(
                "run-time-length heap construction is not admissible in a @bounded function",
                "give every constructed length a compile-time size",
                "E075",
                call.span,
            );
            return;
        }
        if self.loop_depth > 0 && (BOUNDED_ALLOC_CALLS.contains(&full.as_str()) || self.call_allocates(call, m, f)) {
            self.err(
                "an allocating call inside a counted loop is not admissible in a @bounded function",
                "allocate outside the loop and keep the loop body allocation-free",
                "E071",
                call.span,
            );
            return;
        }
        let computes = m == "math" || BOUNDED_FLOAT_COMPUTE_CALLS.contains(&full.as_str()) || self.call_yields_float(call);
        if computes && args.iter().any(|a| self.expr_is_float(a)) {
            self.err(
                "a Float operation is not admissible in a @bounded function",
                "keep to Int arithmetic — Float values may be held and passed, not computed on",
                "E077",
                call.span,
            );
        }
    }

    fn callee_allocates(&mut self, n: &str) -> bool {
        if let Some(known) = self.alloc_memo.borrow().get(n) {
            return known.unwrap_or(true);
        }
        let Some((_, body)) = self.fns.get(n) else { return true };
        let Some(body) = *body else {
            self.alloc_memo.borrow_mut().insert(n.to_string(), Some(true));
            return true;
        };
        self.alloc_memo.borrow_mut().insert(n.to_string(), None);
        let mut scratch: Vec<Diagnostic> = Vec::new();
        let mut probe = BoundedCx {
            checker: self.checker,
            diags: &mut scratch,
            fns: self.fns,
            fn_name: n,
            fn_span: self.fn_span,
            consts: Vec::new(),
            loop_depth: 1,
            alloc_memo: self.alloc_memo,
            declared: self.declared,
        };
        probe.walk_expr(body);
        let allocates = scratch
            .iter()
            .any(|d| matches!(d.code, Some("E071" | "E074" | "E075" | "E100")));
        self.alloc_memo.borrow_mut().insert(n.to_string(), Some(allocates));
        allocates
    }

    fn call_ty(&self, call: &ast::Expr) -> Option<&Ty> {
        self.checker.type_map.get(&call.id).filter(|t| !matches!(t, Ty::Unknown))
    }

    fn call_allocates(&self, call: &ast::Expr, m: &str, f: &str) -> bool {
        let returns_heap = self.call_ty(call).is_none_or(ty_allocates);
        let grows_heap = crate::stdlib::lookup_sig(m, f).is_none_or(|sig| {
            sig.mut_params.iter().any(|&i| sig.params.get(i).is_none_or(|(_, t)| almide_lang::types::is_heap_ty(t)))
        });
        returns_heap || grows_heap
    }

    fn call_sizes_from_an_int(&self, call: &ast::Expr, args: &[ast::Expr]) -> bool {
        let returns_heap = self.call_ty(call).is_none_or(|t| {
            matches!(
                t,
                Ty::Bytes
                    | Ty::Matrix
                    | Ty::Applied(TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Set, _)
                    | Ty::TypeVar(_)
            )
        });
        let arg_ty = |a: &ast::Expr| self.checker.type_map.get(&a.id);
        let bounded_by_input = args.iter().any(|a| arg_ty(a).is_some_and(almide_lang::types::is_heap_ty));
        let runtime_int = args.iter().any(|a| matches!(arg_ty(a), Some(Ty::Int)) && !self.is_const_int(a));
        returns_heap && !bounded_by_input && runtime_int
    }

    fn call_yields_float(&self, call: &ast::Expr) -> bool {
        fn has_float(t: &Ty) -> bool {
            match t {
                Ty::Float | Ty::Float32 | Ty::Float64 => true,
                Ty::Applied(_, args) | Ty::Tuple(args) | Ty::Union(args) | Ty::Named(_, args) => args.iter().any(has_float),
                Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| has_float(t)),
                _ => false,
            }
        }
        self.call_ty(call).is_none_or(has_float)
    }

    fn sizes_at_run_time(&self, call: &ast::Expr, m: &str, f: &str, args: &[ast::Expr]) -> bool {
        let arg_ty = |a: &ast::Expr| self.checker.type_map.get(&a.id);
        let sig = crate::stdlib::lookup_sig(m, f);
        let declared_int = |i: usize| sig.as_ref().is_some_and(|s| s.params.get(i).is_some_and(|(_, t)| matches!(t, Ty::Int)));
        let runtime_int = |i: usize| {
            declared_int(i) && args.get(i).is_some_and(|a| matches!(arg_ty(a), Some(Ty::Int)) && !self.is_const_int(a))
        };
        if let Some(named) = stdlib_sized_by().0.get(m).and_then(|t| t.get(f)) {
            return named.iter().any(|&i| runtime_int(i));
        }
        if sig.is_some()
            && self.call_ty(call).is_none_or(almide_lang::types::is_heap_ty)
            && args.iter().any(|a| arg_ty(a).is_some_and(almide_lang::types::is_heap_ty))
            && (0..args.len()).any(runtime_int)
        {
            return true;
        }
        self.call_sizes_from_an_int(call, args)
    }
}

#[cfg(test)]
mod sized_by_tests {
    #[test]
    fn every_sized_by_declaration_names_parameters_of_its_fn() {
        let (table, unknown) = super::stdlib_sized_by();
        assert!(unknown.is_empty(), "@sized_by names that are not parameters: {unknown:?}");
        assert!(!table.is_empty(), "the stdlib declares @sized_by; the table must not be empty");
    }
}
