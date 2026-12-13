impl LowerCtx {
    fn track_option_subject(&mut self, subj: ValueId, subject: &IrExpr, is_named_call: bool) {
    if is_self_host_option_call(subject)
        || (is_named_call
            && crate::lower::is_variant_ty(&subject.ty)
            && !crate::lower::is_result_ty(&subject.ty))
    {
        self.value_shapes.insert(subj, crate::lower::VariantShape::Option);
        if crate::lower::is_heap_elem_list_ty(&subject.ty) {
            self.value_drops.entry(subj).or_default().flat_elems = true;
        }
    }
    }

    fn track_scalar_result_subject(&mut self, subj: ValueId, subject: &IrExpr, is_named_call: bool, used_effect_subj: bool) {
    if (is_self_host_result_call(subject) && !Self::is_heap_ok_result(&subject.ty))
        || (is_named_call
            && crate::lower::is_result_ty(&subject.ty)
            && !Self::is_heap_ok_result(&subject.ty))
        || (used_effect_subj && !Self::is_heap_ok_result(&subject.ty))
    {
        self.value_shapes.insert(subj, crate::lower::VariantShape::ResultScalar);
        if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a) = &subject.ty {
            if a.len() == 2 && !is_heap_ty(&a[0]) && is_heap_ty(&a[1]) {
                self.value_drops.entry(subj).or_default().flat_elems = true;
            }
        }
    }
    }

    fn track_str_result_subject(&mut self, subj: ValueId, subject: &IrExpr, is_named_call: bool, used_effect_subj: bool) {
    if is_self_host_result_str_call(subject)
        || (is_named_call && Self::is_heap_ok_result(&subject.ty))
        || (used_effect_subj && Self::is_heap_ok_result(&subject.ty))
    {
        self.value_shapes.insert(subj, crate::lower::VariantShape::ResultHeapOk);
        self.track_heap_ok_result_subject_drop(subj, &subject.ty);
    }
    }

    fn track_borrowed_field_subject(&mut self, subj: ValueId, subject: &IrExpr) {
    if matches!(&subject.kind, IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }) {
        use almide_lang::types::constructor::TypeConstructorId;
        match &subject.ty {
            Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => {
                self.value_shapes.insert(subj, crate::lower::VariantShape::Option);
                if is_heap_ty(&a[0]) {
                    self.value_drops.entry(subj).or_default().flat_elems = true;
                }
            }
            Ty::Applied(TypeConstructorId::Result, a)
                if a.len() == 2 && !Self::is_heap_ok_result(&subject.ty) =>
            {
                self.value_shapes.insert(subj, crate::lower::VariantShape::ResultScalar);
                if is_heap_ty(&a[1]) {
                    self.value_drops.entry(subj).or_default().flat_elems = true;
                }
            }
            _ => {}
        }
    }
    }

    fn variant_match_subject(
        &mut self,
        subject: &IrExpr,
        ops_mark: usize,
        lhh_mark: usize,
    ) -> Option<(ValueId, bool, bool, bool)> {
        let lifted_mark = self.lifted.len();
        let rollback = |s: &mut Self| {
            s.ops.truncate(ops_mark);
            s.lifted.truncate(lifted_mark);
            s.live_heap_handles.truncate(lhh_mark);
            None
        };
        let used_effect_subj = self.is_effect_result_subject(subject);
        let subj = if used_effect_subj {
            match self.try_materialize_effect_result_subject(subject) {
                Some(v) => v,
                None => return rollback(self),
            }
        } else {
            match self
            .lower_call_args(std::slice::from_ref(subject))
            .ok()
            .and_then(|a| a.into_iter().next())
        {
            Some(CallArg::Handle(v)) => v,
            _ => return rollback(self),
        }
        };
        let is_named_call =
            matches!(&subject.kind, IrExprKind::Call { target: CallTarget::Named { .. }, .. });
        self.track_option_subject(subj, subject, is_named_call);
        self.track_scalar_result_subject(subj, subject, is_named_call, used_effect_subj);
        self.track_str_result_subject(subj, subject, is_named_call, used_effect_subj);
        self.track_borrowed_field_subject(subj, subject);

        let is_option = self.value_shapes.get(&subj) == Some(&crate::lower::VariantShape::Option);
        let is_result_str = self.value_shapes.get(&subj) == Some(&crate::lower::VariantShape::ResultHeapOk);
        let is_result = self.value_shapes.get(&subj) == Some(&crate::lower::VariantShape::ResultScalar) || is_result_str;
        if !is_option && !is_result {
            return rollback(self);
        }
        Some((subj, is_option, is_result_str, is_result))
    }

    pub(crate) fn is_effect_result_subject(&self, subject: &IrExpr) -> bool {
        if !effect_unwrap_admitted(&subject.ty, &self.variant_layouts)
            && self.result_ok_record_drop_fn(&subject.ty).is_none()
        {
            return false;
        }
        match &subject.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
                !crate::purity::is_pure(module.as_str(), func.as_str())
                    || (!is_self_host_option_call(subject)
                        && !is_self_host_result_call(subject)
                        && !is_self_host_result_str_call(subject))
            }
            IrExprKind::RuntimeCall { .. } => true,
            _ => false,
        }
    }

    pub(crate) fn try_materialize_effect_result_subject(&mut self, subject: &IrExpr) -> Option<ValueId> {
        let ops_mark = self.ops.len();
        let lifted_mark = self.lifted.len();
        let lhh_mark = self.live_heap_handles.len();
        let rollback = |s: &mut Self| {
            s.ops.truncate(ops_mark);
            s.lifted.truncate(lifted_mark);
            s.live_heap_handles.truncate(lhh_mark);
            None
        };
        if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } =
            &subject.kind
        {
            if crate::purity::is_pure(module.as_str(), func.as_str())
                || super::calls::is_admitted_effectful_pure_module_call(
                    module.as_str(),
                    func.as_str(),
                )
            {
                let Ok(dst) = self.lower_pure_module_value_call(
                    module.as_str(),
                    func.as_str(),
                    args,
                    &subject.ty,
                ) else {
                    return rollback(self);
                };
                if !self.live_heap_handles.contains(&dst) {
                    self.live_heap_handles.push(dst);
                }
                return Some(dst);
            }
        }
        let (name, args): (String, &[IrExpr]) = match &subject.kind {
            IrExprKind::Call { target: CallTarget::Module { module, .. }, .. }
                if crate::host_ops::CAP_MODULES.contains(&module.as_str()) =>
            {
                return rollback(self);
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                (format!("{}.{}", module.as_str(), func.as_str()), args)
            }
            IrExprKind::RuntimeCall { symbol, args } => (symbol.as_str().to_string(), args),
            _ => return None,
        };
        let Ok(lowered) = self.lower_call_args(args) else {
            return rollback(self);
        };
        let Ok(repr) = repr_of(&subject.ty) else {
            return rollback(self);
        };
        let dst = self.fresh_value();
        self.ops.push(Op::CallFn { dst: Some(dst), name, args: lowered, result: Some(repr) });
        self.live_heap_handles.push(dst);
        Some(dst)
    }

    pub(crate) fn router_hints(&self, arg_tys: &[Ty], result_ty: &Ty) -> crate::lower::RouterHints {
        crate::lower::RouterHints {
            map_key_nullary: self.map_key_is_nullary_variant(arg_tys, result_ty),
            map_key_scalar_rec: self.map_key_is_scalar_record(arg_tys, result_ty),
            enum_rich_variant: self.enumerate_elem_is_rich_variant(arg_tys),
        }
    }

    pub(crate) fn map_key_is_nullary_variant(&self, arg_tys: &[Ty], result_ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        let probe = |t: &Ty| {
            matches!(t, Ty::Applied(TypeConstructorId::Map, a)
                if a.len() == 2
                    && self
                        .custom_variant_type_name(&a[0])
                        .and_then(|n| self.variant_layouts.by_type.get(&n).cloned())
                        .is_some_and(|l| {
                            !l.cases.is_empty() && l.cases.iter().all(|c| c.fields.is_empty())
                        }))
        };
        arg_tys.first().is_some_and(probe) || probe(result_ty)
    }

    pub(crate) fn enumerate_elem_is_rich_variant(&self, arg_tys: &[Ty]) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() else {
            return false;
        };
        let [elem] = &a[..] else { return false };
        self.variant_layouts
            .is_rich_variant_ty(elem, &|rn| {
                crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
            })
            .is_some()
            || self.record_capture_name(elem).is_some()
    }

    pub(crate) fn map_key_is_scalar_record(&self, arg_tys: &[Ty], result_ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        let probe = |t: &Ty| {
            matches!(t, Ty::Applied(TypeConstructorId::Map, a)
                if a.len() == 2
                    && self.custom_variant_type_name(&a[0]).is_none()
                    && self
                        .aggregate_field_tys(&a[0])
                        .is_some_and(|(_, tys)| {
                            !tys.is_empty()
                                && tys.iter().all(|t| matches!(t, Ty::Int | Ty::Bool))
                        }))
        };
        arg_tys.first().is_some_and(probe) || probe(result_ty)
    }

    pub(crate) fn krec_call_name(
        &self,
        module: &str,
        func: &str,
        arg_tys: &[Ty],
        result_ty: &Ty,
    ) -> Option<String> {
        match module {
            "map" => self.krec_call_name_map(func, arg_tys, result_ty),
            "set" => self.krec_call_name_set(func, arg_tys, result_ty),
            "list" if func == "unique" => self.krec_call_name_list_unique(arg_tys),
            _ => None,
        }
    }

    fn krec_strrec(&self, t: &Ty) -> Option<String> {
        let Ty::Named(n, _) = t else { return None };
        if self.custom_variant_type_name(t).is_some() {
            return None;
        }
        let (_, tys) = self.aggregate_field_tys(t)?;
        (!tys.is_empty()
            && tys.iter().all(|f| matches!(f, Ty::Int | Ty::Bool | Ty::String))
            && tys.iter().any(|f| matches!(f, Ty::String)))
        .then(|| n.as_str().to_string())
    }

    fn krec_call_name_map(&self, func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let probe = |t: &Ty| -> Option<(String, Ty)> {
            let Ty::Applied(TypeConstructorId::Map, a) = t else { return None };
            if a.len() != 2 {
                return None;
            }
            Some((self.krec_strrec(&a[0])?, a[1].clone()))
        };
        let (rname, vty) = arg_tys.first().and_then(&probe).or_else(|| probe(result_ty))?;
        let vclass = match vty {
            Ty::Int | Ty::Bool => "iv",
            Ty::String => "sv",
            _ => return None,
        };
        match func {
            "from_list" | "set" | "get" | "contains" => {
                Some(format!("__krec_map_{func}_{rname}_{vclass}"))
            }
            "len" => Some(if vclass == "iv" { "map.len_skv".to_string() } else { "map.len_str".to_string() }),
            _ => None,
        }
    }

    fn krec_call_name_set(&self, func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let probe = |t: &Ty| -> Option<String> {
            let Ty::Applied(TypeConstructorId::Set, a) = t else { return None };
            if a.len() != 1 {
                return None;
            }
            self.krec_strrec(&a[0])
        };
        let rname = arg_tys.first().and_then(&probe).or_else(|| probe(result_ty))?;
        match func {
            "from_list" | "contains" | "insert" => Some(format!("__krec_set_{func}_{rname}")),
            _ => None,
        }
    }

    fn krec_call_name_list_unique(&self, arg_tys: &[Ty]) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() else { return None };
        if a.len() != 1 {
            return None;
        }
        if let Ty::Record { fields } = &a[0] {
            if !fields.is_empty()
                && fields.iter().all(|(_, t)| matches!(t, Ty::Int | Ty::Bool | Ty::String))
                && fields.iter().any(|(_, t)| matches!(t, Ty::String))
            {
                return Some(format!(
                    "__krec_list_unique_{}",
                    crate::lower::anon_record_drop_name(fields)
                ));
            }
            return None;
        }
        let rname = self.krec_strrec(&a[0])?;
        Some(format!("__krec_list_unique_{rname}"))
    }

    pub(crate) fn custom_variant_type_name(&self, ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let name = match ty {
            Ty::Named(n, _) => n.as_str().to_string(),
            Ty::Variant { name, .. } => name.as_str().to_string(),
            Ty::Applied(TypeConstructorId::UserDefined(n), _) => n.clone(),
            _ => return None,
        };
        self.variant_layouts.by_type.contains_key(&name).then_some(name)
    }

    pub(crate) fn variant_case_tys(&self, ty: &Ty) -> Option<Vec<(almide_lang::intern::Sym, Vec<Ty>)>> {
        use almide_lang::types::constructor::TypeConstructorId;
        let name = self.custom_variant_type_name(ty)?;
        let args: &[Ty] = match ty {
            Ty::Named(_, args) | Ty::Applied(TypeConstructorId::UserDefined(_), args) => args,
            _ => &[],
        };
        let cases = self.variant_layouts.instantiated_cases(&name, args)?;
        Some(cases.into_iter().map(|c| (c.ctor, c.fields.into_iter().map(|(_, t)| t).collect())).collect())
    }

    fn equalize_arm_releases(
        &mut self,
        consumed_by_some: &[ValueId],
        consumed_by_none: &[ValueId],
        else_marker_at: usize,
    ) {
        for x in consumed_by_some.iter().filter(|x| !consumed_by_none.contains(x)) {
            let op = self.drop_op_for(*x);
            self.ops.push(op);
        }
        for x in consumed_by_none.iter().filter(|x| !consumed_by_some.contains(x)) {
            let op = self.drop_op_for(*x);
            self.ops.insert(else_marker_at, op);
        }
    }

    fn rollback_match(
        &mut self,
        ops_mark: usize,
        lifted_mark: usize,
        lhh_mark: usize,
    ) -> Option<ValueId> {
        self.ops.truncate(ops_mark);
        self.lifted.truncate(lifted_mark);
        self.live_heap_handles.truncate(lhh_mark);
        None
    }

    pub(crate) fn try_lower_option_match_value(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        use almide_lang::types::constructor::TypeConstructorId;
        if !is_heap_ty(result_ty) || arms.len() != 2 || arms.iter().any(|a| a.guard.is_some()) {
            return None;
        }
        match &subject.ty {
            Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 && is_heap_ty(&a[0]) => {}
            _ => return None,
        }
        let ((some_body, some_bind), none_body) = classify_heap_option_arms(arms)?;
        let ops_mark = self.ops.len();
        let lifted_mark = self.lifted.len();
        let lhh_mark = self.live_heap_handles.len();
        let subj = self.probe_match_subject(subject, ops_mark, lifted_mark, lhh_mark)?;
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: tag, dst: Some(dst) });
        if let Some(var) = some_bind {
            let payload = self.load_at_offset(h, 12, PrimKind::LoadHandle);
            self.param_values.insert(payload);
            self.value_of.insert(var, payload);
        }
        let outer: Vec<ValueId> = self.live_heap_handles.clone();
        let some_obj = match self.lower_heap_result_branch(some_body, result_ty) {
            Some(v) => v,
            _ => return self.rollback_match(ops_mark, lifted_mark, lhh_mark),
        };
        let consumed_by_some: Vec<ValueId> =
            outer.iter().copied().filter(|x| !self.live_heap_handles.contains(x)).collect();
        let else_marker_at = self.ops.len();
        self.ops.push(Op::Else { val: some_obj });
        let live_after_some: Vec<ValueId> = self.live_heap_handles.clone();
        let none_obj = match self.lower_heap_result_branch(none_body, result_ty) {
            Some(v) => v,
            _ => return self.rollback_match(ops_mark, lifted_mark, lhh_mark),
        };
        let consumed_by_none: Vec<ValueId> = live_after_some
            .iter()
            .copied()
            .filter(|x| !self.live_heap_handles.contains(x))
            .collect();
        if some_obj.is_none() && none_obj.is_none() {
            return self.rollback_match(ops_mark, lifted_mark, lhh_mark);
        }
        self.equalize_arm_releases(&consumed_by_some, &consumed_by_none, else_marker_at);
        self.ops.push(Op::EndIf { val: none_obj });
        Some(dst)
    }
}

fn classify_heap_option_arms(
    arms: &[IrMatchArm],
) -> Option<((&IrExpr, Option<VarId>), &IrExpr)> {
    let mut some_arm: Option<(&IrExpr, Option<VarId>)> = None;
    let mut none_arm: Option<&IrExpr> = None;
    for arm in arms {
        match &arm.pattern {
            IrPattern::Some { inner } => {
                let bind = some_payload_bind(inner)?;
                if some_arm.replace((&arm.body, bind)).is_some() {
                    return None;
                }
            }
            IrPattern::None | IrPattern::Wildcard => {
                if none_arm.replace(&arm.body).is_some() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some((some_arm?, none_arm?))
}

fn some_payload_bind(inner: &IrPattern) -> Option<Option<VarId>> {
    match inner {
        IrPattern::Bind { var, .. } => Some(Some(*var)),
        IrPattern::Wildcard => Some(None),
        _ => None,
    }
}

