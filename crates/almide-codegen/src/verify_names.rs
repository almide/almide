use std::collections::HashSet;
use almide_ir::*;
use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
use almide_lang::types::Ty;
use almide_base::intern::Sym;

/// A bare type reference that no bare declaration satisfies while a
/// module-qualified declaration of the same base name exists.
#[derive(Debug)]
pub struct UnresolvableName {
    pub bare: String,
    pub qualified_candidates: Vec<String>,
    pub where_: String,
}

struct DeclIndex {
    bare: HashSet<Sym>,
    qualified: std::collections::HashMap<String, Vec<String>>,
    fingerprints: std::collections::HashMap<String, String>,
}

fn index_decls(program: &IrProgram) -> DeclIndex {
    let mut bare = HashSet::new();
    let mut qualified: std::collections::HashMap<String, Vec<String>> = Default::default();
    let mut fingerprints: std::collections::HashMap<String, String> = Default::default();
    let mut add = |td: &almide_ir::IrTypeDecl| {
        let s = td.name.as_str();
        match s.rsplit_once('.') {
            Some((_, base)) => {
                qualified.entry(base.to_string()).or_default().push(s.to_string());
                fingerprints.insert(s.to_string(), td.structural_fingerprint());
            }
            None => { bare.insert(td.name); }
        }
    };
    for td in &program.type_decls { add(td); }
    for m in &program.modules {
        for td in &m.type_decls { add(td); }
    }
    DeclIndex { bare, qualified, fingerprints }
}

struct TyChecker<'a> {
    decls: &'a DeclIndex,
    offenders: Vec<UnresolvableName>,
    where_: String,
}

impl TyChecker<'_> {
    fn check_ty_named(&mut self, n: &Sym, args: &[Ty]) {
        let s = n.as_str();
        if !s.contains('.')
            && !self.decls.bare.contains(n)
            && almide_lang::stdlib_info::stdlib_owned_type_owner(s).is_none()
        {
            if let Some(cands) = self.decls.qualified.get(s) {
                if !self.offenders.iter().any(|o| o.bare == s && o.where_ == self.where_) {
                    self.offenders.push(UnresolvableName {
                        bare: s.to_string(),
                        qualified_candidates: cands.clone(),
                        where_: self.where_.clone(),
                    });
                }
            }
        }
        for a in args { self.check_ty(a); }
    }

    fn check_ty_variant(&mut self, cases: &[almide_lang::types::VariantCase]) {
        for c in cases {
            match &c.payload {
                almide_lang::types::VariantPayload::Tuple(ts) => {
                    for t in ts { self.check_ty(t); }
                }
                almide_lang::types::VariantPayload::Record(fs) => {
                    for (_, t) in fs { self.check_ty(t); }
                }
                _ => {}
            }
        }
    }

    fn check_ty(&mut self, ty: &Ty) {
        match ty {
            Ty::Named(n, args) => self.check_ty_named(n, args),
            Ty::Applied(_, args) | Ty::Tuple(args) => {
                for a in args { self.check_ty(a); }
            }
            Ty::Fn { is_effect: _, params, ret } => {
                for p in params { self.check_ty(p); }
                self.check_ty(ret);
            }
            Ty::Record { fields } | Ty::OpenRecord { fields } => {
                for (_, t) in fields { self.check_ty(t); }
            }
            Ty::Variant { cases, .. } => self.check_ty_variant(cases),
            _ => {}
        }
    }
}

impl IrVisitor for TyChecker<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        let saved = self.where_.clone();
        self.where_ = format!("{} / expr `{}` ty", saved, expr_kind_tag(&expr.kind));
        self.check_ty(&expr.ty);
        self.where_ = saved.clone();
        match &expr.kind {
            IrExprKind::Lambda { params, .. } => {
                for (_, ty) in params {
                    self.check_ty(ty);
                }
            }
            IrExprKind::ClosureCreate { captures, .. } => {
                for (_, ty) in captures {
                    self.check_ty(ty);
                }
            }
            IrExprKind::Call { type_args, .. } => {
                for ty in type_args {
                    self.check_ty(ty);
                }
            }
            IrExprKind::RcWrap { cast_ty: Some(ty), .. } => self.check_ty(ty),
            _ => {}
        }
        walk_expr(self, expr);
        self.where_ = saved;
    }
    fn visit_stmt(&mut self, stmt: &IrStmt) {
        if let IrStmtKind::Bind { ty, .. } = &stmt.kind {
            let saved = self.where_.clone();
            self.where_ = format!("{} / bind-stmt ty", saved);
            self.check_ty(ty);
            self.where_ = saved;
        }
        walk_stmt(self, stmt);
    }
}

fn expr_kind_tag(k: &IrExprKind) -> &'static str {
    expr_kind_tag_group_a(k).unwrap_or_else(|| expr_kind_tag_group_b(k))
}

fn expr_kind_tag_group_a(k: &IrExprKind) -> Option<&'static str> {
    Some(match k {
        IrExprKind::Var { .. } => "Var",
        IrExprKind::Call { .. } => "Call",
        IrExprKind::RuntimeCall { .. } => "RuntimeCall",
        IrExprKind::TailCall { .. } => "TailCall",
        IrExprKind::Match { .. } => "Match",
        IrExprKind::If { .. } => "If",
        IrExprKind::Block { .. } => "Block",
        IrExprKind::Member { .. } => "Member",
        IrExprKind::IndexAccess { .. } => "IndexAccess",
        _ => return None,
    })
}

fn expr_kind_tag_group_b(k: &IrExprKind) -> &'static str {
    match k {
        IrExprKind::List { .. } => "List",
        IrExprKind::Record { .. } => "Record",
        IrExprKind::Lambda { .. } => "Lambda",
        IrExprKind::ForIn { .. } => "ForIn",
        IrExprKind::While { .. } => "While",
        IrExprKind::BinOp { .. } => "BinOp",
        IrExprKind::Clone { .. } => "Clone",
        IrExprKind::Borrow { .. } => "Borrow",
        IrExprKind::FnRef { .. } => "FnRef",
        IrExprKind::TupleIndex { .. } => "TupleIndex",
        _ => "other",
    }
}

fn check_variant_case_tys(chk: &mut TyChecker, kind: &IrVariantKind) {
    match kind {
        IrVariantKind::Tuple { fields } => for t in fields { chk.check_ty(t); },
        IrVariantKind::Record { fields } => for f in fields { chk.check_ty(&f.ty); },
        IrVariantKind::Unit => {}
    }
}

fn check_decl_tys(chk: &mut TyChecker, td: &IrTypeDecl) {
    chk.where_ = format!("type decl `{}`", td.name);
    match &td.kind {
        IrTypeDeclKind::Record { fields } => {
            for f in fields { chk.check_ty(&f.ty); }
        }
        IrTypeDeclKind::Variant { cases, .. } => {
            for c in cases { check_variant_case_tys(chk, &c.kind); }
        }
        IrTypeDeclKind::Alias { target } => chk.check_ty(target),
    }
}

fn check_fn_tys(chk: &mut TyChecker, func: &IrFunction) {
    for p in &func.params {
        chk.where_ = format!("fn `{}` / param `{}`", func.name, p.name);
        chk.check_ty(&p.ty);
    }
    chk.where_ = format!("fn `{}` / return ty", func.name);
    chk.check_ty(&func.ret_ty);
    chk.where_ = format!("fn `{}`", func.name);
    chk.visit_expr(&func.body);
}

fn collect_unresolvable_in_scope(
    chk: &mut TyChecker,
    type_decls: &[IrTypeDecl],
    functions: &[IrFunction],
    top_lets: &[IrTopLet],
    var_table: &VarTable,
    scope_prefix: &str,
) {
    for td in type_decls { check_decl_tys(chk, td); }
    for f in functions { check_fn_tys(chk, f); }
    for tl in top_lets {
        chk.where_ = format!("{}top-level let", scope_prefix);
        chk.check_ty(&tl.ty);
        chk.visit_expr(&tl.value);
    }
    for (i, vi) in var_table.entries.iter().enumerate() {
        chk.where_ = format!("{}var #{} `{}`", scope_prefix, i, vi.name);
        chk.check_ty(&vi.ty);
    }
}

/// Pure detector: every Ty position in the program (type decls, signatures,
/// var tables, top-lets, expression types) is scanned for bare names whose
/// only declaration is qualified.
pub fn collect_unresolvable_names(program: &IrProgram) -> Vec<UnresolvableName> {
    let decls = index_decls(program);
    let mut chk = TyChecker { decls: &decls, offenders: Vec::new(), where_: String::new() };

    collect_unresolvable_in_scope(&mut chk, &program.type_decls, &program.functions, &program.top_lets, &program.var_table, "");
    for m in &program.modules {
        collect_unresolvable_in_scope(&mut chk, &m.type_decls, &m.functions, &m.top_lets, &m.var_table, &format!("module `{}` ", m.name));
    }
    chk.offenders
}

fn build_repair_map(decls: &DeclIndex) -> std::collections::HashMap<Sym, Sym> {
    let mut map = std::collections::HashMap::new();
    for (base, owners) in &decls.qualified {
        if decls.bare.contains(&almide_base::intern::sym(base))
            || almide_lang::stdlib_info::stdlib_owned_type_owner(base).is_some()
        {
            continue;
        }
        if owners.len() == 1 {
            map.insert(
                almide_base::intern::sym(base),
                almide_base::intern::sym(&owners[0]),
            );
            continue;
        }
        let mut sorted: Vec<&String> = owners.iter().collect();
        sorted.sort();
        let first_fp = decls.fingerprints.get(sorted[0]);
        if first_fp.is_some()
            && sorted.iter().all(|o| decls.fingerprints.get(*o) == first_fp)
        {
            map.insert(
                almide_base::intern::sym(base),
                almide_base::intern::sym(sorted[0]),
            );
        }
    }
    map
}

fn repair_ty(ty: &Ty, map: &std::collections::HashMap<Sym, Sym>) -> Ty {
    let t = ty.map_children(&|c| repair_ty(c, map));
    match t {
        Ty::Named(n, args) => match map.get(&n) {
            Some(q) => Ty::Named(*q, args),
            None => Ty::Named(n, args),
        },
        Ty::Variant { name, cases } => match map.get(&name) {
            Some(q) => Ty::Variant { name: *q, cases },
            None => Ty::Variant { name, cases },
        },
        other => other,
    }
}

struct RepairVisitor<'a> {
    map: &'a std::collections::HashMap<Sym, Sym>,
    variants: &'a HashSet<Sym>,
}

impl almide_ir::visit_mut::IrMutVisitor for RepairVisitor<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        e.ty = repair_ty(&e.ty, self.map);
        match &mut e.kind {
            IrExprKind::Record { name: Some(n), .. }
                if !matches!(&e.ty, Ty::Named(t, _) if self.variants.contains(t)) =>
            {
                if let Some(q) = self.map.get(n) {
                    *n = *q;
                }
            }
            IrExprKind::Lambda { params, .. } => {
                for (_, ty) in params.iter_mut() {
                    *ty = repair_ty(ty, self.map);
                }
            }
            IrExprKind::ClosureCreate { captures, .. } => {
                for (_, ty) in captures.iter_mut() {
                    *ty = repair_ty(ty, self.map);
                }
            }
            IrExprKind::Call { type_args, .. } => {
                for ty in type_args.iter_mut() {
                    *ty = repair_ty(ty, self.map);
                }
            }
            IrExprKind::RcWrap { cast_ty: Some(ty), .. } => {
                **ty = repair_ty(ty, self.map);
            }
            _ => {}
        }
        almide_ir::visit_mut::walk_expr_mut(self, e);
    }
    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        if let IrStmtKind::Bind { ty, .. } = &mut s.kind {
            *ty = repair_ty(ty, self.map);
        }
        almide_ir::visit_mut::walk_stmt_mut(self, s);
    }
    fn visit_pattern_mut(&mut self, p: &mut IrPattern) {
        if let IrPattern::Bind { ty, .. } = p {
            *ty = repair_ty(ty, self.map);
        }
        almide_ir::visit_mut::walk_pattern_mut(self, p);
    }
}

fn repair_expr_in_place(e: &mut IrExpr, map: &std::collections::HashMap<Sym, Sym>, variants: &HashSet<Sym>) {
    use almide_ir::visit_mut::IrMutVisitor;
    RepairVisitor { map, variants }.visit_expr_mut(e);
}

fn repair_fn(f: &mut IrFunction, map: &std::collections::HashMap<Sym, Sym>, variants: &HashSet<Sym>) {
    for p in &mut f.params {
        p.ty = repair_ty(&p.ty, map);
    }
    f.ret_ty = repair_ty(&f.ret_ty, map);
    repair_expr_in_place(&mut f.body, map, variants);
}

fn repair_decl_kind(kind: &mut IrTypeDeclKind, map: &std::collections::HashMap<Sym, Sym>) {
    match kind {
        IrTypeDeclKind::Record { fields } => {
            for f in fields {
                f.ty = repair_ty(&f.ty, map);
            }
        }
        IrTypeDeclKind::Alias { target } => *target = repair_ty(target, map),
        IrTypeDeclKind::Variant { cases, .. } => {
            for c in cases {
                repair_variant_case_kind(&mut c.kind, map);
            }
        }
    }
}

fn repair_variant_case_kind(kind: &mut IrVariantKind, map: &std::collections::HashMap<Sym, Sym>) {
    match kind {
        IrVariantKind::Unit => {}
        IrVariantKind::Tuple { fields } => {
            for t in fields {
                *t = repair_ty(t, map);
            }
        }
        IrVariantKind::Record { fields } => {
            for f in fields {
                f.ty = repair_ty(&f.ty, map);
            }
        }
    }
}

fn repair_scope(
    type_decls: &mut [IrTypeDecl],
    functions: &mut [IrFunction],
    top_lets: &mut [IrTopLet],
    var_table: &mut VarTable,
    map: &std::collections::HashMap<Sym, Sym>,
    variants: &HashSet<Sym>,
) {
    for td in type_decls {
        repair_decl_kind(&mut td.kind, map);
    }
    for f in functions {
        repair_fn(f, map, variants);
    }
    for tl in top_lets {
        tl.ty = repair_ty(&tl.ty, map);
        repair_expr_in_place(&mut tl.value, map, variants);
    }
    for v in &mut var_table.entries {
        v.ty = repair_ty(&v.ty, map);
    }
}

fn augment_map_for_scope(
    global: &std::collections::HashMap<Sym, Sym>,
    decls: &DeclIndex,
    module_name: &str,
) -> std::collections::HashMap<Sym, Sym> {
    let ns = module_name.split('.').next().unwrap_or(module_name);
    let mut map = global.clone();
    for (base, owners) in &decls.qualified {
        let key = almide_base::intern::sym(base);
        if map.contains_key(&key) || decls.bare.contains(&key) {
            continue;
        }
        let in_pkg: Vec<&String> = owners
            .iter()
            .filter(|o| {
                let modpart = o.rsplit_once('.').map(|(m, _)| m).unwrap_or("");
                modpart == ns || modpart.starts_with(&format!("{ns}."))
            })
            .collect();
        if in_pkg.len() == 1 {
            map.insert(key, almide_base::intern::sym(in_pkg[0]));
        }
    }
    map
}

/// Rewrite every unambiguous bare type reference to its canonical qualified
/// name, in place. Runs at codegen entry, before `assert_names_resolvable`.
pub fn repair_bare_type_names(program: &mut IrProgram) {
    let decls = index_decls(program);
    let map = build_repair_map(&decls);
    let variants: HashSet<Sym> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .filter(|td| matches!(td.kind, IrTypeDeclKind::Variant { .. }))
        .map(|td| td.name)
        .collect();
    if almide_base::env::flag("ALMIDE_NAMES_DEBUG") {
        eprintln!("[names-debug] repair: bare decls = {:?}", decls.bare.iter().map(|s| s.as_str()).collect::<Vec<_>>());
        eprintln!("[names-debug] repair: qualified = {:?}", decls.qualified);
        eprintln!("[names-debug] repair: map = {:?}", map.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>());
    }
    repair_scope(&mut program.type_decls, &mut program.functions, &mut program.top_lets, &mut program.var_table, &map, &variants);
    for d in &mut program.def_table.entries {
        d.ty = repair_ty(&d.ty, &map);
    }
    for m in &mut program.modules {
        let scoped = augment_map_for_scope(&map, &decls, m.name.as_str());
        if almide_base::env::flag("ALMIDE_NAMES_DEBUG") && scoped.len() > map.len() {
            eprintln!(
                "[names-debug] repair: module `{}` scoped additions = {:?}",
                m.name,
                scoped.iter().filter(|(k, _)| !map.contains_key(*k)).map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()
            );
        }
        repair_scope(&mut m.type_decls, &mut m.functions, &mut m.top_lets, &mut m.var_table, &scoped, &variants);
    }
}

/// HARD codegen-entry gate (both targets, debug AND release). A bare type
/// name whose only declaration is module-qualified can never resolve after
/// link — refusing the build here turns the silent E0425 / wasm-trap class
/// into a structured compiler-bug report. Controlled error, not an ICE.
pub fn assert_names_resolvable(program: &IrProgram) {
    let offenders = collect_unresolvable_names(program);
    if almide_base::env::flag("ALMIDE_NAMES_DEBUG") {
        let decls = index_decls(program);
        eprintln!("[names-debug] gate: bare decls = {:?}", decls.bare.iter().map(|s| s.as_str()).collect::<Vec<_>>());
        eprintln!("[names-debug] gate: qualified = {:?}", decls.qualified);
    }
    if offenders.is_empty() { return; }

    let mut msg = String::new();
    msg.push_str("error: [COMPILER BUG] unresolvable bare type name(s) reached codegen\n");
    msg.push_str(&format!(
        "  {} reference(s) use a BARE type name whose only declaration is module-qualified.\n",
        offenders.len()
    ));
    msg.push_str("  After link the declaration is mangled while the reference stays bare, so the\n");
    msg.push_str("  build would fail as generated-Rust E0425 or trap at runtime on wasm. A name\n");
    msg.push_str("  producer (checker/lowering) failed to pin the canonical qualified name (#433).\n");
    msg.push_str("  This is a compiler bug, not an error in your program.\n");
    const MAX_LISTED: usize = 10;
    for o in offenders.iter().take(MAX_LISTED) {
        msg.push_str(&format!(
            "    - `{}` in {} (qualified candidate(s): {})\n",
            o.bare, o.where_, o.qualified_candidates.join(", ")
        ));
    }
    if offenders.len() > MAX_LISTED {
        msg.push_str(&format!("    … and {} more\n", offenders.len() - MAX_LISTED));
    }
    msg.push_str("  Please report this at https://github.com/almide/almide/issues\n");
    eprint!("{}", msg);
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use almide_base::intern::sym;

    fn named(n: &str) -> Ty { Ty::Named(sym(n), Default::default()) }

    fn module_with_decl(decl: &str) -> IrModule {
        IrModule {
            name: sym("m"),
            versioned_name: None,
            package: None,
            type_decls: vec![IrTypeDecl {
                name: sym(decl),
                kind: IrTypeDeclKind::Record { fields: vec![] },
                deriving: None, generics: None,
                visibility: IrVisibility::Public,
                doc: None, blank_lines_before: 0,
            }],
            functions: vec![], top_lets: vec![], var_table: VarTable::new(),
            exports: vec![], imports: vec![],
        }
    }

    #[test]
    fn bare_ref_with_only_qualified_decl_is_flagged() {
        let mut program = IrProgram::default();
        program.modules.push(module_with_decl("m.Cfg"));
        program.var_table.alloc(sym("v"), named("Cfg"), Mutability::Let, None);
        let offenders = collect_unresolvable_names(&program);
        assert_eq!(offenders.len(), 1, "bare `Cfg` with only `m.Cfg` declared must be flagged");
        assert_eq!(offenders[0].bare, "Cfg");
        assert_eq!(offenders[0].qualified_candidates, vec!["m.Cfg".to_string()]);
    }

    #[test]
    fn bare_ref_with_bare_decl_is_fine() {
        let mut program = IrProgram::default();
        program.type_decls.push(IrTypeDecl {
            name: sym("Cfg"),
            kind: IrTypeDeclKind::Record { fields: vec![] },
            deriving: None, generics: None,
            visibility: IrVisibility::Public,
            doc: None, blank_lines_before: 0,
        });
        program.modules.push(module_with_decl("m.Cfg"));
        program.var_table.alloc(sym("v"), named("Cfg"), Mutability::Let, None);
        assert!(collect_unresolvable_names(&program).is_empty(),
            "a bare decl satisfies the bare reference even when a qualified twin exists");
    }

    #[test]
    fn repair_reaches_binds_in_loop_bodies() {
        let mut program = IrProgram::default();
        program.modules.push(module_with_decl("m.Cfg"));
        let unit = || IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None };
        let bind = IrStmt {
            kind: IrStmtKind::Bind {
                var: VarId(0),
                mutability: Mutability::Let,
                ty: named("Cfg"),
                value: unit(),
            },
            span: None,
        };
        let body = IrExpr {
            kind: IrExprKind::While {
                cond: Box::new(IrExpr { kind: IrExprKind::LitBool { value: false }, ty: Ty::Bool, span: None, def_id: None }),
                body: vec![bind],
            },
            ty: Ty::Unit, span: None, def_id: None,
        };
        program.modules[0].functions.push(IrFunction {
            name: sym("m.f"),
            params: vec![],
            ret_ty: Ty::Unit,
            body,
            is_effect: false,
                is_test: false,
            generics: None,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Public,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: vec![], // fresh-fn: test fixture, zero params
            module_origin: Some("m".to_string()),
        });
        assert_eq!(collect_unresolvable_names(&program).len(), 1,
            "the loop-body Bind ty must be scanned");
        repair_bare_type_names(&mut program);
        assert!(collect_unresolvable_names(&program).is_empty(),
            "repair must rewrite the loop-body Bind ty to the qualified name");
    }

    #[test]
    fn nested_named_inside_containers_is_scanned() {
        let mut program = IrProgram::default();
        program.modules.push(module_with_decl("m.Cfg"));
        program.var_table.alloc(
            sym("v"),
            Ty::Applied(almide_lang::types::TypeConstructorId::List, vec![named("Cfg")].into()),
            Mutability::Let, None,
        );
        assert_eq!(collect_unresolvable_names(&program).len(), 1,
            "List[Cfg] must be scanned through the container");
    }

    #[test]
    fn repair_completes_unambiguous_bare_ref() {
        let mut program = IrProgram::default();
        program.modules.push(module_with_decl("m.Cfg"));
        program.var_table.alloc(sym("v"), named("Cfg"), Mutability::Let, None);
        repair_bare_type_names(&mut program);
        assert_eq!(program.var_table.entries[0].ty, named("m.Cfg"),
            "bare `Cfg` with a unique qualified owner is completed to `m.Cfg`");
        assert!(collect_unresolvable_names(&program).is_empty(),
            "the gate passes after repair");
    }

    #[test]
    fn repair_leaves_ambiguous_bare_ref_for_the_gate() {
        let mut program = IrProgram::default();
        program.modules.push(module_with_decl("m.Cfg"));
        let mut n = module_with_decl("n.Cfg");
        if let IrTypeDeclKind::Record { fields } = &mut n.type_decls[0].kind {
            fields.push(almide_ir::IrFieldDecl {
                name: sym("extra"),
                ty: Ty::Int,
                default: None,
                alias: None,
                attrs: vec![],
            });
        }
        program.modules.push(n);
        program.var_table.alloc(sym("v"), named("Cfg"), Mutability::Let, None);
        repair_bare_type_names(&mut program);
        assert_eq!(program.var_table.entries[0].ty, named("Cfg"),
            "two different-shaped qualified owners — repair must not guess");
        assert_eq!(collect_unresolvable_names(&program).len(), 1,
            "ambiguous bare ref is still rejected by the gate");
    }

    #[test]
    fn repair_respects_bare_decl_shadowing() {
        let mut program = IrProgram::default();
        program.type_decls.push(IrTypeDecl {
            name: sym("Cfg"),
            kind: IrTypeDeclKind::Record { fields: vec![] },
            deriving: None, generics: None,
            visibility: IrVisibility::Public,
            doc: None, blank_lines_before: 0,
        });
        program.modules.push(module_with_decl("m.Cfg"));
        program.var_table.alloc(sym("v"), named("Cfg"), Mutability::Let, None);
        repair_bare_type_names(&mut program);
        assert_eq!(program.var_table.entries[0].ty, named("Cfg"),
            "a root-level bare decl owns the bare reference — no rewrite");
    }

    #[test]
    fn repair_reaches_lambda_params_inside_module_fns() {
        let mut program = IrProgram::default();
        let mut m = module_with_decl("m.Cfg");
        let lambda = IrExpr {
            kind: IrExprKind::Lambda {
                params: vec![(VarId(0), named("Cfg"))],
                body: Box::new(IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None }),
                lambda_id: None,
            },
            ty: Ty::Fn { is_effect: false, params: vec![named("Cfg")], ret: Box::new(Ty::Unit) },
            span: None,
            def_id: None,
        };
        m.functions.push(IrFunction {
            name: sym("m.user"),
            params: vec![],
            ret_ty: Ty::Unit,
            body: lambda,
            is_effect: false,
                is_test: false,
            generics: None,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Public,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: vec![], // fresh-fn: test fixture, zero params
            module_origin: Some("m".to_string()),
        });
        program.modules.push(m);
        repair_bare_type_names(&mut program);
        let f = &program.modules[0].functions[0];
        if let IrExprKind::Lambda { params, .. } = &f.body.kind {
            assert_eq!(params[0].1, named("m.Cfg"), "lambda param ty must be completed");
        } else {
            panic!("expected lambda body");
        }
    }
}
