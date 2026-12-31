use super::{Checker, err};

const HINT_INTRINSIC: &str = "intrinsics live in the stdlib; wrap in an effect fn: call the stdlib module that owns the operation (fs, http, process, ...) from an `effect fn` of your own, so `--profile critical` sees the capability";

static STDLIB_AUTHORITY_DIRS: std::sync::RwLock<Vec<std::path::PathBuf>> = std::sync::RwLock::new(Vec::new());

/// Grant stdlib authority to every source under `dir` for the rest of this
/// process (`--stdlib-authority`). `Err` when `dir` is not a directory.
pub fn grant_stdlib_authority(dir: &std::path::Path) -> Result<(), String> {
    let canonical = std::fs::canonicalize(dir)
        .ok()
        .filter(|d| d.is_dir())
        .ok_or_else(|| format!("--stdlib-authority {}: not a directory", dir.display()))?;
    STDLIB_AUTHORITY_DIRS.write().unwrap_or_else(|p| p.into_inner()).push(canonical);
    Ok(())
}

fn under_granted_dir(path: &std::path::Path) -> bool {
    STDLIB_AUTHORITY_DIRS.read().unwrap_or_else(|p| p.into_inner()).iter().any(|d| path.starts_with(d))
}
use crate::ast::{Attribute, Decl, ExternAttr, Span};
use almide_base::intern::Sym;

pub use almide_ir::native_review::NATIVE_DECLARATION_ATTRS;

const NATIVE_PLACE_MARKS: &[&str] =
    &["fs_path", "fs_glob", "fs_temp", "fs_root", "fs_reads", "env_name", "net_host", "net_url", "spawns_process"];

fn binds_native_code(extern_attrs: &[ExternAttr]) -> bool {
    extern_attrs.iter().any(|a| almide_lang::types::extern_abi::native_extern_kind(a.target.as_str()).is_some())
}

fn category_refusal(attr: &Attribute) -> Option<String> {
    attr.args.iter().find_map(|arg| match &arg.value {
        crate::ast::AttrValue::String { value } if almide_ir::effect::Effect::from_name(value).is_some() => None,
        crate::ast::AttrValue::String { value } => Some(format!("names `{value}`, which is not a capability kind")),
        _ => Some("names a capability kind that is not a string".to_string()),
    })
}

fn place_refusal(attr: &Attribute, params: &[crate::ast::Param]) -> Option<String> {
    if attr.args.is_empty() {
        return Some("names no parameter".to_string());
    }
    let is_string = |name: &str| {
        params
            .iter()
            .find(|p| p.name.as_str() == name)
            .map(|p| matches!(&p.ty, crate::ast::TypeExpr::Simple { name } if name.as_str() == "String"))
    };
    attr.args.iter().enumerate().find_map(|(i, arg)| {
        let crate::ast::AttrValue::Ident { name } = &arg.value else {
            return Some("names a parameter with something other than its name".to_string());
        };
        match is_string(name.as_str()) {
            None => Some(format!("names `{name}`, which is not a parameter of the fn")),
            Some(false) if i == 0 || attr.name.as_str() != "net_host" => {
                Some(format!("names `{name}`, which is not a String parameter"))
            }
            _ => None,
        }
    })
}

fn located(mut diagnostic: almide_base::diagnostic::Diagnostic, file: Option<String>, span: Option<Span>) -> almide_base::diagnostic::Diagnostic {
    if let Some(span) = span {
        diagnostic.file = file;
        diagnostic.line = Some(span.line);
        diagnostic.col = Some(span.col);
        diagnostic.end_col = Some(span.end_col);
    }
    diagnostic
}

const RUNTIME_ATTRS: &[&str] =
    &["intrinsic", "wasm_intrinsic", "prim_op", "sized_by", "caller_package", "instance_factory", "spread_record", "targets"];

pub const STDLIB_ONLY_ATTRS: &[&str] = &[
    "place_judge",
    "placed_by",
    "fs_path",
    "fs_glob",
    "fs_temp",
    "fs_root",
    "fs_shm_dir",
    "fs_reads",
    "fs_rooted",
    "env_name",
    "net_host",
    "net_url",
    "spawns_process",
    "signals_process",
    "ordered",
    "total",
    "memory_unsafe",
    "category",
    "halts",
    "header_write",
    "literal_media",
    "media_table",
    "script_capable",
    "store_name",
    "key_read",
    "key_overwrite",
    "instance_closed",
    "value_op",
    "writes_within",
    "reads_only",
    "specializes",
    "scalar_text",
    "implements",
    "reuse",
    "appends",
    "consume",
    "borrow_ref",
    "rewrite",
];

enum RuntimeReach<'a> {
    Attr(&'a Attribute, bool),
    HostImport(&'a ExternAttr),
}

impl<'a> RuntimeReach<'a> {
    fn of(attrs: &'a [Attribute], extern_attrs: &'a [ExternAttr]) -> Option<Self> {
        let attr = attrs
            .iter()
            .find(|a| RUNTIME_ATTRS.contains(&a.name.as_str()) || STDLIB_ONLY_ATTRS.contains(&a.name.as_str()));
        let host_import = extern_attrs
            .iter()
            .find(|a| a.target.as_str() == "wasm" && almide_lang::types::extern_abi::is_host_import_module(a.module.as_str()));
        attr.map(|a| RuntimeReach::Attr(a, STDLIB_ONLY_ATTRS.contains(&a.name.as_str())))
            .or(host_import.map(RuntimeReach::HostImport))
    }

    fn message(&self, fn_name: &str) -> String {
        match self {
            RuntimeReach::Attr(attr, _) => format!("@{} on fn '{}' outside the stdlib", attr.name, fn_name),
            RuntimeReach::HostImport(import) => format!(
                "@extern(wasm) on fn '{fn_name}' imports `{}.{}`, an entry point of the host, outside the stdlib",
                import.module, import.function
            ),
        }
    }

    fn hint(&self) -> String {
        let (attr, read_only_by_stdlib) = match self {
            RuntimeReach::Attr(attr, read_only_by_stdlib) => (attr, *read_only_by_stdlib),
            RuntimeReach::HostImport(_) => {
                return "`almide` and the interfaces of its namespace (`almide:…`) are where the hosts serve the compiler's own \
                        calls (every fs, net, process and kv operation goes through them), so a declaration of your own \
                        would call the host with operands no checked call wrote. Call the stdlib module that owns the \
                        operation instead; an import from a host of your own takes another module name"
                    .to_string();
            }
        };
        if read_only_by_stdlib {
            format!(
                "`@{}` is read only from the standard library's own declarations: written here it would do \
                 nothing, and nothing it declares would be checked or applied. Remove it",
                attr.name
            )
        } else if attr.name.as_str() == "caller_package" {
            "`@caller_package` is how the stdlib has the compiler write the calling package into a call \
             (`kv.store`, ADR-0040); a declaration of your own would let a package read who calls it. Remove \
             it, and take what the fn needs as a parameter"
                .to_string()
        } else if matches!(attr.name.as_str(), "instance_factory" | "spread_record") {
            "`@instance_factory` and `@spread_record` are how the stdlib has the compiler hand a server its app \
             once per worker and its limits as plain arguments (`http.serve`, `http.serve_with_limits`, ADR-0020); \
             a declaration of your own would name runtime hooks only the stdlib's runtime has. Remove it: a fn of \
             yours that passes its parameter on to `http.serve` already serves at once"
                .to_string()
        } else if attr.name.as_str() == "targets" {
            "`@targets` is the stdlib's declaration of the targets a function exists on, read by the build's \
             availability check (E081). A function of your own exists on every target the program is built for: \
             remove it"
                .to_string()
        } else if attr.name.as_str() == "sized_by" {
            "`@sized_by` is the stdlib's declaration of which parameters bound a result's size, read by the \
             @bounded shape rule (E075); a declaration of your own would be an unchecked claim. Remove it: a \
             @bounded fn may call yours only when yours is @bounded too, and its body is then held to the same rules"
                .to_string()
        } else {
            HINT_INTRINSIC.to_string()
        }
    }

    fn span(&self) -> Option<Span> {
        match self {
            RuntimeReach::Attr(attr, _) => attr.span,
            RuntimeReach::HostImport(_) => None,
        }
    }
}

impl Checker {
    fn stdlib_authority(&self) -> Option<bool> {
        if self.in_bundled_module {
            return Some(true);
        }
        let file = self.source_file.as_deref()?;
        let raw = std::path::Path::new(file);
        let path = std::fs::canonicalize(raw).unwrap_or_else(|_| raw.to_path_buf());
        if under_granted_dir(&path) {
            return Some(true);
        }
        let in_stdlib_dir = path
            .parent()
            .and_then(|d| d.file_name())
            .is_some_and(|d| d == "stdlib");
        let embedded_identity = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(almide_lang::embedded::source_of)
            .is_some_and(|embedded| match self.source_text.as_deref() {
                Some(text) => text == embedded,
                None => std::fs::read_to_string(&path).is_ok_and(|t| t == embedded),
            });
        Some(in_stdlib_dir && embedded_identity)
    }

    pub(super) fn check_media_ownership(&mut self, program: &crate::ast::Program) {
        use crate::media_owners as mo;
        if self.stdlib_authority() != Some(false) {
            return;
        }
        let mut found: Vec<(String, String, Option<Span>)> = Vec::new();
        let fn_span = |func: &str| program.decls.iter().find_map(|d| match d {
            Decl::Fn { name, span, .. } if name.as_str() == func => *span,
            _ => None,
        });
        let owns = mo::owns_in(program);
        for (i, o) in owns.iter().enumerate() {
            let span = fn_span(&o.func);
            if !mo::well_formed_pattern(&o.pattern) {
                found.push((format!("`@media_owns(\"{}\")` on `{}` is not a media-type pattern", o.pattern, o.func), "write `type/subtype`, `*` as the type, or `*<suffix>` as the subtype (`*/*+xml`)".to_string(), span));
                continue;
            }
            if let Some((p, owner)) = mo::stdlib_owners().iter().find(|(p, _)| mo::overlap(&o.pattern, p)) {
                found.push((format!("`{}` owns `{}`, which `{owner}` already owns as `{p}`", o.func, o.pattern), "a media type has one owner, so `http.typed` refuses it in one name: build that type with its owner's builders".to_string(), span));
            }
            if let Some(other) = owns[..i].iter().find(|e| mo::overlap(&o.pattern, &e.pattern)) {
                found.push((format!("`{}` owns `{}`, which overlaps `{}` owned by `{}`", o.func, o.pattern, other.pattern, other.func), "a media type has one owner: declare each type once".to_string(), span));
            }
        }
        for d in &program.decls {
            let Decl::Type { name, deriving: Some(protos), span, .. } = d else { continue };
            if !protos.iter().any(|p| p.as_str() == mo::BODY_PROTOCOL) {
                continue;
            }
            let func = format!("{name}.{}", mo::MEDIA_REQUIREMENT);
            let Some(Decl::Fn { body: Some(body), span: fspan, .. }) = program.decls.iter().find(|d| matches!(d, Decl::Fn { name: n, .. } if n.as_str() == func)) else { continue };
            let crate::ast::ExprKind::String { value, .. } = &body.kind else {
                found.push((format!("`{func}` computes its media type"), "a body type's media type is a string literal the checker reads, so what it serves is what it was granted: write it as `= \"text/csv\"`".to_string(), body.span.or(*fspan).or(*span)));
                continue;
            };
            let essence = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            if mo::is_script_capable(&essence) && !owns.iter().any(|o| o.func == func && mo::matches(&essence, &o.pattern)) {
                found.push((format!("`{func}` serves `{essence}`, which runs script in a browser, without owning it"), format!("declare `@media_owns(\"{essence}\")` on `{func}`; the application grants it in almide.toml `[trust] media` (ADR-0032 D7)"), body.span.or(*fspan).or(*span)));
            }
        }
        for (msg, hint, span) in found {
            let mut diagnostic = err(msg, hint, "media-type ownership".to_string()).with_code("E118");
            if let Some(span) = span {
                diagnostic.file = self.source_file.clone();
                diagnostic.line = Some(span.line);
                diagnostic.col = Some(span.col);
                diagnostic.end_col = Some(span.end_col);
            }
            self.emit(diagnostic);
        }
    }

    pub(super) fn reject_user_intrinsic(&mut self, fn_name: &str, attrs: &[Attribute], extern_attrs: &[ExternAttr], params: &[crate::ast::Param], decl_span: Option<Span>) {
        let native = binds_native_code(extern_attrs);
        let undeclared: Vec<Attribute> = if native {
            attrs.iter().filter(|a| !NATIVE_DECLARATION_ATTRS.contains(&a.name.as_str())).cloned().collect()
        } else {
            Vec::new()
        };
        let refusable = if native { &undeclared[..] } else { attrs };
        let reach = RuntimeReach::of(refusable, extern_attrs);
        if reach.is_none() && !(native && undeclared.len() < attrs.len()) {
            return;
        }
        if self.stdlib_authority() != Some(false) {
            return;
        }
        if native {
            self.judge_native_declaration(fn_name, attrs, extern_attrs, params, decl_span);
        }
        let Some(reach) = reach else {
            return;
        };
        let mut diagnostic = err(
            reach.message(fn_name),
            reach.hint(),
            format!("fn {fn_name}"),
        )
        .with_code("E085");
        if let Some(span) = reach.span().or(decl_span) {
            diagnostic.file = self.source_file.clone();
            diagnostic.line = Some(span.line);
            diagnostic.col = Some(span.col);
            diagnostic.end_col = Some(span.end_col);
        }
        self.emit(diagnostic);
    }

    fn judge_native_declaration(&mut self, fn_name: &str, attrs: &[Attribute], extern_attrs: &[ExternAttr], params: &[crate::ast::Param], decl_span: Option<Span>) {
        let declared: Vec<&Attribute> = attrs.iter().filter(|a| NATIVE_DECLARATION_ATTRS.contains(&a.name.as_str())).collect();
        if declared.is_empty() {
            return;
        }
        let mut refused = false;
        for attr in declared {
            let (why, hint) = match attr.name.as_str() {
                "category" => {
                    let kinds: Vec<&str> = almide_ir::effect::Effect::ALL.iter().map(|e| e.name()).collect();
                    (category_refusal(attr), format!(
                        "a native fn declares its effects from the language's closed set of capability kinds, and a package cannot add one: {}",
                        kinds.join(", ")
                    ))
                }
                mark if NATIVE_PLACE_MARKS.contains(&mark) => (
                    place_refusal(attr, params),
                    format!("`@{mark}` names the String parameter that carries the place, as `@{mark}(path)` on `fn {fn_name}(path: String)`"),
                ),
                _ => (None, String::new()),
            };
            let Some(why) = why else { continue };
            refused = true;
            let diagnostic = err(format!("@{} on fn '{fn_name}' {why}", attr.name), hint, format!("fn {fn_name}")).with_code("E129");
            let diagnostic = located(diagnostic, self.source_file.clone(), attr.span.or(decl_span));
            self.emit(diagnostic);
        }
        if refused {
            return;
        }
        let key = almide_ir::native_review::declaration_key(fn_name, params.iter().map(|p| p.name.as_str()), extern_attrs, attrs);
        if self.source_file.as_deref().is_some_and(|file| almide_ir::native_review::covers_source(file, fn_name, &key)) {
            return;
        }
        let diagnostic = almide_base::diagnostic::Diagnostic::warning(
            format!("declaration on '{fn_name}' is not in effect yet"),
            "no review record covers the fn, so it is still charged as the native code of its package, which \
             `[permissions] native` grants. What a native fn declares takes effect once a review record \
             (review/native.toml) bound to its package's native code matches it (ADR-0046 D3)",
            format!("fn {fn_name}"),
        )
        .with_code("E130");
        let diagnostic = located(diagnostic, self.source_file.clone(), decl_span);
        self.emit(diagnostic);
    }

    pub(crate) fn reject_user_prim(&mut self, module: &Sym, field: &Sym, span: Option<Span>) {
        if module.as_str() != "prim"
            || self.env.lookup_var("prim").is_some()
            || self.env.import_table.resolve("prim").map(|c| c.as_str() == "prim") != Some(true)
            || self.stdlib_authority() != Some(false)
        {
            return;
        }
        let at = span.map(|s| (s.line, s.col));
        if at.is_some()
            && self.diagnostics.iter().any(|d| {
                d.code == Some("E085") && d.line.zip(d.col) == at
            })
        {
            return;
        }
        let field = field.as_str();
        let wrappers = super::prim_wrappers::public_wrappers(field);
        let hint = match wrappers {
            [] => format!(
                "`prim` is the standard library's primitive floor, not user surface; `prim.{field}` is internal to the standard library and has no public counterpart"
            ),
            [one] => format!(
                "`prim` is the standard library's primitive floor, not user surface; call `{one}` instead"
            ),
            many => format!(
                "`prim` is the standard library's primitive floor, not user surface; call the public function that wraps it instead: {}",
                many.iter().map(|w| format!("`{w}`")).collect::<Vec<_>>().join(", ")
            ),
        };
        let mut diagnostic = err(
            format!("`prim.{field}` outside the stdlib"),
            hint,
            format!("call to prim.{field}"),
        )
        .with_code("E085");
        if let Some(sp) = span {
            diagnostic.file = self.source_file.clone();
            diagnostic.line = Some(sp.line);
            diagnostic.col = Some(sp.col);
            if sp.end_col > sp.col {
                diagnostic.end_col = Some(sp.end_col);
            }
        }
        self.emit(diagnostic);
    }

    pub(super) fn record_outside_guarantee(&mut self, program: &crate::ast::Program) {
        if self.stdlib_authority() != Some(false) {
            return;
        }
        let file = self.source_file.clone().unwrap_or_default();
        let at = |span: Option<Span>| span.map(|s| format!("{file}:{}", s.line)).unwrap_or_else(|| file.clone());
        let mut found = Vec::new();
        for decl in &program.decls {
            if let Decl::Fn { name, extern_attrs, attrs, span, .. } = decl
                && !extern_attrs.is_empty()
            {
                found.push(format!("@extern fn `{name}` ({})", at(*span)));
                if attrs.iter().any(|a| a.name.as_str() == almide_lang::stdlib_info::REGION_ATTR) {
                    found.push(format!("@region length of `{name}` ({})", at(*span)));
                }
            }
            if let Decl::Fn { name, export_attrs, params, span, .. } = decl
                && export_attrs.iter().any(|a| a.target.as_str() == "c")
            {
                for p in params {
                    if almide_lang::types::extern_abi::is_region(&self.resolve_type_expr(&p.ty)) {
                        found.push(format!("@export(c) Region `{}` of `{name}` ({})", p.name, at(*span)));
                    }
                }
            }
            let (label, body) = match decl {
                Decl::Fn { name, body: Some(b), .. } => (format!("fn `{name}`"), b),
                Decl::TopLet { name, value, .. } => (format!("`{name}`"), value),
                Decl::Test { name, body, .. } => (format!("test \"{name}\""), body),
                _ => continue,
            };
            let mut first: Option<Option<Span>> = None;
            crate::ast::visit_expr(body, &mut |e| {
                if first.is_none()
                    && self.type_map.get(&e.id).is_some_and(|t| {
                        let t = super::resolve_ty(t, &self.uf);
                        t.any_child_recursive(&|c| matches!(c, almide_lang::types::Ty::RawPtr))
                            || matches!(t, almide_lang::types::Ty::RawPtr)
                    })
                {
                    first = Some(e.span);
                }
            });
            if let Some(span) = first {
                found.push(format!("a Handle in {label} ({})", at(span)));
            }
        }
        self.outside_guarantee.extend(found);
    }

    pub(crate) fn reject_unopted_memory_unsafe_member(&mut self, module: &Sym, field: &Sym, span: Option<Span>) {
        if self.env.lookup_var(module.as_str()).is_some() {
            return;
        }
        let Some(canonical) = self.env.import_table.resolve(module.as_str()) else {
            if almide_lang::stdlib_info::is_stdlib_module(module.as_str()) || almide_lang::stdlib_info::is_bundled_module(module.as_str()) {
                self.reject_unopted_memory_unsafe(module.as_str(), field.as_str(), span);
            }
            return;
        };
        if !self.env.import_table.resolves_to_stdlib(module.as_str(), canonical.as_str()) {
            return;
        }
        self.reject_unopted_memory_unsafe(canonical.as_str(), field.as_str(), span);
    }

    pub(crate) fn reject_unopted_memory_unsafe_callee(&mut self, callee: &crate::ast::Expr) {
        use crate::ast::ExprKind;
        match &callee.kind {
            ExprKind::Ident { name, .. } => self.reject_unopted_memory_unsafe_bare(name.as_str(), callee.span),
            ExprKind::Member { object, field, .. } => {
                if let ExprKind::Ident { name, .. } = &object.kind {
                    self.reject_unopted_memory_unsafe_member(name, field, object.span);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn reject_unopted_memory_unsafe_bare(&mut self, name: &str, span: Option<Span>) {
        if self.env.lookup_var(name).is_some() {
            return;
        }
        let Some(qualified) = self.env.import_table.resolve_direct(name) else { return };
        if let Some((module, func)) = qualified.rsplit_once('.') {
            self.reject_unopted_memory_unsafe(module, func, span);
        }
    }

    pub(crate) fn reject_unopted_memory_unsafe(&mut self, module: &str, func: &str, span: Option<Span>) {
        use almide_lang::stdlib_info::{MEMORY_UNSAFE_OPT_IN, is_memory_unsafe_stdlib_fn};
        if !is_memory_unsafe_stdlib_fn(module, func) {
            return;
        }
        let opt_in = almide_base::intern::sym(MEMORY_UNSAFE_OPT_IN);
        if self.env.import_table.stdlib.contains(&opt_in) {
            let written = self.env.import_table.written_name_of(opt_in);
            self.env.import_table.mark_used(written.as_str());
            return;
        }
        if self.profile_critical || self.stdlib_authority() != Some(false) {
            return;
        }
        let at = span.map(|s| (s.line, s.col));
        if at.is_some() && self.diagnostics.iter().any(|d| d.code == Some("E100") && d.line.zip(d.col) == at) {
            return;
        }
        let key = format!("{module}.{func}");
        let rewrite = match self.deprecation_of(&key).and_then(|d| d.use_instead.map(|u| (u, d.note))) {
            Some((replacement, note)) => format!(
                "add `import {MEMORY_UNSAFE_OPT_IN}` and write `{replacement}` in place of the deprecated `{key}`{}",
                note.map(|n| format!(" ({n})")).unwrap_or_default()
            ),
            None => format!("add `import {MEMORY_UNSAFE_OPT_IN}` to this file"),
        };
        let hint = format!(
            "`{key}` reaches memory outside Almide's values — a Region over memory foreign code can also reach; `import {MEMORY_UNSAFE_OPT_IN}` is the opt-in that marks a file as leaving the memory-safety guarantee — {rewrite}. Without raw memory, use the bounded `bytes` functions (`bytes.slice`, `bytes.get`, `bytes.copy_from`)"
        );
        let mut diagnostic = err(
            format!("`{key}` is outside the memory-safety guarantee and needs `import {MEMORY_UNSAFE_OPT_IN}` in this file"),
            hint,
            format!("call to {key}"),
        )
        .with_code("E100");
        if let Some(sp) = span {
            diagnostic.file = self.source_file.clone();
            diagnostic.line = Some(sp.line);
            diagnostic.col = Some(sp.col);
            if sp.end_col > sp.col {
                diagnostic.end_col = Some(sp.end_col);
            }
        }
        self.emit(diagnostic);
    }

    pub(super) fn reject_user_prim_import(&mut self, imports: &[Decl]) {
        for imp in imports {
            let Decl::Import { path, span, .. } = imp else { continue };
            if !(path.len() == 1 && path[0].as_str() == "prim") || self.stdlib_authority() != Some(false) {
                continue;
            }
            let mut diagnostic = err(
                "`import prim` outside the stdlib".to_string(),
                "`prim` is the standard library's primitive floor, not user surface; import the stdlib module that owns the operation (fs, io, bytes, ...) instead",
                "import prim".to_string(),
            )
            .with_code("E085");
            if let Some(sp) = span {
                diagnostic.file = self.source_file.clone();
                diagnostic.line = Some(sp.line);
                diagnostic.col = Some(sp.col);
            }
            self.emit(diagnostic);
        }
    }
}
