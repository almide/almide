// SHARED-CELL locals (closures Rung 6): a `var` that is captured by a lambda AND
// mutated must be shared storage, not an env value-copy — the closure's functional
// rebind (`acc = acc + [1]`, the `list.push` desugar) otherwise writes a copy the
// enclosing scope never sees (probe-confirmed silent wrong value: native 1 / wasm 0
// for a closure stored in a list/tuple/record and then called). The cell is a 1-slot
// DynList block holding the var's CURRENT value (a raw i64 for a scalar, an OWNED
// handle for heap); every read loads slot 0 fresh and every assign stores through it
// — the LOCAL analogue of the proven mutable-global slot machinery
// (`value_or_global`'s slot load / `__mg_take` + type-routed drop + Store), reusing
// the same runtime accessor. `lift_lambda` captures the CELL handle (an rc-shared
// co-own), so closure and enclosing scope address the same storage — both directions
// of mutation (inside the closure, or in the enclosing scope after capture) stay
// visible to the other side.

/// The in-place mutator surface the statement dispatcher rewrites to FUNCTIONAL
/// REBINDS (`lower_stmt_expr`'s bytes/map/list/string arms): a call statement
/// `m.f(var, …)` from this table becomes `var = …` during lowering. The cell scan
/// must treat these as assignments — at IR-scan time the rebind has not happened
/// yet, so an `Assign`-only scan misses exactly the `list.push(acc, 1)`-through-a-
/// closure class this machinery exists for.
///
/// EXACT-MIRROR contract: this table must match the rebind arms and NOTHING more.
/// A genuine in-place effect call that never rebinds (`bytes.__set_u8` — an index
/// store with no realloc) mutates the SHARED block through the handle, so a plain
/// env value-copy capture is already correct; forcing a cell for it regressed the
/// working shape to a wall (wasm_bytes_set_at_shared_through_closure).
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

/// Compute the SHARED-CELL var set for a function body: every var that is (a)
/// captured free by some lambda in the body and (b) mutated anywhere — an
/// `Assign`/`IndexAssign`/`FieldAssign`/`MapInsert` target or an in-place mutator
/// receiver, in the enclosing scope OR inside any lambda body. Globals are excluded
/// (the module slot machinery is already shared storage) and params cannot be
/// reassigned (`mutated_params` fns wall earlier). Over-approximation is safe: a
/// cell for a var whose closure only ever C1-inlines still reads/writes consistently
/// through the cell.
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
                // Native values are copied into closure environments. A declared
                // write, including one below a field path, needs shared storage.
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
                // `IndexAssign` is deliberately NOT here (native adds its own
                // verdict below, `index_written_under_closure`): `xs[0] = v` writes an
                // element SLOT of the shared block through the handle — no
                // rebind, no realloc — so a plain env value-copy capture is
                // already correct in both directions (the same physics as the
                // `bytes.__set_u8` exclusion above). Forcing a cell regressed the
                // proven wasm_indexassign_noncopy_element_through_closure shape
                // to a lift refusal the moment List[String] gained a cell class
                // (cb7c00ee4's admission widening): the closure body's
                // index-assign-through-a-cell has no lowering, so the whole
                // lambda declined. FieldAssign/MapInsert stay: a map write IS
                // the functional-rebind family (`inplace_mutated_receiver`'s
                // map arms), and a record var has no cell class to regress.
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
        // The three sets are `HashSet`s, so `{:?}` ordered them by hash and the
        // same input printed differently between runs — unusable for diffing two
        // compiles against each other, which is the whole point of this channel.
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

/// The vars an element write (`xs[i] = v`) must share with a closure on the
/// native render. A native closure environment holds a COPY of the value, not
/// the block's handle, so a closure misses an element write made after it
/// captured the list (#5308: `hooks = [() => xs[0]]; xs[0] = 3` read the old
/// element). A copy is exact when no write can follow it while the closure is
/// alive, and it is what keeps a fill loop on the plain list: a sieve read by a
/// closure made after it paid 3.7x for a cell it did not need. So a var counts
/// only when some element write of it
///   - sits inside a closure that did not bind the var, or
///   - comes after a KEPT closure that captures it, or
///   - shares with that closure a loop that does not rebind the var.
/// A closure is not kept when it is an argument of a stdlib call that has
/// nowhere to put it ([`stdlib_call_keeps_closure`]) and that holds no write.
fn index_written_under_closure(body: &IrExpr) -> HashSet<VarId> {
    /// Where an event sits: its turn in evaluation order, the loops around
    /// it, and how many closures it is inside of.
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
        /// The next closure visited is the operand of a call that drops it.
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
            // The value and the operands run before the bind or the write.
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

/// Could a stdlib call hold on to a closure it is handed, in its answer, in an
/// argument it writes, or through another closure that takes one? A declared
/// type or a type variable counts as room for it.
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

/// Does `e` hold an element write at any depth?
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

/// The cell INNER classes this brick admits, chosen so the cell rides EXISTING drop
/// machinery end to end: a scalar inner leaves the slot raw (the cell block itself
/// frees flat); a FLAT-heap inner (one `rc_dec` fully frees it — the same
/// `one_level_exact` family the env capture classes use, plus `Bytes`) makes the
/// 1-slot cell physically a `DynListStr`-class block, so both the scope-end drop
/// (`heap_elem_lists` → `DropListStr`: dec slot 0, free the cell) and the env
/// capture (the nested-heap class → `$__drop_closure`'s `__drop_list_str` walk) are
/// already correct. A NESTED inner (`List[String]`, a Map, a record) is NOT admitted
/// — the bind falls through to the plain local path and `lift_lambda`'s
/// mutated-capture gate refuses the lift, an honest wall instead of the value-copy
/// miscompile.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CellClass {
    Scalar,
    FlatHeap,
    /// Native only: the declared Rc cell owns its typed payload recursively.
    /// Its Rust destructor replaces the wasm layout-specific sweep; reads and
    /// writes still use the same owned snapshot / take / store operations.
    NativeOwned,
    /// An inner whose exact free is a TYPE-SPECIFIC generated map sweep —
    /// `Map[String, <variant>]` / `Map[String, <all-scalar record>]` (the
    /// closure_capture_map fold class, #1143), the `map_named_value_drop` set.
    /// The len sweep classes above cannot serve it (the split layout's n value
    /// handles would leak), so: the cell's scope-end drop routes
    /// `optrec:<name>` (the 1-slot cell IS the wrapper shape — len@4 = 1
    /// always, so `DropWrapperRec` recurses into the @12 inner via the
    /// generated `$__drop_<name>` at last ref, then frees the cell), and the
    /// env capture rides the RICH class with a `cell:`-prefixed tag (the
    /// `__drop_env_rich` cell arms free the co-owned cell the same way).
    /// Reads/writes ride the generic heap arms — `materialized_call_arg`
    /// already seeds the inner's own route on every Dup'd read / taken old.
    Routed,
    /// An inner whose block is "len@4-counted OWNED slots, nothing deeper" —
    /// the STRUCTURAL rule, with (so far) two instances: a `Map[String,
    /// <scalar>]` (len counts the KEYS; the key slots are owned Strings, the
    /// value region is scalar — the word-count `bump` closure class) and a
    /// `List[<one-level-exact element>]` (len counts the elements; every slot
    /// is an owned handle whose single `rc_dec` is its full free — the
    /// fs_streaming `var seen` class). Both free through the SAME machinery:
    /// the cell's scope-end drop is the `DropListListStr` walk (cell slot →
    /// len-slot sweep → inner block → cell block) and the env capture takes
    /// `$__drop_closure`'s dedicated 4th header class (`__drop_cellmap`,
    /// whose sweep is len-generic and reads no interior bytes). NOT admitted:
    /// any inner whose slots need recursion of their own (a record-valued
    /// map, `List[List[String]]`) — a len-sweep would leak their interiors,
    /// so those keep the honest lift refusal until a routed cell class
    /// exists.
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
        // A list of ONE-LEVEL-EXACT elements (String, Bytes, List[scalar], a
        // Flat-class ctor like Option[<scalar>]): every len-counted slot is an
        // owned handle one `rc_dec` fully frees — the same physical shape as
        // the skv key region, so the same walk is exact. The predicate is the
        // registry-free one-level-exact subset (flat records/variants need
        // registry access this free fn does not have; they stay refused —
        // honestly — until the class takes `&self`).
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
    /// The registry-aware widening of [`cell_class_of`]: the free fn's classes
    /// first, then the ROUTED map class (`map_named_value_drop` needs the
    /// variant/record registries a free fn does not have). Every cell-class
    /// decision goes through THIS method so admission is one set.
    pub(crate) fn cell_class_of_ctx(&self, ty: &Ty) -> Option<CellClass> {
        cell_class_of(ty).or_else(|| self.map_named_value_drop(ty).map(|_| CellClass::Routed))
            .or_else(|| (crate::lower::owned_tco_slots() && is_heap_ty(ty)).then_some(CellClass::NativeOwned))
    }

    /// The address of a cell's single value slot (slot 0 of the 1-slot block).
    fn cell_slot_addr(&mut self, cell: ValueId) -> ValueId {
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(h), args: vec![cell] });
        let off = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: off, value: layout::slot_offset(0) as i64 });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off });
        addr
    }

    /// `var x = init` for a CELL var: lower the initializer as an owned value, alloc
    /// the 1-slot cell, move the value in (store + `Consume` — the record-slot
    /// move-in pattern), and register the cell's own scope-end drop (flat for a
    /// scalar inner; the `heap_elem_lists` walk for a flat-heap inner, which decs
    /// slot 0 then frees the cell). The var maps into `cell_of` ONLY — never
    /// `value_of` — so every read takes the fresh-load path.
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
                    // The inner needs its TYPE-SPECIFIC generated sweep
                    // (`$__drop_map_<V>` / `$__drop_map_rec_<R>`): the 1-slot
                    // cell IS the optrec wrapper shape (len@4 = 1 always), so
                    // `optrec:<name>` recurses into the @12 inner at last ref
                    // then frees the cell — the len sweeps would leak the split
                    // layout's n value handles.
                    let name = self
                        .map_named_value_drop(ty)
                        .expect("Routed admitted only via map_named_value_drop");
                    self.value_drops.entry(cell).or_default().named_route =
                        Some(format!("optrec:{name}"));
                } else if class == CellClass::LenOwnedSlots {
                    // The inner owns its len-counted slots (skv keys / one-exact
                    // list elements): the cell's scope-end drop is the NESTED
                    // DropListListStr walk (cell slot -> len-slot sweep -> inner
                    // block -> cell block); the flat heap_elem_lists sweep would
                    // dec only the inner handle and leak every owned slot.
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

    /// Preserve the checked binding type when materializing a native cell's
    /// occupant. In particular, empty fields of an anonymous record acquire
    /// the named record's Map/List kinds through ordinary binding lowering.
    fn lower_typed_cell_value(&mut self, ty: &Ty, value: &IrExpr) -> Result<ValueId, LowerError> {
        let temporary = self.fresh_synth_var();
        self.lower_bind(temporary, ty, value)?;
        self.value_for(temporary)
    }

    /// A value-position read of a CELL var: load slot 0 FRESH on every reference
    /// (never cached — an intervening closure call may have written the cell). A
    /// scalar is a plain slot `Load`; a heap inner borrows the slot handle then
    /// `Dup`s it (the same borrow-then-Dup the mutable-global heap read uses — the
    /// function owns a real reference a later cell write cannot invalidate), routed
    /// for its type-correct scope-end drop.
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

    /// ASSIGN through a CELL var's slot — the local mirror of
    /// `lower_mutable_global_assign`: a scalar stores directly; a heap inner builds
    /// the NEW value FIRST (the RHS may read the cell — `acc = acc + [x]`), takes
    /// the OLD slot handle via the same `$__mg_take` accessor (the slot's owned
    /// reference transfers out), drops it by its type route, then stores+`Consume`s
    /// the new value in. A modeled (non-executable) frame must WALL — eliding a
    /// shared-cell write diverges (the write is an effect the closure observes).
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

/// Read counts for EVERY variable in a body — the whole-body half of the fold's
/// liveness test (see `LowerCtx::var_read_counts`). One pass.
///
/// A read inside a loop body or a lambda of a variable bound OUTSIDE it runs
/// again on the next iteration or call, so it counts twice: one syntactic
/// read there is not the variable's last. Without this, `let w = if c then s
/// else t` in a loop body passed the fold's last-reader gate (`t` is named
/// once), the fold rebound `t`'s slot to `s`, and every later iteration read
/// `s` through `t` (#3532).
pub(crate) fn collect_var_read_counts(body: &IrExpr) -> HashMap<VarId, u32> {
    struct C {
        counts: HashMap<VarId, u32>,
        /// The variables bound inside each enclosing loop body / lambda.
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
