fn new_lower_ctx(
    func: &IrFunction,
    globals: &HashMap<VarId, Ty>,
    global_inits: &HashMap<VarId, IrExpr>,
    record_layouts: &RecordLayouts,
    variant_layouts: &VariantLayouts,
) -> LowerCtx {
    LowerCtx {
        globals: globals.clone(),
        global_inits: global_inits.clone(),
        fn_name: func.name.as_str().to_string(),
        record_layouts: record_layouts.clone(),
        variant_layouts: variant_layouts.clone(),
        decl_ret_is_result: matches!(
            &func.ret_ty,
            Ty::Applied(
                almide_lang::types::constructor::TypeConstructorId::Result
                    | almide_lang::types::constructor::TypeConstructorId::Option,
                _
            )
        ),
        ret_is_result_abi: matches!(
            &func.ret_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, _)
        ) || crate::lower::AUTO_WRAP_ABI_FNS
            .with(|s| s.borrow().contains(func.name.as_str())),
        decl_ret_ty_is_unit: matches!(&func.ret_ty, Ty::Unit),
        decl_ret_family: match &func.ret_ty {
            t @ Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, _) => {
                Some(crate::lower::result_family(t))
            }
            t if !matches!(
                    t,
                    Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, _)
                )
                && crate::lower::AUTO_WRAP_ABI_FNS
                    .with(|s| s.borrow().contains(func.name.as_str())) =>
            {
                if !crate::lower::is_heap_ty(t) {
                    Some(crate::lower::ResultFamily::Scalar)
                } else if crate::lower::bang_return_probe() || crate::lower::owned_tco_slots() {
                    Some(crate::lower::result_family(&Ty::result((*t).clone(), Ty::String)))
                } else {
                    None
                }
            }
            _ => None,
        },
        decl_fn_err: match &func.ret_ty {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                if a.len() == 2 =>
            {
                Some(a[1].clone())
            }
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, _) => None,
            _ => Some(Ty::String),
        },
        decl_ret_carrier: match &func.ret_ty {
            t @ Ty::Applied(
                almide_lang::types::constructor::TypeConstructorId::Result
                | almide_lang::types::constructor::TypeConstructorId::Option,
                _,
            ) => Some(t.clone()),
            t if crate::lower::AUTO_WRAP_ABI_FNS.with(|s| s.borrow().contains(func.name.as_str())) => {
                Some(Ty::result(t.clone(), Ty::String))
            }
            _ => None,
        },
        bang_dies: (func.name.as_str() == "main" && matches!(&func.ret_ty, Ty::Unit))
            || crate::native_test_harness::is_entry(func.name.as_str())
            || crate::native_test_harness::is_abort_site(func.name.as_str()),
        ..Default::default()
    }
}

/// The synthetic-Result ABI retype the lowering applies before its desugar ladder: an
/// `AUTO_WRAP_ABI_FNS` member's root body is retyped to the TRUE compiled carrier
/// `Result[<declared>, String]` (`func.ret_ty` keeps the bare sugar type). `pub` because
/// the classify count-side must apply the SAME retype before `desugar_all` —
/// desugar-before-both means BOTH: without it `desugar_loop_unwrap`'s `Result[T, String]`
/// root gate declines on the count side while the lowering fires it, and the rewrite's
/// injected owned-copy concat becomes a MIR op with no counted IR node (a false
/// `mir > ir` breach on every in-profile loop-`!` fn — the #1176 drift).
pub fn auto_wrap_abi_body(func: &IrFunction) -> Option<IrExpr> {
    if crate::lower::AUTO_WRAP_ABI_FNS.with(|s| s.borrow().contains(func.name.as_str())) {
        let result_ty = Ty::result(func.ret_ty.clone(), Ty::String);
        let mut body = IrExpr { ty: result_ty.clone(), ..func.body.clone() };
        let opt_ret = matches!(&func.ret_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, _));
        let wrap_heap = (crate::lower::bang_return_probe() || crate::lower::owned_tco_slots())
            && crate::lower::is_heap_ty(&func.ret_ty);
        if opt_ret || !has_propagation_site(&body) || wrap_heap {
            let root_is_propagation =
                matches!(&func.body.kind, IrExprKind::Unwrap { .. } | IrExprKind::Try { .. });
            let mut unstamped = func.body.clone();
            if !root_is_propagation
                && wrap_return_positions_in_ok(&mut unstamped, &func.ret_ty, &result_ty)
            {
                unstamped.ty = result_ty.clone();
                body = unstamped;
            } else {
                wrap_return_positions_in_ok(&mut body, &func.ret_ty, &result_ty);
            }
        }
        if let IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner } = &body.kind {
            if almide_base::env::flag("ALMIDE_TMPDBG") {
                eprintln!("[tmpdbg] passthrough-check fn={} inner_ty={:?} result_ty={:?} eq={}",
                    func.name.as_str(), inner.ty, result_ty, inner.ty == result_ty);
            }
            if inner.ty == result_ty {
                body = (**inner).clone();
            }
        }
        Some(body)
    } else {
        None
    }
}

fn has_propagation_site(expr: &IrExpr) -> bool {
    struct TryFinder(bool);
    impl almide_ir::visit::IrVisitor for TryFinder {
        fn visit_expr(&mut self, expr: &IrExpr) {
            if matches!(expr.kind, IrExprKind::Try { .. }) {
                self.0 = true;
            }
            if !self.0 {
                almide_ir::visit::walk_expr(self, expr);
            }
        }
    }
    let mut f = TryFinder(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut f, expr);
    f.0
}

fn wrap_return_positions_in_ok(expr: &mut IrExpr, decl_ty: &Ty, result_ty: &Ty) -> bool {
    wrap_return_positions_go(expr, decl_ty, result_ty, false)
}

fn wrap_return_positions_go(expr: &mut IrExpr, decl_ty: &Ty, result_ty: &Ty, in_branch: bool) -> bool {
    let defer_branch = in_branch && !(crate::lower::owned_tco_slots() && crate::lower::is_heap_ty(decl_ty));
    match &mut expr.kind {
        IrExprKind::Block { expr: tail, .. } => {
            let wrapped = tail
                .as_deref_mut()
                .map(|t| wrap_return_positions_go(t, decl_ty, result_ty, in_branch))
                .unwrap_or(false);
            if wrapped {
                expr.ty = result_ty.clone();
            }
            wrapped
        }
        IrExprKind::If { then, else_, .. } => {
            let a = wrap_return_positions_go(then, decl_ty, result_ty, true);
            let b = wrap_return_positions_go(else_, decl_ty, result_ty, true);
            if a || b {
                expr.ty = result_ty.clone();
            }
            a || b
        }
        IrExprKind::Match { arms, .. } => {
            let mut any = false;
            for arm in arms.iter_mut() {
                any |= wrap_return_positions_go(&mut arm.body, decl_ty, result_ty, true);
            }
            if any {
                expr.ty = result_ty.clone();
            }
            any
        }
        IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. } => false,
        IrExprKind::Call { target: CallTarget::Module { .. }, .. }
            if defer_branch || matches!(expr.ty, Ty::Unit) =>
        {
            false
        }
        IrExprKind::Call { target: CallTarget::Named { name }, .. }
            if defer_branch
                || matches!(expr.ty, Ty::Unit)
                || crate::lower::AUTO_WRAP_ABI_FNS.with(|s| s.borrow().contains(name.as_str())) =>
        {
            false
        }
        IrExprKind::Call { target: CallTarget::Computed { .. } | CallTarget::Method { .. }, .. }
        | IrExprKind::TailCall { .. } => false,
        _ => wrap_value_in_ok(expr, decl_ty, result_ty),
    }
}

fn wrap_value_in_ok(expr: &mut IrExpr, decl_ty: &Ty, result_ty: &Ty) -> bool {
    if expr.ty != *decl_ty {
        return false;
    }
    let inner = std::mem::replace(
        expr,
        IrExpr {
            kind: IrExprKind::Unit,
            ty: Ty::Unit,
            span: None,
            def_id: None,
        },
    );
    *expr = IrExpr {
        span: inner.span,
        def_id: inner.def_id,
        kind: IrExprKind::ResultOk { expr: Box::new(inner) },
        ty: result_ty.clone(),
    };
    true
}

fn lower_function_all_impl(
    func: &IrFunction,
    globals: &HashMap<VarId, Ty>,
    global_inits: &HashMap<VarId, IrExpr>,
    record_layouts: &RecordLayouts,
    variant_layouts: &VariantLayouts,
) -> Result<Vec<MirFunction>, LowerError> {
    if let Some(import_fn) = try_lower_extern_wasm(func)? {
        return Ok(vec![import_fn]);
    }
    if !func.mutated_params.is_empty() {
        return Err(LowerError::Unsupported(format!(
            "fn `{}` mutates its `mut` param(s) — the move-mode write-back \
             convention (C-132) not in this brick",
            func.name
        )));
    }
    if !crate::lower::owned_tco_slots() {
        wall_fan_map_propagating_callbacks(&func.body)?;
        wall_parts_read_past_a_write(&func.body, &func.params)?;
    }
    let mut ctx = new_lower_ctx(func, globals, global_inits, record_layouts, variant_layouts);
    let params = ctx.bind_params(&func.params)?;
    let inout_positions = crate::native_inout::positions(func.name.as_str()).unwrap_or_default();
    let inout_params: std::collections::BTreeSet<ValueId> =
        inout_positions.iter().filter_map(|&k| params.get(k)).map(|p| p.value).collect();
    for v in &inout_params {
        ctx.param_values.remove(v);
    }
    let _inout = crate::native_inout::LoweringScope::enter(
        inout_positions.iter().filter_map(|&k| func.params.get(k)).map(|p| p.var).collect(),
    );
    let owned_body;
    let func_body: &IrExpr = if let Some(b) = auto_wrap_abi_body(func) {
        owned_body = b;
        &owned_body
    } else {
        &func.body
    };
    let desugared = apply_pre_lower_desugars(func_body, &func.params);
    let func_body: &IrExpr = desugared.as_ref().unwrap_or(func_body);
    let continued = desugar_err_arm_continuations(func_body, &func.ret_ty);
    let func_body: &IrExpr = continued.as_ref().unwrap_or(func_body);
    let ok_wrapped_body;
    let func_body: &IrExpr = if let Some(result_ty) = unit_tail_result_abi_ty(func, func_body) {
        if crate::lower::owned_tco_slots() {
            ctx.decl_ret_family = Some(crate::lower::result_family(&result_ty));
            ctx.decl_ret_carrier = Some(result_ty.clone());
        }
        ok_wrapped_body = wrap_unit_body_in_ok(func_body, result_ty);
        &ok_wrapped_body
    } else {
        func_body
    };
    crate::lower::dump_desugared_ir(func.name.as_str(), func_body, variant_layouts, record_layouts);
    let pre_tco = desugar_heap_branches(func_body, variant_layouts);
    let body_ref: &IrExpr = pre_tco.as_ref().unwrap_or(func_body);
    let tco_decls = TcoDecls { fields_of: &|t| ctx.aggregate_field_tys(t), cases_of: &|t| ctx.variant_case_tys(t) };
    let tco_body = try_tco_rewrite(&ctx.fn_name, &func.params, body_ref, tco_decls);
    let final_body = tco_body.as_ref().unwrap_or(body_ref);
    ctx.cell_vars = collect_cell_vars(final_body, &ctx.globals, &func.params);
    ctx.var_read_counts = collect_var_read_counts(final_body);
    let ret = ctx.lower_body_into(final_body);
    ctx.refused_bang()?;
    let ret = ret?;
    let mut declared_caps = if func.is_effect {
        vec![
            crate::Capability::Stdout,
            crate::Capability::Entropy,
            crate::Capability::CliArgs,
            crate::Capability::FsRead,
            crate::Capability::FsWrite,
            crate::Capability::Clock,
            crate::Capability::Stdin,
            crate::Capability::Net,
            crate::Capability::Process,
            crate::Capability::Kv,
            crate::Capability::System,
        ]
    } else {
        Vec::new()
    };
    crate::native_foreign::extend_bound(&mut declared_caps, func.is_effect);
    let lifted = std::mem::take(&mut ctx.lifted);
    let heap_slot_masks = ctx.record_masks.iter().map(|(v, m)| (*v, m.clone())).collect();
    let ops = crate::native_inout::hand_back(ctx.ops, &inout_params);
    let main = MirFunction {
        name: func.name.as_str().to_string(),
        params,
        ops,
        ret,
        declared_caps,
        heap_slot_masks,
        owned_params: Default::default(),
        call_moves: Default::default(),
        inout_params,
        aggregate_blocks: ctx.aggregate_blocks.take_inner(), slot_origins: std::mem::take(&mut ctx.slot_origins),
    };
    let mut all = vec![main];
    all.extend(lifted);
    all.extend(std::mem::take(&mut ctx.synth_eq_fns));
    for f in &all {
        if let Err(reason) = crate::mir_wellformed::check_def_before_use(f) {
            return Err(LowerError::Unsupported(reason));
        }
        if let Err(reason) = crate::mir_wellformed::check_return_terminal(f) {
            return Err(LowerError::Unsupported(reason));
        }
    }
    Ok(all)
}

mod binds;
pub(crate) mod layout;
mod tail;
mod control;
mod calls;

pub(crate) use calls::{borrow_release_roots, is_inplace_mutator, place_root};


#[cfg(test)]
mod tests;

include!("drop_sources.rs");
include!("repr_sources_d.rs");
include!("newtype_erase.rs");
include!("runtime_backed_interp.rs");
include!("newtype_subst.rs");
include!("record_defaults.rs");
include!("desugar_guard.rs");
include!("desugar_guard_b.rs");
include!("desugar_guard_c.rs");
include!("desugar_main_payload.rs");
include!("cells.rs");
include!("cells_field_write.rs");
include!("inline_scalar_fns.rs");
include!("mod_p2.rs");
include!("mod_p2_b.rs");
include!("mod_p2_c.rs");
include!("mod_p3.rs");
include!("mod_p3_b.rs");
include!("mod_p3_c.rs");
include!("mod_p4.rs");
include!("mod_p4_b.rs");
include!("mod_p4_c.rs");
include!("mod_p4_f.rs");
include!("mod_p4_d.rs");
include!("mod_p4_e.rs");
include!("mod_p4_g.rs");
include!("mod_p4_h.rs");
include!("mod_p4_i.rs");
include!("mod_p5.rs");
include!("mod_p5_b.rs");
include!("desugar.rs");
include!("desugar_continue.rs");
include!("desugar_b.rs");
include!("desugar_known_ctor.rs");
include!("desugar_c.rs");
include!("desugar_call_arg_anf.rs");
include!("desugar_heap_qq_operands.rs");
include!("desugar_stmt_lists.rs");
include!("desugar_c132_bang.rs");
include!("desugar_unwrap.rs");
include!("desugar_unwrap_b.rs");
include!("desugar_nested_unwrap.rs");
include!("desugar_ctor_payload.rs");
include!("desugar_loop.rs");
include!("desugar_loop_b.rs");
include!("desugar_loop_bound_branch.rs");
include!("desugar_branch.rs");
include!("desugar_branch_b.rs");
include!("desugar_fan.rs");
include!("desugar_fan_settle.rs");
include!("desugar_match.rs");
include!("desugar_match_grouped.rs");
include!("desugar_match_b.rs");
include!("desugar_match_c.rs");
include!("desugar_match_subject.rs");
include!("synth_eq.rs");
include!("desugar_err_arm_cont.rs");
