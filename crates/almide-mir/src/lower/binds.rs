use super::*;
use crate::{CallArg, Init, IntOp, Op, PrimKind, ValueId};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrPattern, VarId,
};
use almide_lang::types::Ty;

impl LowerCtx {
    pub(crate) fn lift_lambda(
        &mut self,
        params: &[(VarId, Ty)],
        body: &IrExpr,
        fn_ty: &Ty,
    ) -> Option<ValueId> {
        let mut typed_body;
        let body = if let Ty::Fn { ret, is_effect: false, .. } = fn_ty {
            if **ret != body.ty && !(body.ty.is_result() && !ret.is_result()) && !matches!(body.ty, Ty::Never) {
                typed_body = body.clone();
                typed_body.ty = (**ret).clone();
                &typed_body
            } else { body }
        } else { body };
        let captured = self.collect_lambda_captures(params, body)?;
        let layout = self.partition_capture_drop_classes(captured)?;
        let cap_vals = self.resolve_capture_values(&layout)?;
        let name = self.lower_lifted_lambda_body(params, body, &layout)?;
        let ret = match (fn_ty, &body.ty) {
            (Ty::Fn { ret, .. }, Ty::Never) => (**ret).clone(),
            _ => body.ty.clone(),
        };
        if matches!(body.ty, Ty::Never) {
            crate::lambda_sigs::record(&name, params.iter().map(|(_, t)| t.clone()).collect(), ret.clone());
        }
        let ty = Ty::Fn { params: params.iter().map(|(_, t)| t.clone()).collect(), ret: Box::new(ret), is_effect: false };
        crate::trace::trace("ALMIDE_DBG_ANF", || format!("[lift] {name} type {ty:?}"));
        let block = self.materialize_closure_block(name, &layout, cap_vals);
        self.aggregate_blocks.insert(block, crate::render_native_rec::block_key(&ty));
        Some(block)
    }

    fn collect_lambda_captures(
        &self,
        params: &[(VarId, Ty)],
        body: &IrExpr,
    ) -> Option<Vec<(VarId, Ty)>> {
        let mut bound: std::collections::HashSet<VarId> = std::collections::HashSet::new();
        for (v, _) in params {
            bound.insert(*v);
        }
        let free = almide_ir::free_vars::free_vars(body, &bound);
        let free: Vec<VarId> = free
            .into_iter()
            .filter(|v| {
                !self.globals.contains_key(v) && crate::lower::mutable_global_info(*v).is_none()
            })
            .collect();
        struct CapCollect<'a> {
            free: &'a [VarId],
            out: Vec<(VarId, Ty)>,
        }
        impl almide_ir::visit::IrVisitor for CapCollect<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                if let IrExprKind::Var { id } = &e.kind {
                    if self.free.contains(id) && !self.out.iter().any(|(v, _)| v == id) {
                        self.out.push((*id, e.ty.clone()));
                    }
                }
                almide_ir::visit::walk_expr(self, e);
            }
        }
        let mut cc = CapCollect { free: &free, out: Vec::new() };
        almide_ir::visit::IrVisitor::visit_expr(&mut cc, body);
        for v in &free {
            if !cc.out.iter().any(|(id, _)| id == v) {
                cc.out.push((*v, self.var_decl_tys.get(v)?.clone()));
            }
        }
        if free.iter().any(|v| self.cell_vars.contains(v) && !self.cell_of.contains_key(v)) {
            return None;
        }
        {
            struct MutScan<'a> {
                free: &'a [VarId],
                hit: bool,
            }
            impl almide_ir::visit::IrVisitor for MutScan<'_> {
                fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
                    match &s.kind {
                        IrStmtKind::Assign { var, .. } if self.free.contains(var) => {
                            self.hit = true;
                        }
                        IrStmtKind::IndexAssign { target, .. }
                        | IrStmtKind::FieldAssign { target, .. }
                        | IrStmtKind::MapInsert { target, .. }
                            if self.free.contains(target) =>
                        {
                            self.hit = true;
                        }
                        _ => {}
                    }
                    almide_ir::visit::walk_stmt(self, s);
                }
                fn visit_expr(&mut self, e: &IrExpr) {
                    if let Some(v) = crate::lower::inplace_mutated_receiver(e) {
                        if self.free.contains(&v) {
                            self.hit = true;
                        }
                    }
                    almide_ir::visit::walk_expr(self, e);
                }
            }
            let ms_free: Vec<VarId> =
                free.iter().copied().filter(|v| !self.cell_of.contains_key(v)).collect();
            let mut ms = MutScan { free: &ms_free, hit: false };
            almide_ir::visit::IrVisitor::visit_expr(&mut ms, body);
            if ms.hit {
                return None;
            }
        }
        Some(cc.out)
    }

    fn partition_capture_drop_classes(
        &self,
        captured: Vec<(VarId, Ty)>,
    ) -> Option<CaptureLayout> {
        use almide_lang::types::constructor::TypeConstructorId;
        let one_level_exact =
            |ty: &Ty| -> bool { matches!(ty, Ty::String) || crate::lower::is_flat_scalar_block_ty(ty) };
        let is_nested_list_str = |ty: &Ty| -> bool {
            matches!(ty, Ty::Applied(TypeConstructorId::List, a)
                if a.len() == 1 && matches!(a[0], Ty::String))
        };
        let is_nested_result_str = |ty: &Ty| -> bool {
            matches!(ty, Ty::Applied(TypeConstructorId::Result, a)
                if a.len() == 2 && matches!(a[1], Ty::String)
                    && (!is_heap_ty(&a[0]) || matches!(a[0], Ty::String)))
        };
        let mut closure_caps: Vec<(VarId, Ty)> = Vec::new();
        let mut rich_caps: Vec<(VarId, Ty)> = Vec::new();
        let mut heap_caps: Vec<(VarId, Ty)> = Vec::new();
        let mut nested_heap_caps: Vec<(VarId, Ty)> = Vec::new();
        let mut cellmap_caps: Vec<(VarId, Ty)> = Vec::new();
        let mut scalar_caps: Vec<(VarId, Ty)> = Vec::new();
        for (v, ty) in captured {
            if self.cell_of.contains_key(&v) {
                match self.cell_class_of_ctx(&ty) {
                    Some(CellClass::Scalar | CellClass::NativeOwned) => heap_caps.push((v, ty)),
                    Some(CellClass::FlatHeap) => nested_heap_caps.push((v, ty)),
                    Some(CellClass::LenOwnedSlots) => cellmap_caps.push((v, ty)),
                    Some(CellClass::Routed) => rich_caps.push((v, ty)),
                    None => {
                        crate::trace::trace("ALMIDE_DBG_ANF", || format!(
                            "[lift] {}: cell capture {v:?} class unadmitted ({ty:?})", self.fn_name));
                        return None;
                    }
                }
                continue;
            }
            if matches!(ty, Ty::Fn { .. }) {
                closure_caps.push((v, ty));
                continue;
            }
            if one_level_exact(&ty) || matches!(ty, Ty::Bytes) {
                heap_caps.push((v, ty));
                continue;
            }
            let scalar_map = matches!(&ty, Ty::Applied(TypeConstructorId::Map, a)
                if a.len() == 2 && a[0] == Ty::String && !is_heap_ty(&a[1]));
            if is_nested_list_str(&ty) || is_nested_result_str(&ty) || scalar_map {
                nested_heap_caps.push((v, ty));
                continue;
            }
            if self.rich_capture_elem_name(&ty).is_some() {
                rich_caps.push((v, ty));
                continue;
            }
            if self.record_capture_name(&ty).or_else(|| self.variant_capture_name(&ty)).is_some() {
                rich_caps.push((v, ty));
                continue;
            }
            if crate::lower::owned_tco_slots() && is_heap_ty(&ty)
                && crate::render_native_rec::checked_kind(&ty).is_some() {
                heap_caps.push((v, ty));
                continue;
            }
            if !is_heap_ty(&ty) {
                scalar_caps.push((v, ty));
                continue;
            }
            crate::trace::trace("ALMIDE_DBG_ANF", || format!(
                "[lift] {}: capture {v:?} outside the class slice ({ty:?})", self.fn_name));
            return None;
        }
        let n_closure = closure_caps.len();
        let n_rich = rich_caps.len();
        let n_heap = heap_caps.len();
        let n_nested_heap = nested_heap_caps.len();
        let n_cellmap = cellmap_caps.len();
        let captures: Vec<(VarId, Ty)> = closure_caps
            .into_iter()
            .chain(rich_caps)
            .chain(nested_heap_caps)
            .chain(heap_caps)
            .chain(cellmap_caps)
            .chain(scalar_caps)
            .collect();
        Some(CaptureLayout { captures, n_closure, n_rich, n_heap, n_nested_heap, n_cellmap })
    }

    pub(crate) fn record_capture_name(&self, ty: &Ty) -> Option<String> {
        if !matches!(ty, Ty::Named(_, args) if args.is_empty()) {
            return None;
        }
        self.record_drop_type_name(ty).filter(|n| !n.contains("anonrec"))
    }

    fn rich_capture_elem_name(&self, ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::List, a) = ty else { return None };
        if a.len() != 1 {
            return None;
        }
        let elem = &a[0];
        if !matches!(elem, Ty::Named(_, args) if args.is_empty()) {
            return None;
        }
        if let Some(vn) = self.variant_layouts.is_rich_variant_ty(elem, &|rn| {
            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
        }) {
            return Some(vn);
        }
        self.record_drop_type_name(elem)
    }

    fn lower_lifted_lambda_body(
        &mut self,
        params: &[(VarId, Ty)],
        body: &IrExpr,
        layout: &CaptureLayout,
    ) -> Option<String> {
        let name = format!("__lambda_{}_{}", self.fn_name, self.lifted.len());
        let mut sub = LowerCtx {
            globals: self.globals.clone(),
            fn_name: name.clone(),
            record_layouts: self.record_layouts.clone(),
            variant_layouts: self.variant_layouts.clone(),
            global_inits: self.global_inits.clone(),
            cell_vars: self.cell_vars.clone(),
            decl_ret_is_result: matches!(
                &body.ty,
                Ty::Applied(
                    almide_lang::types::constructor::TypeConstructorId::Result
                        | almide_lang::types::constructor::TypeConstructorId::Option,
                    _
                )
            ),
            decl_ret_family: match &body.ty {
                t @ Ty::Applied(
                    almide_lang::types::constructor::TypeConstructorId::Result,
                    _,
                ) => Some(crate::lower::result_family(t)),
                _ => None,
            },
            decl_fn_err: match &body.ty {
                Ty::Applied(
                    almide_lang::types::constructor::TypeConstructorId::Result,
                    a,
                ) if a.len() == 2 => Some(a[1].clone()),
                _ => None,
            },
            decl_ret_carrier: match &body.ty {
                t @ Ty::Applied(
                    almide_lang::types::constructor::TypeConstructorId::Result
                    | almide_lang::types::constructor::TypeConstructorId::Option,
                    _,
                ) => Some(t.clone()),
                _ => None,
            },
            bang_dies: self.bang_dies
                && !matches!(
                    &body.ty,
                    Ty::Applied(
                        almide_lang::types::constructor::TypeConstructorId::Result
                            | almide_lang::types::constructor::TypeConstructorId::Option,
                        _
                    )
                ),
            ..Default::default()
        };
        let env_pv = sub.fresh_value();
        sub.param_values.insert(env_pv);
        let mut mir_params =
            vec![crate::MirParam { value: env_pv, repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT } }];
        for (v, ty) in params {
            let pv = sub.fresh_value();
            sub.value_of.insert(*v, pv);
            if matches!(ty, Ty::Fn { .. }) {
                sub.closure_values.insert(pv);
            }
            let repr = param_repr_of(ty).ok()?;
            if repr.is_heap() {
                sub.param_values.insert(pv);
                sub.seed_variant_param(pv, ty);
            }
            mir_params.push(crate::MirParam { value: pv, repr });
        }
        for (i, (v, ty)) in layout.captures.iter().enumerate() {
            let val = sub.fresh_value();
            if i < layout.handle_slots() {
                let h = sub.fresh_value();
                sub.ops
                    .push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![env_pv] });
                let off = sub.fresh_value();
                sub.ops
                    .push(Op::ConstInt { dst: off, value: layout::slot_offset(2 + i) as i64 });
                let addr = sub.fresh_value();
                sub.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
                sub.ops.push(Op::Prim {
                    kind: PrimKind::LoadHandle,
                    dst: Some(val),
                    args: vec![addr],
                });
                sub.param_values.insert(val);
                if i < layout.n_closure {
                    sub.closure_values.insert(val);
                }
                if layout.is_rich(i) {
                    let iwh = sub.fresh_value();
                    sub.ops
                        .push(Op::Prim { kind: PrimKind::Handle, dst: Some(iwh), args: vec![val] });
                    let o20 = sub.fresh_value();
                    sub.ops.push(Op::ConstInt { dst: o20, value: 20 });
                    let laddr = sub.fresh_value();
                    sub.ops.push(Op::IntBinOp { dst: laddr, op: IntOp::Add, a: iwh, b: o20 });
                    let lv = sub.fresh_value();
                    sub.ops.push(Op::Prim {
                        kind: PrimKind::LoadHandle,
                        dst: Some(lv),
                        args: vec![laddr],
                    });
                    sub.param_values.insert(lv);
                    if self.cell_of.contains_key(v) {
                        sub.cell_of.insert(*v, lv);
                        sub.var_decl_tys.insert(*v, ty.clone());
                    } else {
                        sub.seed_variant_param(lv, ty);
                        sub.value_of.insert(*v, lv);
                    }
                    continue;
                }
                if self.cell_of.contains_key(v) {
                    sub.cell_of.insert(*v, val);
                    sub.var_decl_tys.insert(*v, ty.clone());
                    continue;
                }
            } else {
                let idx = sub.fresh_value();
                sub.ops.push(Op::ConstInt { dst: idx, value: (2 + i) as i64 });
                sub.ops.push(Op::ListGetScalar { dst: val, list: env_pv, idx });
            }
            sub.value_of.insert(*v, val);
        }
        let ret = sub.lower_body_into(body);
        self.bang_refused = self.bang_refused.or(sub.bang_refused);
        let ret = match ret {
            Ok(r) => r,
            Err(e) => {
                crate::trace::trace("ALMIDE_DBG_ANF", || format!("[lift] body lower failed for {name}: {e:?}"));
                return None;
            }
        };
        let mut nested = std::mem::take(&mut sub.lifted);
        let lifted_fn = crate::MirFunction {
            name: name.clone(),
            params: mir_params,
            ops: sub.ops,
            ret,
            declared_caps: Vec::new(),
            heap_slot_masks: sub.record_masks.iter().map(|(v, m)| (*v, m.clone())).collect(),
            owned_params: Default::default(),
            call_moves: Default::default(), inout_params: Default::default(),
            aggregate_blocks: sub.aggregate_blocks.take_inner(), slot_origins: std::mem::take(&mut sub.slot_origins),
        };
        crate::lambda_sigs::record(&name, params.iter().map(|(_, t)| t.clone()).collect(), body.ty.clone());
        crate::lambda_sigs::record_captures(&name, layout.captures.iter().enumerate().map(|(i, (v, ty))| {
            crate::lambda_sigs::Capture { ty: ty.clone(), rich: layout.is_rich(i), cell: self.cell_of.contains_key(v) }
        }).collect());
        self.lifted.push(lifted_fn);
        self.lifted.append(&mut nested);
        self.absorb_synth_eq_fns(std::mem::take(&mut sub.synth_eq_fns));
        Some(name)
    }

}

include!("binds_b.rs");

include!("binds_closure_block.rs");
