struct SpecSnapshot {
    ops_len: usize,
    lhh_len: usize,
    lifted_len: usize,
    marks: [super::spec_journal::Mark; 10],
}

impl LowerCtx {
    pub(crate) fn seed_variant_value_shape(&mut self, v: ValueId, ty: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        match ty {
            Ty::Applied(TC::Option, a) if a.len() == 1 => {
                self.value_shapes.insert(v, crate::lower::VariantShape::Option);
                if is_heap_ty(&a[0]) {
                    self.value_drops.entry(v).or_default().flat_elems = true;
                }
            }
            Ty::Applied(TC::Result, a) => match crate::lower::result_family(ty) {
                crate::lower::ResultFamily::Scalar => {
                    self.value_shapes.insert(v, crate::lower::VariantShape::ResultScalar);
                    if a.len() == 2 && !is_heap_ty(&a[0]) && is_heap_ty(&a[1]) {
                        self.value_drops.entry(v).or_default().flat_elems = true;
                    }
                }
                crate::lower::ResultFamily::HeapOk => {
                    self.value_shapes.insert(v, crate::lower::VariantShape::ResultHeapOk);
                    self.seed_result_heap_ok_drop_route(v, ty);
                }
            },
            _ => {}
        }
    }

    pub(crate) fn speculate<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let snap = SpecSnapshot {
            ops_len: self.ops.len(),
            lhh_len: self.live_heap_handles.len(),
            lifted_len: self.lifted.len(),
            marks: self.open_spec_journals(),
        };
        let out = f(self);
        if out.is_none() {
            self.ops.truncate(snap.ops_len);
            self.live_heap_handles.truncate(snap.lhh_len);
            self.lifted.truncate(snap.lifted_len);
        }
        self.close_spec_journals(snap.marks, out.is_some());
        out
    }

    fn open_spec_journals(&mut self) -> [super::spec_journal::Mark; 10] {
        [
            self.value_shapes.open(),
            self.value_drops.open(),
            self.materialized_lists.open(),
            self.value_handles.open(),
            self.value_elem_lists.open(),
            self.str_value_elem_lists.open(),
            self.materialized_aggregates.open(),
            self.closure_values.open(),
            self.record_masks.open(),
            self.aggregate_blocks.open(),
        ]
    }

    fn close_spec_journals(&mut self, m: [super::spec_journal::Mark; 10], keep: bool) {
        self.value_shapes.close(m[0], keep);
        self.value_drops.close(m[1], keep);
        self.materialized_lists.close(m[2], keep);
        self.value_handles.close(m[3], keep);
        self.value_elem_lists.close(m[4], keep);
        self.str_value_elem_lists.close(m[5], keep);
        self.materialized_aggregates.close(m[6], keep);
        self.closure_values.close(m[7], keep);
        self.record_masks.close(m[8], keep);
        self.aggregate_blocks.close(m[9], keep);
    }
}

impl LowerCtx {
    pub(crate) fn try_lower_option_unwrap_or(
        &mut self,
        expr: &IrExpr,
        fallback: &IrExpr,
        track_result: bool,
    ) -> Option<ValueId> {
        if self.unwrap_or_declines_record_payload(expr) {
            return None;
        }
        let fallback_propagates =
            matches!(&fallback.kind, IrExprKind::Unwrap { .. } | IrExprKind::Try { .. });
        let value_ty = Self::unwrap_or_value_ty(expr, fallback);
        if !is_heap_ty(&value_ty) && !fallback_propagates {
            let out = self.try_lower_scalar_unwrap_or_match_first(expr, fallback);
            if out.is_some() {
                return out;
            }
        }
        if !is_heap_ty(&value_ty) || fallback_propagates {
            return None;
        }
        {
            use almide_lang::types::constructor::TypeConstructorId as TC;
            let is_opt_fn = matches!(&expr.ty,
                Ty::Applied(TC::Option, a) if a.len() == 1 && matches!(a[0], Ty::Fn { .. }));
            if is_opt_fn {
                return self.try_lower_opt_fn_unwrap_or(expr, fallback, track_result);
            }
        }
        if let Ty::Tuple(ts) = &value_ty {
            if ts.iter().any(is_heap_ty) {
                crate::trace::trace("ALMIDE_DBG_QQ", || format!("[qq] declined {:?} ?? (heap tuple payload — bind route)", expr.ty));
                return None;
            }
        }
        let synth = IrExpr {
            kind: IrExprKind::Unit,
            ty: value_ty,
            span: expr.span.clone(),
            def_id: None,
        };
        let m = if expr.ty.is_result() {
            Self::unwrap_or_as_result_match(&synth, expr, fallback)
        } else if expr.ty.is_option() {
            Self::unwrap_or_as_option_match(&synth, expr, fallback)
        } else {
            return None;
        };
        let out = self.speculate(|ctx| {
            let IrExprKind::Match { subject, arms } = &m.kind else { unreachable!() };
            if let Some(v) = ctx.try_lower_variant_value_match(subject, arms, &m.ty) {
                return Some(v);
            }
            if !matches!(subject.kind, IrExprKind::Call { .. }) {
                return None;
            }
            let t = almide_ir::VarId(crate::lower::desugar_var_seed());
            ctx.lower_bind(t, &subject.ty, subject).ok()?;
            if let Ok(tval) = ctx.value_for(t) {
                ctx.seed_variant_value_shape(tval, &subject.ty);
            }
            let tv = IrExpr {
                kind: IrExprKind::Var { id: t },
                ty: subject.ty.clone(),
                span: subject.span.clone(),
                def_id: None,
            };
            ctx.try_lower_variant_value_match(&tv, arms, &m.ty)
        });
        if let Some(v) = out {
            self.seed_variant_value_shape(v, &m.ty);
            if track_result && is_heap_ty(&m.ty) {
                self.live_heap_handles.push(v);
                if crate::lower::owned_tco_slots() {
                    self.seed_aggregate_merge(v, &m.ty);
                }
            }
        }
        crate::trace::trace("ALMIDE_DBG_QQ", || match out {
            Some(_) => format!("[qq] match took {:?} ?? (heap)", expr.ty),
            None => format!("[qq] declined {:?} ?? (heap)", expr.ty),
        });
        out
    }

    pub(crate) fn load_at_offset(&mut self, base: ValueId, offset: i64, kind: crate::PrimKind) -> ValueId {
        let off = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: off, value: offset });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: base, b: off });
        let dst = self.fresh_value();
        self.ops.push(Op::Prim { kind, dst: Some(dst), args: vec![addr] });
        dst
    }

    pub(crate) fn lower_scalar_arm(&mut self, arm: &IrExpr) -> Option<ValueId> {
        let (stmts, tail): (&[IrStmt], Option<&IrExpr>) = match &arm.kind {
            IrExprKind::Block { stmts, expr } => (stmts, expr.as_deref()),
            _ => (&[], Some(arm)),
        };
        let lhh_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.unit_arm_depth += 1;
        for stmt in stmts {
            if self.lower_stmt(stmt).is_err() {
                self.unit_arm_depth -= 1;
                self.in_frame -= 1;
                return None;
            }
        }
        let val = tail.and_then(|t| match &t.kind {
            IrExprKind::Block { .. } => self.lower_scalar_arm(t),
            IrExprKind::Call { .. } if matches!(t.ty, Ty::Never) => {
                self.lower_abort_scalar_arm(t)
            }
            IrExprKind::If { cond, then, else_ } => {
                self.try_lower_scalar_if(cond, then, else_, &t.ty)
            }
            IrExprKind::Match { subject, arms }
                if self.custom_variant_type_name(&subject.ty).is_some() =>
            {
                self.try_lower_custom_variant_match(subject, arms, &t.ty)
            }
            IrExprKind::Match { subject, arms }
                if matches!(subject.kind, IrExprKind::Tuple { .. }) =>
            {
                self.try_lower_tuple_refinement_match(subject, arms, &t.ty)
            }
            IrExprKind::Match { subject, arms } if is_variant_ty(&subject.ty) => {
                self.try_lower_variant_value_match(subject, arms, &t.ty)
            }
            IrExprKind::Match { subject, arms } => self
                .desugar_match_to_if(subject, arms, &t.ty)
                .and_then(|if_expr| match &if_expr.kind {
                    IrExprKind::If { cond, then, else_ } => {
                        self.try_lower_scalar_if(cond, then, else_, &t.ty)
                    }
                    _ => None,
                }),
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } if !is_heap_ty(&t.ty) => {
                self.lower_scalar_value(expr).or_else(|| self.try_lower_scalar_call(expr, &expr.ty))
            }
            _ => self.lower_scalar_value(t).or_else(|| self.try_lower_scalar_call(t, &t.ty)),
        });
        self.unit_arm_depth -= 1;
        self.in_frame -= 1;
        self.drop_arm_locals(lhh_mark);
        val
    }
}

