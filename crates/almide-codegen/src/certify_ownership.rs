use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_ir::annotations::CodegenAnnotations;
use almide_lang::types::Ty;
use crate::use_kind::{Ctor, ExplicitBorrows, Site, SlotMode, Use, UseSites};

/// Every violation in `program`, one line each: the function, the variable,
/// the check and what was seen.
pub fn certify(program: &IrProgram) -> Vec<String> {
    let ann = &program.codegen_annotations;
    let records = crate::pass_borrow_inference::seed_record_names(program);
    let variants = crate::pass_borrow_inference::seed_variant_names(program);
    let mut out: Vec<String> = program.functions.iter().flat_map(|f| certify_fn(f, &program.var_table, ann, &records, &variants)).collect();
    out.extend(certify_closure_sites(program));
    out
}

fn certify_closure_sites(program: &IrProgram) -> Vec<String> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    let sigs: HashMap<String, Vec<(ParamBorrow, bool)>> = program.functions.iter()
        .map(|f| (f.name.to_string(), f.params.iter().map(|p| (p.borrow, matches!(p.ty, Ty::Fn { .. }))).collect()))
        .collect();
    struct Sites<'a> { sigs: &'a HashMap<String, Vec<(ParamBorrow, bool)>>, current: String, out: Vec<String> }
    impl IrVisitor for Sites<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind
                && let Some(params) = self.sigs.get(name.as_str())
            {
                for (i, a) in args.iter().enumerate() {
                    if let Some((ParamBorrow::Ref, true)) = params.get(i)
                        && matches!(a.kind, IrExprKind::RcWrap { .. })
                    {
                        self.out.push(format!(
                            "[C5 closure-escape] {}: argument {} of `{}` is a boxed closure at a slot the callee borrows (`&dyn Fn`) — the box is an allocation the borrowed slot exists to remove",
                            self.current, i, name
                        ));
                    }
                }
            }
            walk_expr(self, e);
        }
    }
    let mut s = Sites { sigs: &sigs, current: String::new(), out: Vec::new() };
    for f in &program.functions {
        if has_native_binding(f) { continue; }
        s.current = f.name.to_string();
        s.visit_expr(&f.body);
    }
    s.out
}

fn has_native_binding(f: &IrFunction) -> bool {
    f.extern_attrs.iter().any(|a| almide_lang::types::extern_abi::native_extern_kind(a.target.as_str()).is_some())
}

/// The violations in one function. `records` is the record-type set the
/// borrow pass admits (`is_borrow_eligible`): C4 judges a verdict only over
/// the types the pass can borrow at all — an enum, tuple or matrix param has
/// no borrowed form yet, so its `Own` is the only mode, not a wrong one.
pub fn certify_fn(f: &IrFunction, vars: &VarTable, ann: &CodegenAnnotations, records: &HashSet<String>, variants: &HashSet<String>) -> Vec<String> {
    if has_native_binding(f) { return Vec::new(); }
    let sites = UseSites::of_expr(&f.body, Site::Result, &ExplicitBorrows);
    let uses: Vec<&Use> = sites.iter().collect();
    let mut out: Vec<String> = f.params.iter().filter_map(|p| certify_param(f, p, &uses, &sites, ann, records, variants)).collect();
    out.extend(certify_last_use_clones(f, vars, ann, &uses));
    out
}

fn certify_param(f: &IrFunction, p: &IrParam, uses: &[&Use], sites: &UseSites, ann: &CodegenAnnotations, records: &HashSet<String>, variants: &HashSet<String>) -> Option<String> {
    let mine: Vec<&Use> = uses.iter().copied().filter(|u| u.var == p.var).collect();
    if p.borrow == ParamBorrow::Ref && matches!(p.ty, Ty::Fn { .. }) {
        let u = mine.iter().find(|u| {
            crate::pass_borrow_inference::fn_param_escapes(u) && !reference_passes_through(u) && u.site != Site::Reassign
        })?;
        return Some(format!(
            "[C5 closure-escape] {}: param `{}` is rendered `&dyn Fn` but its callable escapes at a {:?} position (depth {}) — the verdict is wrong for this body",
            f.name, p.name, u.site, u.depth
        ));
    }
    if !heap(&p.ty) || p.open_record.is_some() {
        return None;
    }
    let subject_reads = crate::pass_borrow_inference::is_named_in(&p.ty, variants)
        && crate::pass_borrow_inference::scrutinee_binders_borrow_only(&f.body, p.var, sites, &ann.always_clone_vars);
    match p.borrow {
        ParamBorrow::Ref | ParamBorrow::RefStr | ParamBorrow::RefSlice => {
            let u = mine.iter().find(|u| definitely_consumes(u) && !reference_passes_through(u))?;
            Some(format!(
                "[C1 borrowed-then-consumed] {}: param `{}: {:?}` is rendered {:?} but is consumed at a {:?} position (chain {:?}) — BorrowInsertion's verdict is wrong for this body",
                f.name, p.name, p.ty, p.borrow, u.site, u.chain
            ))
        }
        ParamBorrow::Own if owned_verdict_is_checkable(f, p, ann) && (crate::pass_borrow_inference::is_borrow_eligible(&p.ty, records) || crate::pass_borrow_inference::is_named_in(&p.ty, variants)) => {
            let only_cloned = !mine.is_empty() && mine.iter().all(|u| u.site == Site::Clone && u.depth == 0);
            if only_cloned || mine.iter().any(|u| justifies_ownership(u) && !(subject_reads && u.site == Site::Scrutinee)) {
                return None;
            }
            Some(format!(
                "[C4 owned-never-consumed] {}: param `{}: {:?}` is rendered owned but no occurrence moves, mutates, captures or hands it on ({} occurrence(s): {}) — every caller pays a clone the body never uses",
                f.name, p.name, p.ty, mine.len(),
                mine.iter().map(|u| format!("{:?}", u.site)).collect::<Vec<_>>().join(", ")
            ))
        }
        _ => None,
    }
}

fn certify_last_use_clones(f: &IrFunction, vars: &VarTable, ann: &CodegenAnnotations, uses: &[&Use]) -> Vec<String> {
    let owned_params: HashSet<VarId> = f.params.iter().filter(|p| p.borrow == ParamBorrow::Own && !p.is_mut).map(|p| p.var).collect();
    let let_bound = let_bound_by_value(&f.body);
    let loop_fresh = loop_fresh_union(&f.body);
    let mut out = Vec::new();
    for (i, u) in uses.iter().enumerate() {
        let loop_abstains = u.in_loop && !loop_fresh.contains(&u.var);
        if u.site != Site::Clone || u.depth > 0 || loop_abstains || u.in_chain || u.chain.is_some() {
            continue;
        }
        let v = u.var;
        let candidate = owned_params.contains(&v) || let_bound.contains(&v);
        if !candidate || clone_is_special(v, ann) || is_closure_value(&vars.get(v).ty) {
            continue;
        }
        let borrowed_in_stmt = uses.iter().any(|w| w.var == v && w.top_stmt == u.top_stmt && !std::ptr::eq(*w, *u) && matches!(
            w.site,
            Site::Borrow { .. } | Site::Arg(SlotMode::Borrow | SlotMode::Mut) | Site::Member | Site::TupleIndex
                | Site::Index | Site::MapKeyed | Site::Deref | Site::Receiver | Site::Construct(Ctor::Interp)
        ));
        if borrowed_in_stmt {
            continue;
        }
        if !uses[i + 1..].iter().any(|w| w.var == v) {
            out.push(format!(
                "[C3 clone-at-last-use] {}: `{}: {:?}` is cloned at its last occurrence — the value was owned and never used again, so the clone copies for nothing (CloneInsertion)",
                f.name, vars.get(v).name, vars.get(v).ty
            ));
        }
    }
    out
}

fn definitely_consumes(u: &Use) -> bool {
    if u.depth > 0 {
        return false;
    }
    let moving = |s: &Site| matches!(
        s,
        Site::Result | Site::Concat | Site::Arg(SlotMode::Consume)
            | Site::Callback | Site::Iterable { consumed: true } | Site::FoldInit | Site::Assigned
    ) || matches!(s, Site::Construct(c) if *c != Ctor::Interp);
    match u.chain {
        Some(c) => c.heap && moving(&c.top),
        None => moving(&u.site),
    }
}

fn reference_passes_through(u: &Use) -> bool {
    let through = |s: &Site| matches!(s, Site::Arg(SlotMode::Consume) | Site::Assigned | Site::Iterable { .. });
    match u.chain {
        Some(c) => through(&c.top),
        None => through(&u.site),
    }
}

fn justifies_ownership(u: &Use) -> bool {
    definitely_consumes(u)
        || u.depth > 0
        || u.in_mut
        || u.is_write(true)
        || matches!(
            u.site,
            Site::Scrutinee | Site::Receiver | Site::Callee | Site::Iterable { consumed: true }
                | Site::Arg(SlotMode::Mut) | Site::Borrow { mutable: true } | Site::Construct(Ctor::Interp)
        )
        || matches!(u.chain, Some(c) if c.heap && matches!(c.top, Site::Scrutinee | Site::Receiver | Site::Callee | Site::Borrow { mutable: true } | Site::Construct(Ctor::Record)))
}

fn owned_verdict_is_checkable(f: &IrFunction, p: &IrParam, ann: &CodegenAnnotations) -> bool {
    !p.is_mut
        && p.default.is_none()
        && p.attrs.is_empty()
        && !f.has_attrs_besides_effect_origin()
        && f.extern_attrs.is_empty()
        && f.export_attrs.is_empty()
        && !f.is_test
        && f.name.as_str() != "main"
        && !ann.tco_owned_params.contains(&p.var)
}

fn clone_is_special(v: VarId, ann: &CodegenAnnotations) -> bool {
    ann.shared_mut_vars.contains(&v)
        || ann.needs_cow.contains(&v)
        || ann.always_clone_vars.contains(&v)
        || ann.borrowed_loop_vars.contains(&v)
        || ann.consumed_loop_vars.contains(&v)
        || ann.range_counting_vars.contains(&v)
        || ann.tco_owned_params.contains(&v)
        || ann.globals.contains_key(&v)
        || ann.global_alias.contains_key(&v)
        || ann.is_rc_cow(&v)
}

fn let_bound_by_value(body: &IrExpr) -> HashSet<VarId> {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    struct Binds(HashSet<VarId>);
    impl IrVisitor for Binds {
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, value, .. } = &s.kind
                && !matches!(value.kind, IrExprKind::Borrow { .. })
            {
                self.0.insert(*var);
            }
            walk_stmt(self, s);
        }
        fn visit_expr(&mut self, e: &IrExpr) { walk_expr(self, e); }
    }
    let mut b = Binds(HashSet::new());
    b.visit_expr(body);
    b.0
}

fn is_closure_value(ty: &almide_lang::types::Ty) -> bool {
    matches!(ty, almide_lang::types::Ty::Fn { .. })
}

fn heap(ty: &almide_lang::types::Ty) -> bool {
    !almide_ir::top_let_storage::clone_free(ty) && !matches!(ty, almide_lang::types::Ty::Fn { .. })
}

use crate::pass_clone_loops::loop_fresh_union;

/// One function's contribution to the census.
#[derive(Default, Debug, Clone, Copy)]
pub struct CloneCensus {
    /// `Site::Clone` occurrences seen at all.
    pub clones: usize,
    /// …skipped by the `u.in_loop` arm of `certify_last_use_clones`.
    pub skipped_in_loop: usize,
    /// …of those, whose variable is a loop-FRESH binder: rebound every
    /// iteration, scope ending with it, so its last occurrence in the body
    /// is judgeable exactly as a non-loop clone is. This is the blind spot.
    pub skipped_in_loop_fresh: usize,
    /// …of those, NOT fresh: bound outside the loop, so the lexically last
    /// occurrence is not the dynamically last one. Abstention is correct here
    /// and stays.
    pub skipped_in_loop_nonfresh: usize,
}

/// Measure the `in_loop` exclusion over a whole program (#2410).
pub fn census(program: &IrProgram) -> CloneCensus {
    let mut out = CloneCensus::default();
    for f in &program.functions {
        let fresh = loop_fresh_union(&f.body);
        for u in UseSites::of_fn(f, &ExplicitBorrows).iter() {
            if u.site != Site::Clone {
                continue;
            }
            out.clones += 1;
            if !u.in_loop {
                continue;
            }
            out.skipped_in_loop += 1;
            if fresh.contains(&u.var) {
                out.skipped_in_loop_fresh += 1;
            } else {
                out.skipped_in_loop_nonfresh += 1;
            }
        }
    }
    out
}
