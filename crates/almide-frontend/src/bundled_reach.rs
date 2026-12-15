use std::collections::HashSet;
use std::sync::OnceLock;

use almide_lang::ast::{
    Decl, Expr, ExprKind, GenericParam, Param, Pattern, Program, ProtocolRef, Stmt,
    TestWhere, TypeExpr, VariantCase,
};
use almide_lang::stdlib_info::{bundled_source, AUTO_IMPORT_BUNDLED};

mod live;
pub use live::{compiler_called_fns, live_bundled, reach_within, LiveBundled, COMPILER_INSERTED, REWRITE_INSERTED, TEST_SYNTHESIZED};

#[derive(Default)]
struct Spelled {
    idents: HashSet<String>,
    members: HashSet<String>,
    qualified: HashSet<(String, String)>,
    binders: HashSet<String>,
    module_calls: HashSet<(String, String)>,
    protocol_params: std::collections::HashMap<String, Vec<String>>,
    protocol_members: HashSet<(String, String)>,
    qualifier_nodes: HashSet<*const Expr>,
}

impl Spelled {
    fn absorb(&mut self, local: Spelled) {
        for (a, m) in &local.qualified {
            if let Some(protocols) = local.protocol_params.get(a) {
                for p in protocols {
                    self.protocol_members.insert((p.clone(), m.clone()));
                }
            } else if local.is_module_qualifier(a) {
                self.module_calls.insert((a.clone(), m.clone()));
            } else {
                self.members.insert(m.clone());
            }
        }
        let binders = local.binders;
        self.idents.extend(local.idents.into_iter().filter(|i| !binders.contains(i)));
        self.members.extend(local.members);
        self.protocol_members.extend(local.protocol_members);
    }

    fn is_module_qualifier(&self, a: &str) -> bool {
        !self.binders.contains(a) && is_module_name(a)
    }
}

struct Surface {
    fns: HashSet<String>,
    types: HashSet<String>,
}

fn auto_modules() -> &'static [(&'static str, Surface)] {
    static CELL: OnceLock<Vec<(&'static str, Surface)>> = OnceLock::new();
    CELL.get_or_init(|| {
        AUTO_IMPORT_BUNDLED
            .iter()
            .filter_map(|name| {
                bundled_source(name)?;
                let fns = almide_lang::decl_index::fn_names(name)?.iter().map(|f| f.to_string()).collect();
                let mut types = HashSet::new();
                if let Some(prog) = almide_lang::decl_index::types_source(name).and_then(almide_lang::parse_cached) {
                    for d in &prog.decls {
                        if let Decl::Type { name, ty, .. } = d {
                            types.insert(name.to_string());
                            if let TypeExpr::Variant { cases, .. } = ty {
                                types.extend(cases.iter().map(|c| variant_case_name(c).to_string()));
                            }
                        }
                    }
                }
                Some((*name, Surface { fns, types }))
            })
            .collect()
    })
}

fn auto_program(name: &str) -> &'static Program {
    bundled_source(name)
        .and_then(almide_lang::parse_cached)
        .expect("an auto-imported bundled module parses (its surface was read from it)")
}

/// The auto-imported bundled modules (in `AUTO_IMPORT_BUNDLED` order) that
/// `roots` reach, transitively through the reached modules' own bodies.
/// `roots` is every source already loaded: the entry program, its project
/// and package modules, and explicitly imported bundled modules.
pub fn reached_auto_bundled<'a>(roots: impl IntoIterator<Item = &'a Program>) -> Vec<&'static str> {
    let mut spelled = Spelled::default();
    for p in roots {
        spell_unit(p, p.decls.iter().chain(p.imports.iter()), &mut spelled);
    }
    let modules = auto_modules();
    let mut reached: HashSet<&'static str> = HashSet::new();
    let mut deferred: Vec<(&'static str, &'static Program, &'static Decl)> = Vec::new();
    loop {
        let mut grew = false;
        for (name, surface) in modules {
            if reached.contains(name) || !reaches(&spelled, name, surface) {
                continue;
            }
            reached.insert(name);
            let prog = auto_program(name);
            let (later, now): (Vec<&'static Decl>, Vec<&'static Decl>) = prog
                .decls
                .iter()
                .chain(prog.imports.iter())
                .partition(|d| is_protocol_generic_fn(d) || requirement_of(name, d).is_some());
            spell_unit(prog, now.into_iter(), &mut spelled);
            deferred.extend(later.into_iter().map(|d| (*name, prog, d)));
            grew = true;
        }
        let (named, rest): (Vec<_>, Vec<_>) =
            deferred.into_iter().partition(|(m, _, d)| fn_is_named(&spelled, m, d) || requirement_called(&spelled, m, d));
        deferred = rest;
        for (_, prog, d) in named {
            spell_unit(prog, std::iter::once(d), &mut spelled);
            grew = true;
        }
        if !grew {
            break;
        }
    }
    modules.iter().map(|(n, ..)| *n).filter(|n| reached.contains(n)).collect()
}

fn requirement_of(module: &str, d: &Decl) -> Option<&'static (&'static str, String)> {
    static TABLE: OnceLock<std::collections::HashMap<(String, String), (&'static str, String)>> = OnceLock::new();
    let Decl::Fn { name, .. } = d else { return None };
    TABLE
        .get_or_init(|| {
            crate::canonicalize::protocols::builtin_conformance_requirements()
                .into_iter()
                .map(|r| ((r.module.to_string(), r.function), (r.protocol, r.requirement)))
                .collect()
        })
        .get(&(module.to_string(), name.as_str().to_string()))
}

fn requirement_called(spelled: &Spelled, module: &str, d: &Decl) -> bool {
    requirement_of(module, d).is_some_and(|(protocol, requirement)| {
        spelled.protocol_members.contains(&(protocol.to_string(), requirement.clone())) || spelled.members.contains(requirement)
    })
}

fn is_protocol_generic_fn(d: &Decl) -> bool {
    let Decl::Fn { generics: Some(gs), .. } = d else { return false };
    gs.iter().flat_map(|g| g.bounds.iter().flatten())
        .any(|b| crate::canonicalize::protocols::builtin_protocol(b.as_str()).is_some())
}

fn fn_is_named(spelled: &Spelled, module: &str, d: &Decl) -> bool {
    let Decl::Fn { name, .. } = d else { return false };
    let f = name.as_str();
    spelled.module_calls.contains(&(module.to_string(), f.to_string()))
        || spelled.members.contains(f)
        || spelled.idents.contains(f)
}

fn reaches(spelled: &Spelled, name: &str, surface: &Surface) -> bool {
    let qualified_here = spelled.module_calls.iter().any(|(a, _)| a == name);
    let ufcs = |f: &String| spelled.members.contains(f);
    qualified_here
        || spelled.idents.contains(name)
        || surface.fns.iter().any(ufcs)
        || surface.types.iter().any(|t| spelled.idents.contains(t))
        || spelled.protocol_members.iter().any(|(p, f)| surface.fns.contains(f) && conformer_live(spelled, p, name))
}

fn conformer_live(spelled: &Spelled, protocol: &str, module: &str) -> bool {
    use crate::types::Ty;
    let Some(p) = crate::canonicalize::protocols::builtin_protocol(protocol) else { return true };
    let spelled_only = |ty: &Ty| value_needs_spelling(ty);
    p.conformers.iter().filter(|ty| ty.stdlib_module() == Some(module))
        .any(|ty| !spelled_only(ty) || spelled.idents.contains(&ty.display()))
        || p.named_conformers.iter()
            .filter(|n| almide_lang::stdlib_info::stdlib_owned_type_owner(n) == Some(module))
            .any(|n| spelled.idents.contains(*n))
}

/// A built-in type no literal produces (`Bytes`, the sized numbers): a value
/// of it exists only where a source spells its name or its module.
pub fn value_needs_spelling(ty: &crate::types::Ty) -> bool {
    use crate::types::Ty;
    matches!(
        ty,
        Ty::Bytes | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 | Ty::Float32 | Ty::Float64
    )
}

fn variant_case_name(c: &VariantCase) -> &str {
    match c {
        VariantCase::Unit { name } | VariantCase::Tuple { name, .. } | VariantCase::Record { name, .. } => {
            name.as_str()
        }
    }
}

fn spell_unit<'d>(p: &Program, decls: impl Iterator<Item = &'d Decl>, out: &mut Spelled) {
    let top: HashSet<String> = p.decls.iter().filter_map(|d| match d {
        Decl::TopLet { name, .. } => Some(name.to_string()),
        _ => None,
    }).collect();
    for d in decls {
        let mut local = Spelled { binders: top.clone(), ..Spelled::default() };
        spell_decl(d, &mut local);
        out.absorb(local);
    }
}

fn spell_decl(d: &Decl, out: &mut Spelled) {
    match d {
        Decl::Fn { generics, params, return_type, body, .. } => {
            for g in generics.iter().flatten() {
                let protocols: Vec<String> = g.bounds.iter().flatten()
                    .filter(|b| crate::canonicalize::protocols::builtin_protocol(b.as_str()).is_some())
                    .map(|b| b.to_string())
                    .collect();
                if !protocols.is_empty() {
                    out.protocol_params.insert(g.name.to_string(), protocols);
                }
            }
            spell_generics(generics, out);
            spell_params(params, out);
            spell_type(return_type, out);
            if let Some(b) = body {
                spell_expr(b, out);
            }
        }
        Decl::Test { body, where_clauses, .. } => {
            spell_test_wheres(where_clauses, out);
            spell_expr(body, out);
        }
        Decl::TestWhereDef { clauses, .. } => spell_test_wheres(clauses, out),
        Decl::TopLet { name, ty, value, .. } => {
            out.binders.insert(name.to_string());
            if let Some(t) = ty {
                spell_type(t, out);
            }
            spell_expr(value, out);
        }
        Decl::Type { ty, deriving_refs, generics, .. } => {
            spell_type(ty, out);
            spell_protocol_refs(deriving_refs.as_deref(), out);
            spell_generics(generics, out);
        }
        Decl::Protocol { generics, methods, .. } => {
            spell_generics(generics, out);
            for m in methods {
                spell_params(&m.params, out);
                spell_type(&m.return_type, out);
            }
        }
        Decl::Module { .. } | Decl::Import { .. } => {}
    }
}

fn spell_params(params: &[Param], out: &mut Spelled) {
    for p in params {
        out.binders.insert(p.name.to_string());
        spell_type(&p.ty, out);
        if let Some(d) = &p.default {
            spell_expr(d, out);
        }
    }
}

fn spell_generics(generics: &Option<Vec<GenericParam>>, out: &mut Spelled) {
    for g in generics.iter().flatten() {
        spell_protocol_refs(g.bound_refs.as_deref(), out);
        if let Some(sb) = &g.structural_bound {
            spell_type(sb, out);
        }
    }
}

fn spell_protocol_refs(refs: Option<&[ProtocolRef]>, out: &mut Spelled) {
    for r in refs.into_iter().flatten() {
        if let Some(m) = &r.module {
            out.idents.insert(m.to_string());
        }
        for a in &r.args {
            spell_type(a, out);
        }
    }
}

fn spell_test_wheres(wheres: &[TestWhere], out: &mut Spelled) {
    for w in wheres {
        match w {
            TestWhere::Bind { name, value } => {
                out.binders.insert(name.to_string());
                spell_expr(value, out)
            }
            TestWhere::Override { path, value } => {
                for s in path {
                    out.idents.insert(s.to_string());
                }
                spell_expr(value, out);
            }
            TestWhere::CallResponse { target, params, response } => {
                for s in target {
                    out.idents.insert(s.to_string());
                }
                for p in params {
                    spell_pattern(p, out);
                }
                spell_expr(response, out);
            }
            TestWhere::Case { bindings, .. } => spell_test_wheres(bindings, out),
        }
    }
}

fn spell_type_name(name: &str, out: &mut Spelled) {
    for seg in name.split('.') {
        out.idents.insert(seg.to_string());
    }
}

fn spell_type(t: &TypeExpr, out: &mut Spelled) {
    match t {
        TypeExpr::Simple { name } => spell_type_name(name.as_str(), out),
        TypeExpr::Generic { name, args } => {
            spell_type_name(name.as_str(), out);
            for a in args {
                spell_type(a, out);
            }
        }
        TypeExpr::Record { fields } | TypeExpr::OpenRecord { fields } => {
            for f in fields {
                spell_type(&f.ty, out);
                if let Some(d) = &f.default {
                    spell_expr(d, out);
                }
            }
        }
        TypeExpr::Fn { params, ret, .. } => {
            for p in params {
                spell_type(p, out);
            }
            spell_type(ret, out);
        }
        TypeExpr::Tuple { elements } | TypeExpr::Union { members: elements } => {
            for e in elements {
                spell_type(e, out);
            }
        }
        TypeExpr::Variant { cases, .. } => {
            for c in cases {
                match c {
                    VariantCase::Unit { .. } => {}
                    VariantCase::Tuple { fields, .. } => {
                        for f in fields {
                            spell_type(f, out);
                        }
                    }
                    VariantCase::Record { fields, .. } => {
                        for f in fields {
                            spell_type(&f.ty, out);
                            if let Some(d) = &f.default {
                                spell_expr(d, out);
                            }
                        }
                    }
                }
            }
        }
        TypeExpr::ConstLit { .. } => {}
    }
}

fn spell_pattern(p: &Pattern, out: &mut Spelled) {
    match p {
        Pattern::Constructor { name, args } => {
            spell_type_name(name.as_str(), out);
            for a in args {
                spell_pattern(a, out);
            }
        }
        Pattern::RecordPattern { name, fields, .. } => {
            spell_type_name(name.as_str(), out);
            for f in fields {
                if let Some(p) = &f.pattern {
                    spell_pattern(p, out);
                }
            }
        }
        Pattern::Literal { value } => spell_expr(value, out),
        Pattern::Tuple { elements } => {
            for e in elements {
                spell_pattern(e, out);
            }
        }
        Pattern::List { elements, rest } => {
            if let Some(Some(r)) = rest {
                out.binders.insert(r.to_string());
            }
            for e in elements {
                spell_pattern(e, out);
            }
        }
        Pattern::As { name, inner } => {
            out.binders.insert(name.to_string());
            spell_pattern(inner, out)
        }
        Pattern::Some { inner } | Pattern::Ok { inner } | Pattern::Err { inner } => spell_pattern(inner, out),
        Pattern::Or { alts } => {
            for a in alts {
                spell_pattern(a, out);
            }
        }
        Pattern::Ident { name } => {
            out.binders.insert(name.to_string());
        }
        Pattern::Wildcard | Pattern::None => {}
    }
}

fn is_module_name(a: &str) -> bool {
    almide_lang::stdlib_info::is_any_stdlib(a) || almide_lang::stdlib_info::is_bundled_module(a)
}

fn spell_expr(e: &Expr, out: &mut Spelled) {
    almide_lang::ast::visit_expr(e, &mut |x: &Expr| spell_node(x, out));
}

fn spell_node(x: &Expr, out: &mut Spelled) {
    match &x.kind {
        ExprKind::Ident { .. } if out.qualifier_nodes.contains(&(x as *const Expr)) => {}
        ExprKind::Ident { name } | ExprKind::TypeName { name } => spell_type_name(name.as_str(), out),
        ExprKind::Member { object, field } => match &object.kind {
            ExprKind::Ident { name } if is_module_name(name.as_str()) => {
                out.qualified.insert((name.to_string(), field.to_string()));
                out.qualifier_nodes.insert(&**object as *const Expr);
            }
            ExprKind::Ident { name } | ExprKind::TypeName { name } => {
                out.qualified.insert((name.to_string(), field.to_string()));
            }
            _ => {
                out.members.insert(field.to_string());
            }
        },
        ExprKind::OptionalChain { field, .. } => {
            out.members.insert(field.to_string());
        }
        ExprKind::Record { name: Some(n), .. } => spell_type_name(n.as_str(), out),
        ExprKind::Lambda { params, .. } => {
            for p in params {
                out.binders.insert(p.name.to_string());
                for n in p.tuple_names.iter().flatten() {
                    out.binders.insert(n.to_string());
                }
                if let Some(t) = &p.ty {
                    spell_type(t, out);
                }
            }
        }
        ExprKind::ForIn { var, var_tuple, body, .. } => {
            out.binders.insert(var.to_string());
            for n in var_tuple.iter().flatten() {
                out.binders.insert(n.to_string());
            }
            spell_stmt_types(body, out);
        }
        ExprKind::IfLet { name, .. } => {
            out.binders.insert(name.to_string());
        }
        ExprKind::TypeAscription { ty, .. } => spell_type(ty, out),
        ExprKind::Call { type_args: Some(ts), .. } => {
            for t in ts {
                spell_type(t, out);
            }
        }
        ExprKind::Match { arms, .. } => {
            for a in arms {
                spell_pattern(&a.pattern, out);
            }
        }
        ExprKind::Block { stmts, .. } => spell_stmt_types(stmts, out),
        ExprKind::While { body, .. } => spell_stmt_types(body, out),
        _ => {}
    }
}

fn spell_stmt_types(stmts: &[Stmt], out: &mut Spelled) {
    for s in stmts {
        match s {
            Stmt::Let { name, ty, .. } | Stmt::Var { name, ty, .. } => {
                out.binders.insert(name.to_string());
                if let Some(t) = ty {
                    spell_type(t, out);
                }
            }
            Stmt::LetDestructure { pattern, .. } => spell_pattern(pattern, out),
            Stmt::GuardLet { name, fail, .. } => {
                out.binders.insert(name.to_string());
                if let Some(p) = fail {
                    spell_pattern(p, out);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::reached_auto_bundled;

    fn reached(src: &str) -> Vec<&'static str> {
        let tokens = almide_lang::lexer::Lexer::tokenize(src);
        let prog = almide_lang::parser::Parser::new(tokens).parse().expect("parse");
        reached_auto_bundled(std::iter::once(&prog))
    }

    #[test]
    fn a_qualified_call_reaches_only_its_module() {
        let r = reached("fn main() -> Unit = println(int.to_string(1))\n");
        assert!(!r.contains(&"int8") && !r.contains(&"float64"), "{r:?}");
    }

    #[test]
    fn a_protocol_generic_body_loads_its_conformers_only_when_named() {
        let r = reached("fn main() -> Unit = println(int.to_string(int.from(2.5)))\n");
        assert!(r.contains(&"float"), "{r:?}");
        let r = reached("fn f(x: Int8) -> Int = int.from(x)\n");
        assert!(r.contains(&"int8"), "{r:?}");
        let r = reached("fn main() -> Unit = println(int.to_string(list.len([1])))\n");
        assert!(!r.contains(&"int8"), "{r:?}");
    }

    #[test]
    fn calling_a_requirement_spells_its_conformer_body() {
        let entry = almide_lang::parser::Parser::new(almide_lang::lexer::Lexer::tokenize(
            "import http\nfn main() -> Unit = println(http.body(http.response(200, \"x\")))\n",
        ))
        .parse()
        .expect("parse");
        let http = almide_lang::stdlib_info::bundled_source("http").and_then(almide_lang::parse_cached).expect("http parses");
        let r = reached_auto_bundled([&entry, http]);
        assert!(r.contains(&"string") && r.contains(&"bytes"), "{r:?}");
    }

    #[test]
    fn a_requirement_call_reaches_a_spelled_only_conformer_only_when_spelled() {
        let r = reached("fn f(xs: List[String]) -> String = list.join(xs, \",\")\n");
        assert!(r.contains(&"string") && !r.contains(&"bytes"), "{r:?}");
        let r = reached("fn f(xs: List[Bytes], sep: Bytes) -> Bytes = list.join(xs, sep)\n");
        assert!(r.contains(&"bytes"), "{r:?}");
        let r = reached("fn f(s: String) -> Int = string.len(s)\n");
        assert!(!r.contains(&"bytes") && !r.contains(&"deque"), "{r:?}");
    }

    #[test]
    fn a_binding_spelled_like_a_module_in_the_stdlib_does_not_fan_out() {
        let r = reached("fn f(x: Int) -> String = int.to_string(x)\n");
        for m in ["option", "result", "set", "deque", "heap"] {
            assert!(!r.contains(&m), "{m} reached: {r:?}");
        }
    }

    #[test]
    fn a_param_named_like_a_generic_fn_does_not_name_it() {
        let r = reached("fn f(from: Int) -> Int = int.abs(from)\n");
        assert!(!r.contains(&"int8"), "{r:?}");
    }

    #[test]
    fn a_binding_named_like_a_module_is_a_ufcs_receiver() {
        let r = reached("fn f(list: String) -> String = list.trim()\n");
        assert!(r.contains(&"string"), "{r:?}");
    }

    #[test]
    fn hello_world_reaches_no_bundled_module() {
        assert_eq!(reached("fn main() -> Unit = println(\"x\")\n"), Vec::<&str>::new());
    }

    #[test]
    fn a_qualified_call_reaches_its_module() {
        let r = reached("fn main() -> Unit = println(int.to_string(1))\n");
        assert!(r.contains(&"int"), "{r:?}");
    }

    #[test]
    fn a_ufcs_method_reaches_every_module_declaring_it() {
        let r = reached("fn f(xs: List[Int]) -> Int = xs.sum()\n");
        assert!(r.contains(&"list"), "{r:?}");
    }

    #[test]
    fn a_reached_module_reaches_what_its_body_names() {
        let r = reached("fn f(x: Int8) -> Int8 = int8.abs(x)\n");
        assert!(r.contains(&"int8") && r.contains(&"int"), "{r:?}");
    }

    fn live(src: &str) -> super::LiveBundled {
        let tokens = almide_lang::lexer::Lexer::tokenize(src);
        let prog = almide_lang::parser::Parser::new(tokens).parse().expect("parse");
        super::live_bundled(std::iter::once(&prog), &[], &|_| true)
    }

    fn is_live(l: &super::LiveBundled, module: &str, f: &str) -> bool {
        l.live_fns.get(module).is_some_and(|fs| fs.contains(f))
    }

    fn live_with_json(src: &str) -> super::LiveBundled {
        let tokens = almide_lang::lexer::Lexer::tokenize(src);
        let prog = almide_lang::parser::Parser::new(tokens).parse().expect("parse");
        let json = almide_lang::parse_cached(almide_lang::stdlib_info::bundled_source("json").expect("json"))
            .expect("json parses");
        super::live_bundled(std::iter::once(&prog), &[("json", json)], &|_| true)
    }

    #[test]
    fn a_rewrite_inserted_function_waits_for_its_trigger() {
        let l = live_with_json("import json\nfn main() -> Unit = println(json.stringify(value.int(1)))\n");
        assert!(is_live(&l, "json", "__array_text"), "{:?}", l.live_fns.get("json"));
        assert!(!is_live(&l, "json", "__spans") && !is_live(&l, "json", "__rows"), "{:?}", l.live_fns.get("json"));
        assert!(!l.auto_modules.contains(&"bytes"), "{:?}", l.auto_modules);
        let l = live_with_json("import json\nfn main() -> Unit = println(int.to_string(value.get_int(json.parse(\"{}\") ?? value.null(), \"a\") ?? 0))\n");
        assert!(is_live(&l, "json", "__spans") && is_live(&l, "json", "__leaf_int"), "{:?}", l.live_fns.get("json"));
    }

    #[test]
    fn hello_world_keeps_no_bundled_function() {
        let l = live("fn main() -> Unit = println(\"hi\")\n");
        assert!(l.auto_modules.is_empty() && l.live_fns.values().all(|fs| fs.is_empty()), "{:?}", l.auto_modules);
    }

    #[test]
    fn a_reached_module_keeps_only_the_functions_named() {
        let l = live("fn main() -> Unit = println(int.to_string(list.len(list.map([1], (x) => x + 1))))\n");
        assert!(is_live(&l, "list", "map") && is_live(&l, "list", "len"), "{:?}", l.live_fns.get("list"));
        assert!(!is_live(&l, "list", "sort_by"), "{:?}", l.live_fns.get("list"));
    }

    #[test]
    fn a_module_qualifier_names_no_function_of_its_name() {
        let l = live("fn f(b: Bytes, m: Map[String, Int]) -> Int = bytes.len(b) + map.len(map.set(m, \"k\", 1))\n");
        assert!(is_live(&l, "bytes", "len"), "{:?}", l.live_fns.get("bytes"));
        assert!(!is_live(&l, "bytes", "map"), "{:?}", l.live_fns.get("bytes"));
        assert!(is_live(&l, "map", "set"), "{:?}", l.live_fns.get("map"));
        let l = live("fn f(b: Bytes, xs: List[Int]) -> Int = bytes.len(b) + list.len(list.map(xs, (x) => x))\n");
        assert!(is_live(&l, "list", "map"), "{:?}", l.live_fns.get("list"));
    }

    #[test]
    fn a_live_body_keeps_what_it_names_in_another_module() {
        let l = live("fn main() -> Unit = println(int.to_string(list.sum([1, 2])))\n");
        assert!(is_live(&l, "list", "sum"), "{:?}", l.live_fns.get("list"));
        assert!(is_live(&l, "int", "__sum"), "{:?}", l.live_fns.get("int"));
    }

    #[test]
    fn a_self_hosted_body_keeps_the_bundled_functions_it_calls() {
        let tokens = almide_lang::lexer::Lexer::tokenize(
            "import json\nfn main() -> Unit = println(json.stringify(json.parse(\"1\") ?? value.null()))\n",
        );
        let prog = almide_lang::parser::Parser::new(tokens).parse().expect("parse");
        let json_src = almide_lang::stdlib_info::bundled_source("json").expect("json is bundled");
        let json = almide_lang::parse_cached(json_src).expect("json parses");
        let l = super::live_bundled(std::iter::once(&prog), &[("json", json)], &|_| true);
        assert!(is_live(&l, "string", "from_codepoint"), "{:?}", l.live_fns.get("string"));
    }

    #[test]
    fn a_dispatch_only_requirement_body_waits_for_its_requirement_call() {
        let l = live("fn main() -> Unit = println(string.trim(\" x \"))\n");
        assert!(!is_live(&l, "string", "__string_to_bytes"), "{:?}", l.live_fns.get("string"));
        assert!(!l.auto_modules.contains(&"bytes"), "{:?}", l.auto_modules);
        let tokens = almide_lang::lexer::Lexer::tokenize("import http\nfn main() -> Unit = println(http.body(http.response(200, \"x\")))\n");
        let prog = almide_lang::parser::Parser::new(tokens).parse().expect("parse");
        let http = almide_lang::parse_cached(almide_lang::stdlib_info::bundled_source("http").expect("http")).expect("http parses");
        let l = super::live_bundled(std::iter::once(&prog), &[("http", http)], &|_| true);
        assert!(is_live(&l, "string", "__string_to_bytes"), "{:?}", l.live_fns.get("string"));
        assert!(l.auto_modules.contains(&"bytes"), "{:?}", l.auto_modules);
    }
}
