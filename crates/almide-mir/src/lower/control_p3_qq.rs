impl LowerCtx {
    fn lower_abort_scalar_arm(&mut self, call: &IrExpr) -> Option<ValueId> {
        self.lower_stmt_expr(call).ok()?;
        if !matches!(self.ops.last(), Some(Op::Prim {
            kind: crate::PrimKind::Die | crate::PrimKind::ProcExit, dst: None, ..
        })) { return None; }
        let dst = self.fresh_value();
        self.ops.push(Op::ConstInt { dst, value: 0 });
        Some(dst)
    }

    fn unwrap_or_value_ty(expr: &IrExpr, fallback: &IrExpr) -> Ty {
        if matches!(fallback.ty, Ty::Never) {
            expr.ty.option_inner().or_else(|| expr.ty.result_ok_ty()).unwrap_or(Ty::Never)
        } else {
            fallback.ty.clone()
        }
    }
    fn seed_result_heap_ok_drop_route(&mut self, v: ValueId, ty: &Ty) {
        if crate::lower::is_result_listval_ty(ty) {
            self.value_drops.entry(v).or_default().value_result_list = true;
        } else if crate::lower::is_value_result_ty(ty) {
            self.value_drops.entry(v).or_default().value_result = true;
        } else if crate::lower::is_list_str_result_ty(ty) {
            self.value_drops.entry(v).or_default().list_str_result = true;
            self.value_drops.entry(v).or_default().flat_elems = true;
        } else if crate::lower::is_res_map_si_ty(ty)
            || crate::lower::is_res_list_map_si_ty(ty)
        {
            let route = if crate::lower::is_res_map_si_ty(ty) {
                "res_msi"
            } else {
                "res_lmsi"
            };
            self.value_drops.entry(v).or_default().named_route = Some(route.to_string());
            self.value_drops.entry(v).or_default().flat_elems = true;
        } else {
            self.value_drops.entry(v).or_default().flat_elems = true;
        }
    }

    fn unwrap_or_declines_record_payload(&self, expr: &IrExpr) -> bool {
        if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a) = &expr.ty
        {
            if a.len() == 1 && self.record_or_anon_drop_type_name(&a[0]).is_some() {
                return true;
            }
        }
        if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a) = &expr.ty
        {
            if a.len() == 2 {
                if let Ty::Named(n, _) = &a[0] {
                    if crate::lower::canonical_record_key(&self.record_layouts, n.as_str())
                        .is_some()
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn try_lower_scalar_unwrap_or_match_first(
        &mut self,
        expr: &IrExpr,
        fallback: &IrExpr,
    ) -> Option<ValueId> {
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let synth = IrExpr {
            kind: IrExprKind::Unit,
            ty: Self::unwrap_or_value_ty(expr, fallback),
            span: expr.span.clone(),
            def_id: None,
        };
        let rewritten = if expr.ty.is_result() {
            Some(Self::unwrap_or_as_result_match(&synth, expr, fallback))
        } else if expr.ty.is_option() {
            Some(Self::unwrap_or_as_option_match(&synth, expr, fallback))
        } else {
            None
        };
        if let Some(m) = rewritten {
            if let Some(v) = self.lower_scalar_match_operand(&m) {
                crate::trace::trace("ALMIDE_DBG_QQ", || {
                    format!("[qq] match-first took {:?} ?? (scalar)", expr.ty)
                });
                return Some(v);
            }
            self.ops.truncate(ops_mark);
            self.live_heap_handles.truncate(lhh_mark);
            let m2 = m.clone();
            let out = self.speculate(|ctx| {
                let IrExprKind::Match { subject, .. } = &m2.kind else { unreachable!() };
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
                let IrExprKind::Match { arms, .. } = &m2.kind else { unreachable!() };
                let m3 = IrExpr {
                    kind: IrExprKind::Match { subject: Box::new(tv), arms: arms.clone() },
                    ty: m2.ty.clone(),
                    span: m2.span.clone(),
                    def_id: None,
                };
                ctx.lower_scalar_match_operand(&m3)
            });
            crate::trace::trace("ALMIDE_DBG_QQ", || match out {
                Some(_) => format!("[qq] match took {:?} ?? (scalar, anf)", expr.ty),
                None => format!("[qq] declined {:?} ?? (scalar)", expr.ty),
            });
            if out.is_some() {
                return out;
            }
        }
        None
    }

    fn try_lower_opt_fn_unwrap_or(
        &mut self,
        expr: &IrExpr,
        fallback: &IrExpr,
        track_result: bool,
    ) -> Option<ValueId> {
        if let IrExprKind::Lambda { params, body, .. } = &fallback.kind {
            let (params, body) = (params.clone(), body.clone());
            let out = self.speculate(|ctx| {
                use crate::PrimKind;
                let handle = match &expr.kind {
                    IrExprKind::Var { id } => ctx.value_for(*id).ok()?,
                    IrExprKind::Call { .. } => {
                        let t = almide_ir::VarId(crate::lower::desugar_var_seed());
                        ctx.lower_bind(t, &expr.ty, expr).ok()?;
                        ctx.value_for(t).ok()?
                    }
                    _ => return None,
                };
                let h = ctx.fresh_value();
                ctx.ops.push(Op::Prim {
                    kind: PrimKind::Handle,
                    dst: Some(h),
                    args: vec![handle],
                });
                let tag = ctx.load_at_offset(h, 4, PrimKind::Load { width: 4 });
                let result = ctx.fresh_value();
                ctx.ops.push(Op::IfThen { cond: tag, dst: Some(result) });
                let borrowed = ctx.load_at_offset(h, 12, PrimKind::LoadHandle);
                let owned = ctx.fresh_value();
                ctx.ops.push(Op::Dup { dst: owned, src: borrowed });
                ctx.ops.push(Op::Else { val: Some(owned) });
                let fb = ctx.lift_lambda(&params, &body, &fallback.ty)?;
                ctx.live_heap_handles.retain(|x| *x != fb);
                ctx.ops.push(Op::EndIf { val: Some(fb) });
                if track_result {
                    ctx.live_heap_handles.push(result);
                }
                ctx.closure_values.insert(result);
                Some(result)
            });
            if out.is_some() {
                return out;
            }
        }
        None
    }
}
