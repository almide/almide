use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_lang::types::{Ty, TypeConstructorId};
use almide_lang::types::extern_abi::{native_extern_kind, NativeExtern};
use almide_base::intern::Sym;
use super::use_kind::{Chain, Ctor, Site, SlotMode, SlotOracle, Use, UseSites};

fn is_analysed_fn(func: &IrFunction) -> bool {
    let derived = is_derive_fn(func);
    !func.is_test
        && (derived || !func.generics.as_ref().map_or(false, |g| !g.is_empty()))
}

fn seed_pending_user_fns(program: &IrProgram) -> HashSet<String> {
    let mut set = HashSet::new();
    for func in &program.functions {
        if is_analysed_fn(func) {
            set.insert(func.name.to_string());
        }
    }
    for module in &program.modules {
        let mod_name = module.name.to_string();
        for func in &module.functions {
            if is_analysed_fn(func) {
                set.insert(format!("{}::{}", mod_name, func.name));
                set.extend(mirror_keys(&mod_name, func).into_iter().map(|(k, _)| k));
            }
        }
    }
    set
}

fn tco_owned_params(func: &IrFunction, mut borrows: Vec<ParamBorrow>) -> Vec<ParamBorrow> {
    if borrows.iter().all(|b| matches!(b, ParamBorrow::Own)) {
        return borrows;
    }
    if crate::pass_tco::is_tco_candidate(func) {
        let kept = crate::pass_tco::tco_kept_borrows(func, |i, _| !matches!(borrows.get(i), Some(ParamBorrow::Own) | None));
        for (i, b) in borrows.iter_mut().enumerate() {
            if !kept.get(i).copied().unwrap_or(false) {
                *b = ParamBorrow::Own;
            }
        }
    }
    borrows
}

pub(crate) fn seed_record_names(program: &IrProgram) -> HashSet<String> {
    seed_named_types(program, |k| matches!(k, IrTypeDeclKind::Record { .. }))
}

pub(crate) fn seed_variant_names(program: &IrProgram) -> HashSet<String> {
    seed_named_types(program, |k| matches!(k, IrTypeDeclKind::Variant { .. }))
}

fn seed_named_types(program: &IrProgram, keep: impl Fn(&IrTypeDeclKind) -> bool) -> HashSet<String> {
    let mut set = HashSet::new();
    let mut collect = |decls: &[IrTypeDecl]| {
        for td in decls {
            if keep(&td.kind) {
                set.insert(td.name.to_string());
            }
        }
    };
    collect(&program.type_decls);
    for m in &program.modules { collect(&m.type_decls); }
    set
}

fn apply_intrinsic_mut_overrides(
    symbol: &str,
    params: &[almide_lang::ast::Param],
    attrs: &[almide_lang::ast::Attribute],
    return_type: &almide_lang::ast::TypeExpr,
    borrow_ref_names: &[&str],
    borrows: &mut [ParamBorrow],
) {
    if let Some(native) = crate::generated::runtime_fn_modes::runtime_param_mutability(symbol) {
        for (idx, b) in borrows.iter_mut().enumerate() {
            let is_borrow_ref = params.get(idx)
                .map(|p| borrow_ref_names.iter().any(|r| r == &p.name.as_str()))
                .unwrap_or(false);
            if !is_borrow_ref
                && native.get(idx).copied().unwrap_or(false)
                && matches!(b, ParamBorrow::Ref | ParamBorrow::RefSlice | ParamBorrow::RefStr)
            {
                *b = ParamBorrow::RefMut;
            }
        }
        return;
    }
    let has_mutating = attrs.iter().any(|a| a.name.as_str() == "mutating");
    let implicit_mut = is_unit_type_expr(return_type);
    let mut mut_indices: Vec<usize> = params.iter().enumerate()
        .filter(|(_, p)| p.is_mut)
        .map(|(i, _)| i)
        .collect();
    if (has_mutating || implicit_mut) && !mut_indices.contains(&0) {
        mut_indices.push(0);
    }
    for idx in mut_indices {
        let param_name = params.get(idx).map(|p| p.name.as_str());
        let is_borrow_ref = param_name
            .map(|n| borrow_ref_names.iter().any(|r| r == &n))
            .unwrap_or(false);
        if !is_borrow_ref {
            if let Some(b) = borrows.get_mut(idx) {
                if matches!(b, ParamBorrow::Ref | ParamBorrow::RefSlice | ParamBorrow::RefStr) {
                    *b = ParamBorrow::RefMut;
                }
            }
        }
    }
}

fn seed_intrinsic_sig_for_fn(
    params: &[almide_lang::ast::Param],
    attrs: &[almide_lang::ast::Attribute],
    return_type: &almide_lang::ast::TypeExpr,
    sigs: &mut HashMap<String, Vec<ParamBorrow>>,
) {
    use almide_lang::ast::AttrValue;
    let Some(attr) = attrs.iter().find(|a| a.name.as_str() == "intrinsic") else { return };
    let Some(first) = attr.args.first() else { return };
    let AttrValue::String { value: symbol } = &first.value else { return };
    let mut borrows: Vec<ParamBorrow> = params.iter()
        .map(|p| intrinsic_borrow_mode_from_type_expr(&p.ty))
        .collect();
    let consume_names: Vec<&str> = attrs.iter()
        .filter(|a| a.name.as_str() == "consume")
        .flat_map(|a| a.args.iter().filter_map(|arg| match &arg.value {
            AttrValue::Ident { name } => Some(name.as_str()),
            AttrValue::String { value } => Some(value.as_str()),
            _ => None,
        }))
        .collect();
    for (idx, p) in params.iter().enumerate() {
        if consume_names.iter().any(|n| n == &p.name.as_str()) {
            borrows[idx] = ParamBorrow::Own;
        }
    }
    let borrow_ref_names: Vec<&str> = attrs.iter()
        .filter(|a| a.name.as_str() == "borrow_ref")
        .flat_map(|a| a.args.iter().filter_map(|arg| match &arg.value {
            AttrValue::Ident { name } => Some(name.as_str()),
            AttrValue::String { value } => Some(value.as_str()),
            _ => None,
        }))
        .collect();
    for (idx, p) in params.iter().enumerate() {
        if borrow_ref_names.iter().any(|n| n == &p.name.as_str()) {
            borrows[idx] = ParamBorrow::Ref;
        }
    }
    apply_intrinsic_mut_overrides(symbol, params, attrs, return_type, &borrow_ref_names, &mut borrows);
    sigs.insert(symbol.clone(), borrows);
}

fn seed_codec_helper_sigs(sigs: &mut HashMap<String, Vec<ParamBorrow>>) {
    for prim in ["string", "int", "float", "bool"] {
        sigs.insert(format!("__decode_option_{prim}"), vec![ParamBorrow::Ref, ParamBorrow::Own]);
        sigs.insert(format!("__decode_default_{prim}"), vec![ParamBorrow::Ref, ParamBorrow::Own, ParamBorrow::Own]);
        sigs.insert(format!("__decode_default_list_{prim}"), vec![ParamBorrow::Ref, ParamBorrow::Own, ParamBorrow::Own]);
    }
}

fn seed_builtin_output_sigs(sigs: &mut HashMap<String, Vec<ParamBorrow>>) {
    for name in ["println", "print", "eprintln", "eprint", "panic"] {
        sigs.entry(name.to_string()).or_insert_with(|| vec![ParamBorrow::Ref]);
    }
}

pub(crate) fn seed_intrinsic_sigs(sigs: &mut HashMap<String, Vec<ParamBorrow>>) {
    use almide_lang::ast::Decl;
    for &mod_name in almide_lang::stdlib_info::BUNDLED_MODULES {
        let Some(source) = almide_lang::stdlib_info::bundled_source(mod_name) else { continue };
        let Some(parsed) = almide_lang::parse_cached(source) else { continue };
        for decl in &parsed.decls {
            let Decl::Fn { params, attrs, return_type, .. } = decl else { continue };
            seed_intrinsic_sig_for_fn(params, attrs, return_type, sigs);
        }
    }
}

fn alias_float_variant_sigs(sigs: &mut HashMap<String, Vec<ParamBorrow>>) {
    for (base, float_var) in [
        ("almide_rt_list_sort", "almide_rt_list_sort_float"),
        ("almide_rt_list_min", "almide_rt_list_min_float"),
        ("almide_rt_list_max", "almide_rt_list_max_float"),
        ("almide_rt_list_sort_by", "almide_rt_list_sort_by_float"),
    ] {
        if let Some(b) = sigs.get(base).cloned() {
            sigs.insert(float_var.to_string(), b);
        }
    }
}

fn round_borrows(func: &IrFunction, round: &Round, module: Option<&str>) -> Vec<ParamBorrow> {
    let name = func.name.to_string();
    let scope = Scope { round, module, current_fn: &name };
    let borrows = if is_derive_fn(func) { derived_value_borrows(func, &scope) } else { infer_function_borrows(func, &scope) };
    tco_owned_params(func, borrows)
}

fn infer_program_fn_borrows(program: &mut IrProgram, sigs: &mut HashMap<String, Vec<ParamBorrow>>, round: &Round) {
    for func in &mut program.functions {
        if !is_analysed_fn(func) { continue; }
        let borrows = round_borrows(func, round, None);
        sigs.insert(func.name.to_string(), borrows.clone());
        for (param, borrow) in func.params.iter_mut().zip(borrows) {
            param.borrow = borrow;
        }
    }
}

fn upsert_mirror(
    sigs: &mut HashMap<String, Vec<ParamBorrow>>,
    owners: &mut HashMap<String, String>,
    key: String,
    owner: &str,
    borrows: &[ParamBorrow],
) {
    use std::collections::hash_map::Entry;
    match sigs.entry(key) {
        Entry::Occupied(mut e) => {
            if owners.get(e.key()).is_some_and(|o| o == owner) {
                *e.get_mut() = borrows.to_vec();
            }
        }
        Entry::Vacant(e) => {
            owners.insert(e.key().clone(), owner.to_string());
            e.insert(borrows.to_vec());
        }
    }
}

fn mirror_keys(mod_name: &str, func: &IrFunction) -> Vec<(String, bool)> {
    let is_dispatch_only = func.attrs.iter().any(|a|
        matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic" | "intrinsic"));
    if is_dispatch_only {
        return Vec::new();
    }
    let origin = almide_base::names::module_ident(mod_name);
    let flat = func.name.as_str().replace('.', "_");
    let mut keys = vec![
        (format!("almide_rt_{}_{}", origin, flat), false),
        (format!("{}.{}", mod_name, func.name), false),
    ];
    if func.name.as_str().contains('.') {
        keys.push((func.name.to_string(), true));
    }
    let segs: Vec<&str> = func.name.as_str().split('.').collect();
    if segs.len() > 2 {
        let tail = format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]);
        let base = almide_base::names::strip_module_path(func.name.as_str(), &origin).map_or_else(|| flat.clone(), |r| r.replace('.', "_"));
        keys.push((format!("{}::{}", mod_name, tail), true));
        keys.push((tail, true));
        keys.push((format!("almide_rt_{}_{}", origin, base), true));
    }
    keys
}

fn infer_program_module_borrows(program: &mut IrProgram, sigs: &mut HashMap<String, Vec<ParamBorrow>>, mirror_owners: &mut HashMap<String, String>, round: &Round) {
    for module in &mut program.modules {
        let mod_name = module.name.to_string();
        for func in &mut module.functions {
            if !is_analysed_fn(func) { continue; }
            let borrows = round_borrows(func, round, Some(&mod_name));
            let owner = format!("{}::{}", mod_name, func.name);
            sigs.insert(owner.clone(), borrows.clone());
            for (key, shared) in mirror_keys(&mod_name, func) {
                if shared {
                    upsert_mirror(sigs, mirror_owners, key, &owner, &borrows);
                } else {
                    sigs.insert(key, borrows.clone());
                }
            }
            for (param, borrow) in func.params.iter_mut().zip(borrows) {
                param.borrow = borrow;
            }
        }
    }
}

/// Phase 1: infer borrow signatures for all functions by fixed-point
/// iteration. One pass is not enough because a caller's ownership needs
/// depend on the borrow signatures of its callees: round 1 handles leaf
/// functions, later rounds propagate those borrows up through their callers.
///
/// The iteration is a monotone ascent on a finite lattice — a slot only ever
/// moves `Ref` → `RefMut` → `Own` (a callee that consumes more makes its
/// callers consume more, never less), so it converges by itself and there is
/// no round cap to tune (#2186: the old cap of 6, then 64, was load-bearing
/// under the optimistic first round). What IS checked is the monotonicity
/// the argument rests on: a slot moving DOWN between rounds is an ICE, and
/// so is running past the lattice height, which is the most rounds a
/// monotone ascent can take.
pub fn infer_borrow_signatures(program: &mut IrProgram) -> HashMap<String, Vec<ParamBorrow>> {
    let mut sigs: HashMap<String, Vec<ParamBorrow>> = HashMap::new();
    let mut mirror_owners: HashMap<String, String> = HashMap::new();

    let records = seed_record_names(program);
    let variants = seed_variant_names(program);
    seed_intrinsic_sigs(&mut sigs);
    seed_builtin_output_sigs(&mut sigs);
    seed_codec_helper_sigs(&mut sigs);
    alias_float_variant_sigs(&mut sigs);
    let pending = seed_pending_user_fns(program);

    let mut iter = 0usize;
    loop {
        let snapshot = sigs.clone();
        let round = Round { snapshot: &snapshot, pending: &pending, records: &records, variants: &variants };
        infer_program_fn_borrows(program, &mut sigs, &round);
        infer_program_module_borrows(program, &mut sigs, &mut mirror_owners, &round);

        if let Some(filter) = almide_base::env::var("ALMIDE_DBG_BORROW") {
            for (k, v) in &sigs {
                if k.contains(&filter) { eprintln!("[borrow iter {iter}] {k} -> {v:?}"); }
            }
        }
        if sigs == snapshot {
            break;
        }
        assert_monotone_round(&snapshot, &sigs, iter);
        iter += 1;
    }
    sigs
}

/// Write each fused chain's source mode into its node (#2287): a chain whose
/// receiving lambdas only READ the source element — the verdict every round's
/// use walk gave `Iterable::consumed` through `chain_elements_consumed` —
/// iterates from a borrow, so `consume` becomes `false` and every later pass
/// (the clone pass, `ChainSourceBorrow`, the renderer) sees the same mode the
/// param verdict was built on. Read with the FINAL signatures: the fixed
/// point's last round saw exactly these, so the verdict cannot move.
pub fn commit_chain_source_modes(program: &mut IrProgram, sigs: &HashMap<String, Vec<ParamBorrow>>) {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    struct Commit<'a> { scope: Scope<'a> }
    impl IrMutVisitor for Commit<'_> {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            if let IrExprKind::IterChain { source, consume, steps, collector } = &mut expr.kind
                && *consume
                && is_place(source)
                && !crate::use_kind::chain_elements_consumed(&source.ty, steps, collector, &self.scope)
            {
                *consume = false;
            }
        }
    }
    fn is_place(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Var { .. } => true,
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => is_place(object),
            IrExprKind::Deref { expr } | IrExprKind::Borrow { expr, .. } | IrExprKind::Clone { expr } => is_place(expr),
            _ => false,
        }
    }
    let records = seed_record_names(program);
    let variants = seed_variant_names(program);
    let pending = HashSet::new();
    let round = Round { snapshot: sigs, pending: &pending, records: &records, variants: &variants };
    let commit_fn = |body: &mut IrExpr, module: Option<&str>, name: &str| {
        let mut c = Commit { scope: Scope { round: &round, module, current_fn: name } };
        c.visit_expr_mut(body);
    };
    for f in &mut program.functions { commit_fn(&mut f.body, None, f.name.as_str()); }
    for tl in &mut program.top_lets { commit_fn(&mut tl.value, None, ""); }
    for m in &mut program.modules {
        let module = m.name.to_string();
        for f in &mut m.functions { commit_fn(&mut f.body, Some(&module), f.name.as_str()); }
        for tl in &mut m.top_lets { commit_fn(&mut tl.value, Some(&module), ""); }
    }
}

fn borrow_rank(b: ParamBorrow) -> u8 {
    match b {
        ParamBorrow::Ref | ParamBorrow::RefSlice | ParamBorrow::RefStr => 0,
        ParamBorrow::RefMut => 1,
        ParamBorrow::Own => 2,
    }
}

fn assert_monotone_round(before: &HashMap<String, Vec<ParamBorrow>>, after: &HashMap<String, Vec<ParamBorrow>>, iter: usize) {
    let mut height = 0usize;
    for (key, now) in after {
        height += now.len() * 2;
        let Some(was) = before.get(key) else { continue };
        for (i, (w, n)) in was.iter().zip(now).enumerate() {
            assert!(
                borrow_rank(*n) >= borrow_rank(*w),
                "[ICE] borrow inference is not monotone: {key} slot {i} moved {w:?} -> {n:?} in round {iter}",
            );
        }
    }
    assert!(
        iter <= height,
        "[ICE] borrow inference did not converge within the lattice height ({height} rounds)",
    );
}

fn is_derive_fn(func: &IrFunction) -> bool {
    func.attrs.iter().any(|a| a.name.as_str() == "derived")
}

fn intrinsic_borrow_mode_from_type_expr(ty: &almide_lang::ast::TypeExpr) -> ParamBorrow {
    use almide_lang::ast::TypeExpr;
    match ty {
        TypeExpr::Simple { name } => {
            let n = name.as_str();
            match n {
                "Int" | "Int8" | "Int16" | "Int32" | "Int64"
                | "UInt8" | "UInt16" | "UInt32" | "UInt64"
                | "Float" | "Float32" | "Float64"
                | "Bool" | "Unit"
                    => ParamBorrow::Own,
                "String" => ParamBorrow::RefStr,
                // `Buf` and `Span` are `Bytes` in the runtime (#5509).
                "Bytes" | "Buf" | "Span" => ParamBorrow::Ref,
                "Value" | "Matrix" | "AlmideMatrix" => ParamBorrow::Ref,
                _ => ParamBorrow::Own,
            }
        }
        TypeExpr::Generic { name, .. } => {
            let n = name.as_str();
            match n {
                "List" => ParamBorrow::RefSlice,
                "Map" | "Set" => ParamBorrow::Ref,
                "Option" | "Result" => ParamBorrow::Own,
                "Matrix" => ParamBorrow::Ref,
                _ => ParamBorrow::Own,
            }
        }
        TypeExpr::Record { .. } | TypeExpr::Variant { .. } => ParamBorrow::Ref,
        TypeExpr::Tuple { .. } => ParamBorrow::Ref,
        _ => ParamBorrow::Own,
    }
}

fn is_unit_type_expr(ty: &almide_lang::ast::TypeExpr) -> bool {
    use almide_lang::ast::TypeExpr;
    matches!(ty, TypeExpr::Simple { name } if name.as_str() == "Unit")
}

include!("pass_borrow_inference_ownership.rs");
include!("pass_borrow_inference_call_sites.rs");
include!("pass_borrow_inference_seq_hoist.rs");
include!("pass_borrow_inference_scoped_closures.rs");

#[cfg(test)]
mod declared_mut_agrees_with_runtime {
    #[test]
    fn every_intrinsic_with_a_native_body_writes_exactly_its_declared_mut_params() {
        use almide_lang::ast::{AttrValue, Decl};
        let mut disagree = Vec::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(src) = almide_lang::stdlib_info::bundled_source(module) else { continue };
            let Some(program) = almide_lang::parse_cached(src) else { continue };
            for d in &program.decls {
                let Decl::Fn { name, params, attrs, .. } = d else { continue };
                let Some(attr) = attrs.iter().find(|a| a.name.as_str() == "intrinsic") else { continue };
                let Some(sym) = attr.args.first().and_then(|a| match &a.value {
                    AttrValue::String { value } => Some(value.clone()),
                    _ => None,
                }) else { continue };
                let Some(native) = crate::generated::runtime_fn_modes::runtime_param_mutability(&sym) else { continue };
                let declared = almide_ir::mut_args::declared_mut_positions(params, attrs);
                let runtime: Vec<usize> = native.iter().enumerate().filter(|(_, m)| **m).map(|(i, _)| i).collect();
                if declared != runtime {
                    disagree.push(format!("{module}.{name} ({sym}): declared {declared:?}, runtime &mut {runtime:?}"));
                }
            }
        }
        assert!(disagree.is_empty(), "declaration and native runtime disagree on which args are written:\n{}", disagree.join("\n"));
    }
}
