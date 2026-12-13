/// Protocols whose auto-derive RECURSES INTO EACH FIELD'S TYPE: deriving them on a struct/variant emits per-field work that requires the field type to ALSO satisfy the protocol. `Codec` calls `Field.encode` / `Field.decode`; `Ord`/`Hash` lower to a Rust `#[derive(Ord/Hash)]` that needs the field's Rust type to impl it. `Eq`/`Repr` are excluded — every generated struct gets `PartialEq` + a repr path unconditionally, so a field need not declare them (gating those would be a false positive).
/// A borrowed view of the `type` declaration being registered.
pub struct TypeDeclToRegister<'a> {
    pub name: &'a str,
    pub ty: &'a ast::TypeExpr,
    pub deriving: &'a Option<Vec<Sym>>,
    pub generics: &'a Option<Vec<ast::GenericParam>>,
    pub prefix: Option<&'a str>,
    pub visibility: ast::Visibility,
}

pub fn register_type_decl(env: &mut TypeEnv, diagnostics: &mut Vec<Diagnostic>, decl: &TypeDeclToRegister<'_>) {
    let TypeDeclToRegister { name, ty, deriving, generics, prefix, visibility } = *decl;
    if let Some(derives) = deriving {
        validate_protocols(env, diagnostics, derives, name);
    }
    let gnames: Vec<Sym> = generics.as_ref().map(|gs| gs.iter().map(|g| sym(&g.name)).collect()).unwrap_or_default();
    let shadowed: Vec<(Sym, Option<Ty>)> =
        gnames.iter().map(|gn| (*gn, env.types.insert(*gn, Ty::TypeVar(*gn)))).collect();
    let mut resolved = resolve_in(env, ty, type_cur_mod(env, prefix));
    for (gn, prev) in shadowed.into_iter().rev() {
        match prev {
            Some(t) => { env.types.insert(gn, t); }
            None => { env.types.remove(&gn); }
        }
    }

    let defining_module = prefix.map(sym).or(env.alias_owner_module);
    let declared_in_module = prefix.is_some();
    let identity = opaque_alias_identity(env, prefix, name);
    let owner = type_decl_prefix(env, prefix, name);
    let prefix = owner.as_deref();
    let user_shadow = shadows_stdlib_type(prefix, name);

    if !matches!(visibility, ast::Visibility::Public)
        && matches!(resolved, Ty::Record { .. })
        && let Some(m) = defining_module
    {
        if almide_lang::stdlib_info::is_bundled_module(m.as_str()) {
            env.opaque_records.insert(sym(name), m);
        } else if declared_in_module {
            env.opaque_user_records.insert(sym(&prefixed_key(prefix, name)), (m, visibility));
        }
    }
    resolved = register_type_decl_opaque_alias(env, identity, defining_module, resolved, &gnames, visibility);
    register_type_decl_variant_ctors(env, diagnostics, name, prefix, &mut resolved);
    register_type_decl_check_duplicate(env, diagnostics, name, prefix, &resolved);
    register_type_decl_finalize(env, name, ty, prefix, resolved, user_shadow);
    register_type_params(env, name, prefix, &gnames, user_shadow);

    let input_type = deriving.as_ref()
        .is_some_and(|d| super::protocols::codec_directions(d) == (false, true));
    for field in crate::attr_vocab::declared_fields(ty) {
        crate::attr_vocab::check_field_attrs(field, &mut env.attr_diagnostics);
        if input_type {
            crate::attr_vocab::check_input_type_field_skips(name, field, &mut env.attr_diagnostics);
        }
    }

    if let Some(derives) = deriving {
        register_derive_sigs(env, derives, name, prefix);
    }
}
fn register_type_decl_opaque_alias(env: &mut TypeEnv, identity: Sym, defining_module: Option<Sym>, resolved: Ty, gnames: &[Sym], visibility: ast::Visibility) -> Ty {
    if !opaque_alias_shape(&resolved, visibility) {
        return resolved;
    }
    env.opaque_alias_targets.insert(identity, resolved.clone());
    let generic_args: Vec<Ty> = gnames.iter().map(|g| Ty::TypeVar(*g)).collect();
    let resolved = Ty::Named(identity, generic_args.into());
    env.opaque_alias_visibility.insert(identity, visibility);
    env.opaque_alias_module.insert(identity, defining_module);
    resolved
}

fn opaque_alias_identity(env: &TypeEnv, prefix: Option<&str>, name: &str) -> Sym {
    let scope = match prefix {
        Some(p) => Some(p.to_string()),
        None => env.alias_owner_module.map(|m| m.to_string()).or_else(|| type_decl_prefix(env, None, name)),
    };
    match scope {
        Some(p) if !almide_lang::stdlib_info::is_bundled_module(&p) => sym(&format!("{}.{}", p, name)),
        _ => sym(name),
    }
}

fn opaque_alias_shape(resolved: &Ty, visibility: ast::Visibility) -> bool {
    !matches!(visibility, ast::Visibility::Public)
        && !matches!(resolved, Ty::Variant { .. } | Ty::Record { .. })
}
fn register_type_decl_variant_ctors(env: &mut TypeEnv, diagnostics: &mut Vec<Diagnostic>, name: &str, prefix: Option<&str>, resolved: &mut Ty) {
    if let Ty::Variant { name: vn, cases } = resolved {
        *vn = sym(name);
        let owner_mod = prefix.map(sym).or(env.alias_owner_module);
        for case in cases.iter() {
            let entry = env.constructors.entry(case.name).or_default();
            if env.alias_owner_module.is_none() {
                if let Some((prior, _, _)) = entry.iter().find(|(t, m, _)| *t != sym(name) && *m == owner_mod) {
                    diagnostics.push(err(
                        format!("ambiguous constructor '{}': declared in both '{}' and '{}' of the same module", case.name, prior, name),
                        format!("Rename the case in one of them so '{}' has exactly one meaning here.", case.name),
                        format!("constructor {}", case.name),
                    ).with_code("E019"));
                }
            }
            if !entry.iter().any(|(t, m, _)| *t == sym(name) && *m == owner_mod) {
                entry.push((sym(name), owner_mod, case.clone()));
            }
        }
    }
}
fn register_type_decl_check_duplicate(env: &TypeEnv, diagnostics: &mut Vec<Diagnostic>, name: &str, prefix: Option<&str>, resolved: &Ty) {
    if env.alias_owner_module.is_some() {
        return;
    }
    if matches!(resolved, Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. }) {
        let canonical_key = prefixed_key(prefix, name);
        let shadows_dep_alias = prefix.is_none() && env.prefixed_bare_aliases.contains(&sym(&canonical_key));
        let replaces_stdlib_preregistration = env.stdlib_preregistered_types.contains(&sym(&canonical_key));
        if !shadows_dep_alias && !replaces_stdlib_preregistration {
            if let Some(existing) = env.types.get(&sym(&canonical_key)) {
                if existing != resolved
                    && matches!(existing, Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. })
                {
                    diagnostics.push(err(
                        format!("type '{}' is declared more than once with different structures", name),
                        format!("Two distinct types share the name '{}' within the same module. Rename one so the name is unique.", name),
                        format!("type {}", name),
                    ).with_code("E020"));
                }
            }
        }
    }
}
fn register_type_decl_finalize(env: &mut TypeEnv, name: &str, ty: &ast::TypeExpr, prefix: Option<&str>, resolved: Ty, user_shadow: bool) {
    let key = prefixed_key(prefix, name);
    let dual_register_bare = prefix.is_some() && !user_shadow;
    if let ast::TypeExpr::Record { fields } | ast::TypeExpr::OpenRecord { fields } = ty {
        let defaults: std::collections::HashSet<Sym> =
            fields.iter().filter(|f| f.default.is_some()).map(|f| f.name).collect();
        env.record_field_defaults.insert(sym(&key), defaults.clone());
        if dual_register_bare {
            env.record_field_defaults.insert(sym(name), defaults);
        }
    }
    if let ast::TypeExpr::Variant { cases, .. } = ty {
        for c in cases {
            if let ast::VariantCase::Record { name: cname, fields } = c {
                let defs: Vec<Sym> = fields.iter().filter(|f| f.default.is_some()).map(|f| f.name).collect();
                if !defs.is_empty() {
                    env.ctor_field_defaults.entry(*cname).or_default().extend(defs);
                }
            }
        }
    }
    register_field_default_exprs(env, &key, ty, prefix);
    env.types.insert(sym(&key), resolved.clone());
    env.stdlib_preregistered_types.remove(&sym(&key));
    if dual_register_bare {
        env.types.insert(sym(name), resolved);
        env.prefixed_bare_aliases.insert(sym(name));
        env.types.remove(&crate::canonicalize::resolve::entry_own_type_key(name));
    } else if prefix.is_none() {
        env.prefixed_bare_aliases.remove(&sym(name));
        if env.alias_owner_module.is_none() {
            env.types.insert(crate::canonicalize::resolve::entry_own_type_key(name), Ty::Unit);
        }
    }
}
fn register_type_params(env: &mut TypeEnv, name: &str, prefix: Option<&str>, gnames: &[Sym], user_shadow: bool) {
    let params = Ty::Tuple(gnames.iter().map(|g| Ty::TypeVar(*g)).collect());
    let key = prefixed_key(prefix, name);
    env.types.insert(crate::canonicalize::resolve::type_params_key(&key), params.clone());
    if prefix.is_some() && !user_shadow {
        env.types.insert(crate::canonicalize::resolve::type_params_key(name), params);
    }
}
fn register_field_default_exprs(env: &mut TypeEnv, key: &str, ty: &ast::TypeExpr, prefix: Option<&str>) {
    let Some(module) = prefix else { return };
    if env.alias_owner_module.is_some() || !env.user_modules.contains(&sym(module)) {
        return;
    }
    let harvest = |fields: &[ast::FieldType]| -> Vec<(Sym, ast::Expr)> {
        fields.iter().filter_map(|f| f.default.as_ref().map(|d| (f.name, d.clone()))).collect()
    };
    let mut put = |k: String, defs: Vec<(Sym, ast::Expr)>| {
        if !defs.is_empty() {
            env.field_default_exprs.insert(sym(&k), (sym(module), defs));
        }
    };
    match ty {
        ast::TypeExpr::Record { fields } | ast::TypeExpr::OpenRecord { fields } => put(key.to_string(), harvest(fields)),
        ast::TypeExpr::Variant { cases, .. } => {
            for c in cases {
                if let ast::VariantCase::Record { name: cname, fields } = c {
                    put(format!("{}.{}", key, cname), harvest(fields));
                }
            }
        }
        _ => {}
    }
}
const RESERVATION: &str = "<reserved>";

fn is_reservation(t: &Ty) -> bool {
    match t {
        Ty::Record { fields } => fields.len() == 1 && fields[0].0.as_str() == RESERVATION,
        Ty::Variant { name, cases } => cases.is_empty() && name.as_str() == RESERVATION,
        _ => false,
    }
}

fn reserve_own_nominal_types(env: &mut TypeEnv, decls: &[ast::Decl], prefix: Option<&str>) -> Vec<Sym> {
    let Some(m) = type_cur_mod(env, prefix) else { return Vec::new() };
    if almide_lang::stdlib_info::is_bundled_module(m) {
        return Vec::new();
    }
    let mut keys = Vec::new();
    for decl in decls {
        let ast::Decl::Type { name, ty, .. } = decl else { continue };
        let placeholder = match ty {
            ast::TypeExpr::Record { .. } => Ty::Record { fields: vec![(sym(RESERVATION), Ty::Unknown)] },
            ast::TypeExpr::Variant { .. } => Ty::Variant { name: sym(RESERVATION), cases: vec![] },
            _ => continue,
        };
        let key = sym(&format!("{}.{}", m, name));
        if let std::collections::hash_map::Entry::Vacant(slot) = env.types.entry(key) {
            slot.insert(placeholder);
            keys.push(key);
        }
    }
    keys
}

pub fn register_decls(env: &mut TypeEnv, diagnostics: &mut Vec<Diagnostic>, decls: &[ast::Decl], prefix: Option<&str>) {
    let mut seen_fn: HashMap<String, Option<ast::Span>> = HashMap::new();
    let mut seen_test: HashMap<String, Option<ast::Span>> = HashMap::new();

    let reserved = reserve_own_nominal_types(env, decls, prefix);
    super::resolve::register_builtin_named_type_keys(env, decls, type_cur_mod(env, prefix));
    if prefix.is_none() && env.alias_owner_module.is_none() {
        super::resolve::register_entry_own_type_keys(env, decls);
    }
    for step in type_registration_steps(decls) {
        match step {
            DeclStep::Type { decl, cyclic } => {
                let ast::Decl::Type { name, .. } = decl else { continue };
                if let Some(key) = reserved.iter().find(|k| k.as_str().rsplit_once('.').is_some_and(|(_, b)| b == name.as_str()))
                    && env.types.get(key).is_some_and(is_reservation)
                {
                    env.types.remove(key);
                }
                register_decl_type(env, diagnostics, decl, prefix);
                if cyclic {
                    register_cyclic_alias_unknown(env, name.as_str(), prefix);
                }
            }
            DeclStep::Protocol(ast::Decl::Protocol { name, generics, methods, .. }) => {
                if super::protocols::builtin_protocol(name.as_str()).is_some() {
                    diagnostics.push(err(
                        format!("protocol '{}' is built in and cannot be redeclared", name),
                        format!("Give the protocol another name, or bound on the built-in `{}` directly", name),
                        format!("protocol {}", name),
                    ));
                    continue;
                }
                register_protocol_decl(env, name, generics, methods, prefix);
            }
            DeclStep::Protocol(_) => {}
            DeclStep::Cycle(_) => {}
        }
    }
    for decl in decls {
        if env.alias_owner_module.is_none() {
            refuse_builtin_named_decl(diagnostics, decl);
        }
        match decl {
            ast::Decl::Fn { .. } => register_decl_fn(env, diagnostics, &mut seen_fn, decl, prefix),
            ast::Decl::Test { .. } => register_decl_test(diagnostics, &mut seen_test, decl),
            ast::Decl::TopLet { .. } => register_decl_top_let(env, decl, prefix),
            _ => {}
        }
    }
    if env.alias_owner_module.is_none() {
        validate_protocol_impls(env, diagnostics);
        validate_derive_field_support(env, diagnostics);
        validate_convention_method_conflicts(env, diagnostics);
    }
}
fn refuse_builtin_named_decl(diagnostics: &mut Vec<Diagnostic>, decl: &ast::Decl) {
    let (kind, name, span) = match decl {
        ast::Decl::Fn { name, span, .. } => ("fn", name.as_str(), span),
        ast::Decl::TopLet { name, span, mutable, .. } => (if *mutable { "var" } else { "let" }, name.as_str(), span),
        _ => return,
    };
    if !crate::check::is_output_abort_builtin(name) {
        return;
    }
    let mut diag = err(
        format!("top-level {kind} '{name}' redefines the builtin '{name}'"),
        format!(
            "Every call to `{name}(…)` reaches the builtin, never this declaration. Give it another name (e.g. `my_{name}`) and call that"
        ),
        format!("{kind} {name}"),
    )
    .with_code("E012");
    if let Some(s) = span {
        diag.line = Some(s.line);
        diag.col = Some(s.col);
    }
    diagnostics.push(diag);
}
fn register_decl_fn(env: &mut TypeEnv, diagnostics: &mut Vec<Diagnostic>, seen_fn: &mut HashMap<String, Option<ast::Span>>, decl: &ast::Decl, prefix: Option<&str>) {
    let ast::Decl::Fn { name, params, return_type, effect, generics, span, visibility, extern_attrs, body, attrs, .. } = decl else { unreachable!() };
    if extern_attrs.is_empty() {
        let key = prefixed_key(prefix, name);
        if let Some(first_span) = seen_fn.get(&key) {
            let mut diag = err(
                format!("duplicate function '{}'", name),
                format!("Rename one of the definitions, or remove the earlier one. Almide requires each function name to be unique within a module."),
                format!("fn {}", name),
            ).with_code("E012");
            if let Some(s) = span {
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            if let Some(first) = first_span {
                diag.secondary.push(almide_base::diagnostic::SecondarySpan {
                    line: first.line,
                    col: Some(first.col),
                    label: format!("first definition of '{}' here", name),
                });
            }
            diagnostics.push(diag);
            return;
        }
        seen_fn.insert(key, span.clone());
    }
    register_fn_sig(env, &FnSigToRegister {
        name, params, return_type, effect, generics,
        prefix, span: span.as_ref(), visibility: *visibility, attrs,
    });
    let fn_key = prefixed_key(prefix, name);
    let pkg = prefix.and_then(|p| p.split('.').next()).unwrap_or("");
    let mod_path = prefix.unwrap_or("");
    let ret = env.functions.get(&sym(&fn_key)).map(|s| s.ret.clone()).unwrap_or(Ty::Unknown);
    let did = env.def_table.alloc(sym(pkg), sym(mod_path), sym(name), almide_ir::DefKind::Function, ret);
    env.def_map.insert(sym(&fn_key), did);
    if !extern_attrs.is_empty() {
        env.extern_fns.insert(sym(&fn_key));
    }
    if prefix.is_none_or(crate::lower::is_user_module) && attrs.iter().any(|a| a.name.as_str() == "inline_rust") {
        env.inline_rust_fns.insert(sym(&fn_key));
    }
    if prefix.is_some_and(crate::lower::is_user_module)
        && crate::lower::user_fn_needs_escape(name, extern_attrs, attrs)
    {
        env.escaped_module_fns.insert(sym(&fn_key));
    }
    if name.contains('.') && body.is_some() {
        env.explicit_convention_fns.insert(sym(&fn_key));
    }
}
fn register_decl_test(diagnostics: &mut Vec<Diagnostic>, seen_test: &mut HashMap<String, Option<ast::Span>>, decl: &ast::Decl) {
    let ast::Decl::Test { name, span, .. } = decl else { unreachable!() };
    let test_key = name.to_string();
    if let Some(first_span) = seen_test.get(&test_key) {
        let mut diag = err(
            format!("duplicate test '{}'", name),
            format!("Rename one of the tests, or merge them. Each test name must be unique within a file."),
            format!("test \"{}\"", name),
        ).with_code("E012");
        if let Some(s) = span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        if let Some(first) = first_span {
            diag.secondary.push(almide_base::diagnostic::SecondarySpan {
                line: first.line,
                col: Some(first.col),
                label: format!("first test '{}' here", name),
            });
        }
        diagnostics.push(diag);
        return;
    }
    seen_test.insert(test_key, span.clone());
}
fn register_decl_type(env: &mut TypeEnv, diagnostics: &mut Vec<Diagnostic>, decl: &ast::Decl, prefix: Option<&str>) {
    let ast::Decl::Type { name, ty, deriving, generics, visibility, .. } = decl else { unreachable!() };
    register_type_decl(env, diagnostics, &TypeDeclToRegister {
        name, ty, deriving, generics, prefix, visibility: *visibility,
    });
    let owner = type_decl_prefix(env, prefix, name);
    let scoped_key = prefixed_key(owner.as_deref(), name);
    let type_key = if env.types.contains_key(&sym(&scoped_key)) { scoped_key } else { prefixed_key(prefix, name) };
    let pkg = prefix.and_then(|p| p.split('.').next()).unwrap_or("");
    let mod_path = prefix.unwrap_or("");
    let resolved_ty = env.types.get(&sym(&type_key)).cloned().unwrap_or(Ty::Unknown);
    let did = env.def_table.alloc(sym(pkg), sym(mod_path), sym(name), almide_ir::DefKind::Type, resolved_ty);
    env.def_map.insert(sym(&type_key), did);
    if prefix.is_none() && env.alias_owner_module.is_none() && owner.is_none() {
        env.type_protocols.remove(&sym(name));
    }
    if let Some(derives) = deriving {
        let protocol_keys: Vec<Sym> = if type_key != prefixed_key(prefix, name) || shadows_stdlib_type(owner.as_deref(), name) {
            vec![sym(&type_key)]
        } else {
            vec![sym(name), sym(&type_key)]
        };
        for d in derives {
            for p in super::protocols::protocol_closure(d.as_str()) {
                for key in protocol_keys.iter().copied() {
                    env.type_protocols
                        .entry(key)
                        .or_insert_with(std::collections::HashSet::new)
                        .insert(sym(p));
                }
            }
        }
        register_conformance_args(env, diagnostics, decl, prefix, &protocol_keys);
    }
}
fn register_conformance_args(env: &mut TypeEnv, diagnostics: &mut Vec<Diagnostic>, decl: &ast::Decl, prefix: Option<&str>, keys: &[Sym]) {
    let ast::Decl::Type { name, deriving: Some(derives), deriving_refs, generics, .. } = decl else { return };
    let mut seen: HashMap<Sym, usize> = HashMap::new();
    for (i, d) in derives.iter().enumerate() {
        if let Some(&first) = seen.get(d) {
            let show = |j: usize| display_protocol_ref(env, derives[j], ast::protocol_ref_at(deriving_refs, j), prefix);
            diagnostics.push(err(
                format!("type '{}' conforms to protocol '{}' twice ('{}' and '{}') — the conformance is ambiguous", name, d, show(first), show(i)),
                format!("A type implements a protocol at most once: its `fn {}.<method>` definitions are that one implementation. Keep one conformance and wrap the type (`type {}2: {} = {{ inner: {} }}`) for the other", name, name, show(i), name),
                format!("type {} : {}", name, d),
            ));
            continue;
        }
        seen.insert(*d, i);
    }
    let Some(refs) = deriving_refs else { return };
    let gnames: Vec<Sym> = generics.iter().flatten().map(|g| g.name).collect();
    let shadowed: Vec<(Sym, Option<Ty>)> =
        gnames.iter().map(|gn| (*gn, env.types.insert(*gn, Ty::TypeVar(*gn)))).collect();
    let tcm = type_cur_mod(env, prefix);
    let resolved: Vec<(Sym, Vec<Ty>)> = derives.iter().zip(refs.iter()).enumerate()
        .filter(|(i, (d, r))| !r.args.is_empty() && seen.get(*d) == Some(i))
        .map(|(_, (d, r))| (*d, r.args.iter().map(|a| resolve_in(env, a, tcm)).collect()))
        .collect();
    for (gn, prev) in shadowed.into_iter().rev() {
        match prev {
            Some(t) => { env.types.insert(gn, t); }
            None => { env.types.remove(&gn); }
        }
    }
    for (d, args) in resolved {
        for key in keys.iter().copied() {
            env.type_protocol_args.entry(key).or_default().entry(d).or_insert_with(|| args.clone());
        }
    }
}
fn display_protocol_ref(env: &TypeEnv, name: Sym, r: Option<&ast::ProtocolRef>, prefix: Option<&str>) -> String {
    let Some(r) = r.filter(|r| !r.args.is_empty()) else { return name.to_string() };
    let tcm = type_cur_mod(env, prefix);
    format!("{}[{}]", name, r.args.iter().map(|a| resolve_in(env, a, tcm).display()).collect::<Vec<_>>().join(", "))
}
fn register_decl_top_let(env: &mut TypeEnv, decl: &ast::Decl, prefix: Option<&str>) {
    let ast::Decl::TopLet { name, ty, value, mutable, .. } = decl else { unreachable!() };
    let tcm = type_cur_mod(env, prefix);
    let rt = ty.as_ref().map(|te| resolve_in(env, te, tcm))
        .unwrap_or_else(|| infer_top_let_seed(env, tcm, value));
    let key = prefixed_key(prefix, name);
    let keep_existing = prefix.is_some()
        && (rt.contains_unknown() || rt.contains_typevar())
        && env.top_lets.get(&sym(&key)).is_some_and(|t| {
            !t.contains_unknown() && !t.contains_typevar()
        });
    if !keep_existing {
        env.top_lets.insert(sym(&key), rt.clone());
    }
    let pkg = prefix.and_then(|p| p.split('.').next()).unwrap_or("");
    let mod_path = prefix.unwrap_or("");
    let did = env.def_table.alloc(sym(pkg), sym(mod_path), sym(name), almide_ir::DefKind::TopLet, rt);
    env.def_map.insert(sym(&key), did);
    if *mutable { env.mutable_top_lets.insert(sym(&key)); }
}
