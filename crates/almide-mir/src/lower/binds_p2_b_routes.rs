impl LowerCtx {
    fn seed_call_named_heap_drop_route_b(&mut self, dst: ValueId, ty: &Ty) {
        if crate::lower::is_map_mlo_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_mlo".to_string());
            return;
        }
        if let Some(rname) = match ty {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 =>
            {
                self.record_or_anon_drop_type_name(&a[0])
            }
            _ => None,
        }  {
            self.value_drops.entry(dst).or_default().named_route = Some(format!("list_{rname}"));
            return;
        }
        if crate::lower::is_lenlist_list_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("list_lenlist".to_string());
            return;
        }
        if crate::lower::is_opt_list_str_ty(ty) {
            self.value_drops.entry(dst).or_default().list_list_str = true;
            return;
        }
        if matches!(ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, a)
                if a.len() == 2 && matches!(a[0], Ty::String) && !is_heap_ty(&a[1]))
        {
            self.value_drops.entry(dst).or_default().flat_elems = true;
            return;
        }
        if is_heap_elem_list_ty(ty) {
            self.value_drops.entry(dst).or_default().flat_elems = true;
            return;
        }
        if is_scalar_elem_list_ty(ty) {
            self.materialized_lists.insert(dst);
        }
    }

    pub(crate) fn seed_call_named_heap_read_shape(&mut self, dst: ValueId, ty: &Ty) {
        if matches!(ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 && is_heap_ty(&a[0]))
        {
            self.materialized_lists.insert(dst);
        }
        if crate::lower::is_value_ty(ty) {
            self.value_handles.insert(dst);
        }
        if matches!(ty, Ty::Fn { .. }) {
            self.closure_values.insert(dst);
        }
        if is_variant_ty(ty) {
            self.seed_variant_param(dst, ty);
        } else if let Some((_, tys)) = self.aggregate_field_tys(ty) {
            let heap_slots: Vec<usize> =
                (0..tys.len()).filter(|&i| is_heap_ty(&tys[i])).collect();
            self.materialized_aggregates.insert(dst);
            self.record_masks.insert(dst, heap_slots);
            if let Some(name) = self.record_or_anon_drop_type_name(ty) {
                self.value_drops.entry(dst).or_default().named_route = Some(name);
            }
        }
    }
}
