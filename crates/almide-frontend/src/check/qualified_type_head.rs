enum QualifiedTypeMiss {
    UnknownModule,
    NoSuchType,
}

impl Checker {
    pub(crate) fn validate_type_spellings(&mut self, program: &mut ast::Program) {
        let s = spellings(program, true);
        self.validate_bare_type_visibility(program, s.bare_types);
        self.validate_qualified_type_heads(program, s.qualified_types);
    }

    fn validate_qualified_type_heads(&mut self, program: &mut ast::Program, spelled: std::collections::HashSet<Sym>) {
        if !spelled.iter().any(|n| self.qualified_type_miss(*n).is_some()) {
            return;
        }
        let mut shell = program.clone();
        shell.decls.clear();
        let saved = self.current_span;
        let mut reported: std::collections::HashSet<Sym> = std::collections::HashSet::new();
        for decl in &program.decls {
            let span = match decl {
                ast::Decl::Fn { span, .. } | ast::Decl::Type { span, .. } | ast::Decl::Protocol { span, .. }
                | ast::Decl::TopLet { span, .. } | ast::Decl::Test { span, .. }
                | ast::Decl::TestWhereDef { span, .. } => *span,
                ast::Decl::Module { .. } | ast::Decl::Import { .. } => continue,
            };
            shell.decls = vec![decl.clone()];
            let mut here: Vec<Sym> = spellings(&mut shell, true).qualified_types.into_iter().collect();
            here.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            for name in here {
                let Some(miss) = self.qualified_type_miss(name) else { continue };
                if reported.insert(name) {
                    self.qualified_type_misses.insert(name);
                    if let Some((_, bare)) = name.as_str().rsplit_once('.') {
                        self.qualified_type_misses.insert(sym(bare));
                    }
                    let diag = self.qualified_type_diag(name, miss, span);
                    self.diagnostics.push(diag);
                }
            }
        }
        self.current_span = saved;
    }

    fn qualified_type_miss(&self, name: Sym) -> Option<QualifiedTypeMiss> {
        let (head, bare) = name.as_str().rsplit_once('.')?;
        let Some(module) = self.type_qualifier_module(head) else {
            return Some(QualifiedTypeMiss::UnknownModule);
        };
        let types = &self.env.types;
        let cur = self.current_module_prefix.as_deref();
        let declared = types.contains_key(&name)
            || types.contains_key(&sym(&format!("{}.{}", module, bare)))
            || crate::canonicalize::resolve::canonical_user_type_sym(name.as_str(), types, cur).is_some();
        let stdlib_head = crate::stdlib::is_stdlib_module(head) || almide_lang::stdlib_info::is_bundled_module(head);
        let stdlib_type = stdlib_head
            && (types.contains_key(&sym(bare))
                || crate::canonicalize::resolve::builtin_type_head(bare, TypeSpelling::Bare).is_some()
                || almide_lang::stdlib_info::stdlib_owned_type_owner(bare).is_some()
                || almide_lang::stdlib_info::runtime_backed_type_owner(bare).is_some()
                || crate::bundled_sigs::bundled_type_owner(bare).is_some());
        (!declared && !stdlib_type).then_some(QualifiedTypeMiss::NoSuchType)
    }

    fn type_qualifier_module(&self, head: &str) -> Option<String> {
        if let Some(m) = self.env.import_table.resolve(head) {
            return Some(m.to_string());
        }
        let stdlib = crate::stdlib::is_stdlib_module(head) || almide_lang::stdlib_info::is_bundled_module(head);
        if stdlib && !crate::stdlib::is_import_suggestable(head) {
            return Some(head.to_string());
        }
        let cur = self.current_module_prefix.as_deref()?;
        if cur == head || cur.ends_with(&format!(".{}", head)) {
            return Some(cur.to_string());
        }
        let pkg = cur.split('.').next()?;
        let sibling = format!("{}.{}", pkg, head);
        self.env.user_modules.contains(&sym(&sibling)).then_some(sibling)
    }

    fn nearest_module_type(&self, head: &str, bare: &str) -> Option<String> {
        let module = self.type_qualifier_module(head)?;
        let prefix = format!("{}.", module);
        let candidates: Vec<&str> = self.env.types.keys()
            .filter_map(|k| k.as_str().strip_prefix(prefix.as_str()))
            .filter(|b| !b.contains('.'))
            .collect();
        almide_base::diagnostic::suggest(bare, candidates.into_iter()).map(|s| s.to_string())
    }

    fn qualified_type_diag(&mut self, name: Sym, miss: QualifiedTypeMiss, span: Option<crate::ast::Span>) -> Diagnostic {
        let (head, bare) = name.as_str().rsplit_once('.').unwrap_or(("", name.as_str()));
        let import_fix = matches!(miss, QualifiedTypeMiss::UnknownModule) && crate::stdlib::is_import_suggestable(head);
        let (message, hint) = match miss {
            QualifiedTypeMiss::UnknownModule if import_fix => (
                format!("unknown module '{}' in type '{}'", head, name),
                format!(
                    "Add `import {}` (stdlib: {})\nOr run `almide fmt` to auto-add missing imports",
                    head, crate::stdlib::module_description(head)
                ),
            ),
            QualifiedTypeMiss::UnknownModule => (
                format!("unknown module '{}' in type '{}'", head, name),
                format!(
                    "No module '{}' is imported in this file. Import the module that declares `{}` \
                     (`import self.{}` for a module of this package), or drop the qualifier for a type \
                     this file declares",
                    head, bare, head
                ),
            ),
            QualifiedTypeMiss::NoSuchType => (
                format!("unknown type '{}': module '{}' declares no such type", bare, head),
                match self.nearest_module_type(head, bare) {
                    Some(t) => format!("did you mean `{}.{}`? Otherwise declare `type {}` in module '{}'", head, t, bare, head),
                    None => format!("Check the type name, or declare `type {}` in module '{}'", bare, head),
                },
            ),
        };
        self.current_span = span;
        let mut diag = err(message, hint, format!("type {}", name)).with_code("E029");
        if let Some(sp) = span {
            diag.file = self.source_file.clone();
            diag.line = Some(sp.line);
            diag.col = Some(sp.col);
            if let Some((line, col)) = self.locate_type_name(sp.line, sp.col, name.as_str()) {
                diag.line = Some(line);
                diag.col = Some(col);
                diag.end_col = Some(col + name.as_str().chars().count());
            }
        }
        if import_fix {
            diag = diag.with_suggested_fix(1, 1, 1, format!("import {}\n", head));
        }
        diag
    }
}
