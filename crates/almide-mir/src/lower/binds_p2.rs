impl LowerCtx {
    pub(crate) fn map_named_value_drop(&self, ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::Map, a) = ty else { return None };
        if a.len() != 2 || !matches!(a[0], Ty::String) {
            return None;
        }
        let Ty::Named(n, _) = &a[1] else { return None };
        let ns = n.as_str();
        if self.variant_layouts.by_type.contains_key(ns) {
            return Some(format!("map_{}", crate::lower::drop_fn_ident(ns)));
        }
        if crate::lower::canonical_record_key(&self.record_layouts, ns).is_some()
            && self
                .aggregate_field_tys(&a[1])
                .is_some_and(|(_, tys)| tys.iter().all(|t| !is_heap_ty(t)))
        {
            return Some(format!("map_rec_{}", crate::lower::drop_fn_ident(ns)));
        }
        None
    }

    pub(crate) fn list_int_variant_drop(&self, ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::List, a) = ty else { return None };
        let [Ty::Tuple(tys)] = &a[..] else { return None };
        let [k, v] = &tys[..] else { return None };
        if is_heap_ty(k) {
            return None;
        }
        let vn = self
            .variant_layouts
            .is_rich_variant_ty(v, &|rn| {
                crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
            })
            .or_else(|| self.record_capture_name(v))?;
        Some(format!("list_int_{}", crate::lower::drop_fn_ident(&vn)))
    }

    pub(crate) fn lower_bind(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        self.lambda_bindings.remove(&var);
        if matches!(&value.kind, IrExprKind::Unwrap { .. }) {
            if self.try_lower_bind_unwrap_return(var, ty, value)? {
                return Ok(());
            }
            return Err(LowerError::Unsupported(
                "unwrap `!` bound to a let/var cannot be faithfully computed (needs early-return \
                 propagation; a Const/Opaque would be a silently wrong value) not in this brick"
                    .into(),
            ));
        }
        if crate::lower::bang_return_probe()
            && matches!(&value.kind, IrExprKind::Try { .. })
            && self.try_lower_bind_unwrap_return(var, ty, value)?
        {
            return Ok(());
        }
        if let IrExprKind::Block { stmts, expr: Some(tail) } = &value.kind {
            for stmt in stmts {
                self.lower_stmt(stmt)?;
            }
            return self.lower_bind(var, ty, tail);
        }
        if self.cell_vars.contains(&var) {
            if let Some(class) = self.cell_class_of_ctx(ty) {
                return self.lower_cell_bind(var, ty, value, class);
            }
        }
        if !is_heap_ty(ty) {
            return self.lower_bind_scalar(var, ty, value);
        }
        self.lower_bind_heap(var, ty, value)
    }

    pub(crate) fn try_lower_bind_unwrap_return(
        &mut self,
        var: VarId,
        ty: &Ty,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        if !crate::lower::bang_return_probe() && !crate::lower::owned_tco_slots() {
            return Ok(false);
        }
        if self.linearized > 0 {
            return Ok(false);
        }
        let dbg = almide_base::env::flag("ALMIDE_DBG_BANG");
        macro_rules! decline {
            ($gate:expr) => {{
                if dbg {
                    eprintln!("BANG-DECLINE {} :: {}", $gate, self.fn_name);
                }
                return Ok(false);
            }};
        }
        let (IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }) = &value.kind else {
            return Ok(false);
        };
        let adm = match self.bang_return_admission(ty, expr, dbg) {
            Ok(adm) => adm,
            Err(gate) => decline!(gate),
        };
        let mut adm = adm;
        let err_text = if !adm.callee_is_option && self.unwrap_tail_err_mismatch(expr) {
            match self.bang_err_text_admission(expr, &mut adm) {
                Some(t) => Some(t),
                None => decline!("err-mismatch"),
            }
        } else {
            None
        };
        if err_text.is_none() {
            return Ok(self.emit_bang_return_rule(var, ty, expr, &adm, None, dbg).is_some());
        }
        let fired =
            self.speculate(|ctx| ctx.emit_bang_return_rule(var, ty, expr, &adm, err_text.as_ref(), dbg));
        if fired.is_none() {
            decline!("err-text-lowering");
        }
        Ok(true)
    }

    fn emit_bang_return_rule(
        &mut self,
        var: VarId,
        ty: &Ty,
        expr: &IrExpr,
        adm: &BangAdmission,
        err_text: Option<&(VarId, Ty, IrExpr)>,
        dbg: bool,
    ) -> Option<()> {
        use crate::PrimKind;
        let BangAdmission { void_fn, callee_is_option, callee_fam, rebox, .. } = *adm;
        let attempt = self.speculate(|ctx| {
            let tmp = VarId(crate::lower::desugar_var_seed());
            ctx.lower_bind(tmp, &expr.ty, expr).ok()?;
            let v = *ctx.value_of.get(&tmp)?;
            if !ctx.live_heap_handles.contains(&v) {
                return None;
            }
            Some(v)
        });
        let Some(v) = attempt else {
            if dbg {
                eprintln!("BANG-DECLINE callee-lowering :: {}", self.fn_name);
            }
            return None;
        };
        if dbg {
            eprintln!(
                "BANG-FIRE {} :: callee_ty={:?} fam={:?} opt={} rebox={} void={}",
                self.fn_name, expr.ty, callee_fam, callee_is_option, rebox, void_fn
            );
        }
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![v] });
        let void_msg_pieces =
            if void_fn { Some(self.bang_void_msg_pieces(callee_is_option)) } else { None };
        let tag_off = if callee_is_option {
            4
        } else {
            match callee_fam {
                crate::lower::ResultFamily::Scalar => 4,
                crate::lower::ResultFamily::HeapOk => 16,
            }
        };
        let tag = self.load_at_offset(h, tag_off, PrimKind::Load { width: 4 });
        let exit_cond = if callee_is_option {
            let zero = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: zero, value: 0 });
            let is_none = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: is_none, op: crate::IntOp::Eq, a: tag, b: zero });
            is_none
        } else {
            tag
        };
        self.ops.push(Op::IfThen { cond: exit_cond, dst: None });
        self.emit_bang_exit_arm(h, v, adm, void_msg_pieces, err_text)?;
        self.ops.push(Op::EndIf { val: None });
        self.bind_bang_ok_payload(var, ty, h, adm);
        Some(())
    }

    fn lower_bind_scalar(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        if let Some(dst) = self.try_lower_scalar_call(value, ty) {
            self.value_of.insert(var, dst);
            return Ok(());
        }
        if *ty == Ty::Unit
            && matches!(value.kind, IrExprKind::Call { .. } | IrExprKind::RuntimeCall { .. })
        {
            let ops_mark = self.ops.len();
            match self.lower_stmt_expr(value) {
                Ok(()) => {
                    let dst = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst, value: 0 });
                    self.value_of.insert(var, dst);
                    return Ok(());
                }
                Err(_) => {
                    self.ops.truncate(ops_mark);
                }
            }
        }
        if self.try_lower_bind_scalar_literal(var, value) {
            return Ok(());
        }
        if self.try_lower_bind_scalar_operator_or_prim(var, value) {
            return Ok(());
        }
        if self.try_lower_bind_scalar_if_value(var, ty, value) {
            return Ok(());
        }
        if self.try_lower_bind_scalar_match(var, ty, value)? {
            return Ok(());
        }
        if self.try_lower_bind_scalar_unwrap_or(var, value)? {
            return Ok(());
        }
        if self.try_lower_bind_scalar_var_alias(var, value) {
            return Ok(());
        }
        if self.try_lower_bind_scalar_projection(var, value) {
            return Ok(());
        }
        self.lower_bind_scalar_deferred_const(var, value)
    }

    fn try_lower_bind_scalar_literal(&mut self, var: VarId, value: &IrExpr) -> bool {
        if let IrExprKind::LitInt { .. }
        | IrExprKind::LitFloat { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::Unit = &value.kind
        {
            if let Some(dst) = self.lower_scalar_value(value) {
                self.value_of.insert(var, dst);
                return true;
            }
        }
        false
    }

    fn try_lower_bind_scalar_operator_or_prim(&mut self, var: VarId, value: &IrExpr) -> bool {
        if let IrExprKind::BinOp { .. }
        | IrExprKind::UnOp { .. }
        | IrExprKind::RuntimeCall { .. } = &value.kind
        {
            let mark = self.ops.len();
            if let Some(dst) = self.lower_scalar_value(value) {
                self.value_of.insert(var, dst);
                return true;
            }
            self.ops.truncate(mark);
        }
        false
    }

    fn try_lower_bind_scalar_if_value(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> bool {
        if let IrExprKind::If { cond, then, else_ } = &value.kind {
            if let Some(dst) = self.try_lower_scalar_if(cond, then, else_, ty) {
                self.value_of.insert(var, dst);
                return true;
            }
        }
        false
    }

    fn try_lower_bind_scalar_match(
        &mut self,
        var: VarId,
        ty: &Ty,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        let IrExprKind::Match { subject, arms } = &value.kind else {
            return Ok(false);
        };
        if self.try_lower_bind_scalar_tuple_extract(var, subject, arms) {
            return Ok(true);
        }
        if let Some(dst) = self.try_lower_custom_variant_match(subject, arms, ty) {
            self.value_of.insert(var, dst);
            return Ok(true);
        }
        if self.try_lower_bind_scalar_variant_match(var, ty, subject, arms)? {
            return Ok(true);
        }
        if self.try_lower_bind_scalar_tuple_destructure_arm(var, ty, subject, arms) {
            return Ok(true);
        }
        if self.try_lower_bind_scalar_desugared_if_arm(var, ty, subject, arms) {
            return Ok(true);
        }
        Ok(false)
    }

    fn try_lower_bind_scalar_tuple_extract(
        &mut self,
        var: VarId,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> bool {
        if let Some((idx, elem_ty)) = self.tuple_extract_match_index(subject, arms) {
            if !is_heap_ty(&elem_ty) {
                let synth = Self::synth_tuple_index(subject, idx, elem_ty);
                let mark = self.ops.len();
                if let Some(dst) = self.lower_scalar_value(&synth) {
                    self.value_of.insert(var, dst);
                    return true;
                }
                self.ops.truncate(mark);
            }
        }
        false
    }

    fn try_lower_bind_scalar_variant_match(
        &mut self,
        var: VarId,
        ty: &Ty,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> Result<bool, LowerError> {
        if is_variant_ty(&subject.ty) {
            if let Some(dst) = self.try_lower_variant_value_match(subject, arms, ty) {
                self.value_of.insert(var, dst);
                return Ok(true);
            }
            return Err(LowerError::shaped(
                subject.span,
                WallShape::VariantValueMatch,
                "variant (Option/Result) match bound to a let/var outside the \
                 executable subset cannot be faithfully computed (a Const-0 would \
                 silently pick a wrong arm) not in this brick",
            ));
        }
        Ok(false)
    }

    fn try_lower_bind_scalar_tuple_destructure_arm(
        &mut self,
        var: VarId,
        ty: &Ty,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> bool {
        if matches!(subject.ty, Ty::Tuple(_))
            && arms.len() == 1
            && arms[0].guard.is_none()
            && matches!(&arms[0].pattern, almide_ir::IrPattern::Tuple { .. })
            && !is_heap_ty(ty)
        {
            let almide_ir::IrPattern::Tuple { elements } = &arms[0].pattern else {
                unreachable!("matches! above already proved this arm's pattern is Tuple")
            };
            let mark = self.ops.len();
            let lhh = self.live_heap_handles.len();
            'single_arm_tuple: {
                let Ok(Some(CallArg::Handle(subj))) = self
                    .lower_call_args(std::slice::from_ref(subject))
                    .map(|v| v.into_iter().next())
                else {
                    break 'single_arm_tuple;
                };
                if !self.try_lower_tuple_destructure(elements, subj, Some(&subject.ty)) {
                    break 'single_arm_tuple;
                }
                let Some(dst) = self.lower_scalar_value(&arms[0].body) else {
                    break 'single_arm_tuple;
                };
                self.value_of.insert(var, dst);
                return true;
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh);
        }
        false
    }

    fn try_lower_bind_scalar_desugared_if_arm(
        &mut self,
        var: VarId,
        ty: &Ty,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> bool {
        if let Some(if_expr) = self.desugar_match_to_if(subject, arms, ty) {
            let mark = self.ops.len();
            let lhh = self.live_heap_handles.len();
            if let Some(dst) = self.lower_scalar_arm(&if_expr) {
                self.value_of.insert(var, dst);
                return true;
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh);
        }
        false
    }

    fn try_lower_bind_scalar_unwrap_or(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        if let IrExprKind::UnwrapOr { expr, fallback } = &value.kind {
            if let Some(dst) = self.try_lower_option_unwrap_or(expr, fallback, true) {
                self.value_of.insert(var, dst);
                return Ok(true);
            }
            if is_variant_ty(&expr.ty) {
                return Err(LowerError::Unsupported(
                    "?? over an Option/Result operand outside the executable subset (e.g. a \
                     user-function result not tracked as materialized) cannot be faithfully \
                     computed (a Const-0 would be a wrong value) not in this brick"
                        .into(),
                ));
            }
        }
        Ok(false)
    }

    fn try_lower_bind_scalar_var_alias(&mut self, var: VarId, value: &IrExpr) -> bool {
        if let IrExprKind::Var { id } = &value.kind {
            if let Ok(src) = self.value_for(*id) {
                if !is_heap_ty(&value.ty) {
                    let dst = self.copy_scalar(src);
                    self.value_of.insert(var, dst);
                } else {
                    self.value_of.insert(var, src);
                }
                return true;
            }
        }
        false
    }

    fn copy_scalar(&mut self, src: ValueId) -> ValueId {
        let zero = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Add, a: src, b: zero });
        dst
    }

    pub(crate) fn own_scalar_slot(&mut self, v: ValueId) -> ValueId {
        if self.value_of.values().any(|named| *named == v) {
            self.copy_scalar(v)
        } else {
            v
        }
    }

    fn try_lower_bind_scalar_projection(&mut self, var: VarId, value: &IrExpr) -> bool {
        if let IrExprKind::Member { .. }
        | IrExprKind::TupleIndex { .. }
        | IrExprKind::IndexAccess { .. }
        | IrExprKind::Var { .. } = &value.kind
        {
            let mark = self.ops.len();
            if let Some(value) = self.lower_scalar_value(value) {
                let dst = self.own_scalar_slot(value);
                self.value_of.insert(var, dst);
                return true;
            }
            self.ops.truncate(mark);
        }
        false
    }

    fn lower_bind_scalar_deferred_const(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        let dst = self.fresh_value();
        self.value_of.insert(var, dst);
        if crate::lower::strict_values() {
            if almide_base::env::flag("ALMIDE_BOUNDED_DEBUG") {
                eprintln!("[bounded-debug] deferred bind var={var:?} value kind = {}",
                    match &value.kind {
                        IrExprKind::RuntimeCall { symbol, .. } => format!("RuntimeCall {}", symbol.as_str()),
                        IrExprKind::Call { .. } => "Call".to_string(),
                        other => { let d = format!("{other:?}"); d.chars().take(120).collect() },
                    });
            }
            return Err(crate::lower::strict_const_wall("binding"));
        }
        self.ops.push(Op::Const { dst });
        self.record_elided_calls(value);
        Ok(())
    }

}
