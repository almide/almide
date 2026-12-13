impl LowerCtx {
    pub(crate) fn variant_needs_eq_helper(&self, tyname: &str) -> bool {
        variant_layout_recursive(&self.variant_layouts, tyname)
    }

    pub(crate) fn absorb_synth_eq_fns(&mut self, fns: Vec<MirFunction>) {
        for f in fns {
            if !self.synth_eq_fns.iter().any(|g| g.name == f.name) {
                self.synth_eq_fns.push(f);
            }
        }
    }

    fn eq_helper_name(&self, tyname: &str) -> String {
        format!("__eq_{}__{}", sanitize_ty_ident(tyname), sanitize_ty_ident(&self.fn_name))
    }

    fn list_eq_helper_name(&self, tyname: &str) -> String {
        format!("__eq_list_{}__{}", sanitize_ty_ident(tyname), sanitize_ty_ident(&self.fn_name))
    }

    fn eq_handle_arg(&self, v: ValueId) -> crate::CallArg {
        let base = self.ops.iter().rev().find_map(|op| match op {
            Op::Prim { kind: crate::PrimKind::Handle, dst: Some(d), args }
                if *d == v && args.len() == 1 => Some(args[0]),
            _ => None,
        }).unwrap_or(v);
        crate::CallArg::Handle(base)
    }

    pub(crate) fn emit_eq_helper_call(&mut self, name: String, lv: ValueId, rv: ValueId) -> ValueId {
        let dst = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(dst),
            name,
            args: vec![self.eq_handle_arg(lv), self.eq_handle_arg(rv)],
            result: Some(crate::Repr::Scalar { width: crate::ScalarWidth::Double }),
        });
        dst
    }

    pub(crate) fn ensure_variant_eq_helper(
        &mut self,
        tyname: &str,
        layout: &crate::lower::VariantLayout,
        ty: &Ty,
    ) -> bool {
        let name = self.eq_helper_name(tyname);
        if self.synth_eq_fns.iter().any(|f| f.name == name)
            || self.synth_eq_types.contains(tyname)
        {
            return true;
        }
        self.synth_eq_types.insert(tyname.to_string());
        let mut sub = LowerCtx {
            variant_layouts: self.variant_layouts.clone(),
            record_layouts: self.record_layouts.clone(),
            fn_name: self.fn_name.clone(),
            next_value: 2,
            synth_eq_types: self.synth_eq_types.clone(),
            ..Default::default()
        };
        sub.param_values.insert(ValueId(0));
        sub.param_values.insert(ValueId(1));
        let ha = sub.handle_of(ValueId(0));
        let hb = sub.handle_of(ValueId(1));
        let res = sub.variant_eq_from_handles(ha, hb, layout, 0);
        for f in std::mem::take(&mut sub.synth_eq_fns) {
            if !self.synth_eq_fns.iter().any(|g| g.name == f.name) {
                self.synth_eq_fns.push(f);
            }
        }
        for t in sub.synth_eq_types {
            self.synth_eq_types.insert(t);
        }
        match res {
            Some(r) => {
                let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
                self.synth_eq_fns.push(MirFunction {
                    name,
                    params: vec![
                        MirParam { value: ValueId(0), repr: ptr },
                        MirParam { value: ValueId(1), repr: ptr },
                    ],
                    ops: sub.ops,
                    ret: Some(r),
                    declared_caps: Vec::new(),
                    heap_slot_masks: Default::default(),
                    owned_params: Default::default(),
                    call_moves: Default::default(), inout_params: Default::default(),
                    aggregate_blocks: eq_helper_types(sub.aggregate_blocks.take_inner(), ty), slot_origins: Default::default(),
                });
                true
            }
            None => {
                self.synth_eq_types.remove(tyname);
                false
            }
        }
    }

    pub(crate) fn ensure_list_eq_helper(
        &mut self,
        elem_tyname: &str,
        elem_layout: &crate::lower::VariantLayout,
        elem_ty: &Ty,
    ) -> bool {
        let name = self.list_eq_helper_name(elem_tyname);
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        if !self.ensure_variant_eq_helper(elem_tyname, elem_layout, elem_ty) {
            return false;
        }
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        let elem_call = self.eq_helper_name(elem_tyname);
        let f = synth_list_eq_loop_fn(name, elem_call, &Ty::list(elem_ty.clone()));
        self.synth_eq_fns.push(f);
        true
    }

    pub(crate) fn anon_aggregate_eq_key(&self, elem: &Ty) -> Option<(String, Vec<Ty>)> {
        let spell = |parts: Vec<String>| parts.iter().map(|p| sanitize_ty_ident(p)).collect::<Vec<_>>().join("_");
        match elem {
            Ty::Tuple(tys) => Some((format!("anontup_{}", spell(tys.iter().map(|t| format!("{t:?}")).collect())), tys.to_vec())),
            Ty::Record { .. } if crate::lower::owned_tco_slots() => {
                let (names, ftys) = self.aggregate_field_tys(elem)?;
                let key = spell(names.iter().zip(&ftys).map(|(n, t)| format!("{n}_{t:?}")).collect());
                Some((format!("anonrec_{key}"), ftys))
            }
            _ => None,
        }
    }

    fn record_eq_helper_name(&self, key: &str) -> String {
        format!("__eq_rec_{}__{}", sanitize_ty_ident(key), sanitize_ty_ident(&self.fn_name))
    }

    pub(crate) fn list_record_eq_helper_name(&self, key: &str) -> String {
        format!("__eq_list_rec_{}__{}", sanitize_ty_ident(key), sanitize_ty_ident(&self.fn_name))
    }

    pub(crate) fn ensure_record_eq_helper(&mut self, key: &str, ftys: &[Ty], ty: &Ty) -> bool {
        let name = self.record_eq_helper_name(key);
        let guard = format!("rec:{key}");
        if self.synth_eq_fns.iter().any(|f| f.name == name) || self.synth_eq_types.contains(&guard)
        {
            return true;
        }
        self.synth_eq_types.insert(guard.clone());
        let mut sub = LowerCtx {
            variant_layouts: self.variant_layouts.clone(),
            record_layouts: self.record_layouts.clone(),
            fn_name: self.fn_name.clone(),
            next_value: 2,
            synth_eq_types: self.synth_eq_types.clone(),
            ..Default::default()
        };
        sub.param_values.insert(ValueId(0));
        sub.param_values.insert(ValueId(1));
        let ha = sub.handle_of(ValueId(0));
        let hb = sub.handle_of(ValueId(1));
        let res = sub.aggregate_eq_from_handles(ha, hb, ftys, 0);
        for f in std::mem::take(&mut sub.synth_eq_fns) {
            if !self.synth_eq_fns.iter().any(|g| g.name == f.name) {
                self.synth_eq_fns.push(f);
            }
        }
        for t in sub.synth_eq_types {
            self.synth_eq_types.insert(t);
        }
        match res {
            Some(r) => {
                let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
                self.synth_eq_fns.push(MirFunction {
                    name,
                    params: vec![
                        MirParam { value: ValueId(0), repr: ptr },
                        MirParam { value: ValueId(1), repr: ptr },
                    ],
                    ops: sub.ops,
                    ret: Some(r),
                    declared_caps: Vec::new(),
                    heap_slot_masks: Default::default(),
                    owned_params: Default::default(),
                    call_moves: Default::default(), inout_params: Default::default(),
                    aggregate_blocks: eq_helper_types(sub.aggregate_blocks.take_inner(), ty), slot_origins: Default::default(),
                });
                true
            }
            None => {
                self.synth_eq_types.remove(&guard);
                false
            }
        }
    }

    fn opt_record_eq_helper_name(&self, key: &str) -> String {
        format!("__eq_opt_rec_{}__{}", sanitize_ty_ident(key), sanitize_ty_ident(&self.fn_name))
    }

    pub(crate) fn list_opt_record_eq_helper_name(&self, key: &str) -> String {
        format!(
            "__eq_list_opt_rec_{}__{}",
            sanitize_ty_ident(key),
            sanitize_ty_ident(&self.fn_name)
        )
    }

    fn ensure_opt_record_eq_helper(&mut self, key: &str, ftys: &[Ty], ty: &Ty) -> bool {
        use crate::{IntOp, PrimKind};
        let name = self.opt_record_eq_helper_name(key);
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        if !self.ensure_record_eq_helper(key, ftys, ty) {
            return false;
        }
        let rec_call = self.record_eq_helper_name(key);
        let mut sub = LowerCtx { next_value: 2, ..Default::default() };
        let ha = sub.handle_of(ValueId(0));
        let hb = sub.handle_of(ValueId(1));
        let tag_a = sub.load_at_offset(ha, 4, PrimKind::Load { width: 4 });
        let tag_b = sub.load_at_offset(hb, 4, PrimKind::Load { width: 4 });
        let both_some = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: both_some, op: IntOp::And, a: tag_a, b: tag_b });
        let dst = sub.fresh_value();
        sub.ops.push(Op::IfThen { cond: both_some, dst: Some(dst) });
        let pa = sub.load_payload_addr(ha, 12);
        let pb = sub.load_payload_addr(hb, 12);
        let pay_eq = sub.emit_eq_helper_call(rec_call, pa, pb);
        sub.ops.push(Op::Else { val: Some(pay_eq) });
        let tags_eq = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: tags_eq, op: IntOp::Eq, a: tag_a, b: tag_b });
        sub.ops.push(Op::EndIf { val: Some(tags_eq) });
        let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
        self.synth_eq_fns.push(MirFunction {
            name,
            params: vec![
                MirParam { value: ValueId(0), repr: ptr },
                MirParam { value: ValueId(1), repr: ptr },
            ],
            ops: sub.ops,
            ret: Some(dst),
            declared_caps: Vec::new(),
            heap_slot_masks: Default::default(),
            owned_params: Default::default(),
            call_moves: Default::default(), inout_params: Default::default(),
            aggregate_blocks: eq_helper_types(sub.aggregate_blocks.take_inner(), &Ty::option(ty.clone())), slot_origins: Default::default(),
        });
        true
    }

    pub(crate) fn ensure_list_opt_record_eq_helper(&mut self, key: &str, ftys: &[Ty], ty: &Ty) -> bool {
        let name = self.list_opt_record_eq_helper_name(key);
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        if !self.ensure_opt_record_eq_helper(key, ftys, ty) {
            return false;
        }
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        let elem_call = self.opt_record_eq_helper_name(key);
        let f = synth_list_eq_loop_fn(name, elem_call, &Ty::list(Ty::option(ty.clone())));
        self.synth_eq_fns.push(f);
        true
    }

    fn typed_eq_helper_name(&self, ty: &Ty) -> String {
        format!("__eq_ty_{}__{}", sanitize_ty_ident(&format!("{ty:?}")), sanitize_ty_ident(&self.fn_name))
    }

    pub(crate) fn list_typed_eq_helper_name(&self, elem: &Ty) -> String {
        format!("__eq_list_ty_{}__{}", sanitize_ty_ident(&format!("{elem:?}")), sanitize_ty_ident(&self.fn_name))
    }

    fn ensure_typed_eq_helper(&mut self, ty: &Ty) -> bool {
        let name = self.typed_eq_helper_name(ty);
        let guard = format!("ty:{ty:?}");
        if self.synth_eq_fns.iter().any(|f| f.name == name) || self.synth_eq_types.contains(&guard) {
            return true;
        }
        self.synth_eq_types.insert(guard.clone());
        let mut sub = LowerCtx {
            variant_layouts: self.variant_layouts.clone(),
            record_layouts: self.record_layouts.clone(),
            fn_name: self.fn_name.clone(),
            next_value: 2,
            synth_eq_types: self.synth_eq_types.clone(),
            ..Default::default()
        };
        sub.param_values.insert(ValueId(0));
        sub.param_values.insert(ValueId(1));
        let ha = sub.handle_of(ValueId(0));
        let hb = sub.handle_of(ValueId(1));
        let res = sub.typed_slot_eq(ha, hb, ty, 0);
        for f in std::mem::take(&mut sub.synth_eq_fns) {
            if !self.synth_eq_fns.iter().any(|g| g.name == f.name) {
                self.synth_eq_fns.push(f);
            }
        }
        for t in sub.synth_eq_types {
            self.synth_eq_types.insert(t);
        }
        let Some(r) = res else {
            self.synth_eq_types.remove(&guard);
            return false;
        };
        let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
        self.synth_eq_fns.push(MirFunction {
            name,
            params: vec![
                MirParam { value: ValueId(0), repr: ptr },
                MirParam { value: ValueId(1), repr: ptr },
            ],
            ops: sub.ops,
            ret: Some(r),
            declared_caps: Vec::new(),
            heap_slot_masks: Default::default(),
            owned_params: Default::default(),
            call_moves: Default::default(), inout_params: Default::default(),
            aggregate_blocks: eq_helper_types(sub.aggregate_blocks.take_inner(), ty), slot_origins: Default::default(),
        });
        true
    }

    pub(crate) fn ensure_list_typed_eq_helper(&mut self, elem: &Ty) -> bool {
        let name = self.list_typed_eq_helper_name(elem);
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        if !self.ensure_typed_eq_helper(elem) {
            return false;
        }
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        let elem_call = self.typed_eq_helper_name(elem);
        let f = synth_list_eq_loop_fn(name, elem_call, &Ty::list(elem.clone()));
        self.synth_eq_fns.push(f);
        true
    }

    pub(crate) fn ensure_list_record_eq_helper(&mut self, key: &str, ftys: &[Ty], ty: &Ty) -> bool {
        let name = self.list_record_eq_helper_name(key);
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        if !self.ensure_record_eq_helper(key, ftys, ty) {
            return false;
        }
        if self.synth_eq_fns.iter().any(|f| f.name == name) {
            return true;
        }
        let elem_call = self.record_eq_helper_name(key);
        let f = synth_list_eq_loop_fn(name, elem_call, &Ty::list(ty.clone()));
        self.synth_eq_fns.push(f);
        true
    }
}

fn synth_list_eq_loop_fn(name: String, elem_call: String, ty: &Ty) -> MirFunction {
    {
        let mut sub = LowerCtx { next_value: 2, ..Default::default() };
        let ha = sub.handle_of(ValueId(0));
        let hb = sub.handle_of(ValueId(1));
        let la = sub.load_at_offset(ha, 4, crate::PrimKind::Load { width: 4 });
        let lb = sub.load_at_offset(hb, 4, crate::PrimKind::Load { width: 4 });
        let res = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: res, op: crate::IntOp::Eq, a: la, b: lb });
        let n = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: n, op: crate::IntOp::Mul, a: la, b: res });
        let i = sub.fresh_value();
        sub.ops.push(Op::ConstInt { dst: i, value: 0 });
        sub.ops.push(Op::LoopStart);
        let cond = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: cond, op: crate::IntOp::Lt, a: i, b: n });
        sub.ops.push(Op::LoopBreakUnless { cond });
        let c8 = sub.fresh_value();
        sub.ops.push(Op::ConstInt { dst: c8, value: 8 });
        let c12 = sub.fresh_value();
        sub.ops.push(Op::ConstInt { dst: c12, value: 12 });
        let off = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: off, op: crate::IntOp::Mul, a: i, b: c8 });
        let base_a = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: base_a, op: crate::IntOp::Add, a: ha, b: c12 });
        let addr_a = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: addr_a, op: crate::IntOp::Add, a: base_a, b: off });
        let ea = sub.fresh_value();
        sub.ops.push(Op::Prim {
            kind: crate::PrimKind::LoadHandle,
            dst: Some(ea),
            args: vec![addr_a],
        });
        let base_b = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: base_b, op: crate::IntOp::Add, a: hb, b: c12 });
        let addr_b = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: addr_b, op: crate::IntOp::Add, a: base_b, b: off });
        let eb = sub.fresh_value();
        sub.ops.push(Op::Prim {
            kind: crate::PrimKind::LoadHandle,
            dst: Some(eb),
            args: vec![addr_b],
        });
        let e = sub.emit_eq_helper_call(elem_call, ea, eb);
        let and = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: and, op: crate::IntOp::And, a: res, b: e });
        sub.ops.push(Op::SetLocal { local: res, src: and });
        let one = sub.fresh_value();
        sub.ops.push(Op::ConstInt { dst: one, value: 1 });
        let i2 = sub.fresh_value();
        sub.ops.push(Op::IntBinOp { dst: i2, op: crate::IntOp::Add, a: i, b: one });
        sub.ops.push(Op::SetLocal { local: i, src: i2 });
        sub.ops.push(Op::LoopEnd);
        let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
        MirFunction {
            name,
            params: vec![
                MirParam { value: ValueId(0), repr: ptr },
                MirParam { value: ValueId(1), repr: ptr },
            ],
            ops: sub.ops,
            ret: Some(res),
            declared_caps: Vec::new(),
            heap_slot_masks: Default::default(),
            owned_params: Default::default(),
            call_moves: Default::default(), inout_params: Default::default(),
            aggregate_blocks: eq_param_types(ty), slot_origins: Default::default(),
        }
    }
}

pub(crate) fn sanitize_ty_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if c.is_ascii() {
            out.push('_');
        } else {
            out.push_str(&format!("_u{:x}_", c as u32));
        }
    }
    out
}

pub(crate) fn instantiate_variant_layout(
    tyname: &str,
    layout: &crate::lower::VariantLayout,
    ty: &Ty,
) -> (String, crate::lower::VariantLayout) {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let args: &[Ty] = match ty {
        Ty::Named(_, a) => a,
        Ty::Applied(TC::UserDefined(_), a) => a,
        _ => &[],
    };
    if layout.generics.is_empty() || args.is_empty() {
        return (tyname.to_string(), layout.clone());
    }
    let mut subst: std::collections::HashMap<almide_lang::intern::Sym, Ty> =
        std::collections::HashMap::new();
    for (g, a) in layout.generics.iter().zip(args.iter()) {
        subst.insert(*g, a.clone());
    }
    let mut inst = layout.clone();
    for case in &mut inst.cases {
        for (_, fty) in &mut case.fields {
            *fty = calls::subst_type_var(fty, &subst);
        }
    }
    let key = format!(
        "{}_{}",
        tyname,
        args.iter().map(|a| sanitize_ty_ident(&format!("{a:?}"))).collect::<Vec<_>>().join("_")
    );
    (key, inst)
}

/// Does `tyname` reach itself through eq-descended payload positions? (The
/// classify counter consults this exact walk.)
pub fn variant_layout_recursive(layouts: &crate::lower::VariantLayouts, tyname: &str) -> bool {
    fn ty_mentions(
        layouts: &crate::lower::VariantLayouts,
        ty: &Ty,
        target: &str,
        visited: &mut std::collections::HashSet<String>,
    ) -> bool {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        let named = match ty {
            Ty::Named(n, _) => Some(n.as_str().to_string()),
            Ty::Variant { name, .. } => Some(name.as_str().to_string()),
            Ty::Applied(TC::UserDefined(n), _) => Some(n.clone()),
            _ => None,
        };
        if let Some(n) = named {
            if n == target {
                return true;
            }
            if let Some(l) = layouts.by_type.get(&n) {
                if visited.insert(n) {
                    return l.cases.iter().flat_map(|c| c.fields.iter()).any(|(_, fty)| {
                        ty_mentions(layouts, fty, target, visited)
                    });
                }
            }
            return false;
        }
        match ty {
            Ty::Applied(TC::List | TC::Option | TC::Result | TC::Set, args) => {
                args.iter().any(|a| ty_mentions(layouts, a, target, visited))
            }
            Ty::Tuple(elems) => elems.iter().any(|a| ty_mentions(layouts, a, target, visited)),
            _ => false,
        }
    }
    let Some(layout) = layouts.by_type.get(tyname) else { return false };
    let mut visited = std::collections::HashSet::new();
    visited.insert(tyname.to_string());
    layout
        .cases
        .iter()
        .flat_map(|c| c.fields.iter())
        .any(|(_, fty)| ty_mentions(layouts, fty, tyname, &mut visited))
}

/// The classify-counter mirror: the STATIC CallFn count a synthesized-eq SITE
/// contributes — 1 (the site's helper call) + every helper body generated for
/// the transitive type set, each counted once. Must match the generator above
/// op-for-op; a drift shows up as a `mir > ir` breach in the corpus gate.
pub fn eq_helper_call_count(layouts: &crate::lower::VariantLayouts, ty: &Ty) -> usize {
    let mut variant_set: Vec<String> = Vec::new();
    let mut list_set: Vec<String> = Vec::new();
    let mut queue: Vec<Ty> = vec![ty.clone()];
    let mut total = 1;
    while let Some(t) = queue.pop() {
        let Some(n) = named_variant(layouts, &t) else { continue };
        let Some(layout) = layouts.by_type.get(&n).cloned() else { continue };
        let (key, inst) = instantiate_variant_layout(&n, &layout, &t);
        if variant_set.contains(&key) {
            continue;
        }
        variant_set.push(key);
        for (_, fty) in inst.cases.iter().flat_map(|c| c.fields.iter()) {
            total += field_eq_call_count(layouts, fty);
            collect_helper_types(layouts, fty, &mut queue, &mut list_set);
        }
    }
    total += list_set.len();
    total
}

fn collect_helper_types(
    layouts: &crate::lower::VariantLayouts,
    fty: &Ty,
    queue: &mut Vec<Ty>,
    list_set: &mut Vec<String>,
) {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if named_variant(layouts, fty).is_some() {
        queue.push(fty.clone());
        return;
    }
    if let Ty::Applied(TC::List, es) = fty {
        if es.len() == 1 {
            if let Some(n) = named_variant(layouts, &es[0]) {
                let layout = layouts.by_type.get(&n).cloned();
                if let Some(layout) = layout {
                    let (key, _) = instantiate_variant_layout(&n, &layout, &es[0]);
                    if !list_set.contains(&key) {
                        list_set.push(key);
                    }
                }
                queue.push(es[0].clone());
            }
        }
    }
}

fn named_variant(layouts: &crate::lower::VariantLayouts, ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let n = match ty {
        Ty::Named(n, _) => n.as_str().to_string(),
        Ty::Variant { name, .. } => name.as_str().to_string(),
        Ty::Applied(TC::UserDefined(n), _) => n.clone(),
        _ => return None,
    };
    layouts.by_type.contains_key(&n).then_some(n)
}

fn list_eq_call_count(layouts: &crate::lower::VariantLayouts, es: &[Ty]) -> usize {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if es.len() != 1 {
        return 0;
    }
    if named_variant(layouts, &es[0]).is_some() {
        return 1;
    }
    let module_eq = match &es[0] {
        Ty::Int | Ty::String | Ty::Float | Ty::Bool => true,
        t if crate::lower::is_value_ty(t) => true,
        Ty::Applied(TC::List, i2) => i2.len() == 1 && matches!(i2[0], Ty::Int | Ty::Float | Ty::String),
        Ty::Applied(TC::Option, i2) => i2.len() == 1 && matches!(i2[0], Ty::Int | Ty::Bool),
        _ => false,
    };
    usize::from(module_eq)
}

fn field_eq_call_count(layouts: &crate::lower::VariantLayouts, fty: &Ty) -> usize {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if matches!(fty, Ty::String) || crate::lower::is_value_ty(fty) {
        return 1;
    }
    if named_variant(layouts, fty).is_some() {
        return 1;
    }
    if let Ty::Applied(TC::List, es) = fty {
        return list_eq_call_count(layouts, es);
    }
    if let Ty::Applied(TC::Option, oa) = fty {
        if oa.len() == 1 {
            return if crate::lower::is_heap_ty(&oa[0]) {
                field_eq_call_count(layouts, &oa[0])
            } else {
                0
            };
        }
    }
    if let Ty::Applied(TC::Result, ra) = fty {
        if ra.len() == 2 {
            return if !crate::lower::is_heap_ty(&ra[0]) && matches!(ra[1], Ty::String) {
                1
            } else {
                field_eq_call_count(layouts, &ra[0]) + field_eq_call_count(layouts, &ra[1])
            };
        }
    }
    if let Ty::Tuple(elems) = fty {
        return elems.iter().map(|t| field_eq_call_count(layouts, t)).sum();
    }
    0
}

/// The self-host module whose bare `eq` compares two values of `ty` over the
/// plain scalar cores: `bytes.eq` (Bytes), `map.eq` (map_core: int-class keys
/// and values) and `set.eq` (set_core: int-class elements). One borrowed,
/// Bool-returning call. A Float slot is excluded (bit-eq is not `==` on -0.0
/// and NaN). Shared with the classify counter, so `mir == ir` holds.
pub fn scalar_core_eq_module(ty: &Ty) -> Option<&'static str> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let int_class = |t: &Ty| matches!(t, Ty::Int | Ty::Bool);
    match ty {
        Ty::Bytes => Some("bytes"),
        Ty::Applied(TC::Map, kv) if kv.len() == 2 && kv.iter().all(int_class) => Some("map"),
        Ty::Applied(TC::Set, es) if es.len() == 1 && int_class(&es[0]) => Some("set"),
        _ => None,
    }
}

fn eq_helper_types(mut body: std::collections::BTreeMap<ValueId, String>, ty: &Ty) -> std::collections::BTreeMap<ValueId, String> {
    body.extend(eq_param_types(ty));
    body
}

fn eq_param_types(ty: &Ty) -> std::collections::BTreeMap<ValueId, String> {
    let key = crate::render_native_rec::block_key(ty);
    [(ValueId(0), key.clone()), (ValueId(1), key)].into_iter().collect()
}
