use std::collections::{HashSet, HashMap};
use almide_ir::*;
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};
use super::walker;

#[derive(Debug)]
pub struct BoxDerefPass;

impl NanoPass for BoxDerefPass {
    fn name(&self) -> &str { "BoxDeref" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn run_before(&self) -> Vec<&'static str> { vec!["CloneInsertion"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let (deref_ids, recursive) = collect_deref_vars(&program);
        insert_deref_nodes(&mut program, &deref_ids);
        program.codegen_annotations.box_binders.extend(deref_ids);

        let all_type_decls: Vec<_> = program.type_decls.iter()
            .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
            .cloned().collect();
        let shared_vt = program.var_table.clone();
        for module in &mut program.modules {
            let mod_deref_ids = collect_module_deref_vars_with_vt(module, &shared_vt, &all_type_decls);
            insert_module_deref_nodes(module, &mod_deref_ids);
            program.codegen_annotations.box_binders.extend(mod_deref_ids);
        }

        program.codegen_annotations.recursive_enums = recursive.clone();

        let rec_ref = &recursive;
        let boxed: Vec<(String, String, String)> = program.type_decls.iter()
            .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
            .filter(|td| rec_ref.contains(&*td.name))
            .filter_map(|td| match &td.kind {
                IrTypeDeclKind::Variant { cases, .. } => Some((td.name.to_string(), cases)),
                _ => None,
            })
            .flat_map(|(enum_name, cases)| {
                cases.iter().flat_map(move |c| {
                    let boxed_at: Vec<String> = match &c.kind {
                        IrVariantKind::Record { fields } => fields.iter()
                            .filter(|f| walker::ty_contains_any_recursive(&f.ty, rec_ref))
                            .map(|f| f.name.to_string())
                            .collect(),
                        IrVariantKind::Tuple { fields } => fields.iter().enumerate()
                            .filter(|(_, t)| walker::ty_contains_any_recursive(t, rec_ref))
                            .map(|(i, _)| format!("{}", i))
                            .collect(),
                        _ => vec![],
                    };
                    let enum_name = enum_name.clone();
                    boxed_at.into_iter().map(move |f| (enum_name.clone(), c.name.to_string(), f))
                })
            })
            .collect();
        program.codegen_annotations.boxed_fields = boxed.iter().map(|(_, c, f)| (c.clone(), f.clone())).collect();
        program.codegen_annotations.boxed_case_fields = boxed.into_iter().collect();
        let boxed_records: Vec<(String, String)> = program.type_decls.iter()
            .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
            .filter(|td| rec_ref.contains(&*td.name))
            .filter_map(|td| match &td.kind {
                IrTypeDeclKind::Record { fields } => Some((td.name.to_string(), fields)),
                _ => None,
            })
            .flat_map(|(name, fields)| fields.iter()
                .filter(|f| walker::ty_contains_any_recursive(&f.ty, rec_ref))
                .map(move |f| (name.clone(), f.name.to_string())))
            .collect();
        program.codegen_annotations.boxed_fields.extend(boxed_records.iter().flat_map(|(t, f)| {
            let bare = t.rsplit('.').next().unwrap_or(t).to_string();
            [(t.clone(), f.clone()), (bare, f.clone())]
        }));
        program.codegen_annotations.boxed_record_fields = boxed_records.into_iter().collect();

        let mut defaults = std::collections::HashMap::new();
        for (mod_prefix, td_iter) in std::iter::once((None, program.type_decls.iter()))
            .chain(program.modules.iter().map(|m| (Some(m.name.as_str()), m.type_decls.iter())))
        {
            for td in td_iter {
                let entries: Vec<((String, String), IrExpr)> = match &td.kind {
                    IrTypeDeclKind::Variant { cases, .. } => cases.iter()
                        .filter_map(|c| match &c.kind {
                            IrVariantKind::Record { fields } => Some(fields.iter()
                                .filter_map(|f| f.default.as_ref().map(|def| ((c.name.to_string(), f.name.to_string()), def.clone())))
                                .collect::<Vec<_>>()),
                            _ => None,
                        })
                        .flatten()
                        .collect(),
                    IrTypeDeclKind::Record { fields } => fields.iter()
                        .filter_map(|f| f.default.as_ref().map(|def| ((td.name.to_string(), f.name.to_string()), def.clone())))
                        .collect(),
                    _ => vec![],
                };
                for ((type_name, field_name), expr) in entries {
                    if let Some(prefix) = mod_prefix {
                        defaults.insert((format!("{}.{}", prefix, type_name), field_name.clone()), expr.clone());
                    }
                    defaults.insert((type_name, field_name), expr);
                }
            }
        }
        program.codegen_annotations.default_fields = defaults;
        program.codegen_annotations.case_default_fields = case_default_fields(&program);

        PassResult { program, changed: true }
    }
}

fn collect_type_names(ty: &Ty, out: &mut HashSet<String>) {
    let names = std::cell::RefCell::new(out);
    ty.any_child_recursive(&|t| {
        match t {
            Ty::Named(n, _) => { names.borrow_mut().insert(n.to_string()); }
            Ty::Variant { name, .. } => { names.borrow_mut().insert(name.to_string()); }
            _ => {}
        }
        false
    });
}

fn find_recursive_enums<'a>(type_decls: impl Iterator<Item = &'a IrTypeDecl>) -> HashSet<String> {
    let graph = build_type_ref_graph(type_decls);
    find_cycle_reachable_types(&graph)
}

fn build_type_ref_graph<'a>(type_decls: impl Iterator<Item = &'a IrTypeDecl>) -> HashMap<String, HashSet<String>> {
    let mut graph: HashMap<String, HashSet<String>> = HashMap::new();
    for td in type_decls {
        match &td.kind {
            IrTypeDeclKind::Variant { cases, .. } => {
                let mut refs = HashSet::new();
                for case in cases { collect_variant_case_refs(case, &mut refs); }
                graph.insert(td.name.to_string(), refs);
            }
            IrTypeDeclKind::Record { fields } => {
                let mut refs = HashSet::new();
                for f in fields { collect_type_names(&f.ty, &mut refs); }
                graph.insert(td.name.to_string(), refs);
            }
            IrTypeDeclKind::Alias { target } => {
                let mut refs = HashSet::new();
                collect_type_names(target, &mut refs);
                graph.insert(td.name.to_string(), refs);
            }
        }
    }
    graph
}

fn collect_variant_case_refs(case: &IrVariantDecl, refs: &mut HashSet<String>) {
    match &case.kind {
        IrVariantKind::Tuple { fields } => {
            for f in fields { collect_type_names(f, refs); }
        }
        IrVariantKind::Record { fields } => {
            for f in fields { collect_type_names(&f.ty, refs); }
        }
        _ => {}
    }
}

fn find_cycle_reachable_types(graph: &HashMap<String, HashSet<String>>) -> HashSet<String> {
    let mut recursive = HashSet::new();
    for start in graph.keys().cloned().collect::<Vec<_>>() {
        let mut stack: Vec<String> = graph[&start].iter().cloned().collect();
        let mut visited: HashSet<String> = HashSet::new();
        while let Some(n) = stack.pop() {
            if n == start { recursive.insert(start.clone()); break; }
            if !visited.insert(n.clone()) { continue; }
            if let Some(next) = graph.get(&n) {
                stack.extend(next.iter().cloned());
            }
        }
    }
    recursive
}

/// Find which enums have recursive variants and collect
/// VarIds that are bound from Box'd fields in match patterns.
pub fn collect_deref_vars(program: &IrProgram) -> (HashSet<VarId>, HashSet<String>) {
    let mut name_to_var: std::collections::HashMap<String, Vec<VarId>> = std::collections::HashMap::new();
    for i in 0..program.var_table.len() {
        let id = VarId(i as u32);
        let info = program.var_table.get(id);
        name_to_var.entry(info.name.to_string()).or_default().push(id);
    }
    let mut deref_vars = HashSet::new();

    let recursive_enums = find_recursive_enums(
        program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
    );

    let all_type_decls: Vec<IrTypeDecl> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .cloned().collect();
    collect_scope(&program.functions, &program.top_lets, &recursive_enums, &all_type_decls, &name_to_var, &mut deref_vars);

    (deref_vars, recursive_enums)
}

/// Insert Deref IR nodes for box'd pattern variables
pub fn insert_deref_nodes(program: &mut IrProgram, deref_ids: &HashSet<VarId>) {
    if deref_ids.is_empty() { return; }
    for func in &mut program.functions {
        func.body = insert_derefs(std::mem::take(&mut func.body), deref_ids);
    }
    for tl in &mut program.top_lets {
        tl.value = insert_derefs(std::mem::take(&mut tl.value), deref_ids);
    }
}

/// Collect deref vars for a single module scope using the supplied
/// `VarTable`. Post-unification the supplied table is the
/// program-level one; callers pass it explicitly to avoid cloning per
/// module.
pub fn collect_module_deref_vars_with_vt(
    module: &IrModule,
    vt: &VarTable,
    all_type_decls: &[IrTypeDecl],
) -> HashSet<VarId> {
    let mut name_to_var: std::collections::HashMap<String, Vec<VarId>> = std::collections::HashMap::new();
    for i in 0..vt.len() {
        let id = VarId(i as u32);
        let info = vt.get(id);
        name_to_var.entry(info.name.to_string()).or_default().push(id);
    }
    let mut deref_vars = HashSet::new();
    let recursive_enums = find_recursive_enums(all_type_decls.iter());
    collect_scope(&module.functions, &module.top_lets, &recursive_enums, all_type_decls, &name_to_var, &mut deref_vars);
    deref_vars
}

fn collect_scope(
    functions: &[IrFunction],
    top_lets: &[IrTopLet],
    recursive_enums: &HashSet<String>,
    type_decls: &[IrTypeDecl],
    name_to_var: &std::collections::HashMap<String, Vec<VarId>>,
    deref_vars: &mut HashSet<VarId>,
) {
    let bodies = functions.iter().map(|f| &f.body).chain(top_lets.iter().map(|tl| &tl.value));
    let holders = types_holding(recursive_enums, type_decls);
    for body in bodies {
        DerefCollector { recursive_enums, holders: &holders, type_decls, name_to_var, deref_vars }.visit_expr(body);
    }
}

fn types_holding(recursive_enums: &HashSet<String>, type_decls: &[IrTypeDecl]) -> HashSet<String> {
    let mut holders = recursive_enums.clone();
    if holders.is_empty() {
        return holders;
    }
    loop {
        let before = holders.len();
        for td in type_decls {
            let held = |ty: &Ty| walker::ty_contains_any_recursive(ty, &holders);
            let holds = match &td.kind {
                IrTypeDeclKind::Record { fields } => fields.iter().any(|f| held(&f.ty)),
                IrTypeDeclKind::Variant { cases, .. } => cases.iter().any(|c| match &c.kind {
                    IrVariantKind::Unit => false,
                    IrVariantKind::Tuple { fields } => fields.iter().any(held),
                    IrVariantKind::Record { fields } => fields.iter().any(|f| held(&f.ty)),
                }),
                IrTypeDeclKind::Alias { target } => held(target),
            };
            if holds {
                holders.insert(td.name.to_string());
            }
        }
        if holders.len() == before {
            return holders;
        }
    }
}

/// Insert Deref IR nodes for a single module's functions and top_lets.
pub fn insert_module_deref_nodes(module: &mut IrModule, deref_ids: &HashSet<VarId>) {
    if deref_ids.is_empty() { return; }
    for func in &mut module.functions {
        func.body = insert_derefs(std::mem::take(&mut func.body), deref_ids);
    }
    for tl in &mut module.top_lets {
        tl.value = insert_derefs(std::mem::take(&mut tl.value), deref_ids);
    }
}

fn insert_derefs(expr: IrExpr, deref_ids: &HashSet<VarId>) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;
    match expr.kind {
        IrExprKind::Var { id } => {
            let var = IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None };
            if !deref_ids.contains(&id) {
                return var;
            }
            IrExpr { kind: IrExprKind::Deref { expr: Box::new(var) }, ty, span, def_id: None }
        }
        kind => IrExpr { kind, ty, span, def_id: None }
            .map_children(&mut |e| insert_derefs(e, deref_ids)),
    }
}

struct DerefCollector<'a> {
    recursive_enums: &'a HashSet<String>,
    holders: &'a HashSet<String>,
    type_decls: &'a [IrTypeDecl],
    name_to_var: &'a std::collections::HashMap<String, Vec<VarId>>,
    deref_vars: &'a mut HashSet<VarId>,
}

impl IrVisitor for DerefCollector<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        if let IrExprKind::Match { subject, arms } = &expr.kind
            && walker::ty_contains_any_recursive(&subject.ty, self.holders)
        {
            for arm in arms {
                self.collect(&arm.pattern);
            }
        }
        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        if let IrStmtKind::BindDestructure { pattern, value } = &stmt.kind
            && walker::ty_contains_any_recursive(&value.ty, self.holders)
        {
            self.collect(pattern);
        }
        walk_stmt(self, stmt);
    }
}

impl DerefCollector<'_> {
    fn collect(&mut self, pat: &IrPattern) {
        collect_wrapped(pat, self.recursive_enums, self.type_decls, self.name_to_var, self.deref_vars);
    }
}

fn collect_wrapped(pat: &IrPattern, recursive: &HashSet<String>, type_decls: &[IrTypeDecl], name_to_var: &HashMap<String, Vec<VarId>>, deref_vars: &mut HashSet<VarId>) {
    let mut inside = |p: &IrPattern| collect_wrapped(p, recursive, type_decls, name_to_var, deref_vars);
    match pat {
        IrPattern::Constructor { name, .. } | IrPattern::RecordPattern { name, .. }
            if find_td_for_ctor(type_decls, name.as_str())
                .or_else(|| find_record_td(type_decls, name.as_str()))
                .is_some_and(|td| recursive.contains(td.name.as_str())) =>
            collect_deref_from_pattern(pat, recursive, type_decls, name_to_var, deref_vars),
        IrPattern::Constructor { args, .. } => args.iter().for_each(inside),
        IrPattern::RecordPattern { fields, .. } => fields.iter()
            .filter_map(|f| f.pattern.as_ref()).for_each(inside),
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner }
        | IrPattern::As { inner, .. } => inside(inner),
        IrPattern::Tuple { elements } => elements.iter().for_each(inside),
        IrPattern::List { elements, rest } => elements.iter().chain(rest.as_deref()).for_each(inside),
        _ => {}
    }
}

fn find_variant_case<'a>(td: Option<&'a IrTypeDecl>, ctor_name: &str) -> Option<&'a IrVariantKind> {
    let td = td?;
    let cases = match &td.kind {
        IrTypeDeclKind::Variant { cases, .. } => cases,
        _ => return None,
    };
    cases.iter().find(|c| c.name == ctor_name).map(|c| &c.kind)
}

fn find_td_for_ctor<'a>(type_decls: &'a [IrTypeDecl], ctor: &str) -> Option<&'a IrTypeDecl> {
    type_decls.iter().find(|td| matches!(&td.kind,
        IrTypeDeclKind::Variant { cases, .. } if cases.iter().any(|c| c.name == ctor)))
}

fn find_record_td<'a>(type_decls: &'a [IrTypeDecl], name: &str) -> Option<&'a IrTypeDecl> {
    let bare = |n: &str| n.rsplit('.').next().unwrap_or(n).to_string();
    type_decls.iter().find(|td| matches!(&td.kind, IrTypeDeclKind::Record { .. })
        && (td.name.as_str() == name || bare(td.name.as_str()) == bare(name)))
}

fn collect_deref_from_pattern(pattern: &IrPattern, recursive: &HashSet<String>, type_decls: &[IrTypeDecl], name_to_var: &std::collections::HashMap<String, Vec<VarId>>, deref_vars: &mut HashSet<VarId>) {
    match pattern {
        IrPattern::Constructor { name, args } => {
            let td = find_td_for_ctor(type_decls, name.as_str());
            let Some(IrVariantKind::Tuple { fields }) = find_variant_case(td, name) else { return };
            for (i, arg) in args.iter().enumerate() {
                if fields.get(i).is_some_and(|ft| walker::ty_contains_any_recursive(ft, recursive)) {
                    mark_boxed_field_pattern(arg, recursive, type_decls, name_to_var, deref_vars);
                } else {
                    collect_wrapped(arg, recursive, type_decls, name_to_var, deref_vars);
                }
            }
        }
        IrPattern::RecordPattern { name, fields, .. } => {
            let td = find_td_for_ctor(type_decls, name.as_str());
            let case_fields = match find_variant_case(td, name) {
                Some(IrVariantKind::Record { fields: case_fields }) => case_fields,
                _ => match find_record_td(type_decls, name.as_str()).map(|td| &td.kind) {
                    Some(IrTypeDeclKind::Record { fields: record_fields }) => record_fields,
                    _ => return,
                },
            };
            for field_pat in fields {
                let is_recursive = case_fields.iter()
                    .find(|f| f.name == field_pat.name)
                    .map_or(false, |f| walker::ty_contains_any_recursive(&f.ty, recursive));
                if !is_recursive {
                    if let Some(p) = &field_pat.pattern {
                        collect_wrapped(p, recursive, type_decls, name_to_var, deref_vars);
                    }
                    continue;
                }

                if let Some(ref p) = field_pat.pattern {
                    mark_boxed_field_pattern(p, recursive, type_decls, name_to_var, deref_vars);
                } else if let Some(var_ids) = name_to_var.get(&field_pat.name) {
                    if var_ids.len() == 1 {
                        deref_vars.insert(var_ids[0]);
                    }
                }
            }
        }
        _ => {}
    }
}

fn mark_boxed_field_pattern(pat: &IrPattern, recursive: &HashSet<String>, type_decls: &[IrTypeDecl], name_to_var: &std::collections::HashMap<String, Vec<VarId>>, deref_vars: &mut HashSet<VarId>) {
    match pat {
        IrPattern::Bind { var, .. } => { deref_vars.insert(*var); }
        IrPattern::Constructor { .. } | IrPattern::RecordPattern { .. } =>
            collect_deref_from_pattern(pat, recursive, type_decls, name_to_var, deref_vars),
        _ => collect_wrapped(pat, recursive, type_decls, name_to_var, deref_vars),
    }
}

fn case_default_fields(program: &IrProgram) -> HashMap<(String, String, String), IrExpr> {
    let mut out = HashMap::new();
    for (mod_prefix, decls) in std::iter::once((None, &program.type_decls))
        .chain(program.modules.iter().map(|m| (Some(m.name.as_str()), &m.type_decls)))
    {
        for td in decls {
            let IrTypeDeclKind::Variant { cases, .. } = &td.kind else { continue };
            let enum_name = match mod_prefix {
                Some(p) if !td.name.as_str().contains('.') => format!("{}.{}", p, td.name),
                _ => td.name.to_string(),
            };
            for c in cases {
                let IrVariantKind::Record { fields } = &c.kind else { continue };
                for f in fields {
                    if let Some(d) = &f.default {
                        out.insert((enum_name.clone(), c.name.to_string(), f.name.to_string()), d.clone());
                    }
                }
            }
        }
    }
    out
}
