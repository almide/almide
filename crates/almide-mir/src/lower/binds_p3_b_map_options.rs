impl LowerCtx {
    fn classify_elem_drop_map_options(&self, elem_ty: &Ty) -> Option<ListElemDrop> {
        if matches!(elem_ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, o)
            if o.len() == 1
                && matches!(&o[0], Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, b)
                    if b.len() == 2 && matches!(b[0], Ty::String)
                        && matches!(b[1], Ty::Bool | Ty::Int | Ty::Float)))
        {
            return Some(ListElemDrop::OptMapSkv);
        }
        if matches!(elem_ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, b)
            if b.len() == 2 && matches!(b[0], Ty::String)
                && matches!(b[1], Ty::Bool | Ty::Int | Ty::Float))
        {
            return Some(ListElemDrop::MapSkv);
        }
        if let almide_lang::types::Ty::Applied(
            almide_lang::types::constructor::TypeConstructorId::Option, oa) = elem_ty
        {
            if let [Ty::Named(n, args)] = &oa[..] {
                if args.is_empty()
                    && self.custom_variant_type_name(&oa[0]).is_none()
                    && self.aggregate_field_tys(&oa[0]).is_some()
                {
                    return Some(ListElemDrop::OptRecord(n.as_str().to_string()));
                }
            }
        }
        if let Some(class) = crate::lower::lenlist_elem_class(elem_ty) {
            return Some(match class {
                crate::lower::CtorElemClass::Flat => ListElemDrop::CtorFlat,
                crate::lower::CtorElemClass::LenLoop => ListElemDrop::CtorLenLoop,
            });
        }
        if matches!(elem_ty, Ty::Fn { .. }) {
            return Some(ListElemDrop::Closure);
        }
        if is_heap_ty(elem_ty)
            && self
                .aggregate_field_tys(elem_ty)
                .and_then(|(_, tys)| crate::lower::layout::scalar_slots(&tys))
                .is_some()
        {
            return Some(ListElemDrop::CtorFlat);
        }
        None
    }
}
