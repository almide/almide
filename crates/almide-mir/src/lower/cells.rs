pub(crate) fn inplace_mutated_receiver(e: &IrExpr) -> Option<VarId> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind
    else {
        return None;
    };
    let mutates = match (module.as_str(), func.as_str()) {
        ("list", "push") | ("list", "clear") => true,
        ("string", "push") => true,
        ("map", "clear") => true,
        ("bytes", f) => matches!(f, "push" | "append_u8") || f.starts_with("append_"),
        _ => false,
    };
    if !mutates {
        return None;
    }
    match args.first().map(|a| &a.kind) {
        Some(IrExprKind::Var { id }) => Some(*id),
        _ => None,
    }
}

pub(crate) fn collect_cell_vars(
    body: &IrExpr,
    globals: &HashMap<VarId, Ty>,
    params: &[almide_ir::IrParam],
) -> HashSet<VarId> {
    struct Scan<'a> {
        globals: &'a HashMap<VarId, Ty>,
        captured: HashSet<VarId>,
        mutated: HashSet<VarId>,
    }
    impl almide_ir::visit::IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Lambda { params, body, .. } = &e.kind {
                let mut bound: HashSet<VarId> = HashSet::new();
                for (v, _) in params {
                    bound.insert(*v);
                }
                for v in almide_ir::free_vars::free_vars(body, &bound) {
                    if !self.globals.contains_key(&v)
                        && crate::lower::mutable_global_info(v).is_none()
                    {
                        self.captured.insert(v);
                    }
                }
            }
            if let Some(v) = inplace_mutated_receiver(e) {
                self.mutated.insert(v);
            }
            if crate::lower::owned_tco_slots() {
                if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind {
                    for k in almide_ir::mut_args::stdlib_mut_positions(module.as_str(), func.as_str()).into_iter().flatten() {
                        if let Some(v) = args.get(k).and_then(almide_ir::mut_args::place_root) {
                            self.mutated.insert(v);
                        }
                    }
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
            match &s.kind {
                IrStmtKind::Assign { var, .. } => {
                    self.mutated.insert(*var);
                }
                IrStmtKind::FieldAssign { target, .. }
                | IrStmtKind::MapInsert { target, .. } => {
                    self.mutated.insert(*target);
                }
                _ => {}
            }
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    let mut scan = Scan { globals, captured: HashSet::new(), mutated: HashSet::new() };
    almide_ir::visit::IrVisitor::visit_expr(&mut scan, body);
    if crate::lower::owned_tco_slots() {
        scan.mutated.extend(index_written_under_closure(body));
    }
    let param_ids: HashSet<VarId> = params.iter().map(|p| p.var).collect();
    let out: HashSet<VarId> = scan
        .captured
        .intersection(&scan.mutated)
        .filter(|v| !param_ids.contains(v))
        .copied()
        .collect();
    crate::trace::trace("ALMIDE_DBG_CELLS", || {
        let show = |s: &std::collections::HashSet<VarId>| {
            let mut v: Vec<u32> = s.iter().map(|x| x.0).collect();
            v.sort_unstable();
            format!("{v:?}")
        };
        format!("[cells] captured={} mutated={} cells={}",
                show(&scan.captured), show(&scan.mutated), show(&out))
    });
    out
}

fn index_written_under_closure(body: &IrExpr) -> HashSet<VarId> {
    #[derive(Clone)]
    struct At {
        turn: usize,
        loops: Vec<usize>,
        closures: usize,
    }
    #[derive(Default)]
    struct Scan {
        turn: usize,
        loops: Vec<usize>,
        closures: usize,
        dropped: bool,
        bound: HashMap<VarId, At>,
        kept: Vec<(VarId, At)>,
        writes: Vec<(VarId, At)>,
    }
    impl Scan {
        fn at(&mut self) -> At {
            self.turn += 1;
            At { turn: self.turn, loops: self.loops.clone(), closures: self.closures }
        }
        fn in_loop(&mut self, visit: impl FnOnce(&mut Self)) {
            self.turn += 1;
            self.loops.push(self.turn);
            visit(self);
            self.loops.pop();
        }
    }
    impl almide_ir::visit::IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            let dropped = std::mem::take(&mut self.dropped);
            match &e.kind {
                IrExprKind::Lambda { params, body, .. } => {
                    if !dropped {
                        let own: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
                        let at = self.at();
                        self.kept.extend(almide_ir::free_vars::free_vars(body, &own).into_iter().map(|v| (v, at.clone())));
                    }
                    self.closures += 1;
                    almide_ir::visit::walk_expr(self, e);
                    self.closures -= 1;
                }
                IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                    if !stdlib_call_keeps_closure(module.as_str(), func.as_str(), args, &e.ty) && !args.iter().any(writes_an_element) =>
                {
                    for a in args {
                        self.dropped = matches!(a.kind, IrExprKind::Lambda { .. });
                        self.visit_expr(a);
                    }
                }
                IrExprKind::ForIn { iterable, .. } => {
                    self.visit_expr(iterable);
                    self.in_loop(|s| almide_ir::visit::walk_expr(s, e));
                }
                IrExprKind::While { .. } => self.in_loop(|s| almide_ir::visit::walk_expr(s, e)),
                _ => almide_ir::visit::walk_expr(self, e),
            }
        }
        fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
            almide_ir::visit::walk_stmt(self, s);
            match &s.kind {
                IrStmtKind::Bind { var, .. } => {
                    let at = self.at();
                    self.bound.insert(*var, at);
                }
                IrStmtKind::IndexAssign { target, .. } => {
                    let at = self.at();
                    self.writes.push((*target, at));
                }
                _ => {}
            }
        }
    }
    let mut scan = Scan::default();
    almide_ir::visit::IrVisitor::visit_expr(&mut scan, body);
    let outermost = At { turn: 0, loops: Vec::new(), closures: 0 };
    scan.writes
        .iter()
        .filter(|(v, w)| {
            let bound = scan.bound.get(v).unwrap_or(&outermost);
            w.closures > bound.closures
                || scan.kept.iter().filter(|(k, _)| k == v).any(|(_, c)| {
                    let shared = c.loops.iter().zip(&w.loops).take_while(|(a, b)| a == b).count();
                    c.closures > bound.closures || w.turn > c.turn || shared > bound.loops.len()
                })
        })
        .map(|(v, _)| *v)
        .collect()
}

fn stdlib_call_keeps_closure(module: &str, func: &str, args: &[IrExpr], answer: &Ty) -> bool {
    fn room(ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        matches!(ty, Ty::Fn { .. } | Ty::Named(..) | Ty::TypeVar(_) | Ty::Unknown | Ty::Applied(TypeConstructorId::UserDefined(_), _))
            || ty.children().into_iter().any(room)
    }
    let written = almide_ir::mut_args::stdlib_mut_positions(module, func).unwrap_or_default();
    room(answer)
        || written.iter().any(|&k| args.get(k).is_none_or(|a| room(&a.ty)))
        || args.iter().any(|a| matches!(&a.ty, Ty::Fn { params, .. } if params.iter().any(room)))
}

fn writes_an_element(e: &IrExpr) -> bool {
    struct W(bool);
    impl almide_ir::visit::IrVisitor for W {
        fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
            self.0 |= matches!(s.kind, IrStmtKind::IndexAssign { .. });
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    let mut w = W(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut w, e);
    w.0
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CellClass {
    Scalar,
    FlatHeap,
    NativeOwned,
    Routed,
    LenOwnedSlots,
}

pub(crate) fn cell_class_of(ty: &Ty) -> Option<CellClass> {
    use almide_lang::types::constructor::TypeConstructorId;
    match ty {
        Ty::Int | Ty::Bool => Some(CellClass::Scalar),
        Ty::String | Ty::Bytes => Some(CellClass::FlatHeap),
        Ty::Applied(TypeConstructorId::List, a)
            if a.len() == 1 && matches!(a[0], Ty::Int | Ty::Float) =>
        {
            Some(CellClass::FlatHeap)
        }
        Ty::Applied(TypeConstructorId::Map, a)
            if a.len() == 2 && matches!(a[0], Ty::String) && !is_heap_ty(&a[1]) =>
        {
            Some(CellClass::LenOwnedSlots)
        }
        Ty::Applied(TypeConstructorId::List, a)
            if a.len() == 1
                && (matches!(a[0], Ty::String | Ty::Bytes)
                    || matches!(&a[0], Ty::Applied(TypeConstructorId::List, b)
                        if b.len() == 1 && !is_heap_ty(&b[0]))
                    || crate::lower::lenlist_elem_class(&a[0])
                        == Some(crate::lower::CtorElemClass::Flat)) =>
        {
            Some(CellClass::LenOwnedSlots)
        }
        _ => None,
    }
}

#[cfg(test)]
mod native_cell_tests {
    use super::*;
    #[test]
    fn typed_recursive_cells_are_admitted_only_in_native_owned_mode() {
        use almide_lang::types::constructor::TypeConstructorId::List;
        let ty = Ty::Applied(List, vec![Ty::Applied(List, vec![Ty::String].into())].into());
        let ctx = LowerCtx::default();
        let _off = crate::lower::OwnedTcoSlotsGuard::set(false);
        assert!(ctx.cell_class_of_ctx(&ty).is_none());
        {
            let _on = crate::lower::OwnedTcoSlotsGuard::set(true);
            assert!(matches!(ctx.cell_class_of_ctx(&ty), Some(CellClass::NativeOwned)));
        }
        assert!(ctx.cell_class_of_ctx(&ty).is_none());
    }
}

impl LowerCtx {
    pub(crate) fn cell_class_of_ctx(&self, ty: &Ty) -> Option<CellClass> {
        cell_class_of(ty).or_else(|| self.map_named_value_drop(ty).map(|_| CellClass::Routed))
            .or_else(|| (crate::lower::owned_tco_slots() && is_heap_ty(ty)).then_some(CellClass::NativeOwned))
    }

    fn cell_slot_addr(&mut self, cell: ValueId) -> ValueId {
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(h), args: vec![cell] });
        let off = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: off, value: layout::slot_offset(0) as i64 });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off });
        addr
    }

    pub(crate) fn lower_cell_bind(
        &mut self,
        var: VarId,
        ty: &Ty,
        value: &IrExpr,
        class: CellClass,
    ) -> Result<(), LowerError> {
        let inner: ValueId = match class {
            CellClass::Scalar => self
                .lower_scalar_value(value)
                .or_else(|| self.try_lower_scalar_call(value, &value.ty))
                .ok_or_else(|| {
                    LowerError::Unsupported(format!(
                        "cell var {var:?} scalar initializer outside the value subset"
                    ))
                })?,
            CellClass::NativeOwned => self.lower_typed_cell_value(ty, value)?,
            CellClass::FlatHeap | CellClass::LenOwnedSlots | CellClass::Routed => {
                self.lower_owned_heap_field(value).ok_or_else(|| {
                    LowerError::Unsupported(format!(
                        "cell var {var:?} heap initializer outside the value subset"
                    ))
                })?
            }
        };
        let len_c = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: len_c, value: 1 });
        let cell = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: cell,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: Init::DynList { len: len_c },
        });
        crate::lambda_sigs::record_cell(ty);
        self.aggregate_blocks.insert(cell, crate::lambda_sigs::cell_key(ty));
        let addr = self.cell_slot_addr(cell);
        match class {
            CellClass::Scalar => {
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::Store { width: 8 },
                    dst: None,
                    args: vec![addr, inner],
                });
            }
            CellClass::FlatHeap | CellClass::LenOwnedSlots | CellClass::Routed | CellClass::NativeOwned => {
                let handle = self.fresh_value();
                self.ops
                    .push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(handle), args: vec![inner] });
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::Store { width: 8 },
                    dst: None,
                    args: vec![addr, handle],
                });
                self.ops.push(Op::Consume { v: inner });
                self.live_heap_handles.retain(|x| *x != inner);
                if class == CellClass::Routed {
                    let name = self
                        .map_named_value_drop(ty)
                        .expect("Routed admitted only via map_named_value_drop");
                    self.value_drops.entry(cell).or_default().named_route =
                        Some(format!("optrec:{name}"));
                } else if class == CellClass::LenOwnedSlots {
                    self.value_drops.entry(cell).or_default().list_list_str = true;
                } else if class != CellClass::NativeOwned {
                    self.value_drops.entry(cell).or_default().flat_elems = true;
                }
            }
        }
        self.live_heap_handles.push(cell);
        self.cell_of.insert(var, cell);
        self.var_decl_tys.insert(var, ty.clone());
        Ok(())
    }

    fn lower_typed_cell_value(&mut self, ty: &Ty, value: &IrExpr) -> Result<ValueId, LowerError> {
        let temporary = self.fresh_synth_var();
        self.lower_bind(temporary, ty, value)?;
        self.value_for(temporary)
    }

    pub(crate) fn lower_cell_read(&mut self, var: VarId, cell: ValueId) -> Result<ValueId, LowerError> {
        let ty = self.var_decl_tys.get(&var).cloned().ok_or_else(|| {
            LowerError::Unsupported(format!("cell var {var:?} has no recorded type"))
        })?;
        let class = self.cell_class_of_ctx(&ty).ok_or_else(|| {
            LowerError::Unsupported(format!("cell var {var:?} inner class not in this brick"))
        })?;
        let addr = self.cell_slot_addr(cell);
        match class {
            CellClass::Scalar => {
                let dst = self.fresh_value();
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::Load { width: 8 },
                    dst: Some(dst),
                    args: vec![addr],
                });
                Ok(dst)
            }
            CellClass::FlatHeap | CellClass::LenOwnedSlots | CellClass::Routed | CellClass::NativeOwned => {
                let repr = repr_of(&ty)?;
                let borrowed = self.fresh_value();
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::LoadHandle,
                    dst: Some(borrowed),
                    args: vec![addr],
                });
                let dst = self.fresh_value();
                self.ops.push(Op::Dup { dst, src: borrowed });
                self.materialized_call_arg(dst, repr, &ty);
                self.materialized_aggregates.insert(dst);
                self.materialized_lists.insert(dst);
                Ok(dst)
            }
        }
    }

    pub(crate) fn lower_cell_assign(
        &mut self,
        var: VarId,
        cell: ValueId,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        if self.in_frame > 0 && self.unit_arm_depth == 0 && self.scalar_loop_depth == 0 {
            return Err(LowerError::Unsupported(format!(
                "assignment to shared-cell var {var:?} inside a modeled (non-executable) \
                 frame — the cell write is an effect the model would elide"
            )));
        }
        let ty = self.var_decl_tys.get(&var).cloned().ok_or_else(|| {
            LowerError::Unsupported(format!("cell var {var:?} has no recorded type"))
        })?;
        let class = self.cell_class_of_ctx(&ty).ok_or_else(|| {
            LowerError::Unsupported(format!("cell var {var:?} inner class not in this brick"))
        })?;
        match class {
            CellClass::Scalar => {
                let src = self
                    .lower_scalar_value(value)
                    .or_else(|| self.try_lower_scalar_call(value, &value.ty))
                    .ok_or_else(|| {
                        LowerError::Unsupported(format!(
                            "non-scalar value assigned to cell var {var:?} outside the \
                             executable subset"
                        ))
                    })?;
                let addr = self.cell_slot_addr(cell);
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::Store { width: 8 },
                    dst: None,
                    args: vec![addr, src],
                });
                Ok(())
            }
            CellClass::FlatHeap | CellClass::LenOwnedSlots | CellClass::Routed | CellClass::NativeOwned => {
                let new = if class == CellClass::NativeOwned {
                    self.lower_typed_cell_value(&ty, value)?
                } else { self.lower_owned_heap_field(value).ok_or_else(|| {
                    LowerError::Unsupported(format!(
                        "heap value assigned to cell var {var:?} outside the executable subset"
                    ))
                })? };
                let repr = repr_of(&ty)?;
                let addr = self.cell_slot_addr(cell);
                let old = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(old),
                    name: crate::mir_ops::MG_TAKE.to_string(),
                    args: vec![crate::CallArg::Scalar(addr)],
                    result: Some(repr),
                });
                self.materialized_call_arg(old, repr, &ty);
                let drop_old = self.drop_op_for(old);
                self.ops.push(drop_old);
                self.live_heap_handles.retain(|v| *v != old);
                let handle = self.fresh_value();
                self.ops
                    .push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(handle), args: vec![new] });
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::Store { width: 8 },
                    dst: None,
                    args: vec![addr, handle],
                });
                self.ops.push(Op::Consume { v: new });
                self.live_heap_handles.retain(|v| *v != new);
                Ok(())
            }
        }
    }
}

pub(crate) fn collect_var_read_counts(body: &IrExpr) -> HashMap<VarId, u32> {
    struct C {
        counts: HashMap<VarId, u32>,
        repeating: Vec<std::collections::HashSet<VarId>>,
    }
    impl almide_ir::visit::IrVisitor for C {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                let repeats = self.repeating.last().is_some_and(|inner| !inner.contains(id));
                *self.counts.entry(*id).or_insert(0) += if repeats { 2 } else { 1 };
            }
            let region = matches!(e.kind, IrExprKind::ForIn { .. } | IrExprKind::While { .. } | IrExprKind::Lambda { .. });
            if region {
                self.repeating.push(almide_ir::free_vars::bound_vars(e));
            }
            almide_ir::visit::walk_expr(self, e);
            if region {
                self.repeating.pop();
            }
        }
    }
    let mut c = C { counts: HashMap::new(), repeating: Vec::new() };
    almide_ir::visit::IrVisitor::visit_expr(&mut c, body);
    c.counts
}
