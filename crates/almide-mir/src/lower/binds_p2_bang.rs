#[derive(Clone, Copy)]
pub(crate) struct BangAdmission {
    void_fn: bool,
    callee_is_option: bool,
    callee_fam: crate::lower::ResultFamily,
    rebox: bool,
    rebox_repr: Option<crate::Repr>,
    rebox_str_ok: bool,
    heap_payload_class: bool,
    adt_payload: bool,
}

struct BangFnShape {
    fn_fam: Option<crate::lower::ResultFamily>,
    void_fn: bool,
    callee_is_option: bool,
    opt_fn: bool,
}

impl LowerCtx {
    fn bang_fn_shape(&self, expr: &IrExpr) -> BangFnShape {
        use almide_lang::types::constructor::TypeConstructorId;
        let fn_fam = self.decl_ret_family;
        let void_fn = fn_fam.is_none()
            && !self.ret_is_result_abi
            && self.decl_ret_ty_is_unit
            && (!crate::lower::owned_tco_slots() || self.bang_dies);
        let callee_is_option =
            matches!(&expr.ty, Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1);
        let opt_fn = self.decl_ret_is_result && self.decl_fn_err.is_none();
        BangFnShape { fn_fam, void_fn, callee_is_option, opt_fn }
    }

    fn bang_return_admission(
        &self,
        ty: &Ty,
        expr: &IrExpr,
        dbg: bool,
    ) -> Result<BangAdmission, &'static str> {
        use almide_lang::types::constructor::TypeConstructorId;
        let shape = self.bang_fn_shape(expr);
        let BangFnShape { fn_fam, void_fn, callee_is_option, opt_fn } = shape;
        if fn_fam.is_none() && !void_fn && !opt_fn {
            return Err("fn-family");
        }
        if opt_fn && !callee_is_option && !void_fn {
            return Err("result-in-option-fn");
        }
        if callee_is_option {
            if !void_fn && !opt_fn && !matches!(self.decl_fn_err, Some(Ty::String)) {
                return Err("option-fn-channel");
            }
        } else if !matches!(&expr.ty, Ty::Applied(TypeConstructorId::Result, _)) {
            return Err("callee-family");
        }
        let callee_fam = crate::lower::result_family(&expr.ty);
        let fn_fam = fn_fam.unwrap_or(callee_fam);
        let retyped = self.bang_retyped(expr, &shape)?;
        let rebox = !void_fn && !opt_fn && (callee_is_option || callee_fam != fn_fam || retyped);
        let rebox_str_ok = retyped
            && self.decl_ret_carrier.as_ref().is_some_and(|t| {
                crate::render_native_rec::scalar_carrier_kind(t) == Some(crate::render_native::NTy::ResStr)
            });
        let rebox_repr = if rebox {
            match crate::lower::repr_of(&expr.ty) {
                Ok(r) => Some(r),
                Err(_) => return Err("rebox-repr"),
            }
        } else {
            None
        };
        let (heap_payload_class, adt_payload) =
            self.bang_heap_payload_class(ty, callee_is_option, callee_fam, dbg)?;
        Ok(BangAdmission {
            void_fn,
            callee_is_option,
            callee_fam,
            rebox,
            rebox_repr,
            rebox_str_ok,
            heap_payload_class,
            adt_payload,
        })
    }

    fn bang_retyped(&self, expr: &IrExpr, shape: &BangFnShape) -> Result<bool, &'static str> {
        let retyped = crate::lower::owned_tco_slots()
            && !shape.void_fn
            && self.decl_ret_carrier.as_ref() != Some(&expr.ty);
        if !retyped {
            return Ok(false);
        }
        if shape.opt_fn {
            return Err("option-retype");
        }
        if !shape.callee_is_option && !self.decl_fn_err.as_ref().is_some_and(is_heap_ty) {
            return Err("rebox-scalar-err");
        }
        Ok(true)
    }

    fn bang_heap_payload_class(
        &self,
        ty: &Ty,
        callee_is_option: bool,
        callee_fam: crate::lower::ResultFamily,
        dbg: bool,
    ) -> Result<(bool, bool), &'static str> {
        use almide_lang::types::constructor::TypeConstructorId;
        let mut adt_payload = false;
        let heap_payload_class = if is_heap_ty(ty) {
            if !callee_is_option && callee_fam != crate::lower::ResultFamily::HeapOk {
                return Err("heap-payload-scalar-carrier");
            }
            if matches!(ty, Ty::String)
                || crate::lower::is_heap_elem_list_ty(ty)
                || matches!(
                    ty,
                    Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, _)
                )
            {
                true
            } else if matches!(ty, Ty::Named(n, a)
                    if a.is_empty() && self.variant_layouts.by_type.contains_key(n.as_str()))
                || self.aggregate_field_tys(ty).is_some_and(|(_, tys)| {
                    self.record_or_anon_drop_type_name(ty).is_some()
                        || tys.iter().all(|f| !is_heap_ty(f))
                })
                || crate::lower::is_value_ty(ty)
                || matches!(ty, Ty::Applied(TypeConstructorId::Map, a)
                    if a.len() == 2 && matches!(a[0], Ty::String) && !is_heap_ty(&a[1]))
                || matches!(ty, Ty::Applied(TypeConstructorId::List | TypeConstructorId::Set, a)
                    if a.len() == 1 && !is_heap_ty(&a[0]))
                || matches!(ty, Ty::Bytes)
                || matches!(ty, Ty::Tuple(ts)
                    if ts.iter().all(|f| !is_heap_ty(f) || matches!(f, Ty::String)))
                || (crate::lower::owned_tco_slots() && matches!(ty, Ty::Tuple(_)) && self.bang_tuple_slots_typed(ty))
            {
                adt_payload = true;
                true
            } else {
                if dbg {
                    eprintln!("BANG-PAYLOAD-TY {:?} :: {}", ty, self.fn_name);
                }
                return Err("heap-payload-class");
            }
        } else {
            false
        };
        Ok((heap_payload_class, adt_payload))
    }

    fn bang_tuple_slots_typed(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        match ty {
            Ty::Tuple(ts) => ts.iter().all(|f| !is_heap_ty(f) || self.bang_tuple_slots_typed(f)),
            Ty::String => true,
            Ty::Named(n, a) => {
                a.is_empty()
                    && (self.variant_layouts.by_type.contains_key(n.as_str()) || self.aggregate_field_tys(ty).is_some())
            }
            Ty::Applied(TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Option, a) => {
                a.iter().all(|f| !is_heap_ty(f) || self.bang_tuple_slots_typed(f))
            }
            _ => false,
        }
    }

    pub(crate) fn lower_unwrap_by_return(&mut self, bang: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if !crate::lower::owned_tco_slots() || !matches!(&bang.kind, IrExprKind::Unwrap { .. }) {
            return Ok(None);
        }
        let tmp = VarId(crate::lower::desugar_var_seed());
        if !self.try_lower_bind_unwrap_return(tmp, &bang.ty, bang)? {
            return Ok(None);
        }
        Ok(self.value_of.get(&tmp).copied())
    }

    fn bang_void_msg_pieces(&mut self, callee_is_option: bool) -> (ValueId, Option<ValueId>) {
        if callee_is_option {
            let msg = self.fresh_value();
            self.ops.push(Op::Alloc {
                dst: msg,
                repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                init: crate::Init::Str("Error: none\n".into()),
            });
            self.live_heap_handles.push(msg);
            (msg, None)
        } else {
            let pre = self.fresh_value();
            self.ops.push(Op::Alloc {
                dst: pre,
                repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                init: crate::Init::Str("Error: ".into()),
            });
            self.live_heap_handles.push(pre);
            let nl = self.fresh_value();
            self.ops.push(Op::Alloc {
                dst: nl,
                repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                init: crate::Init::Str("\n".into()),
            });
            self.live_heap_handles.push(nl);
            (pre, Some(nl))
        }
    }

    fn emit_bang_exit_arm(
        &mut self,
        h: ValueId,
        v: ValueId,
        adm: &BangAdmission,
        void_msg_pieces: Option<(ValueId, Option<ValueId>)>,
        err_text: Option<&(VarId, Ty, IrExpr)>,
    ) -> Option<()> {
        use crate::PrimKind;
        let BangAdmission { void_fn, callee_is_option, rebox_repr, .. } = *adm;
        let text = if let Some((evar, err_ty, conv)) = err_text {
            Some(self.bang_err_text_value(h, *evar, err_ty, conv)?)
        } else {
            None
        };
        if void_fn {
            let (line, balance) = match void_msg_pieces {
                Some((msg, None)) => (msg, Vec::new()),
                Some((pre, Some(nl))) => {
                    let eb = self.load_at_offset(h, 12, PrimKind::LoadHandle);
                    let t1 = self.fresh_value();
                    self.ops.push(Op::CallFn {
                        dst: Some(t1),
                        name: "__str_concat".to_string(),
                        args: vec![crate::CallArg::Handle(pre), crate::CallArg::Handle(eb)],
                        result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }),
                    });
                    let t2 = self.fresh_value();
                    self.ops.push(Op::CallFn {
                        dst: Some(t2),
                        name: "__str_concat".to_string(),
                        args: vec![crate::CallArg::Handle(t1), crate::CallArg::Handle(nl)],
                        result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }),
                    });
                    (t2, vec![t1, t2])
                }
                None => unreachable!("void_fn set but no message pieces"),
            };
            let mh = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(mh), args: vec![line] });
            self.ops.push(Op::Prim { kind: PrimKind::Die, dst: None, args: vec![mh] });
            for t in balance {
                self.ops.push(Op::Drop { v: t });
            }
        } else if let Some(repr) = rebox_repr {
            let e_dup = if let Some(t) = text {
                t
            } else if callee_is_option {
                let msg = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: msg,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init: crate::Init::Str("none".into()),
                });
                msg
            } else {
                let eb = self.load_at_offset(h, 12, PrimKind::LoadHandle);
                let e_dup = self.fresh_value();
                self.ops.push(Op::Dup { dst: e_dup, src: eb });
                e_dup
            };
            let live: Vec<ValueId> = self.live_heap_handles.clone();
            for other in live {
                if other != v {
                    let op = self.drop_op_for(other);
                    self.ops.push(op);
                }
            }
            let vop = self.drop_op_for(v);
            self.ops.push(vop);
            let new = if adm.rebox_str_ok {
                self.materialize_result_str(e_dup, repr, true, false)
            } else {
                self.materialize_result_err_str(e_dup, repr)
            };
            self.ops.push(Op::Return { val: Some(new) });
        } else {
            let live: Vec<ValueId> = self.live_heap_handles.clone();
            for other in live {
                if other != v {
                    let op = self.drop_op_for(other);
                    self.ops.push(op);
                }
            }
            self.ops.push(Op::Return { val: Some(v) });
        }
        Some(())
    }

    fn bang_err_text_admission(&self, expr: &IrExpr, adm: &mut BangAdmission) -> Option<(VarId, Ty, IrExpr)> {
        if self.decl_fn_err != Some(Ty::String) || adm.void_fn {
            return None;
        }
        let err_ty = expr.ty.result_err_ty()?;
        if !is_heap_ty(&err_ty) {
            return None;
        }
        let evar = VarId(crate::lower::desugar_var_seed());
        let conv = super::let_unwrap_err_payload(expr, evar, &err_ty, &Ty::String)?;
        if adm.rebox_repr.is_none() {
            adm.rebox_repr = Some(crate::lower::repr_of(&expr.ty).ok()?);
            adm.rebox = true;
        }
        Some((evar, err_ty, conv))
    }

    fn bang_err_text_value(&mut self, h: ValueId, evar: VarId, err_ty: &Ty, conv: &IrExpr) -> Option<ValueId> {
        use crate::PrimKind;
        let eb = self.load_at_offset(h, 12, PrimKind::LoadHandle);
        self.param_values.insert(eb);
        self.seed_call_named_heap_read_shape(eb, err_ty);
        self.seed_variant_value_shape(eb, err_ty);
        self.value_of.insert(evar, eb);
        let before = self.live_heap_handles.clone();
        let tvar = VarId(crate::lower::desugar_var_seed());
        self.lower_bind(tvar, &Ty::String, conv).ok()?;
        let s = *self.value_of.get(&tvar)?;
        let fresh: Vec<ValueId> =
            self.live_heap_handles.iter().copied().filter(|x| !before.contains(x)).collect();
        if fresh != [s] {
            return None;
        }
        self.live_heap_handles = before;
        Some(s)
    }

    fn bind_bang_ok_payload(&mut self, var: VarId, ty: &Ty, h: ValueId, adm: &BangAdmission) {
        use crate::PrimKind;
        let BangAdmission { heap_payload_class, adt_payload, .. } = *adm;
        if matches!(ty, Ty::Unit) {
            let d = self.fresh_value();
            if crate::lower::owned_tco_slots() {
                self.ops.push(Op::ConstInt { dst: d, value: 0 });
            } else {
                self.ops.push(Op::Const { dst: d });
            }
            self.value_of.insert(var, d);
        } else if heap_payload_class {
            let borrowed = self.load_at_offset(h, 12, PrimKind::LoadHandle);
            let payload = self.fresh_value();
            self.ops.push(Op::Dup { dst: payload, src: borrowed });
            self.live_heap_handles.push(payload);
            self.seed_call_named_heap_drop_route(payload, ty);
            self.seed_call_named_heap_read_shape(payload, ty);
            self.seed_variant_value_shape(payload, ty);
            if adt_payload {
                if let Ty::Named(n, args) = ty {
                    if args.is_empty()
                        && self.variant_layouts.needs_recursive_drop(n.as_str(), &|rn| {
                            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
                        })
                    {
                        self.value_drops.entry(payload).or_default().named_route =
                            Some(n.as_str().to_string());
                    }
                }
            }
            self.value_of.insert(var, payload);
        } else {
            let payload = self.load_at_offset(h, 12, PrimKind::Load { width: 8 });
            self.value_of.insert(var, payload);
        }
    }
}
