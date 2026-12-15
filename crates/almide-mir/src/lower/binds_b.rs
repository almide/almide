struct CaptureLayout {
    captures: Vec<(VarId, Ty)>,
    n_closure: usize,
    n_rich: usize,
    n_heap: usize,
    n_nested_heap: usize,
    n_cellmap: usize,
}

impl CaptureLayout {
    fn handle_slots(&self) -> usize {
        self.n_closure + self.n_rich + self.n_heap + self.n_nested_heap + self.n_cellmap
    }

    fn is_rich(&self, i: usize) -> bool {
        i >= self.n_closure && i < self.n_closure + self.n_rich
    }
}

pub(crate) struct StrListElemShape<'a> {
    pub value: bool,
    pub str_value: bool,
    pub int_str: bool,
    pub str_int: bool,
    pub list_str: bool,
    pub list_flat: bool,
    pub rich_variant: &'a Option<String>,
    pub recdrop: &'a Option<String>,
}

pub(crate) struct StrListLiteralClass {
    pub elem_str: bool,
    pub elem_scalar_aggregate: bool,
    pub elem_value: bool,
    pub elem_str_value: bool,
    pub elem_list_str: bool,
    pub elem_list_scalar: bool,
    pub elem_list_flat: bool,
    pub elem_int_str: bool,
    pub elem_str_int: bool,
    pub elem_recdrop: Option<String>,
    pub elem_flat_variant: bool,
    pub elem_rich_variant: Option<String>,
}

pub(crate) struct StrListTupleVariantClasses {
    pub elem_int_str: bool,
    pub elem_str_int: bool,
    pub elem_recdrop: Option<String>,
    pub elem_flat_variant: bool,
    pub elem_rich_variant: Option<String>,
}

impl StrListLiteralClass {
    fn admits_none(&self) -> bool {
        !self.elem_str && !self.elem_scalar_aggregate && !self.elem_value && !self.elem_str_value
            && !self.elem_list_str && !self.elem_int_str && !self.elem_str_int
            && !self.elem_flat_variant && self.elem_rich_variant.is_none()
            && self.elem_recdrop.is_none() && !self.elem_list_scalar && !self.elem_list_flat
    }
}

impl LowerCtx {
    #[allow(clippy::too_many_arguments)]
    fn classify_str_list_literal_drop(&mut self, list: ValueId, elem: &StrListElemShape<'_>) {
        let &StrListElemShape {
            value: elem_value, str_value: elem_str_value, int_str: elem_int_str,
            str_int: elem_str_int, list_str: elem_list_str, list_flat: elem_list_flat,
            rich_variant: elem_rich_variant, recdrop: elem_recdrop,
        } = elem;
        if elem_value {
            self.value_elem_lists.insert(list);
            return;
        }
        if elem_str_value {
            self.str_value_elem_lists.insert(list);
            return;
        }
        if elem_int_str {
            self.value_drops.entry(list).or_default().named_route = Some("list_int_str".to_string());
            return;
        }
        if elem_str_int {
            self.value_drops.entry(list).or_default().named_route = Some("list_str_int".to_string());
            return;
        }
        if elem_list_str || elem_list_flat {
            self.value_drops.entry(list).or_default().list_list_str = true;
            return;
        }
        if let Some(vname) = elem_rich_variant {
            self.value_drops.entry(list).or_default().named_route = Some(format!("list_{vname}"));
            return;
        }
        if let Some(rname) = elem_recdrop {
            self.value_drops.entry(list).or_default().named_route = Some(format!("list_{rname}"));
            return;
        }
        self.value_drops.entry(list).or_default().flat_elems = true;
    }

    fn classify_str_list_literal_ty(&self, ty: &Ty) -> StrListLiteralClass {
        use almide_lang::types::constructor::TypeConstructorId;
        let elem_str = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(a[0], Ty::String | Ty::Bytes));
        let elem_scalar_aggregate = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a)
                if a.len() == 1 && self.aggregate_field_tys(&a[0])
                    .and_then(|(_, tys)| layout::scalar_slots(&tys)).is_some());
        let elem_value = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && is_value_ty(&a[0]));
        let elem_str_value = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(&a[0],
                Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String) && is_value_ty(&tys[1])));
        let elem_list_str = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(&a[0],
                Ty::Applied(TypeConstructorId::List, b) if b.len() == 1 && matches!(b[0], Ty::String)));
        let elem_list_scalar = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(&a[0],
                Ty::Applied(TypeConstructorId::List, b) if b.len() == 1 && !is_heap_ty(&b[0])));
        let elem_list_flat = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(&a[0],
                Ty::Matrix
                | Ty::Applied(TypeConstructorId::Matrix, _))
        ) || matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(&a[0],
                Ty::Applied(TypeConstructorId::List, b) if b.len() == 1 && matches!(&b[0],
                    Ty::Applied(TypeConstructorId::List, c) if c.len() == 1 && !is_heap_ty(&c[0]))));
        let tuple_variant = self.classify_str_list_literal_tuple_variant_classes(ty);
        StrListLiteralClass {
            elem_str, elem_scalar_aggregate, elem_value, elem_str_value, elem_list_str,
            elem_list_scalar, elem_list_flat,
            elem_int_str: tuple_variant.elem_int_str,
            elem_str_int: tuple_variant.elem_str_int,
            elem_recdrop: tuple_variant.elem_recdrop,
            elem_flat_variant: tuple_variant.elem_flat_variant,
            elem_rich_variant: tuple_variant.elem_rich_variant,
        }
    }

    fn classify_str_list_literal_tuple_variant_classes(&self, ty: &Ty) -> StrListTupleVariantClasses {
        use almide_lang::types::constructor::TypeConstructorId;
        let elem_int_str = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(&a[0],
                Ty::Tuple(tys) if tys.len() == 2 && !is_heap_ty(&tys[0]) && matches!(tys[1], Ty::String)));
        let elem_str_int = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(&a[0],
                Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String) && matches!(tys[1], Ty::Int)));
        let elem_recdrop = match ty {
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => {
                self.record_drop_type_name(&a[0])
            }
            _ => None,
        };
        let elem_flat_variant = matches!(ty,
            Ty::Applied(TypeConstructorId::List, a)
                if a.len() == 1 && self.variant_layouts.is_flat_variant_ty(&a[0]));
        let elem_rich_variant: Option<String> = match ty {
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => {
                self.variant_layouts.is_rich_variant_ty(&a[0], &|rn| {
                    crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
                })
            }
            _ => None,
        };
        StrListTupleVariantClasses {
            elem_int_str, elem_str_int, elem_recdrop, elem_flat_variant, elem_rich_variant,
        }
    }

    fn str_list_literal_elems_lowerable(&self, elements: &[IrExpr], class: &StrListLiteralClass) -> bool {
        elements.iter().all(|e| self.str_list_literal_elem_lowerable(e, class))
    }

    fn str_list_literal_elem_lowerable(&self, e: &IrExpr, class: &StrListLiteralClass) -> bool {
        use almide_ir::BinOp;
        let &StrListLiteralClass { elem_str, elem_list_scalar, .. } = class;
        match &e.kind {
            IrExprKind::UnwrapOr { .. } => elem_str && crate::lower::owned_tco_slots(),
            IrExprKind::LitStr { .. } | IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => true,
            IrExprKind::StringInterp { .. } => elem_str,
            IrExprKind::Var { id } => self.value_of.contains_key(id)
                || (crate::lower::owned_tco_slots() && self.globals.contains_key(id) && !crate::lower::is_mutable_global(*id)),
            IrExprKind::List { .. } => elem_list_scalar || (crate::lower::owned_tco_slots()
                && (class.elem_list_str || class.elem_list_flat)),
            IrExprKind::If { then, else_, .. } => {
                self.str_list_literal_elem_lowerable(then, class)
                    && self.str_list_literal_elem_lowerable(else_, class)
            }
            _ => self.str_list_literal_elem_ctor_lowerable(e, class),
        }
    }

    fn str_list_literal_elem_ctor_lowerable(&self, e: &IrExpr, class: &StrListLiteralClass) -> bool {
        let &StrListLiteralClass {
            elem_scalar_aggregate, elem_str_value, elem_int_str, elem_str_int,
            ref elem_recdrop, elem_flat_variant, ref elem_rich_variant, ..
        } = class;
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Computed { .. }, .. } =>
                class.elem_str && crate::lower::owned_tco_slots(),
            IrExprKind::Record { name: Some(n), .. }
                if (elem_flat_variant || elem_rich_variant.is_some())
                    && self.variant_layouts.is_ctor_for(n.as_str(), &e.ty) =>
            {
                true
            }
            IrExprKind::Record { .. } => elem_scalar_aggregate || elem_recdrop.is_some(),
            IrExprKind::Tuple { .. } => elem_scalar_aggregate || elem_str_value || elem_int_str || elem_str_int,
            _ => self.str_list_literal_elem_call_lowerable(e, class),
        }
    }

    fn str_list_literal_elem_call_lowerable(&self, e: &IrExpr, class: &StrListLiteralClass) -> bool {
        let &StrListLiteralClass {
            elem_str, elem_value, elem_list_flat, elem_flat_variant, ref elem_rich_variant, ..
        } = class;
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, .. }
                if (elem_flat_variant || elem_rich_variant.is_some())
                    && self.variant_layouts.is_ctor_for(name.as_str(), &e.ty) =>
            {
                true
            }
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. }
                if (elem_flat_variant || elem_rich_variant.is_some() || elem_str || elem_value)
                    && is_heap_ty(&e.ty) =>
            {
                self.heap_field_container_tracked(object)
            }
            IrExprKind::Call { target: CallTarget::Named { .. } | CallTarget::Module { .. }, .. } => {
                (elem_value && is_value_ty(&e.ty)) || elem_str || elem_list_flat
            }
            _ => Self::list_literal_elem_is_bound_block(e),
        }
    }

    fn lower_str_list_literal_elem(&mut self, elem: &IrExpr, class: &StrListLiteralClass) -> Option<ValueId> {
        let &StrListLiteralClass {
            elem_str_value, elem_list_scalar, elem_int_str, elem_str_int,
            ref elem_recdrop, elem_flat_variant, ref elem_rich_variant, ..
        } = class;
        let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
        let ev = match &elem.kind {
            IrExprKind::Call { target: CallTarget::Computed { .. }, .. }
                if class.elem_str && crate::lower::owned_tco_slots() => {
                let owned = self.lower_owned_heap_field(elem)?;
                self.live_heap_handles.retain(|v| *v != owned);
                owned
            }
            IrExprKind::LitStr { value: s } => {
                let obj = self.fresh_value();
                self.ops.push(Op::Alloc { dst: obj, repr: ptr, init: Init::Str(s.clone()) });
                obj
            }
            IrExprKind::If { cond, then, else_ } => {
                self.try_lower_heap_result_if(cond, then, else_, &elem.ty)?
            }
            IrExprKind::Var { id } => {
                let src = self.value_of.get(id).copied().or_else(|| self.value_or_global(*id).ok())?;
                let dup = self.fresh_value();
                self.ops.push(Op::Dup { dst: dup, src });
                dup
            }
            IrExprKind::Record { name: Some(n), .. }
                if (elem_flat_variant || elem_rich_variant.is_some())
                    && self.variant_layouts.is_ctor_for(n.as_str(), &elem.ty) =>
            {
                self.try_lower_variant_ctor(elem)?
            }
            IrExprKind::Record { .. } if elem_recdrop.is_some() => {
                self.try_lower_record_construct(elem)?
            }
            IrExprKind::List { elements: inner } if elem_list_scalar => {
                self.try_lower_scalar_list_slots(inner)?
            }
            IrExprKind::List { .. } if crate::lower::owned_tco_slots()
                && (class.elem_list_str || class.elem_list_flat) => {
                let owned = self.lower_owned_heap_field(elem)?;
                self.live_heap_handles.retain(|v| *v != owned);
                owned
            }
            IrExprKind::Record { .. } => self.try_lower_scalar_record_construct(elem)?,
            IrExprKind::Tuple { elements: tup_elems } if elem_str_value || elem_int_str || elem_str_int => {
                self.try_lower_tuple_construct(tup_elems)?
            }
            IrExprKind::Tuple { .. } => self.try_lower_scalar_tuple_construct_for_elem(elem)?,
            _ => self.lower_str_list_literal_call_elem(elem, class)?,
        };
        Some(ev)
    }

    fn lower_named_call_elem(
        &mut self,
        name: &str,
        args: &[IrExpr],
        elem_ty: &Ty,
    ) -> Option<ValueId> {
        let lowered = self.lower_call_args(args).ok()?;
        let repr = repr_of(elem_ty).ok()?;
        let obj = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(obj),
            name: name.to_string(),
            args: lowered,
            result: Some(repr),
        });
        Some(obj)
    }

    fn lower_str_list_literal_call_elem(
        &mut self,
        elem: &IrExpr,
        class: &StrListLiteralClass,
    ) -> Option<ValueId> {
        let &StrListLiteralClass { elem_str, elem_value, elem_list_flat, elem_flat_variant, ref elem_rich_variant, .. } = class;
        let ev = match &elem.kind {
            IrExprKind::UnwrapOr { expr, fallback }
                if elem_str && crate::lower::owned_tco_slots() => {
                self.try_lower_option_unwrap_or(expr, fallback, false)?
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                if elem_value || elem_str || elem_list_flat =>
            {
                self.lower_pure_module_value_call(module.as_str(), func.as_str(), args, &elem.ty).ok()?
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
                if elem_value || elem_str || elem_list_flat =>
            {
                self.lower_named_call_elem(name.as_str(), args, &elem.ty)?
            }
            IrExprKind::Call { target: CallTarget::Named { name }, .. }
                if (elem_flat_variant || elem_rich_variant.is_some())
                && self.variant_layouts.is_ctor_for(name.as_str(), &elem.ty) =>
            {
                self.try_lower_variant_ctor(elem)?
            }
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                if elem_flat_variant || elem_rich_variant.is_some() || elem_str || elem_value =>
            {
                let borrowed = self.try_lower_heap_field_borrow(elem)?;
                let dup = self.fresh_value();
                self.ops.push(Op::Dup { dst: dup, src: borrowed });
                dup
            }
            IrExprKind::StringInterp { parts } => self.try_lower_string_interp(parts)?,
            _ => self.try_lower_concat_str(elem)?,
        };
        Some(ev)
    }

    pub(crate) fn try_lower_str_list_literal(&mut self, value: &IrExpr) -> Option<ValueId> {
        if crate::lower::owned_tco_slots() {
            self.speculate(|ctx| ctx.build_str_list_literal(value))
        } else {
            self.build_str_list_literal(value)
        }
    }

    fn build_str_list_literal(&mut self, value: &IrExpr) -> Option<ValueId> {
        let IrExprKind::List { elements } = &value.kind else {
            return None;
        };
        let class = self.classify_str_list_literal_ty(&value.ty);
        if class.admits_none() {
            return None;
        }
        if !self.str_list_literal_elems_lowerable(elements, &class) {
            crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[str-list] shape declined: {elements:?}"));
            return None;
        }
        let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
        let n = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: n, value: elements.len() as i64 });
        let list = self.fresh_value();
        self.ops.push(Op::Alloc { dst: list, repr: ptr, init: Init::DynListStr { len: n } });
        self.aggregate_blocks.insert(list, crate::render_native_rec::block_key(&value.ty));
        self.classify_str_list_literal_drop(list, &StrListElemShape {
            value: class.elem_value,
            str_value: class.elem_str_value,
            int_str: class.elem_int_str,
            str_int: class.elem_str_int,
            list_str: class.elem_list_str,
            list_flat: class.elem_list_flat,
            rich_variant: &class.elem_rich_variant,
            recdrop: &class.elem_recdrop,
        });
        self.materialized_lists.insert(list);
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(h), args: vec![list] });
        for (i, elem) in elements.iter().enumerate() {
            let Some(ev) = self.lower_list_literal_elem_or_bound_block(elem, &class) else {
                crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[str-list] lowering declined: {elem:?}"));
                return None;
            };
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: 12 + (i as i64) * 8 });
            let slot = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: slot, op: crate::IntOp::Add, a: h, b: off });
            let eh = self.fresh_value();
            self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(eh), args: vec![ev] });
            self.ops.push(Op::Prim { kind: crate::PrimKind::Store { width: 8 }, dst: None, args: vec![slot, eh] });
            self.ops.push(Op::Consume { v: ev });
        }
        Some(list)
    }
}

include!("binds_p2.rs");
include!("binds_p2_bang.rs");
include!("binds_p2_heap.rs");
include!("binds_p2_b.rs");
include!("binds_p2_c.rs");
include!("binds_p3.rs");
include!("binds_p3_c.rs");
include!("binds_p3_b.rs");
include!("list_literal_elements.rs");
include!("binds_p4.rs");
include!("owned_heap_field.rs");
include!("binds_p4_b.rs");
include!("binds_p4_b_ok.rs");
include!("binds_p4_b_b.rs");

#[cfg(test)]
mod native_capture_tests {
    use super::*;
    #[test]
    fn recursive_capture_classes_require_native_mode_and_a_checked_type() {
        use almide_lang::types::constructor::TypeConstructorId::Map;
        let ty = Ty::Applied(Map, vec![Ty::String, Ty::String].into());
        let ctx = LowerCtx::default();
        let captured = || vec![(VarId(0), ty.clone())];
        let _types = crate::render_native_rec::install_derived(&Default::default(),
            &Default::default(), vec![ty.clone()], Default::default());
        let _off = crate::lower::OwnedTcoSlotsGuard::set(false);
        assert!(ctx.partition_capture_drop_classes(captured()).is_none());
        {
            let _on = crate::lower::OwnedTcoSlotsGuard::set(true);
            let layout = ctx.partition_capture_drop_classes(captured()).expect("the slot guard is on, so the captures partition");
            assert_eq!(layout.handle_slots(), 1);
            let unknown = Ty::Named(almide_lang::intern::sym("UndeclaredCapture"), Default::default());
            assert!(ctx.partition_capture_drop_classes(vec![(VarId(0), unknown)]).is_none());
        }
        assert!(ctx.partition_capture_drop_classes(captured()).is_none());
    }

}

impl LowerCtx {
    fn resolve_capture_values(&self, layout: &CaptureLayout) -> Option<Vec<ValueId>> {
        let mut cap_vals: Vec<ValueId> = Vec::new();
        for (i, (v, _)) in layout.captures.iter().enumerate() {
            let cv = match self.cell_of.get(v) {
                Some(&c) => c,
                None => *self.value_of.get(v)?,
            };
            if i < layout.n_closure && !self.closure_values.contains(&cv) {
                return None;
            }
            cap_vals.push(cv);
        }
        Some(cap_vals)
    }
}
