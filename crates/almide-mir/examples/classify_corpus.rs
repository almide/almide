use almide_frontend::canonicalize;
use almide_frontend::check::Checker;
use almide_frontend::lower::lower_program;
use almide_ir::IrTypeDeclKind;
use almide_lang::lexer::Lexer;
use almide_lang::parser::Parser;
use almide_mir::certificate::{
    name_witness_string, program_cap_graph_witness,
    reachable_caps_or_tainted,
};
use almide_mir::{Capability, MirFunction, MirProgram, Op};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

const KNOWN_STDOUT_FREE_BUILTINS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "eprintln",
    "panic",
    "to_string",
    "__str_concat",
    "__list_concat",
    "option.unwrap_or_str",
];

fn count_eq_calls(
    ty: &almide_lang::types::Ty,
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
) -> usize {
    count_eq_calls_depth(ty, registry, variant_layouts, 0)
}

fn count_eq_calls_depth(
    ty: &almide_lang::types::Ty,
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
    depth: u32,
) -> usize {
    use almide_lang::types::{constructor::TypeConstructorId as TC, Ty};
    if depth > 8 {
        return 0;
    }
    if matches!(ty, Ty::String) || almide_mir::lower::is_value_ty(ty) {
        return 1;
    }
    if let Ty::Applied(TC::List, es) = ty {
        return count_eq_calls_list(es, registry, variant_layouts, depth);
    }
    if let Some(n) = count_eq_calls_map_set(ty) {
        return n;
    }
    if let Some(n) = count_eq_calls_variant(ty, registry, variant_layouts, depth) {
        return n;
    }
    count_eq_calls_compound(ty, registry, variant_layouts, depth)
}

fn count_eq_calls_list_records(
    es: &[almide_lang::types::Ty],
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
    depth: u32,
) -> Option<usize> {
    use almide_lang::types::{constructor::TypeConstructorId as TC, Ty};
    if let [Ty::Named(n, args)] = &es[..] {
        if args.is_empty()
            && !variant_layouts.by_type.contains_key(n.as_str())
            && registry.get(n.as_str()).is_some()
        {
            return Some(2 + count_eq_calls_depth(&es[0], registry, variant_layouts, depth + 1));
        }
    }
    if let [Ty::Applied(TC::Option, oa)] = &es[..] {
        if let [Ty::Named(n, args)] = &oa[..] {
            if args.is_empty()
                && !variant_layouts.by_type.contains_key(n.as_str())
                && registry.get(n.as_str()).is_some()
            {
                return Some(3 + count_eq_calls_depth(&oa[0], registry, variant_layouts, depth + 1));
            }
        }
    }
    None
}

fn count_eq_calls_list(
    es: &[almide_lang::types::Ty],
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
    depth: u32,
) -> usize {
    use almide_lang::types::{constructor::TypeConstructorId as TC, Ty};
    {
        if es.len() == 1 {
            let elem_variant = match &es[0] {
                Ty::Named(n, _) => Some(n.as_str().to_string()),
                Ty::Variant { name, .. } => Some(name.as_str().to_string()),
                Ty::Applied(TC::UserDefined(n), _) => Some(n.clone()),
                _ => None,
            };
            if let Some(n) = elem_variant {
                if variant_layouts.by_type.contains_key(&n) {
                    return almide_mir::lower::eq_helper_call_count(variant_layouts, &es[0]);
                }
            }
            if let Some(n) = count_eq_calls_list_records(es, registry, variant_layouts, depth) {
                return n;
            }
        }
        let nested_list = matches!(&es[..],
            [Ty::Applied(TC::List, inner)]
                if matches!(inner[..], [Ty::Int | Ty::Float | Ty::String]));
        let opt_scalar_elem = matches!(&es[..],
            [Ty::Applied(TC::Option, inner)]
                if matches!(inner[..], [Ty::Int | Ty::Bool | Ty::String]));
        let res_scalar_elem = matches!(&es[..],
            [Ty::Applied(TC::Result, ra)]
                if ra.len() == 2 && matches!(ra[0], Ty::Int | Ty::Bool)
                    && matches!(ra[1], Ty::String));
        return usize::from(
            es.len() == 1
                && (matches!(es[0], Ty::Int | Ty::String | Ty::Float | Ty::Bool)
                    || almide_mir::lower::is_value_ty(&es[0])
                    || nested_list
                    || opt_scalar_elem
                    || res_scalar_elem),
        );
    }
}

fn count_eq_calls_map_set(ty: &almide_lang::types::Ty) -> Option<usize> {
    use almide_lang::types::{constructor::TypeConstructorId as TC, Ty};
    if almide_mir::lower::is_map_ivh_ty(ty) || almide_mir::lower::is_map_hval_ty(ty) {
        return Some(1);
    }
    if let Ty::Applied(TC::Map, kv) = ty {
        if kv.len() == 2 && matches!(kv[0], Ty::String) && !almide_mir::lower::is_heap_ty(&kv[1]) {
            return Some(1);
        }
    }
    if let Ty::Applied(TC::Set, es) = ty {
        if es.len() == 1 && matches!(es[0], Ty::String) {
            return Some(1);
        }
    }
    almide_mir::lower::scalar_core_eq_module(ty).map(|_| 1)
}

fn count_eq_calls_variant(
    ty: &almide_lang::types::Ty,
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
    depth: u32,
) -> Option<usize> {
    use almide_lang::types::{constructor::TypeConstructorId as TC, Ty};
    let variant_name: Option<String> = match ty {
        Ty::Named(n, _) => Some(n.as_str().to_string()),
        Ty::Variant { name, .. } => Some(name.as_str().to_string()),
        Ty::Applied(TC::UserDefined(n), _) => Some(n.clone()),
        _ => None,
    };
    let name = variant_name?;
    let layout = variant_layouts.by_type.get(&name)?;
    if almide_mir::lower::variant_layout_recursive(variant_layouts, &name) {
        return Some(almide_mir::lower::eq_helper_call_count(variant_layouts, ty));
    }
    Some(
        layout
            .cases
            .iter()
            .flat_map(|c| c.fields.iter())
            .map(|(_, t)| count_eq_calls_depth(t, registry, variant_layouts, depth + 1))
            .sum(),
    )
}

fn count_eq_calls_compound(
    ty: &almide_lang::types::Ty,
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
    depth: u32,
) -> usize {
    use almide_lang::types::{constructor::TypeConstructorId as TC, Ty};
    match ty {
        Ty::Tuple(elems) => elems
            .iter()
            .map(|t| count_eq_calls_depth(t, registry, variant_layouts, depth + 1))
            .sum(),
        Ty::Record { fields } => fields
            .iter()
            .map(|(_, t)| count_eq_calls_depth(t, registry, variant_layouts, depth + 1))
            .sum(),
        Ty::Named(name, _args) => registry
            .get(name.as_str())
            .map(|(_, decl)| {
                decl.iter()
                    .map(|(_, t)| count_eq_calls_depth(t, registry, variant_layouts, depth + 1))
                    .sum()
            })
            .unwrap_or(0),
        Ty::Applied(TC::Option, oa) if oa.len() == 1 => {
            count_eq_calls_depth(&oa[0], registry, variant_layouts, depth + 1)
        }
        Ty::Applied(TC::Result, ra) if ra.len() == 2 => {
            if !almide_mir::lower::is_heap_ty(&ra[0]) && matches!(ra[1], Ty::String) {
                1
            } else {
                count_eq_calls_depth(&ra[0], registry, variant_layouts, depth + 1)
                    + count_eq_calls_depth(&ra[1], registry, variant_layouts, depth + 1)
            }
        }
        _ => 0,
    }
}

fn operator_credit(
    e: &almide_ir::IrExpr,
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
) -> usize {
    let mut n = 0;
    if matches!(
        &e.kind,
        almide_ir::IrExprKind::BinOp {
            op: almide_ir::BinOp::ConcatStr,
            ..
        }
    ) {
        n += 1;
    }
    if let almide_ir::IrExprKind::BinOp {
        op: almide_ir::BinOp::Eq | almide_ir::BinOp::Neq,
        left,
        ..
    } = &e.kind
    {
        n += count_eq_calls(&left.ty, registry, variant_layouts);
    }
    if let almide_ir::IrExprKind::BinOp {
        op:
            almide_ir::BinOp::Lt | almide_ir::BinOp::Lte | almide_ir::BinOp::Gt | almide_ir::BinOp::Gte,
        left,
        ..
    } = &e.kind
    {
        if matches!(left.ty, almide_lang::types::Ty::String) {
            n += 1;
        }
    }
    if let almide_ir::IrExprKind::Match { subject, arms } = &e.kind {
        if matches!(subject.ty, almide_lang::types::Ty::String) {
            let lit_arms = arms
                .iter()
                .filter(|a| matches!(a.pattern, almide_ir::IrPattern::Literal { .. }))
                .count();
            n += lit_arms;
        }
    }
    if let almide_ir::IrExprKind::BinOp {
        op: almide_ir::BinOp::ConcatList,
        ..
    } = &e.kind
    {
        n += 1;
    }
    if matches!(
        &e.kind,
        almide_ir::IrExprKind::BinOp {
            op: almide_ir::BinOp::PowFloat | almide_ir::BinOp::PowInt | almide_ir::BinOp::ModFloat,
            ..
        }
    ) {
        n += 1;
    }
    if let almide_ir::IrExprKind::Call { args, .. } = &e.kind {
        n += args
            .iter()
            .filter(|a| {
                matches!(&a.kind, almide_ir::IrExprKind::Range { .. })
                    && almide_mir::lower::is_heap_ty(&a.ty)
            })
            .count();
    }
    n
}

fn unwrap_or_credit(_e: &almide_ir::IrExpr) -> usize {
    0
}

fn count_ir_calls(
    body: &almide_ir::IrExpr,
    registry: &almide_mir::lower::RecordLayouts,
    variant_layouts: &almide_mir::lower::VariantLayouts,
) -> usize {
    struct CallCounter<'a> {
        n: usize,
        registry: &'a almide_mir::lower::RecordLayouts,
        variant_layouts: &'a almide_mir::lower::VariantLayouts,
    }
    impl almide_ir::visit::IrVisitor for CallCounter<'_> {
        fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
            if matches!(s.kind, almide_ir::IrStmtKind::MapInsert { .. }) {
                self.n += 1;
            }
            if matches!(&s.kind, almide_ir::IrStmtKind::IndexAssign { value, .. }
                if matches!(value.ty, almide_lang::types::Ty::String)
                    || almide_mir::lower::is_value_ty(&value.ty))
            {
                self.n += 1;
            }
            if matches!(&s.kind, almide_ir::IrStmtKind::Bind { value, .. }
                if matches!(value.kind, almide_ir::IrExprKind::Range { .. })
                    && almide_mir::lower::is_heap_ty(&value.ty))
            {
                self.n += 1;
            }
            almide_ir::visit::walk_stmt(self, s);
        }
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            use almide_ir::IrExprKind::{Call, ClosureCreate, FnRef, RuntimeCall, TailCall};
            if matches!(e.kind, Call { .. } | RuntimeCall { .. } | TailCall { .. } | FnRef { .. } | ClosureCreate { .. })
                && almide_mir::lower::identity_int_widening_call(e).is_none()
                && almide_mir::lower::float_from_int_prim_call(e).is_none()
            {
                self.n += 1;
            }
            self.n += operator_credit(e, self.registry, self.variant_layouts);
            self.n += unwrap_or_credit(e);
            if let almide_ir::IrExprKind::StringInterp { parts } = &e.kind {
                self.n += almide_mir::lower::interp_str_synthetic_call_count(parts, self.registry);
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut cc = CallCounter {
        n: 0,
        registry,
        variant_layouts,
    };
    almide_ir::visit::IrVisitor::visit_expr(&mut cc, body);
    cc.n
}

fn plus_one_events_backed(mir: &MirFunction) -> bool {
    almide_mir::certificate::plus_one_events_backed(mir)
}

enum FrontendOutcome {
    Ir(almide_ir::IrProgram),
    Rejected,
    Panicked,
}

fn dep_paths_for(path: &Path) -> Vec<(almide::project::PkgId, std::path::PathBuf)> {
    let mut dir = path.parent();
    while let Some(d) = dir {
        let toml = d.join("almide.toml");
        if toml.exists() {
            if let Ok(proj) = almide::project::parse_toml(&toml) {
                if let Ok(deps) = almide::project_fetch::fetch_all_deps(&proj) {
                    return deps
                        .into_iter()
                        .map(|fd| (fd.pkg_id, fd.source_dir))
                        .collect();
                }
            }
            return Vec::new();
        }
        dir = d.parent();
    }
    Vec::new()
}

include!("classify_corpus_parts/classify_corpus_b.rs");
include!("classify_corpus_parts/classify_corpus_c.rs");
