fn collect_type_aliases_and_generics(program: &IrProgram) -> (
    std::collections::HashMap<almide_base::intern::Sym, Ty>,
    std::collections::HashSet<almide_base::intern::Sym>,
    std::collections::HashMap<almide_base::intern::Sym, Ty>,
) {
    let mut type_aliases = std::collections::HashMap::new();
    let mut generic_types = std::collections::HashSet::new();
    let mut newtype_ctors = std::collections::HashMap::new();
    let all_type_decls = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()));
    for td in all_type_decls {
        if let IrTypeDeclKind::Alias { target } = &td.kind {
            if matches!(td.visibility, IrVisibility::Public) {
                type_aliases.insert(td.name, target.clone());
            } else if !matches!(target, Ty::Fn { .. }) {
                newtype_ctors.insert(td.name, target.clone());
            }
        }
        if td.generics.as_ref().map_or(false, |g| !g.is_empty()) {
            generic_types.insert(td.name);
        }
    }
    (type_aliases, generic_types, newtype_ctors)
}

fn collect_repr_named_types(program: &IrProgram) -> std::collections::HashSet<almide_base::intern::Sym> {
    let mut repr_named_types = std::collections::HashSet::new();
    let all: Vec<_> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .cloned()
        .collect();
    let fn_blocked = declarations::compute_fn_blocked_types(&all);
    for td in &all {
        if declarations::type_has_repr_impl(td, &fn_blocked) {
            repr_named_types.insert(td.name);
        }
    }
    repr_named_types
}

fn build_program_ann(ctx: &RenderContext, program: &IrProgram) -> CodegenAnnotations {
    let mut ann = (*ctx.ann).clone();
    let all_type_decls: Vec<IrTypeDecl> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .cloned()
        .collect();
    ann.eq_blocked_types = super::walker::declarations::compute_eq_blocked_types(&all_type_decls);
    ann.fn_blocked_types = super::walker::declarations::compute_fn_blocked_types(&all_type_decls);
    ann.rc_blocked_types = super::walker::declarations::compute_rc_blocked_types(&all_type_decls);
    ann.phantom_param_structs = super::walker::declarations::compute_phantom_param_structs(&all_type_decls);
    ann
}

fn register_ctor_to_enum(ctx: &mut RenderContext, program: &IrProgram) {
    for td in &program.type_decls {
        register_type_decl_ctors(ctx, td);
    }
    for module in &program.modules {
        for td in &module.type_decls {
            register_type_decl_ctors(ctx, td);
        }
    }
}

fn register_type_decl_ctors(ctx: &mut RenderContext, td: &IrTypeDecl) {
    if let IrTypeDeclKind::Variant { cases, .. } = &td.kind {
        let enum_name = runtime_owned::decl_rust_name(td);
        let ann = std::rc::Rc::make_mut(&mut ctx.ann);
        for c in cases {
            ann.ctor_to_enum.insert(c.name.to_string(), enum_name.clone());
            ann.enum_cases.entry(enum_name.clone()).or_default().insert(c.name.to_string());
            let fields = match &c.kind {
                IrVariantKind::Unit => Vec::new(),
                IrVariantKind::Tuple { fields } => fields.iter().enumerate().map(|(i, t)| (i.to_string(), t.clone())).collect(),
                IrVariantKind::Record { fields } => fields.iter().map(|f| (f.name.to_string(), f.ty.clone())).collect(),
            };
            ann.case_fields.insert((enum_name.clone(), c.name.to_string()), fields);
        }
    }
}

fn render_program_type_decls(ctx: &RenderContext, program: &IrProgram, parts: &mut Vec<String>) {
    let mut emitted_types: std::collections::HashSet<String> = std::collections::HashSet::new();
    for td in &program.type_decls {
        if runtime_owned::twin_spelling(td).is_some() {
            continue;
        }
        emitted_types.insert(td.name.as_str().to_string());
        let mut rendered = render_type_decl(ctx, td);
        if let Some(ref doc) = td.doc {
            let doc_lines: String = doc.lines()
                .map(|line| if line.is_empty() { "///".to_string() } else { format!("/// {}", line) })
                .collect::<Vec<_>>()
                .join("\n");
            rendered = format!("{}\n{}", doc_lines, rendered);
        }
        parts.push(rendered);
    }
}

fn render_program_top_lets(ctx: &RenderContext, program: &IrProgram, parts: &mut Vec<String>) {
    let mut tls_fields: Vec<String> = Vec::new();
    for tl in &program.top_lets {
        let raw = expressions::rc_cow_needs_glue(&tl.ty);
        let ty_str = render_type_fn(ctx, &tl.ty);
        let ty_str = if raw { expressions::rc_cow_raw_type(&ty_str) } else { ty_str };
        let val_str = expressions::rc_cow_unglue(render_expr_fn(ctx, &tl.value), &tl.ty);
        let info = ctx.ann.globals.get(&tl.var).unwrap_or_else(|| panic!(
            "[COMPILER BUG] top-let `{}` missing from the storage attribute",
            ctx.var_table.get(tl.var).name.as_str()
        ));
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        let static_name = info.static_name.as_str();
        let cell_slot = |cell_ty: String, init: String, fields: &mut Vec<String>| {
            fields.push(format!("    {static_name}: std::cell::OnceCell<{cell_ty}>,"));
            render_tls_cell_handle(static_name, &cell_ty, &init)
        };
        let mut rendered = match info.storage {
            Tls::Cell => cell_slot(
                format!("std::cell::Cell<{ty_str}>"),
                format!("std::cell::Cell::new({val_str})"),
                &mut tls_fields,
            ),
            Tls::RcRefCell => cell_slot(
                format!("std::cell::RefCell<std::rc::Rc<{ty_str}>>"),
                format!("std::cell::RefCell::new(std::rc::Rc::new({val_str}))"),
                &mut tls_fields,
            ),
            Tls::Lazy { .. } if top_let_is_thread_local(ctx, &tl.ty) => {
                tls_fields.push(format!("    {static_name}: std::cell::OnceCell<&'static {ty_str}>,"));
                ctx.templates.render_with("top_let_thread_lazy", None, &[], &[("name", static_name), ("type", ty_str.as_str()), ("value", val_str.as_str())])
                    .unwrap_or_else(|| format!("const {} = {};", static_name, val_str))
            }
            Tls::Const | Tls::Lazy { .. } => {
                let construct = if matches!(info.storage, Tls::Const) { "top_let_const" } else { "top_let_lazy" };
                let val_str = if construct == "top_let_lazy" { format!("almide_shared_value({val_str})") } else { val_str.clone() };
                ctx.templates.render_with(construct, None, &[], &[("name", static_name), ("type", ty_str.as_str()), ("value", val_str.as_str())])
                    .unwrap_or_else(|| format!("const {} = {};", static_name, val_str))
            }
        };
        if let Some(ref doc) = tl.doc {
            let doc_lines: String = doc.lines()
                .map(|line| if line.is_empty() { "///".to_string() } else { format!("/// {}", line) })
                .collect::<Vec<_>>()
                .join("\n");
            rendered = format!("{}\n{}", doc_lines, rendered);
        }
        parts.push(rendered);
    }
    if !tls_fields.is_empty() {
        parts.push(render_tls_struct(&tls_fields));
    }
}

fn render_tls_struct(fields: &[String]) -> String {
    let inits: String = fields.iter()
        .filter_map(|f| f.trim().split(':').next())
        .map(|name| format!(" {name}: std::cell::OnceCell::new(),"))
        .collect();
    format!(
        "#[allow(non_snake_case, non_camel_case_types)]\nstruct __AlmideTls {{\n{}\n}}\n\
         thread_local! {{ static __ALMIDE_TLS: __AlmideTls = const {{ __AlmideTls {{{} }} }}; }}",
        fields.join("\n"),
        inits,
    )
}

fn render_tls_cell_handle(name: &str, cell_ty: &str, init: &str) -> String {
    format!(
        "#[allow(non_camel_case_types)]\nstruct __AlmideTls_{name};\n\
         impl __AlmideTls_{name} {{\n    \
         fn with<R>(&self, f: impl FnOnce(&{cell_ty}) -> R) -> R {{\n        \
         __ALMIDE_TLS.with(|g| {{ let _ = g.{name}.get_or_init(|| {init}); match g.{name}.get() {{ Some(c) => f(c), None => unreachable!() }} }})\n    }}\n}}\n\
         #[allow(non_upper_case_globals)]\nstatic {name}: __AlmideTls_{name} = __AlmideTls_{name};"
    )
}

fn render_program_functions(ctx: &RenderContext, program: &IrProgram, parts: &mut Vec<String>) {
    let mut import_parts = Vec::new();
    let mut fn_parts = Vec::new();
    let group = program.functions.iter().any(|f| f.is_test);
    let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
    for func in program.functions.iter().filter(|f| !f.is_test) {
        let rendered = render_function(ctx, func);
        if !func.extern_attrs.is_empty() {
            import_parts.push(rendered);
            continue;
        }
        match func.module_origin.as_deref().filter(|_| group && is_plain_pub_fn(&rendered)) {
            Some(origin) => {
                let name = almide_base::names::fns_module(origin);
                match grouped.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, fns)) => fns.push(rendered),
                    None => grouped.push((name, vec![rendered])),
                }
            }
            None => fn_parts.push(rendered),
        }
    }
    if !import_parts.is_empty() {
        parts.push(import_parts.join("\n"));
    }
    parts.extend(fn_parts);
    for (name, fns) in grouped {
        parts.push(format!(
            "#[allow(unused_imports)]\n{}\n#[allow(unused_imports)]\npub(crate) use {name}::*;",
            module_file_group(&name, &fns.join("\n\n"))
        ));
    }
}

use crate::test_harness::module_file_group;

fn is_plain_pub_fn(rendered: &str) -> bool {
    rendered
        .lines()
        .map(str::trim_start)
        .find(|l| !l.is_empty() && !l.starts_with("#[") && !l.starts_with("//"))
        .is_some_and(|l| l.starts_with("pub fn "))
}

fn render_program_test_fns(ctx: &RenderContext, program: &IrProgram, parts: &mut Vec<String>) {
    let test_fns: Vec<&IrFunction> = program.functions.iter().filter(|f| f.is_test).collect();
    if test_fns.is_empty() {
        return;
    }
    let mut items = Vec::new();
    for f in &test_fns {
        items.push((f.module_origin.clone(), render_function(ctx, f)));
    }
    for dispatch in program.functions.iter().filter(|f| f.name.as_str() == almide_ir::ABORT_DISPATCH_FN) {
        let origin = dispatch.module_origin.as_deref();
        if origin.is_some() && !test_fns.iter().any(|t| t.module_origin.as_deref() == origin) {
            continue;
        }
        let symbol = match origin {
            Some(origin) => module_fn_symbol(almide_ir::ABORT_DISPATCH_FN, origin),
            None => almide_ir::ABORT_DISPATCH_FN.to_string(),
        };
        let prefix = symbol.strip_suffix(almide_ir::ABORT_DISPATCH_FN).unwrap_or_default();
        let entry_name = format!("{prefix}__almd_abort_site_entry");
        if let Some(entry) = crate::test_harness::abort_entry(ctx.templates, &symbol, &entry_name) {
            items.push((origin.map(str::to_owned), entry));
        }
    }
    parts.push(crate::test_harness::render_module(ctx.templates, items));
}

pub fn render_program(ctx: &RenderContext, program: &IrProgram) -> String {
    let (type_aliases, generic_types, newtype_ctors) = collect_type_aliases_and_generics(program);
    let repr_named_types = collect_repr_named_types(program);
    let ann = build_program_ann(ctx, program);
    let mut ctx = RenderContext {
        templates: ctx.templates,
        var_table: ctx.var_table,
        indent: ctx.indent,
        target: ctx.target,
        auto_unwrap: ctx.auto_unwrap,
        is_test: ctx.is_test,
        bang_unwraps: ctx.bang_unwraps,
        ann: std::rc::Rc::new(ann),
        type_aliases: std::rc::Rc::new(type_aliases),
        generic_types: std::rc::Rc::new(generic_types),
        minimal_generic_bounds: false,
        repr_c: ctx.repr_c,
        trace: ctx.trace,
        repr_named_types: std::rc::Rc::new(repr_named_types),
        newtype_ctors: std::rc::Rc::new(newtype_ctors),
        fn_err_ty: None,
        temps: Default::default(),
    };
    register_ctor_to_enum(&mut ctx, program);
    let var_global_holds_fn = program.top_lets.iter().any(|tl| tl.mutable && may_hold_closure(&ctx, &tl.ty));
    std::rc::Rc::make_mut(&mut ctx.ann).var_global_holds_fn = var_global_holds_fn;

    {
        let ann = std::rc::Rc::make_mut(&mut ctx.ann);
        ann.runtime_owned_types = runtime_owned::spellings_for(program);
        ann.named_records = collect_named_records(program);
        ann.anon_records = collect_anon_records(program, &ann.named_records);
        ann.anon_records_with_fn = declarations::take_anon_fn_keys();
        ann.record_field_counts = collect_record_field_counts(program);
        ann.static_generics = declarations::keyed_by_a_parameter(program);
    }

    let mut parts = Vec::new();

    render_anon_record_decls(&ctx, &mut parts);
    render_program_type_decls(&ctx, program, &mut parts);
    render_program_top_lets(&ctx, program, &mut parts);
    render_program_functions(&ctx, program, &mut parts);
    render_program_test_fns(&ctx, program, &mut parts);
    render_callback_faces(&ctx, program, &mut parts);

    debug_assert!(program.modules.is_empty(), "ir_link_flatten should have emptied modules");

    parts.join("\n\n")
}

fn render_anon_record_decls(ctx: &RenderContext, parts: &mut Vec<String>) {
    if ctx.ann.anon_records.is_empty() {
        return;
    }
    let mut sorted_anon: Vec<(&Vec<String>, &String)> = ctx.ann.anon_records.iter().collect();
    sorted_anon.sort_by(|a, b| a.1.cmp(b.1));
    for (field_names, struct_name) in sorted_anon {
        let has_fn = ctx.ann.anon_records_with_fn.contains(field_names);
        let generics: Vec<String> = (0..field_names.len()).map(|i| format!("T{}", i)).collect();
        let fields: Vec<String> = field_names.iter().enumerate()
            .map(|(i, name)| {
                let type_s = format!("T{}", i);
                let fname = ctx.field_ident(name);
                ctx.templates.render_with("struct_field", None, &[], &[("name", fname.as_str()), ("type", type_s.as_str())])
                    .unwrap_or_else(|| format!("    pub {}: T{}", fname, i))
            })
            .collect();
        let fields_str = fields.join("\n");
        let full_name = format!("{}<{}>", struct_name, generics.join(", "));
        let mut decl_attrs: Vec<&str> = if ctx.repr_c { vec!["repr_c"] } else { vec![] };
        if has_fn { decl_attrs.push("has_fn_fields"); }
        let repr_prefix = if ctx.repr_c { "#[repr(C)]\n" } else { "" };
        parts.push(ctx.templates.render_with("struct_decl", None, &decl_attrs, &[("name", full_name.as_str()), ("fields", fields_str.as_str())])
            .unwrap_or_else(|| format!("{}pub struct {} {{\n{}\n}}", repr_prefix, struct_name, fields_str)));

        if !has_fn {
            let bare_generics: Vec<String> = (0..field_names.len())
                .map(|i| format!("T{}", i)).collect();
            let impl_bounds = bare_generics.iter()
                .map(|t| {
                    let own = declarations::render_generic_bound(ctx, "generic_bound_minimal", t.as_str())
                        .unwrap_or_else(|| format!("{}: Clone", t));
                    match own.split_once(':') {
                        Some((name, rest)) => format!("{}: AlmideRepr +{}", name.trim_end(), rest),
                        None => format!("{}: AlmideRepr", t),
                    }
                })
                .collect::<Vec<_>>().join(", ");
            let target = format!("{}<{}>", struct_name, bare_generics.join(", "));
            let fmt = field_names.iter().enumerate()
                .map(|(i, name)| format!("{}{}: {{}}", if i > 0 { ", " } else { "" }, name))
                .collect::<Vec<_>>().join("");
            let args = field_names.iter()
                .map(|name| format!("self.{}.almide_repr()", ctx.field_ident(name)))
                .collect::<Vec<_>>().join(", ");
            parts.push(format!(
                "impl<{}> AlmideRepr for {} {{ fn almide_repr(&self) -> String {{ format!(\"{{{{ {} }}}}\", {}) }} }}",
                impl_bounds, target, fmt, args
            ));
        }
    }
}
