impl LowerCtx {
    fn two_level_field_cow(
        &mut self,
        object: &IrExpr,
        field: almide_lang::intern::Sym,
    ) -> Option<()> {
        let (root, path) = member_path(object);
        let IrExprKind::Var { id } = &root.kind else { return None };
        let old = self.value_for(*id).ok()?;
        let borrowed = self.param_values.contains(&old);
        if borrowed && (self.scalar_loop_depth > 0 || self.unit_arm_depth > 0) {
            return None;
        }
        if self.in_frame > 0 && self.scalar_loop_depth == 0 && self.unit_arm_depth == 0 {
            return None;
        }
        if !borrowed && !self.materialized_aggregates.contains(&old) {
            return None;
        }
        let levels = self.record_path_levels(&root.ty, &path, field)?;
        let (new, new_h) = self.copy_record_path(old, &levels);
        if self.scalar_loop_depth > 0 || self.unit_arm_depth > 0 {
            let old_drop = self.drop_op_for(old);
            self.ops.push(old_drop);
            self.ops.push(Op::SetLocal { local: old, src: new });
            self.live_heap_handles.retain(|h| *h != new);
            self.path_field_unique(new_h, &levels);
            return Some(());
        }
        self.value_of.insert(*id, new);
        self.materialized_aggregates.insert(new);
        if let Some(mask) = self.record_masks.get(&old).cloned() {
            self.record_masks.insert(new, mask);
        }
        if let Some(route) = self.value_drops.get(&old).and_then(|d| d.named_route.as_ref()).cloned() {
            self.value_drops.entry(new).or_default().named_route = Some(route);
        }
        if self.value_drops.get(&old).is_some_and(|d| d.flat_elems) {
            self.value_drops.entry(new).or_default().flat_elems = true;
        }
        if !borrowed {
            let old_drop = self.drop_op_for(old);
            self.ops.push(old_drop);
            self.live_heap_handles.retain(|h| *h != old);
        }
        self.live_heap_handles.push(new);
        self.path_field_unique(new_h, &levels);
        Some(())
    }

    fn record_path_levels(
        &self,
        root_ty: &Ty,
        path: &[almide_lang::intern::Sym],
        field: almide_lang::intern::Sym,
    ) -> Option<Vec<(Vec<Ty>, usize, Ty)>> {
        let mut levels = Vec::with_capacity(path.len() + 1);
        let mut ty = root_ty.clone();
        for f in path.iter().chain(std::iter::once(&field)) {
            let (names, tys) = self.aggregate_field_tys(&ty)?;
            let idx = names.iter().position(|n| n.as_str() == f.as_str())?;
            let child_ty = tys[idx].clone();
            levels.push((tys, idx, ty));
            ty = child_ty;
        }
        is_heap_ty(&ty).then_some(levels)
    }

    fn copy_record_path(&mut self, src: ValueId, levels: &[(Vec<Ty>, usize, Ty)]) -> (ValueId, ValueId) {
        use crate::{Init, PrimKind};
        let (tys, fidx, record_ty) = &levels[0];
        let len = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: len, value: tys.len() as i64 });
        let new = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: new,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: Init::DynList { len },
        });
        self.aggregate_blocks.insert(new, crate::render_native_rec::block_key(record_ty));
        let old_h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(old_h), args: vec![src] });
        let new_h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(new_h), args: vec![new] });
        for (i, fty) in tys.iter().enumerate() {
            let off = crate::lower::layout::slot_offset(i) as i64;
            let src_addr = self.addr_at(old_h, off);
            let dst_addr = self.addr_at(new_h, off);
            if i == *fidx && levels.len() > 1 {
                let child = self.load_handle(src_addr);
                let (copy, _) = self.copy_record_path(child, &levels[1..]);
                self.store_moved(dst_addr, copy);
            } else if is_heap_ty(fty) {
                let child = self.load_handle(src_addr);
                let owned = self.fresh_value();
                self.ops.push(Op::Dup { dst: owned, src: child });
                self.store_moved(dst_addr, owned);
            } else {
                let val = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(val), args: vec![src_addr] });
                self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![dst_addr, val] });
            }
        }
        (new, new_h)
    }

    fn path_field_unique(&mut self, root_h: ValueId, levels: &[(Vec<Ty>, usize, Ty)]) {
        let (last, inner) = levels.split_last().expect("a path has a field level");
        let mut h = root_h;
        for (_, idx, _) in inner {
            let addr = self.addr_at(h, crate::lower::layout::slot_offset(*idx) as i64);
            let child = self.load_handle(addr);
            h = self.fresh_value();
            self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(h), args: vec![child] });
        }
        self.two_level_field_unique(h, last.1);
    }

    fn load_handle(&mut self, addr: ValueId) -> ValueId {
        let child = self.fresh_value();
        self.ops.push(Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(child), args: vec![addr] });
        child
    }

    fn store_moved(&mut self, addr: ValueId, v: ValueId) {
        use crate::PrimKind;
        let handle = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![v] });
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![addr, handle] });
        self.ops.push(Op::Consume { v });
    }

    fn two_level_field_unique(&mut self, new_h: ValueId, fidx: usize) {
        use crate::PrimKind;
        let foff = crate::lower::layout::slot_offset(fidx) as i64;
        let faddr = self.addr_at(new_h, foff);
        let buf = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(buf), args: vec![faddr] });
        self.ops.push(Op::MakeUnique { v: buf });
        let faddr2 = self.addr_at(new_h, foff);
        let bh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(bh), args: vec![buf] });
        self.ops.push(Op::Prim {
            kind: PrimKind::Store { width: 8 },
            dst: None,
            args: vec![faddr2, bh],
        });
    }

    fn addr_at(&mut self, base: ValueId, off: i64) -> ValueId {
        let o = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: o, value: off });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: base, b: o });
        addr
    }

    pub(crate) fn record_elided_calls(&mut self, value: &IrExpr) {
        use almide_ir::visit::{walk_expr, IrVisitor};
        struct Collector<'a> {
            names: Vec<String>,
            registry: &'a crate::lower::RecordLayouts,
        }
        impl IrVisitor for Collector<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                match &e.kind {
                    IrExprKind::Call { target, args, .. } => {
                        if !is_higher_order(args) {
                            match target {
                                CallTarget::Named { name } => {
                                    self.names.push(name.as_str().to_string())
                                }
                                CallTarget::Module { module, func, .. }
                                    if purity::is_pure(module.as_str(), func.as_str()) =>
                                {
                                    self.names
                                        .push(format!("{}.{}", module.as_str(), func.as_str()))
                                }
                                _ => {}
                            }
                        }
                    }
                    IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. } => {
                        self.names.push("__str_concat".to_string());
                    }
                    IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, .. } => {
                        use almide_lang::types::constructor::TypeConstructorId;
                        let scalar_elem = matches!(&e.ty,
                            Ty::Applied(TypeConstructorId::List, a)
                                if a.len() == 1 && !crate::lower::is_heap_ty(&a[0]));
                        if scalar_elem {
                            self.names.push("__list_concat".to_string());
                        }
                    }
                    IrExprKind::StringInterp { parts } => {
                        for name in crate::lower::interp_synthetic_call_names(parts, self.registry) {
                            self.names.push(name);
                        }
                    }
                    _ => {}
                }
                walk_expr(self, e);
            }
        }
        let names = {
            let mut c = Collector { names: Vec::new(), registry: &self.record_layouts };
            c.visit_expr(value);
            c.names
        };
        for name in names {
            self.ops.push(Op::CallFn { dst: None, name, args: Vec::new(), result: None });
        }
    }

    fn classify_stmt_call_heap_drop(&mut self, dst: ValueId, ty: &Ty) {
        if crate::lower::is_result_listval_ty(ty) {
            self.value_drops.entry(dst).or_default().value_result_list = true;
            return;
        }
        if crate::lower::is_value_result_ty(ty) {
            self.value_drops.entry(dst).or_default().value_result = true;
            return;
        }
        if crate::lower::is_lenlist_list_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("list_lenlist".to_string());
            return;
        }
        if crate::lower::is_heap_elem_list_ty(ty) {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
    }

    pub(crate) fn lower_effect_call(&mut self, call: &IrExpr) -> Result<(), LowerError> {
        if let IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } = &call.kind {
            if crate::lower::owned_tco_slots() && (expr.ty.is_result() || expr.ty.is_option()) {
                if !self.bang_dies && self.lower_unwrap_by_return(call)?.is_some() {
                    return Ok(());
                }
                return self.lower_discarded_unwrap(expr);
            }
            return self.lower_effect_call(expr);
        }
        if let IrExprKind::RuntimeCall { symbol, args } = &call.kind {
            if let Some(func) = symbol.as_str().strip_prefix("almide_rt_prim_") {
                self.lower_prim_call(func, args)?;
                return Ok(());
            }
        }
        let (target, args) = match &call.kind {
            IrExprKind::Call { target, args, .. } => (target, args),
            IrExprKind::Unit => return Ok(()),
            other => {
                return Err(LowerError::Unsupported(format!(
                    "effect statement {} is not a call",
                    kind_name(other)
                )))
            }
        };
        let name = match target {
            CallTarget::Named { name } => name.as_str(),
            CallTarget::Module { module, func, .. } => {
                return self.lower_effect_module_call(module.as_str(), func.as_str(), args, &call.ty)
            }
            CallTarget::Method { method, .. } => {
                return Err(LowerError::Unsupported(format!(
                    "effect Method call .{} (unresolved dispatch) not in this brick",
                    method.as_str()
                )))
            }
            CallTarget::Computed { callee } => {
                return self.lower_effect_computed_call(call, callee, args)
            }
        };
        self.lower_named_effect_call(call, name, args)
    }

    fn lower_named_effect_call(
        &mut self,
        call: &IrExpr,
        name: &str,
        args: &[IrExpr],
    ) -> Result<(), LowerError> {
        match (name, args) {
            ("println", [arg]) if is_heap_ty(&arg.ty) => {
                let lowered = self.lower_call_args(std::slice::from_ref(arg))?;
                self.ops.push(Op::Call { dst: None, func: RtFn::PrintStr, args: lowered, result: None });
                Ok(())
            }
            (callee, call_args) => {
                let lowered = self.lower_call_args(call_args)?;
                if is_heap_ty(&call.ty) {
                    let dst = self.fresh_value();
                    let pr = repr_of(&call.ty)?;
                    self.ops.push(Op::CallFn {
                        dst: Some(dst),
                        name: callee.to_string(),
                        args: lowered,
                        result: Some(pr),
                    });
                    self.classify_stmt_call_heap_drop(dst, &call.ty);
                    self.live_heap_handles.push(dst);
                } else {
                    self.ops.push(Op::CallFn {
                        dst: None,
                        name: callee.to_string(),
                        args: lowered,
                        result: None,
                    });
                }
                Ok(())
            }
        }
    }

    fn lower_effect_computed_call(
        &mut self,
        call: &IrExpr,
        callee: &IrExpr,
        args: &[IrExpr],
    ) -> Result<(), LowerError> {
        if self.try_inline_unit_direct_lambda_call(callee, args) {
            return Ok(());
        }
        if self.try_lower_effect_closure_dispatch(callee, args)? {
            return Ok(());
        }
        if crate::lower::strict_values() {
            return Err(LowerError::Unsupported(
                "computed closure call outside the liftable subset cannot be \
                 faithfully executed (eliding it would drop the invocation's \
                 effects — a silently wrong value) not in this brick"
                    .into(),
            ));
        }
        self.record_elided_calls(call);
        if is_heap_ty(&call.ty) {
            let dst = self.fresh_value();
            let repr = repr_of(&call.ty)?;
            self.ops.push(Op::Alloc { dst, repr, init: Init::Opaque });
            self.live_heap_handles.push(dst);
        }
        Ok(())
    }

    fn try_inline_unit_direct_lambda_call(&mut self, callee: &IrExpr, args: &[IrExpr]) -> bool {
        'inline_lambda_call: {
            if !args.is_empty() {
                break 'inline_lambda_call;
            }
            let IrExprKind::Var { id } = &callee.kind else {
                break 'inline_lambda_call;
            };
            let id = *id;
            let Some((params, body)) = self.lambda_bindings.get(&id).cloned() else {
                break 'inline_lambda_call;
            };
            let recurses = {
                struct R {
                    id: almide_ir::VarId,
                    found: bool,
                }
                impl almide_ir::visit::IrVisitor for R {
                    fn visit_expr(&mut self, e: &IrExpr) {
                        if matches!(&e.kind, IrExprKind::Var { id } if *id == self.id) {
                            self.found = true;
                        }
                        almide_ir::visit::walk_expr(self, e);
                    }
                }
                let mut r = R { id, found: false };
                almide_ir::visit::IrVisitor::visit_expr(&mut r, &body);
                r.found
            };
            if params.is_empty() && !recurses && crate::lower::lambda_call_inlines(&body) {
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let stmt = almide_ir::IrStmt {
                    kind: almide_ir::IrStmtKind::Expr { expr: body },
                    span: None,
                };
                match self.lower_stmt(&stmt) {
                    Ok(()) => return true,
                    Err(e) => {
                        crate::trace::trace("ALMIDE_DBG_ANF", || format!(
                            "[c1-stmt-inline] body failed in {}: {e:?}", self.fn_name));
                    }
                }
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
            }
        }
        false
    }

    fn try_lower_effect_closure_dispatch(
        &mut self,
        callee: &IrExpr,
        args: &[IrExpr],
    ) -> Result<bool, LowerError> {
        if let Some(blk) = self.closure_block_of_mut(callee) {
            let mark = self.ops.len();
            let lhh = self.live_heap_handles.len();
            if let Ok(lowered) = self.lower_call_args(args) {
                let ret_ty = match &callee.ty {
                    Ty::Fn { ret, .. } => (**ret).clone(),
                    _ => Ty::Unit,
                };
                if matches!(ret_ty, Ty::Unit) {
                    self.emit_closure_call(blk, None, lowered, None);
                } else {
                    let repr = repr_of(&ret_ty)?;
                    let dst = self.fresh_value();
                    self.emit_closure_call(blk, Some(dst), lowered, Some(repr));
                    if is_heap_ty(&ret_ty) {
                        self.live_heap_handles.push(dst);
                        self.register_owned_heap_eq_drop(dst, &ret_ty);
                    }
                }
                return Ok(true);
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh);
        }
        Ok(false)
    }
}

include!("calls_p2.rs");
include!("calls_p3.rs");
include!("calls_p4.rs");
include!("calls_p4_b.rs");
include!("calls_p4_b_tail.rs");
include!("calls_p4_c.rs");

fn member_path(e: &IrExpr) -> (&IrExpr, Vec<almide_lang::intern::Sym>) {
    match &e.kind {
        IrExprKind::Member { object, field } => {
            let (root, mut path) = member_path(object);
            path.push(*field);
            (root, path)
        }
        _ => (e, Vec::new()),
    }
}
