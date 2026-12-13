mod utils;
mod discovery;
mod specialization;
mod varid_remap;
mod rewrite;
mod propagation;

use almide_base::budget::BudgetId;
use std::collections::HashMap;
use std::collections::BTreeMap;
use almide_ir::*;
use almide_lang::types::Ty;
use almide_base::Sym;

use utils::{module_mono_suffix, BoundedParam, MonoKey, ty_contains_typevar, bindings_all_concrete};
use almide_base::intern::sym;
use discovery::{bind_from_conformances, discover_instances, discover_instances_in_frontier, module_call_bindings, CallSite};
use specialization::specialize_function;
use rewrite::rewrite_calls;
use propagation::propagate_concrete_types;

/// Run the monomorphization pass on an IR program.
/// Specialize generic functions for concrete type arguments at each call site.
///
/// Uses frontier-based incremental discovery: after the first round scans all
/// functions, subsequent rounds only scan newly created specializations.
/// This reduces transitive discovery from O(N × total_functions) to O(N × new_functions).
pub fn monomorphize(program: &mut IrProgram) {
    monomorphize_module_fns(program, false);
    let bound_fns = find_structurally_bounded_fns(&program.functions, &program.type_decls);
    if bound_fns.is_empty() {
        route_declared_reprs(program);
        prune_generic_module_fns(program);
        crate::mutual_tco::run_mutual_tco(program);
        return;
    }

    let mut all_instances: BTreeMap<MonoKey, HashMap<String, Ty>> = BTreeMap::new();
    let mut frontier_start: Option<usize> = None;

    loop {
        let instances = match frontier_start {
            None => discover_instances(program, &bound_fns),
            Some(start) => discover_instances_in_frontier(
                &program.functions[start..],
                &bound_fns,
                &program.functions,
            ),
        };

        let new: BTreeMap<MonoKey, HashMap<String, Ty>> = instances.into_iter()
            .filter(|(k, _)| !all_instances.contains_key(k))
            .collect();
        if new.is_empty() {
            break;
        }
        let total = (all_instances.len() + new.len()) as u64;
        almide_base::budget::observe(BudgetId::GenericInstances, total);
        almide_base::budget::add_work(BudgetId::GenericInstances, new.len() as u64);
        let type_cap = almide_base::budget::limit(BudgetId::TypeSize);
        let oversized = new.values().flat_map(|b| b.values()).any(|t| t.size_capped(type_cap) > type_cap);
        if total > almide_base::budget::limit(BudgetId::GenericInstances) || oversized {
            almide_base::budget::exceed(BudgetId::GenericInstances, total);
            break;
        }

        let global_vars: std::collections::HashSet<almide_ir::VarId> = program
            .top_lets
            .iter()
            .map(|tl| tl.var)
            .chain(program.modules.iter().flat_map(|m| m.top_lets.iter().map(|tl| tl.var)))
            .collect();
        let mut new_functions = Vec::new();
        for ((fn_name, suffix), bindings) in &new {
            if let Some(orig) = program.functions.iter().find(|f| !f.is_test && f.name == *fn_name) {
                let bindings = bind_from_conformances(orig, bindings, &program.protocol_conformance_args);
                new_functions.push(specialize_function(orig, suffix, &bindings, &mut program.var_table, &global_vars, &program.operator_requirements));
            }
        }

        all_instances.extend(new);

        frontier_start = Some(program.functions.len());
        program.functions.extend(new_functions);

        rewrite_calls(program, &bound_fns, &all_instances);
    }

    monomorphize_module_fns(program, false);
    route_declared_reprs(program);
    prune_generic_module_fns(program);

    let mono_fn_names: std::collections::HashSet<String> = all_instances.keys().map(|(name, _)| name.clone()).collect();
    program.functions.retain(|f| {
        if f.is_test { return true; }
        if mono_fn_names.contains::<str>(&f.name) { return false; }
        if f.generics.as_ref().map_or(false, |g| !g.is_empty()) {
            return false;
        }
        true
    });

    propagate_concrete_types(program);

    crate::mutual_tco::run_mutual_tco(program);

    erase_orphan_typevars(&mut program.var_table);

    verify_no_typevars_post_mono(program);
}

struct ModuleGeneric {
    mi: usize,
    fi: usize,
    name: String,
    letters: Vec<String>,
    ret_ty: Ty,
    bounds: Vec<BoundedParam>,
}

trait ModuleScoped {
    fn set_current_module(&mut self, mi: Option<usize>);
}

fn walk_program_exprs_scoped<V: almide_ir::visit_mut::IrMutVisitor + ModuleScoped>(
    program: &mut IrProgram,
    v: &mut V,
) {
    use almide_ir::IrExprKind;
    fn placeholder() -> almide_ir::IrExpr {
        almide_ir::IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None }
    }
    v.set_current_module(None);
    for func in &mut program.functions {
        v.visit_expr_mut(&mut func.body);
    }
    for tl in &mut program.top_lets {
        v.visit_expr_mut(&mut tl.value);
    }
    for mi in 0..program.modules.len() {
        v.set_current_module(Some(mi));
        for fi in 0..program.modules[mi].functions.len() {
            let mut body =
                std::mem::replace(&mut program.modules[mi].functions[fi].body, placeholder());
            v.visit_expr_mut(&mut body);
            program.modules[mi].functions[fi].body = body;
        }
        for ti in 0..program.modules[mi].top_lets.len() {
            let mut val =
                std::mem::replace(&mut program.modules[mi].top_lets[ti].value, placeholder());
            v.visit_expr_mut(&mut val);
            program.modules[mi].top_lets[ti].value = val;
        }
    }
}

fn generic_param_types(program: &IrProgram, generics: &[ModuleGeneric]) -> Vec<Vec<Ty>> {
    generics
        .iter()
        .map(|g| {
            program.modules[g.mi].functions[g.fi]
                .params
                .iter()
                .map(|p| p.ty.clone())
                .collect()
        })
        .collect()
}

fn collect_module_generics(program: &IrProgram) -> Vec<ModuleGeneric> {
    program
        .modules
        .iter()
        .enumerate()
        .flat_map(|(mi, m)| {
            m.functions.iter().enumerate().filter_map(move |(fi, f)| {
                let gs = f.generics.as_ref()?;
                if gs.is_empty() {
                    return None;
                }
                let is_template_dispatch = f.attrs.iter().any(|a| {
                    matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic" | "intrinsic")
                });
                if is_template_dispatch {
                    return None;
                }
                let mut bounded = Vec::new();
                for g in gs.iter() {
                    for (i, param) in f.params.iter().enumerate() {
                        if ty_contains_typevar(&param.ty, &g.name) {
                            bounded.push(BoundedParam {
                                param_idx: i,
                                type_var: g.name.to_string(),
                            });
                        }
                    }
                }
                let unbound: Vec<String> = gs.iter().map(|g| g.name.to_string())
                    .filter(|l| !bounded.iter().any(|b| b.type_var == *l)).collect();
                bounded.extend(unbound.into_iter().map(|type_var| BoundedParam { param_idx: usize::MAX, type_var }));
                let letters = gs.iter().map(|g| g.name.to_string()).collect();
                Some(ModuleGeneric { mi, fi, name: f.name.to_string(), letters, ret_ty: f.ret_ty.clone(), bounds: bounded })
            })
        })
        .collect()
}

fn flat_fn_name(module: &str, func: &str) -> String {
    format!("almide_rt_{}_{}", almide_base::names::module_ident(module), func)
}

fn flatten_spellings(generics: &[ModuleGeneric], module_names: &[String]) -> Vec<Sym> {
    generics
        .iter()
        .map(|g| sym(&flat_fn_name(&module_names[g.mi], &g.name)))
        .collect()
}

struct Discover<'a> {
    generics: &'a [ModuleGeneric],
    param_types: Vec<Vec<Ty>>,
    module_names: &'a [String],
    flat_names: &'a [Sym],
    out: Vec<(usize, usize, HashMap<String, Ty>, String)>,
    current_mi: Option<usize>,
}

impl ModuleScoped for Discover<'_> {
    fn set_current_module(&mut self, mi: Option<usize>) {
        self.current_mi = mi;
    }
}

impl almide_ir::visit_mut::IrMutVisitor for Discover<'_> {
    fn visit_expr_mut(&mut self, expr: &mut almide_ir::IrExpr) {
        use almide_ir::{CallTarget, IrExprKind};
        almide_ir::visit_mut::walk_expr_mut(self, expr);
        let IrExprKind::Call { target, args, type_args } = &expr.kind else { return };
        let site = CallSite { args, type_args, ty: &expr.ty };
        match target {
            CallTarget::Named { name } => {
                self.record_flattened_call(*name, &site);
                self.record_bare_sibling_call(*name, &site);
            }
            CallTarget::Module { module, func, .. } => {
                self.record_module_call(module.as_str(), func.as_str(), &site);
            }
            _ => {}
        }
    }
}

impl Discover<'_> {
    fn record_flattened_call(&mut self, name: Sym, site: &CallSite<'_>) {
        for gi in 0..self.generics.len() {
            if name != self.flat_names[gi] {
                continue;
            }
            self.record(gi, site, None);
            break;
        }
    }

    fn record_bare_sibling_call(&mut self, name: Sym, site: &CallSite<'_>) {
        let Some(mi) = self.current_mi else { return };
        for (gi, g) in self.generics.iter().enumerate() {
            if g.mi != mi || g.name != name.as_str() {
                continue;
            }
            self.record(gi, site, None);
            break;
        }
    }

    fn record_module_call(&mut self, m: &str, f: &str, site: &CallSite<'_>) {
        for (gi, g) in self.generics.iter().enumerate() {
            if g.name != f {
                continue;
            }
            if self.module_names[g.mi] != m {
                continue;
            }
            self.record(gi, site, Some((m, f)));
            break;
        }
    }

    fn record(&mut self, gi: usize, site: &CallSite<'_>, debug_call: Option<(&str, &str)>) {
        let g = &self.generics[gi];
        let bindings = module_call_bindings(g, &self.param_types[gi], site);
        let all_concrete = bindings_all_concrete(&bindings);
        if let Some((m, f)) = debug_call {
            if almide_base::env::flag("ALMIDE_MONO_DEBUG") {
                let atys: Vec<_> = site.args.iter().map(|a| &a.ty).collect();
                let ptys = &self.param_types[gi];
                eprintln!(
                    "[mono-debug] {m}.{f} args={atys:?} ptys={ptys:?} \
                     bindings={bindings:?} concrete={all_concrete}"
                );
            }
        }
        if !all_concrete {
            return;
        }
        let suffix = module_mono_suffix(&g.bounds, &bindings);
        self.out.push((g.mi, g.fi, bindings, suffix));
    }
}

struct Rewriter<'a> {
    generics: &'a [ModuleGeneric],
    param_types: &'a [Vec<Ty>],
    rename: &'a HashMap<(String, String, String), String>,
    module_names: &'a [String],
    flat_names: &'a [Sym],
    current_mi: Option<usize>,
}

impl ModuleScoped for Rewriter<'_> {
    fn set_current_module(&mut self, mi: Option<usize>) {
        self.current_mi = mi;
    }
}

impl almide_ir::visit_mut::IrMutVisitor for Rewriter<'_> {
    fn visit_expr_mut(&mut self, expr: &mut almide_ir::IrExpr) {
        use almide_ir::{CallTarget, IrExprKind};
        almide_ir::visit_mut::walk_expr_mut(self, expr);
        let IrExprKind::Call { target, args, type_args } = &mut expr.kind else { return };
        let site = CallSite { args, type_args, ty: &expr.ty };
        match target {
            CallTarget::Named { name } => {
                self.rewrite_flattened_call(name, &site);
                self.rewrite_bare_sibling_call(name, &site);
            }
            CallTarget::Module { module, func, .. } => {
                self.rewrite_module_call(module.as_str(), func, &site);
            }
            _ => {}
        }
    }
}

impl Rewriter<'_> {
    fn specialized_name(&self, gi: usize, m: &str, site: &CallSite<'_>) -> Option<&String> {
        let g = &self.generics[gi];
        let bindings = module_call_bindings(g, &self.param_types[gi], site);
        if !bindings_all_concrete(&bindings) {
            return None;
        }
        let suffix = module_mono_suffix(&g.bounds, &bindings);
        self.rename.get(&(m.to_string(), g.name.clone(), suffix))
    }

    fn rewrite_flattened_call(&self, name: &mut Sym, site: &CallSite<'_>) {
        for (gi, g) in self.generics.iter().enumerate() {
            if *name != self.flat_names[gi] {
                continue;
            }
            let m = &self.module_names[g.mi];
            if let Some(new_name) = self.specialized_name(gi, m, site) {
                *name = sym(&flat_fn_name(m, new_name));
            }
            break;
        }
    }

    fn rewrite_bare_sibling_call(&self, name: &mut Sym, site: &CallSite<'_>) {
        let Some(mi) = self.current_mi else { return };
        for (gi, g) in self.generics.iter().enumerate() {
            if g.mi != mi || g.name != name.as_str() {
                continue;
            }
            let m = &self.module_names[g.mi];
            if let Some(new_name) = self.specialized_name(gi, m, site) {
                *name = sym(new_name);
            }
            break;
        }
    }

    fn rewrite_module_call(&self, m: &str, func: &mut Sym, site: &CallSite<'_>) {
        let f = *func;
        for (gi, g) in self.generics.iter().enumerate() {
            if g.name != f.as_str() || self.module_names[g.mi] != m {
                continue;
            }
            if let Some(new_name) = self.specialized_name(gi, m, site) {
                *func = sym(new_name);
            }
            break;
        }
    }
}

fn specialize_discovered(
    program: &mut IrProgram,
    found: Vec<(usize, usize, HashMap<String, Ty>, String)>,
    seen: &mut std::collections::HashSet<(String, String, String)>,
    rename: &mut HashMap<(String, String, String), String>,
) -> bool {
    let mut any_new = false;
    for (mi, fi, bindings, suffix) in found {
        let mod_name = program.modules[mi].name.to_string();
        let fn_name = program.modules[mi].functions[fi].name.to_string();
        let key = (mod_name, fn_name.clone(), suffix.clone());
        if !seen.insert(key.clone()) {
            continue;
        }
        let spec_name_probe = almide_ir::mono_instance_name(&fn_name, &suffix);
        if program.modules[mi].functions.iter().any(|f| f.name.as_str() == spec_name_probe) {
            rename.entry(key).or_insert(spec_name_probe);
            continue;
        }
        any_new = true;
        let module_globals: std::collections::HashSet<almide_ir::VarId> =
            program.modules[mi].top_lets.iter().map(|tl| tl.var).collect();
        let orig = program.modules[mi].functions[fi].clone();
        let bindings = bind_from_conformances(&orig, &bindings, &program.protocol_conformance_args);
        let mod_vt = &mut program.modules[mi].var_table;
        let specialized = specialize_function(&orig, &suffix, &bindings, mod_vt, &module_globals, &program.operator_requirements);
        let new_name = specialized.name.to_string();
        program.modules[mi].functions.push(specialized);
        rename.insert(key, new_name);
    }
    any_new
}

fn prune_generic_module_fns(program: &mut IrProgram) {
    for module in &mut program.modules {
        module.functions.retain(|f| {
            let is_generic = f.generics.as_ref().is_some_and(|g| !g.is_empty());
            !is_generic
                || f.attrs
                    .iter()
                    .any(|a| matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic"))
        });
    }
}

fn route_declared_reprs(program: &mut IrProgram) {
    for _ in 0..8 {
        if !almide_ir::declared_repr::route_instantiated_segments(program) {
            break;
        }
        monomorphize_module_fns(program, false);
    }
}

fn monomorphize_module_fns(program: &mut IrProgram, prune: bool) {
    let generics = collect_module_generics(program);
    if generics.is_empty() {
        if prune {
            prune_generic_module_fns(program);
        }
        return;
    }

    let mut seen: std::collections::HashSet<(String, String, String)> =
        std::collections::HashSet::new();
    let mut rename: HashMap<(String, String, String), String> = HashMap::new();
    loop {
        let module_names: Vec<String> =
            program.modules.iter().map(|m| m.name.to_string()).collect();
        let flat_names = flatten_spellings(&generics, &module_names);
        let mut d = Discover {
            generics: &generics,
            param_types: generic_param_types(program, &generics),
            module_names: &module_names,
            flat_names: &flat_names,
            out: Vec::new(),
            current_mi: None,
        };
        walk_program_exprs_scoped(program, &mut d);
        let found = std::mem::take(&mut d.out);
        drop(d);
        let type_cap = almide_base::budget::limit(BudgetId::TypeSize);
        if found.iter().flat_map(|(_, _, b, _)| b.values()).any(|t| t.size_capped(type_cap) > type_cap) {
            almide_base::budget::exceed(BudgetId::GenericInstances, seen.len() as u64 + 1);
            break;
        }
        if !specialize_discovered(program, found, &mut seen, &mut rename) {
            break;
        }
        let total = seen.len() as u64;
        almide_base::budget::observe(BudgetId::GenericInstances, total);
        if total > almide_base::budget::limit(BudgetId::GenericInstances) {
            almide_base::budget::exceed(BudgetId::GenericInstances, total);
            break;
        }
    }

    if !rename.is_empty() {
        let param_types = generic_param_types(program, &generics);
        let module_names: Vec<String> =
            program.modules.iter().map(|m| m.name.to_string()).collect();
        let flat_names = flatten_spellings(&generics, &module_names);
        let mut rw = Rewriter {
            generics: &generics,
            param_types: &param_types,
            rename: &rename,
            module_names: &module_names,
            flat_names: &flat_names,
            current_mi: None,
        };
        walk_program_exprs_scoped(program, &mut rw);
    }

    if prune {
        prune_generic_module_fns(program);
    }
}

fn erase_orphan_typevars(vt: &mut VarTable) {
    fn erase(ty: &Ty) -> Ty {
        match ty {
            Ty::TypeVar(_) => Ty::Unknown,
            _ => ty.map_children(&erase),
        }
    }
    for i in 0..vt.len() {
        let has_tv = utils::has_typevar(&vt.entries[i].ty);
        if has_tv {
            let erased = erase(&vt.entries[i].ty);
            vt.entries[i].ty = erased;
        }
    }
}

fn verify_no_typevars_post_mono(program: &almide_ir::IrProgram) {
    use std::collections::HashSet;

    let mut live_vars: HashSet<u32> = HashSet::new();
    for func in &program.functions {
        for p in &func.params { live_vars.insert(p.var.0); }
        collect_live_vars(&func.body, &mut live_vars);
    }
    for tl in &program.top_lets {
        collect_live_vars(&tl.value, &mut live_vars);
    }

    let count = count_fn_sig_typevars(&program.functions) + count_live_var_typevars(program, &live_vars);
    if count > 0 {
        eprintln!("[ICE] {} TypeVar(s) remain after monomorphization. Generic params should be fully substituted.", count);
    }
}

fn has_any_typevar(ty: &Ty) -> bool {
    match ty {
        Ty::TypeVar(_) => true,
        Ty::Applied(_, args) => args.iter().any(has_any_typevar),
        Ty::Tuple(elems) => elems.iter().any(has_any_typevar),
        Ty::Fn { params, ret, is_effect: _ } => params.iter().any(has_any_typevar) || has_any_typevar(ret),
        Ty::Named(_, args) => args.iter().any(has_any_typevar),
        Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| has_any_typevar(t)),
        _ => false,
    }
}

fn count_fn_sig_typevars(functions: &[almide_ir::IrFunction]) -> usize {
    let mut count = 0;
    for func in functions {
        if has_any_typevar(&func.ret_ty) { count += 1; }
        for p in &func.params { if has_any_typevar(&p.ty) { count += 1; } }
    }
    count
}

fn count_live_var_typevars(program: &almide_ir::IrProgram, live_vars: &std::collections::HashSet<u32>) -> usize {
    let mut count = 0;
    for &vid in live_vars {
        if (vid as usize) < program.var_table.len() {
            let info = program.var_table.get(almide_ir::VarId(vid));
            if has_any_typevar(&info.ty) { count += 1; }
        }
    }
    count
}

fn collect_live_vars(expr: &IrExpr, vars: &mut std::collections::HashSet<u32>) {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    struct VarCollector<'a> { vars: &'a mut std::collections::HashSet<u32> }
    impl IrVisitor for VarCollector<'_> {
        fn visit_expr(&mut self, expr: &IrExpr) {
            match &expr.kind {
                IrExprKind::Var { id } => { self.vars.insert(id.0); }
                IrExprKind::Lambda { params, .. } => {
                    for (vid, _) in params { self.vars.insert(vid.0); }
                }
                IrExprKind::ForIn { var, var_tuple, .. } => {
                    self.vars.insert(var.0);
                    if let Some(tvs) = var_tuple { for v in tvs { self.vars.insert(v.0); } }
                }
                _ => {}
            }
            walk_expr(self, expr);
        }
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            match &stmt.kind {
                IrStmtKind::Bind { var, .. } => { self.vars.insert(var.0); }
                IrStmtKind::Assign { var, .. } => { self.vars.insert(var.0); }
                IrStmtKind::BindDestructure { pattern, .. } => collect_pattern_vars(pattern, self.vars),
                _ => {}
            }
            walk_stmt(self, stmt);
        }
    }
    VarCollector { vars }.visit_expr(expr);
}

fn collect_pattern_vars(pattern: &IrPattern, vars: &mut std::collections::HashSet<u32>) {
    match pattern {
        IrPattern::Bind { var, .. } => { vars.insert(var.0); }
        IrPattern::Constructor { args, .. } => { for a in args { collect_pattern_vars(a, vars); } }
        IrPattern::Tuple { elements } => { for e in elements { collect_pattern_vars(e, vars); } }
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
            collect_pattern_vars(inner, vars);
        }
        IrPattern::RecordPattern { fields, .. } => {
            for f in fields { if let Some(p) = &f.pattern { collect_pattern_vars(p, vars); } }
        }
        _ => {}
    }
}

fn find_structurally_bounded_fns(functions: &[IrFunction], type_decls: &[IrTypeDecl]) -> HashMap<String, Vec<BoundedParam>> {
    let mut result = HashMap::new();
    for func in functions {
        let bounded = find_bounded_params_for_fn(func, type_decls);
        if almide_base::env::flag("ALMIDE_MONO_DEBUG")
            && func.generics.as_ref().is_some_and(|g| !g.is_empty())
        {
            eprintln!(
                "[mono-debug] bounded_fn {} generics={:?} params={:?} bounded={:?}",
                func.name,
                func.generics.as_ref().map(|gs| gs.iter().map(|g| g.name.to_string()).collect::<Vec<_>>()),
                func.params.iter().map(|p| p.ty.clone()).collect::<Vec<_>>(),
                bounded.iter().map(|b| (b.param_idx, b.type_var.clone())).collect::<Vec<_>>(),
            );
        }
        if !bounded.is_empty() || func.generics.as_ref().map_or(false, |g| !g.is_empty()) {
            result.insert(func.name.to_string(), bounded);
        }
    }
    result
}

fn find_bounded_params_for_fn(func: &IrFunction, type_decls: &[IrTypeDecl]) -> Vec<BoundedParam> {
    let (mut bounded, seen_tvars) = bounded_from_structural_generics(func);
    bounded.extend(bounded_from_protocol_generics(func, &seen_tvars));
    bounded.extend(bounded_from_open_record_params(func, type_decls));
    bounded
}

fn bounded_from_structural_generics(func: &IrFunction) -> (Vec<BoundedParam>, std::collections::HashSet<Sym>) {
    let mut seen_tvars = std::collections::HashSet::new();
    let mut bounded = Vec::new();
    if let Some(ref generics) = func.generics {
        bounded.extend(
            generics.iter()
                .flat_map(|g| {
                    seen_tvars.insert(g.name.clone());
                    func.params.iter().enumerate()
                        .filter(|(_, param)| ty_contains_typevar(&param.ty, &g.name))
                        .map(|(i, _)| BoundedParam { param_idx: i, type_var: g.name.to_string() })
                })
        );
    }
    (bounded, seen_tvars)
}

fn bounded_from_protocol_generics(func: &IrFunction, seen_tvars: &std::collections::HashSet<Sym>) -> Vec<BoundedParam> {
    let mut bounded = Vec::new();
    let Some(ref generics) = func.generics else { return bounded };
    for g in generics.iter() {
        let Some(ref bounds) = g.bounds else { continue };
        if bounds.is_empty() || seen_tvars.contains(&g.name) { continue; }
        for (i, param) in func.params.iter().enumerate() {
            if ty_contains_typevar(&param.ty, &g.name) {
                bounded.push(BoundedParam { param_idx: i, type_var: g.name.to_string() });
            }
        }
    }
    bounded
}

fn bounded_from_open_record_params(func: &IrFunction, type_decls: &[IrTypeDecl]) -> Vec<BoundedParam> {
    let mut bounded = Vec::new();
    for (i, param) in func.params.iter().enumerate() {
        let is_open = matches!(&param.ty, Ty::OpenRecord { .. })
            || matches!(&param.ty, Ty::Named(name, args) if args.is_empty()
                && type_decls.iter().any(|td| td.name == *name
                    && matches!(&td.kind, IrTypeDeclKind::Alias { target } if matches!(target, Ty::OpenRecord { .. }))));
        if is_open {
            let tv_name = format!("__open_{}", i);
            bounded.push(BoundedParam {
                param_idx: i,
                type_var: tv_name,
            });
        }
    }
    bounded
}
