impl LowerCtx {

    pub(crate) fn value_for(&self, var: VarId) -> Result<ValueId, LowerError> {
        self.value_of
            .get(&var)
            .copied()
            .ok_or_else(|| LowerError::Unsupported(format!("use of unbound var {var:?}")))
    }

    fn lower_mutable_global_assign(
        &mut self,
        var: VarId,
        index: u32,
        gty: &Ty,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        use crate::PrimKind;
        if self.in_frame > 0 && self.unit_arm_depth == 0 && self.scalar_loop_depth == 0 {
            return Err(LowerError::Unsupported(format!(
                "assignment to mutable module-level var {var:?} inside a modeled (non-\
                 executable) frame — the global write is an effect the model would elide"
            )));
        }
        let in_mg_init = self.fn_name == "__mg_init";
        if !is_heap_ty(gty) {
            let src = self
                .lower_scalar_value(value)
                .or_else(|| self.try_lower_scalar_call(value, &value.ty))
                .ok_or_else(|| {
                    LowerError::Unsupported(format!(
                        "non-scalar value assigned to mutable module-level var {var:?} \
                         outside the executable subset"
                    ))
                })?;
            let addr = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: addr, value: crate::mg_slot_addr(index) as i64 });
            self.ops.push(Op::Prim {
                kind: PrimKind::Store { width: 8 },
                dst: None,
                args: vec![addr, src],
            });
            return Ok(());
        }
        let new = if owned_tco_slots() { self.lower_owned_binding(value) } else { self.lower_owned_heap_field(value) }.ok_or_else(|| {
            LowerError::Unsupported(format!(
                "heap value assigned to mutable module-level var {var:?} outside the \
                 executable subset"
            ))
        })?;
        let repr = repr_of(gty)?;
        let addr = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: addr, value: crate::mg_slot_addr(index) as i64 });
        if !in_mg_init {
            let old = self.fresh_value();
            self.ops.push(Op::CallFn {
                dst: Some(old),
                name: crate::mir_ops::MG_TAKE.to_string(),
                args: vec![crate::CallArg::Scalar(addr)],
                result: Some(repr),
            });
            self.materialized_call_arg(old, repr, gty);
            let drop_old = self.drop_op_for(old);
            self.ops.push(drop_old);
            self.live_heap_handles.retain(|v| *v != old);
        }
        let handle = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![new] });
        self.ops.push(Op::Prim {
            kind: PrimKind::Store { width: 8 },
            dst: None,
            args: vec![addr, handle],
        });
        self.ops.push(Op::Consume { v: new });
        self.live_heap_handles.retain(|v| *v != new);
        Ok(())
    }

    fn memo_global(&mut self, var: VarId, dst: ValueId) {
        if self.in_frame == 0
            && self.unit_arm_depth == 0
            && self.scalar_loop_depth == 0
            && self.open_region_depth() == 0
        {
            self.value_of.insert(var, dst);
        }
    }

    fn open_region_depth(&self) -> u32 {
        let mut depth: u32 = 0;
        for op in &self.ops {
            match op {
                Op::IfThen { .. } | Op::LoopStart => depth += 1,
                Op::EndIf { .. } | Op::LoopEnd => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        depth
    }

    pub(crate) fn value_or_global(&mut self, var: VarId) -> Result<ValueId, LowerError> {
        if let Some(&cell) = self.cell_of.get(&var) {
            return self.lower_cell_read(var, cell);
        }
        if let Some(&v) = self.value_of.get(&var) {
            return Ok(v);
        }
        if let Some((index, ty)) = crate::lower::mutable_global_info(var) {
            if let Some((pv, pval)) = self.pending_inplace_receiver {
                if pv == var {
                    self.pending_inplace_receiver = None;
                    return Ok(pval);
                }
            }
            return self.read_mutable_global_slot(index, &ty);
        }
        let ty = self
            .globals
            .get(&var)
            .cloned()
            .ok_or_else(|| LowerError::Unsupported(format!("use of unbound var {var:?}")))?;
        if is_heap_ty(&ty) {
            return self.materialize_heap_global(var, &ty);
        }
        if let Some(init) = self.global_inits.get(&var).cloned() {
            return self.materialize_scalar_global(var, &init);
        }
        if crate::lower::strict_values() {
            return Err(crate::lower::strict_const_wall("module-level global"));
        }
        let dst = self.fresh_value();
        self.ops.push(Op::Const { dst });
        self.memo_global(var, dst);
        Ok(dst)
    }

    fn read_mutable_global_slot(&mut self, index: u32, ty: &Ty) -> Result<ValueId, LowerError> {
        let addr = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: addr, value: crate::mg_slot_addr(index) as i64 });
        if is_heap_ty(ty) {
            let repr = repr_of(ty)?;
            let borrowed = self.fresh_value();
            self.ops.push(Op::Prim {
                kind: crate::PrimKind::LoadHandle,
                dst: Some(borrowed),
                args: vec![addr],
            });
            let dst = self.fresh_value();
            self.ops.push(Op::Dup { dst, src: borrowed });
            self.materialized_call_arg(dst, repr, ty);
            if crate::lower::owned_tco_slots() { self.seed_variant_read_shape(dst, ty); }
            self.materialized_aggregates.insert(dst);
            self.materialized_lists.insert(dst);
            if matches!(ty, Ty::Fn { .. }) {
                self.closure_values.insert(dst);
            }
            return Ok(dst);
        }
        let dst = self.fresh_value();
        self.ops.push(Op::Prim {
            kind: crate::PrimKind::Load { width: 8 },
            dst: Some(dst),
            args: vec![addr],
        });
        Ok(dst)
    }

    fn materialize_heap_global(&mut self, var: VarId, ty: &Ty) -> Result<ValueId, LowerError> {
        if let Some(init) = self.global_inits.get(&var).cloned() {
            if let Some(v) = self.materialize_heap_global_from_init(var, ty, &init)? {
                return Ok(v);
            }
        }
        crate::trace::trace("ALMIDE_DBG_ELEM", || {
            match self.global_inits.get(&var) {
                Some(i) => format!(
                    "[global-init] {var:?} init present, kind {}, contains_call={}\n{i:#?}",
                    crate::lower::kind_name(&i.kind),
                    crate::lower::expr_contains_call(i)
                ),
                None => format!("[global-init] {var:?} has NO global_inits entry"),
            }
        });
        let shape = match self.global_inits.get(&var) {
            Some(i) if crate::lower::expr_contains_call(i) => "a computed initializer that calls a function",
            Some(i) => match &i.kind {
                IrExprKind::List { .. } => "a list literal with a non-literal element",
                IrExprKind::BinOp { .. } => "a computed initializer over non-literal operands",
                _ => "a computed initializer",
            },
            None => "no initializer visible to this brick",
        };
        Err(LowerError::Unsupported(format!(
            "reference to a heap module-level global {var:?} cannot be faithfully \
             materialized in this brick ({shape}; only a literal, another such \
             global, or `xs + ys` over those folds — a computed init would inject \
             an uncounted call)"
        )))
    }

    fn materialize_heap_global_from_init(
        &mut self,
        var: VarId,
        ty: &Ty,
        init: &IrExpr,
    ) -> Result<Option<ValueId>, LowerError> {
        if let Some(v) = self.materialize_global_alias_let(var, init)? {
            return Ok(Some(v));
        }
        if let Some(v) = self.materialize_const_data_global(var, ty, init)? {
            return Ok(Some(v));
        }
        if let Some(v) = self.materialize_literal_list_global(var, init) {
            return Ok(Some(v));
        }
        if let Some(folded) = self.fold_pure_literal_init(init) {
            if matches!(folded.kind, IrExprKind::LitStr { .. }) {
                return self.materialize_const_data_global(var, ty, &folded);
            }
            if let Some(v) = self.materialize_literal_list_global(var, &folded) {
                return Ok(Some(v));
            }
        }
        if let Some(v) = self.materialize_record_literal_global(var, ty, init) {
            return Ok(Some(v));
        }
        if let Some(v) = self.materialize_option_ctor_global(var, ty, init) {
            return Ok(Some(v));
        }
        Ok(self.materialize_record_list_global(var, init))
    }

    fn materialize_global_alias_let(
        &mut self,
        var: VarId,
        init: &IrExpr,
    ) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Var { id: src } = &init.kind else {
            return Ok(None);
        };
        let src = *src;
        if crate::lower::is_mutable_global(src) {
            return Err(LowerError::Unsupported(format!(
                "global alias-let of a MUTABLE module-level var {src:?} (a \
                 startup snapshot) is not in this brick"
            )));
        }
        if self.globals.contains_key(&src) {
            let v = self.value_or_global(src)?;
            self.memo_global(var, v);
            return Ok(Some(v));
        }
        Ok(None)
    }

    fn materialize_const_data_global(
        &mut self,
        var: VarId,
        ty: &Ty,
        init: &IrExpr,
    ) -> Result<Option<ValueId>, LowerError> {
        let Some(const_init) = const_global_init(init) else {
            return Ok(None);
        };
        let repr = repr_of(ty)?;
        let is_int_list = matches!(const_init, crate::Init::IntList(_));
        let dst = self.fresh_value();
        self.ops.push(Op::Alloc { dst, repr, init: const_init });
        self.live_heap_handles.push(dst);
        if is_int_list {
            self.materialized_lists.insert(dst);
        }
        self.memo_global(var, dst);
        Ok(Some(dst))
    }

    fn fold_pure_literal_init(&self, init: &IrExpr) -> Option<IrExpr> {
        self.fold_pure_literal_expr(init, &mut PureLiteralFold::default())
    }

    fn fold_pure_literal_expr(&self, init: &IrExpr, fold: &mut PureLiteralFold) -> Option<IrExpr> {
        match &init.kind {
            IrExprKind::LitStr { .. } => Some(init.clone()),
            IrExprKind::List { .. } if crate::lower::is_pure_literal_list(init) => Some(init.clone()),
            IrExprKind::List { elements } if crate::lower::owned_tco_slots() => {
                let elements = elements.iter().map(|e| match &e.kind {
                    IrExprKind::Var { .. } => self.fold_pure_literal_expr(e, fold),
                    _ => Some(e.clone()),
                }).collect::<Option<Vec<_>>>()?;
                let folded = IrExpr { kind: IrExprKind::List { elements }, ty: init.ty.clone(), span: init.span, def_id: None };
                crate::lower::is_pure_literal_list(&folded).then_some(folded)
            }
            IrExprKind::Var { id } => self.fold_pure_literal_global(*id, fold),
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, left, right } => {
                let l = self.fold_pure_literal_expr(left, fold)?;
                let r = self.fold_pure_literal_expr(right, fold)?;
                let (IrExprKind::List { elements: le }, IrExprKind::List { elements: re }) = (&l.kind, &r.kind) else {
                    return None;
                };
                if le.len() + re.len() > PureLiteralFold::MAX_LIST_ELEMS {
                    return None;
                }
                let mut elements = le.clone();
                elements.extend(re.iter().cloned());
                Some(IrExpr { kind: IrExprKind::List { elements }, ty: init.ty.clone(), span: init.span, def_id: None })
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, left, right } => {
                let l = self.fold_pure_literal_expr(left, fold)?;
                let r = self.fold_pure_literal_expr(right, fold)?;
                let (IrExprKind::LitStr { value: mut text }, IrExprKind::LitStr { value: suffix }) = (l.kind, r.kind) else {
                    return None;
                };
                if text.len() + suffix.len() > PureLiteralFold::MAX_STR_BYTES {
                    return None;
                }
                text.push_str(&suffix);
                Some(IrExpr { kind: IrExprKind::LitStr { value: text }, ty: init.ty.clone(), span: init.span, def_id: None })
            }
            _ => None,
        }
    }

    fn fold_pure_literal_global(&self, id: VarId, fold: &mut PureLiteralFold) -> Option<IrExpr> {
        if crate::lower::is_mutable_global(id) {
            return None;
        }
        if let Some(done) = fold.memo.get(&id) {
            return done.clone();
        }
        if !fold.open.insert(id) {
            return None;
        }
        let src = self.global_inits.get(&id).cloned();
        let out = src.and_then(|src| self.fold_pure_literal_expr(&src, fold));
        fold.open.remove(&id);
        fold.memo.insert(id, out.clone());
        out
    }

    fn materialize_literal_list_global(
        &mut self,
        var: VarId,
        init: &IrExpr,
    ) -> Option<ValueId> {
        if !is_pure_literal_list(init) {
            return None;
        }
        let dst = self.try_lower_str_list_literal(init).or_else(|| {
            crate::lower::owned_tco_slots().then(|| self.try_lower_scalar_list_construct(init)).flatten()
        })?;
        self.live_heap_handles.push(dst);
        self.memo_global(var, dst);
        Some(dst)
    }

    fn materialize_record_literal_global(
        &mut self,
        var: VarId,
        ty: &Ty,
        init: &IrExpr,
    ) -> Option<ValueId> {
        if !matches!(init.kind, IrExprKind::Record { .. }) {
            return None;
        }
        if crate::lower::expr_contains_call(init) {
            return None;
        }
        let dst = self
            .try_lower_record_construct(init)
            .or_else(|| self.try_lower_scalar_record_construct(init))?;
        if !self.live_heap_handles.contains(&dst) {
            self.live_heap_handles.push(dst);
        }
        self.materialized_aggregates.insert(dst);
        if let Some(name) = self.record_or_anon_drop_type_name(ty) {
            self.record_masks.remove(&dst);
            self.value_drops.entry(dst).or_default().named_route = Some(name);
        }
        self.memo_global(var, dst);
        Some(dst)
    }

    fn materialize_option_ctor_global(
        &mut self,
        var: VarId,
        ty: &Ty,
        init: &IrExpr,
    ) -> Option<ValueId> {
        if !matches!(init.kind, IrExprKind::OptionSome { .. } | IrExprKind::OptionNone) {
            return None;
        }
        if crate::lower::expr_contains_call(init) {
            return None;
        }
        let dst = self.try_lower_option_ctor(init, ty)?;
        if !self.live_heap_handles.contains(&dst) {
            self.live_heap_handles.push(dst);
        }
        self.value_shapes.insert(dst, crate::lower::VariantShape::Option);
        self.memo_global(var, dst);
        Some(dst)
    }

    fn materialize_record_list_global(&mut self, var: VarId, init: &IrExpr) -> Option<ValueId> {
        if !matches!(init.kind, IrExprKind::List { .. }) {
            return None;
        }
        if crate::lower::expr_contains_call(init) {
            return None;
        }
        let dst = self.try_lower_record_list_literal(init)?;
        if !self.live_heap_handles.contains(&dst) {
            self.live_heap_handles.push(dst);
        }
        self.memo_global(var, dst);
        Some(dst)
    }

    fn materialize_scalar_global(
        &mut self,
        var: VarId,
        init: &IrExpr,
    ) -> Result<ValueId, LowerError> {
        fn init_has_call(e: &IrExpr) -> bool {
            use almide_ir::visit::{walk_expr, IrVisitor};
            struct C(bool);
            impl IrVisitor for C {
                fn visit_expr(&mut self, e: &IrExpr) {
                    if matches!(
                        e.kind,
                        IrExprKind::Call { .. }
                            | IrExprKind::TailCall { .. }
                            | IrExprKind::RuntimeCall { .. }
                    ) {
                        self.0 = true;
                    }
                    walk_expr(self, e);
                }
            }
            let mut c = C(false);
            c.visit_expr(e);
            c.0
        }
        if !init_has_call(init) {
            let mark = self.ops.len();
            if let Some(dst) = self.lower_scalar_value(init) {
                self.memo_global(var, dst);
                return Ok(dst);
            }
            self.ops.truncate(mark);
        }
        Err(LowerError::Unsupported(format!(
            "scalar module-level global {var:?} has a non-const-foldable initializer                  (a call would be uncounted; a deferred Const-0 would be silently wrong)                  not in this brick"
        )))
    }

    pub(crate) fn record_drop_type_name(&self, ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let name = match ty {
            Ty::Named(n, _) => n.as_str().to_string(),
            Ty::Applied(TypeConstructorId::UserDefined(n), _) => n.clone(),
            _ => return None,
        };
        let canonical =
            crate::lower::canonical_record_key(&self.record_layouts, &name)?.to_string();
        let (names, tys) = self.aggregate_field_tys(ty)?;
        if self.record_layouts.get(canonical.as_str()).is_some_and(|(gs, _)| !gs.is_empty()) {
            let pairs: Vec<(almide_lang::intern::Sym, Ty)> =
                names.into_iter().zip(tys.iter().cloned()).collect();
            if crate::lower::anon_record_needs_recursive_drop(&pairs) {
                return Some(crate::lower::anon_record_drop_name(&pairs));
            }
            return None;
        }
        tys.iter()
            .any(record_field_needs_recursive_drop)
            .then_some(canonical)
    }

    pub(crate) fn record_or_anon_drop_type_name(&self, ty: &Ty) -> Option<String> {
        if let Some(name) = self.record_drop_type_name(ty) {
            return Some(name);
        }
        if let Ty::Record { fields } = ty {
            if crate::lower::anon_record_needs_recursive_drop(fields) {
                return Some(crate::lower::anon_record_drop_name(fields));
            }
        }
        None
    }
}

#[derive(Default)]
struct PureLiteralFold {
    memo: std::collections::HashMap<VarId, Option<IrExpr>>,
    open: std::collections::HashSet<VarId>,
}

impl PureLiteralFold {
    const MAX_STR_BYTES: usize = 1 << 20;
    const MAX_LIST_ELEMS: usize = 1 << 16;
}

include!("mod_p3_c_drops.rs");
