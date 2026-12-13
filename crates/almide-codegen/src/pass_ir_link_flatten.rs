use almide_ir::*;
use almide_ir::annotations::CodegenAnnotations;
use almide_base::intern::{sym, Sym};
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};
use std::collections::{HashSet, HashMap};

#[derive(Debug)]
pub(crate) struct IrLinkFlattenPass;

impl NanoPass for IrLinkFlattenPass {
    fn name(&self) -> &str { "IrLinkFlatten" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn depends_on(&self) -> Vec<&'static str> { vec!["UnifyVarTables"] }

    fn barrier(&self) -> bool { true }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut reserved_origins: HashMap<String, String> = HashMap::new();
        for td in &program.type_decls {
            note_rust_reserved_type_name(td, almide_lang::stdlib_info::ROOT_TYPE_SCOPE, &mut reserved_origins);
        }

        if program.modules.is_empty() {
            let renamed = qualify_rust_reserved_type_names(&mut program, &reserved_origins);
            let scoped = program.type_decls.iter().any(|td| td.name.as_str().contains('.'));
            if renamed || scoped {
                mangle_qualified_type_names(&mut program);
            }
            return PassResult { program, changed: renamed || scoped };
        }

        let modules = std::mem::take(&mut program.modules);

        let mut emitted_types: HashSet<String> = program.type_decls.iter()
            .map(|td| td.name.as_str().to_string())
            .collect();

        for module in modules {
            let mod_ident = module.versioned_name
                .map(|v| almide_base::names::module_ident(v.as_str()))
                .unwrap_or_else(|| almide_base::names::module_ident(module.name.as_str()));

            for td in module.type_decls {
                note_rust_reserved_type_name(&td, &mod_ident, &mut reserved_origins);
                merge_module_type_decl(td, &mut emitted_types, &mut program.type_decls);
            }

            for mut func in module.functions {
                func.module_origin = Some(mod_ident.clone());
                program.functions.push(func);
            }

            for tl in module.top_lets {
                program.top_lets.push(tl);
            }
        }

        qualify_rust_reserved_type_names(&mut program, &reserved_origins);

        mangle_qualified_type_names(&mut program);

        PassResult { program, changed: true }
    }
}

/// Type names the generated Rust crate already binds at its top level, which a
/// user declaration of the same bare name would shadow for the whole crate:
/// every type and trait in the Rust 2024 prelude. The generated preamble
/// imports no std name (#4284: it used to bind `HashMap` / `HashSet`, and the
/// emitted code now spells them `std::collections::…`), so neither is here.
/// The runtime's own items all carry the `Almide` / `almide_` prefix, which
/// [`is_rust_reserved_type_name`] reserves as a family.
///
/// A user type normally never reaches Rust under a bare name that could clash:
/// a module's types are mangled `almide_rt_<mod>_<Type>`. Two kinds arrive
/// bare — the entry program's own types, and the types of a package module
/// whose key coincides with a stdlib module name (`src/option.almd`), whose
/// declarations the frontend keeps bare like the stdlib module's own. Either
/// one declaring `type Option` emitted `pub struct Option`, and every runtime
/// `Option<A>` then named the user's struct (rustc E0107, #2842).
pub const RUST_RESERVED_TYPE_NAMES: &[&str] = &[
    "Option", "Some", "None", "Result", "Ok", "Err", "String", "Vec", "Box",
    "ToOwned", "ToString", "Clone", "Copy", "Send", "Sized", "Sync", "Unpin",
    "Drop", "Fn", "FnMut", "FnOnce", "AsyncFn", "AsyncFnMut", "AsyncFnOnce",
    "AsRef", "AsMut", "Into", "From", "TryFrom", "TryInto", "Default",
    "Iterator", "IntoIterator", "DoubleEndedIterator", "ExactSizeIterator",
    "Extend", "FromIterator", "PartialEq", "PartialOrd", "Eq", "Ord",
    "Future", "IntoFuture",
    "Path", "Duration", "TcpStream", "Read", "Write", "Cell", "RefCell",
];

/// The prefix of the struct the walker emits for each anonymous record shape
/// (`AlmdRec_<sorted field names>`, `walker::declarations::collect_anon_records`).
/// A user `type AlmdRec_x_y` was that struct's name: E0428 / E0107 at rustc
/// (#3487), so the prefix is reserved as a family like `Almide*`.
pub const ANON_RECORD_PREFIX: &str = "AlmdRec_";

/// Would a top-level Rust item with this name shadow one the generated crate
/// relies on? See [`RUST_RESERVED_TYPE_NAMES`].
pub fn is_rust_reserved_type_name(name: &str) -> bool {
    RUST_RESERVED_TYPE_NAMES.contains(&name)
        || name.starts_with("Almide")
        || name.starts_with("almide_")
        || name.starts_with(ANON_RECORD_PREFIX)
}

fn note_rust_reserved_type_name(td: &IrTypeDecl, origin: &str, out: &mut HashMap<String, String>) {
    let name = td.name.as_str();
    if !name.contains('.') && is_rust_reserved_type_name(name) {
        out.entry(name.to_string()).or_insert_with(|| origin.to_string());
    }
}

fn qualify_rust_reserved_type_names(program: &mut IrProgram, origins: &HashMap<String, String>) -> bool {
    if origins.is_empty() {
        return false;
    }
    let case_names: HashSet<&str> = program.type_decls.iter()
        .filter_map(|td| match &td.kind {
            IrTypeDeclKind::Variant { cases, .. } => Some(cases.iter().map(|c| c.name.as_str())),
            _ => None,
        })
        .flatten()
        .collect();
    let mut types: HashMap<String, Sym> = HashMap::new();
    let mut ctors: HashMap<String, Sym> = HashMap::new();
    for (name, origin) in origins {
        let Some(td) = program.type_decls.iter().find(|td| td.name.as_str() == name) else { continue };
        let spells_its_ctor = match &td.kind {
            IrTypeDeclKind::Record { .. } => true,
            IrTypeDeclKind::Alias { .. } => matches!(td.visibility, IrVisibility::Mod | IrVisibility::Private),
            IrTypeDeclKind::Variant { .. } => false,
        };
        if spells_its_ctor && case_names.contains(name.as_str()) {
            continue;
        }
        let qualified = sym(&format!("{}.{}", origin, name));
        types.insert(name.clone(), qualified);
        if spells_its_ctor {
            ctors.insert(name.clone(), qualified);
        }
    }
    if types.is_empty() {
        return false;
    }
    rename_program_types(program, &TypeRename { types: &types, ctors: &ctors });
    true
}

struct TypeRename<'a> {
    types: &'a HashMap<String, Sym>,
    ctors: &'a HashMap<String, Sym>,
}

/// Apply resolved declaration identities to every type-bearing IR site.
/// Callers supply only aliases established by their declaration registry.
pub fn rename_declared_type_references(program: &mut IrProgram, map: &HashMap<String, Sym>) {
    rename_program_types(program, &TypeRename { types: map, ctors: &HashMap::new() });
}

fn merge_module_type_decl(td: IrTypeDecl, emitted_types: &mut HashSet<String>, type_decls: &mut Vec<IrTypeDecl>) {
    let name = td.name.as_str().to_string();
    if !emitted_types.contains(&name) {
        emitted_types.insert(name.clone());
        type_decls.push(td);
    } else if matches!(&td.kind, IrTypeDeclKind::Alias { .. }) {
        if let Some(pos) = type_decls.iter().position(|t| t.name.as_str() == name) {
            if !matches!(&type_decls[pos].kind, IrTypeDeclKind::Alias { .. }) {
                type_decls[pos] = td;
            }
        }
    }
}

fn mangle_qualified_type_names(program: &mut IrProgram) {
    let map = build_type_rename_map(&program.type_decls);
    if map.is_empty() {
        return;
    }

    for td in &mut program.type_decls {
        if let Some(nn) = map.get(td.name.as_str()) {
            program.codegen_annotations.repr_names
                .insert(nn.as_str().to_string(), td.declared_name().to_string());
        }
    }
    rename_program_types(program, &TypeRename { types: &map, ctors: &map });
    let mut seen: std::collections::HashSet<Sym> = std::collections::HashSet::new();
    program.type_decls.retain(|td| seen.insert(td.name));
}

fn rename_program_types(program: &mut IrProgram, r: &TypeRename) {
    let map = r.types;
    for td in &mut program.type_decls {
        if let Some(nn) = map.get(td.name.as_str()) {
            td.name = *nn;
        }
        rename_type_decl_kind(&mut td.kind, map);
    }
    for f in &mut program.functions {
        for p in &mut f.params {
            p.ty = rename_ty(&p.ty, map);
        }
        f.ret_ty = rename_ty(&f.ret_ty, map);
        let body = std::mem::replace(&mut f.body, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None });
        f.body = rename_expr(body, r);
    }
    for tl in &mut program.top_lets {
        tl.ty = rename_ty(&tl.ty, map);
        let v = std::mem::replace(&mut tl.value, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None });
        tl.value = rename_expr(v, r);
    }
    for v in &mut program.var_table.entries {
        v.ty = rename_ty(&v.ty, map);
    }
    for d in &mut program.def_table.entries {
        d.ty = rename_ty(&d.ty, map);
    }
    remap_codegen_annotations(&mut program.codegen_annotations, r);
}

fn build_type_rename_map(type_decls: &[IrTypeDecl]) -> HashMap<String, Sym> {
    type_rename_map(type_decls, true)
}

/// Realize the checker's structural-twin equivalence without choosing Rust
/// identifiers. The MIR backend keeps qualified type names through lowering.
pub fn canonicalize_structural_twins(program: &mut IrProgram) {
    let map = type_rename_map(&program.type_decls, false);
    if map.is_empty() { return; }
    rename_program_types(program, &TypeRename { types: &map, ctors: &map });
    let mut seen = std::collections::HashSet::new();
    program.type_decls.retain(|td| seen.insert(td.name));
}

fn type_rename_map(type_decls: &[IrTypeDecl], mangle: bool) -> HashMap<String, Sym> {
    let mut groups: HashMap<(String, String), Vec<String>> = HashMap::new();
    for td in type_decls {
        let n = td.name.as_str();
        let base = almide_ir::declared_type_name(n).to_string();
        groups.entry((base, td.structural_fingerprint())).or_default().push(n.to_string());
    }

    let mut map: HashMap<String, Sym> = HashMap::new();
    for ((_base, _fp), mut members) in groups {
        members.sort();
        let canonical: Sym = match members.iter().find(|m| !m.contains('.')) {
            Some(bare) => sym(bare),
            None if mangle => sym(&format!("almide_rt_{}", almide_base::names::qualified_ident(&members[0]))),
            None => sym(&members[0]),
        };
        for m in &members {
            if m.contains('.') && (mangle || m != canonical.as_str()) {
                map.insert(m.clone(), canonical);
            }
        }
    }
    map
}

fn remap_codegen_annotations(ann: &mut CodegenAnnotations, r: &TypeRename) {
    let remap_in = |m: &HashMap<String, Sym>, n: &str| m.get(n).map(|s| s.as_str().to_string()).unwrap_or_else(|| n.to_string());
    let remap = |n: &str| remap_in(r.types, n);
    let remap_ctor = |n: &str| remap_in(r.ctors, n);
    ann.default_fields = std::mem::take(&mut ann.default_fields).into_iter()
        .map(|((c, f), e)| ((remap_ctor(&c), f), rename_expr(e, r))).collect();
    ann.case_default_fields = std::mem::take(&mut ann.case_default_fields).into_iter()
        .map(|((e, c, f), d)| ((remap(&e), c, f), rename_expr(d, r))).collect();
    ann.boxed_case_fields = std::mem::take(&mut ann.boxed_case_fields).into_iter()
        .map(|(e, c, f)| (remap(&e), c, f)).collect();
    ann.boxed_fields = std::mem::take(&mut ann.boxed_fields).into_iter()
        .map(|(c, f)| (remap_ctor(&c), f)).collect();
    ann.boxed_record_fields = std::mem::take(&mut ann.boxed_record_fields).into_iter()
        .map(|(t, f)| (remap(&t), f)).collect();
    ann.ctor_to_enum = std::mem::take(&mut ann.ctor_to_enum).into_iter()
        .map(|(c, e)| (remap_ctor(&c), remap(&e))).collect();
    ann.recursive_enums = std::mem::take(&mut ann.recursive_enums).into_iter()
        .map(|n| remap(&n)).collect();
    ann.region_enums = std::mem::take(&mut ann.region_enums).into_iter()
        .map(|n| remap(&n)).collect();
}

fn rename_type_decl_kind(kind: &mut IrTypeDeclKind, map: &HashMap<String, Sym>) {
    match kind {
        IrTypeDeclKind::Record { fields } => {
            for f in fields {
                f.ty = rename_ty(&f.ty, map);
            }
        }
        IrTypeDeclKind::Alias { target } => {
            *target = rename_ty(target, map);
        }
        IrTypeDeclKind::Variant { cases, .. } => {
            for c in cases {
                rename_variant_case_kind(&mut c.kind, map);
            }
        }
    }
}

fn rename_variant_case_kind(kind: &mut IrVariantKind, map: &HashMap<String, Sym>) {
    match kind {
        IrVariantKind::Unit => {}
        IrVariantKind::Tuple { fields } => {
            for t in fields {
                *t = rename_ty(t, map);
            }
        }
        IrVariantKind::Record { fields } => {
            for f in fields {
                f.ty = rename_ty(&f.ty, map);
            }
        }
    }
}

fn rename_ty(ty: &Ty, map: &HashMap<String, Sym>) -> Ty {
    let t = ty.map_children(&|c| rename_ty(c, map));
    match t {
        Ty::Named(n, args) => match map.get(n.as_str()) {
            Some(nn) => Ty::Named(*nn, args),
            None => Ty::Named(n, args),
        },
        Ty::Variant { name, cases } => match map.get(name.as_str()) {
            Some(nn) => Ty::Variant { name: *nn, cases },
            None => Ty::Variant { name, cases },
        },
        other => other,
    }
}

fn rename_bind_tys_in_stmts(stmts: &mut [IrStmt], r: &TypeRename) {
    for s in stmts.iter_mut() {
        match &mut s.kind {
            IrStmtKind::Bind { ty, .. } => *ty = rename_ty(ty, r.types),
            IrStmtKind::BindDestructure { pattern, .. } => rename_pattern(pattern, r),
            _ => {}
        }
    }
}

fn rename_lambda_param_tys(params: &mut [(VarId, Ty)], map: &HashMap<String, Sym>) {
    for (_, ty) in params.iter_mut() {
        *ty = rename_ty(ty, map);
    }
}

fn rename_closure_capture_tys(captures: &mut [(VarId, Ty)], map: &HashMap<String, Sym>) {
    for (_, ty) in captures.iter_mut() {
        *ty = rename_ty(ty, map);
    }
}

fn rename_call_type_args(type_args: &mut [Ty], map: &HashMap<String, Sym>) {
    for ty in type_args.iter_mut() {
        *ty = rename_ty(ty, map);
    }
}

fn rename_inline_rust_template(template: &mut String, map: &HashMap<String, Sym>) {
    if template.contains('.') {
        let mut keys: Vec<&String> = map.keys()
            .filter(|k| k.contains('.') && template.contains(k.as_str()))
            .collect();
        keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
        for k in keys {
            *template = template.replace(k.as_str(), map[k].as_str());
        }
    }
}

fn rename_expr(e: IrExpr, r: &TypeRename) -> IrExpr {
    let map = r.types;
    let mut e = e.map_children(&mut |c| rename_expr(c, r));
    e.ty = rename_ty(&e.ty, map);
    match &mut e.kind {
        IrExprKind::Block { stmts, .. } => rename_bind_tys_in_stmts(stmts, r),
        IrExprKind::While { body, .. } => rename_bind_tys_in_stmts(body, r),
        IrExprKind::ForIn { body, .. } => rename_bind_tys_in_stmts(body, r),
        IrExprKind::Record { name: Some(n), .. } => {
            if let Some(nn) = r.ctors.get(n.as_str()) {
                *n = *nn;
            }
        }
        IrExprKind::Lambda { params, .. } => rename_lambda_param_tys(params, map),
        IrExprKind::ClosureCreate { captures, .. } => rename_closure_capture_tys(captures, map),
        IrExprKind::Call { target: CallTarget::Named { name }, type_args, .. } => {
            if let Some(nn) = r.ctors.get(name.as_str()) {
                *name = *nn;
            }
            rename_call_type_args(type_args, map)
        }
        IrExprKind::TailCall { target: CallTarget::Named { name }, .. } => {
            if let Some(nn) = r.ctors.get(name.as_str()) {
                *name = *nn;
            }
        }
        IrExprKind::Call { type_args, .. } => rename_call_type_args(type_args, map),
        IrExprKind::RcWrap { cast_ty: Some(ty), .. } => {
            **ty = rename_ty(ty, map);
        }
        IrExprKind::InlineRust { template, .. } => rename_inline_rust_template(template, map),
        IrExprKind::Match { arms, .. } => {
            for arm in arms.iter_mut() {
                rename_pattern(&mut arm.pattern, r);
            }
        }
        _ => {}
    }
    e
}

fn rename_pattern(p: &mut IrPattern, r: &TypeRename) {
    match p {
        IrPattern::RecordPattern { name, fields, .. } => {
            if let Some(nn) = r.ctors.get(name.as_str()) {
                *name = nn.as_str().to_string();
            }
            for f in fields.iter_mut() {
                if let Some(inner) = &mut f.pattern {
                    rename_pattern(inner, r);
                }
            }
        }
        IrPattern::Constructor { name, args } => {
            if let Some(nn) = r.ctors.get(name.as_str()) {
                *name = nn.as_str().to_string();
            }
            for e in args.iter_mut() {
                rename_pattern(e, r);
            }
        }
        IrPattern::Tuple { elements } => {
            for e in elements.iter_mut() {
                rename_pattern(e, r);
            }
        }
        IrPattern::List { elements, rest } => {
            for e in elements.iter_mut() {
                rename_pattern(e, r);
            }
            if let Some(rest) = rest {
                rename_pattern(rest, r);
            }
        }
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => rename_pattern(inner, r),
        IrPattern::As { ty, inner, .. } => {
            *ty = rename_ty(ty, r.types);
            rename_pattern(inner, r);
        }
        IrPattern::Bind { ty, .. } => *ty = rename_ty(ty, r.types),
        IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => {}
    }
}
