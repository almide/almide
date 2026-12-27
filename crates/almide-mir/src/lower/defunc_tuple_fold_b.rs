/// The accumulator variables an `(scalar, Option[scalar])` fold threads through
/// its body.
///
/// All four are `VarId` and were adjacent positional parameters — any
/// transposition type-checks and then reads or writes the wrong slot, which
/// produces a wrong VALUE rather than a compile error.
#[derive(Copy, Clone)]
pub(crate) struct OptFoldAcc {
    /// The accumulator tuple.
    pub acc: VarId,
    /// The `found` flag of the accumulator's Option half.
    pub found: VarId,
    /// The destructured `found` tag.
    pub found_tag: VarId,
    /// The destructured `found` payload.
    pub found_val: VarId,
}

/// [`OptFoldAcc`] plus the lambda's element parameter.
///
/// Projection needs the element parameter (it appears in the body being
/// projected); emitting the body does not, which is why the two are separate
/// types rather than one with a field nobody reads.
#[derive(Copy, Clone)]
pub(crate) struct OptFoldVars {
    pub param: VarId,
    pub acc: OptFoldAcc,
}

/// Where the fold's state lives while its body is emitted.
#[derive(Copy, Clone)]
pub(crate) struct OptFoldSlots {
    /// The accumulator's scalar half.
    pub scalar: ValueId,
    /// The Option half's tag slot.
    pub tag: ValueId,
    /// The Option half's payload slot.
    pub val: ValueId,
}

/// The GATE of [`LowerCtx::try_lower_defunc_opt_tuple_fold`] — a
/// `(scalar, Option[scalar])` accumulator seeded `(e0, none)`, the body a
/// single acc-pair destructure over a tail tree. Returns the destructured
/// component vars `(p_var, found_var)`.
fn plan_opt_tuple_fold(
    params: &[(VarId, Ty)],
    body: &IrExpr,
    init: &IrExpr,
    result_ty: &Ty,
) -> Option<(VarId, VarId)> {
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_ir::{IrPattern, IrStmtKind};
    match result_ty {
        Ty::Tuple(ts)
            if ts.len() == 2
                && !is_heap_ty(&ts[0])
                && matches!(&ts[1],
                    Ty::Applied(TypeConstructorId::Option, a)
                        if a.len() == 1 && !is_heap_ty(&a[0])) => {}
        _ => return None,
    }
    // Seed: (e0, none).
    let IrExprKind::Tuple { elements: init_elems } = &init.kind else { return None };
    if init_elems.len() != 2 || !matches!(init_elems[1].kind, IrExprKind::OptionNone) {
        return None;
    }
    let acc_var = params[0].0;
    let IrExprKind::Block { stmts, expr: Some(_) } = &body.kind else { return None };
    if stmts.len() != 1 {
        return None;
    }
    let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements: pats }, value } =
        &stmts[0].kind
    else {
        return None;
    };
    if pats.len() != 2 || !matches!(&value.kind, IrExprKind::Var { id } if *id == acc_var) {
        return None;
    }
    let IrPattern::Bind { var: p_var, .. } = &pats[0] else { return None };
    let IrPattern::Bind { var: found_var, .. } = &pats[1] else { return None };
    Some((*p_var, *found_var))
}

impl LowerCtx {

    /// C1 defunc for a `(scalar, Option[scalar])` accumulator fold — the wav
    /// find_chunk_at scanner: `fold(range, (pos, none), (state, _) => { let (p, found)
    /// = state; match found { some(_) => state, none => <if-tree over (p', none|some)> } })`.
    /// The Option component runs as TWO scalar locals (tag: 0=none/1=some, payload);
    /// every tail leaf is projected per SUB-component (the match-over-found becomes an
    /// `if tag != 0`). After the loop the Option materializes ONCE — a cap-1 block whose
    /// len field is OVERWRITTEN with the tag (len-as-tag, no branch) and which this
    /// SCOPE owns; the result tuple holds it as a BORROWED slot (view semantics — the
    /// downstream `.1` projection Dup-acquires). Fully rolled back outside the shape.
    ///
    /// The body lowers ONCE per iteration as a UNIT control tree (Block stmts and `if`
    /// conds emitted a single time); each tuple LEAF computes all three component values
    /// and SetLocals them together. (The earlier per-sub-component PROJECTION re-lowered
    /// shared preambles up to 3× — value-identical because scalar-only, but it emitted
    /// 3× the CallFn ops and permanently tripped the corpus `mir <= ir` caps gate.)
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_lower_defunc_opt_tuple_fold(
        &mut self,
        xs: &IrExpr,
        lambda: DefuncLambda<'_>,
        init: &IrExpr,
        fuse_index: Option<VarId>,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let DefuncLambda { params, body } = lambda;
        use crate::{IntOp, PrimKind};
        
        use almide_ir::{BinOp, IrPattern};
        let (p_var, found_var) = plan_opt_tuple_fold(params, body, init, result_ty)?;
        let acc_var = params[0].0;
        let IrExprKind::Tuple { elements: init_elems } = &init.kind else { return None };
        let IrExprKind::Block { expr: Some(tail), .. } = &body.kind else { return None };
        // Synthetic vars standing for the tag/payload locals inside projected trees.
        let base = crate::lower::desugar_var_seed();
        let ft = VarId(base);
        let fv = VarId(base + 1);

        #[derive(Clone, Copy, PartialEq)]
        enum Comp {
            C0,
            C1Tag,
            C1Val,
        }
        fn subst_var(e: &IrExpr, from: VarId, to: VarId) -> IrExpr {
            let mut out = e.clone();
            fn walk(e: IrExpr, from: VarId, to: VarId) -> IrExpr {
                let mut e = e.map_children(&mut |c| walk(c, from, to));
                if let IrExprKind::Var { id } = &mut e.kind {
                    if *id == from {
                        *id = to;
                    }
                }
                e
            }
            out = walk(out, from, to);
            out
        }
        fn int_expr(kind: IrExprKind, like: &IrExpr) -> IrExpr {
            IrExpr { kind, ty: Ty::Int, span: like.span.clone(), def_id: like.def_id }
        }
        fn tag_of(e: &IrExpr, found_var: VarId, ft: VarId) -> Option<IrExpr> {
            match &e.kind {
                IrExprKind::OptionNone => Some(int_expr(IrExprKind::LitInt { value: 0 }, e)),
                IrExprKind::OptionSome { .. } => {
                    Some(int_expr(IrExprKind::LitInt { value: 1 }, e))
                }
                IrExprKind::Var { id } if *id == found_var => {
                    Some(int_expr(IrExprKind::Var { id: ft }, e))
                }
                _ => None,
            }
        }
        fn val_of(e: &IrExpr, found_var: VarId, fv: VarId) -> Option<IrExpr> {
            match &e.kind {
                IrExprKind::OptionNone => Some(int_expr(IrExprKind::LitInt { value: 0 }, e)),
                IrExprKind::OptionSome { expr } => Some((**expr).clone()),
                IrExprKind::Var { id } if *id == found_var => {
                    Some(int_expr(IrExprKind::Var { id: fv }, e))
                }
                _ => None,
            }
        }
        fn project(e: &IrExpr, comp: Comp, vars: OptFoldVars) -> Option<IrExpr> {
            let OptFoldVars { param: p_var, acc } = vars;
            let OptFoldAcc { acc: acc_var, found: found_var, found_tag: ft, found_val: fv } = acc;
            match &e.kind {
                IrExprKind::Tuple { elements } if elements.len() == 2 => match comp {
                    Comp::C0 => Some(elements[0].clone()),
                    Comp::C1Tag => tag_of(&elements[1], found_var, ft),
                    Comp::C1Val => val_of(&elements[1], found_var, fv),
                },
                IrExprKind::Var { id } if *id == acc_var => Some(match comp {
                    Comp::C0 => int_expr(IrExprKind::Var { id: p_var }, e),
                    Comp::C1Tag => int_expr(IrExprKind::Var { id: ft }, e),
                    Comp::C1Val => int_expr(IrExprKind::Var { id: fv }, e),
                }),
                IrExprKind::If { cond, then, else_ } => {
                    let t = project(then, comp, vars)?;
                    let el = project(else_, comp, vars)?;
                    Some(IrExpr {
                        kind: IrExprKind::If {
                            cond: cond.clone(),
                            then: Box::new(t),
                            else_: Box::new(el),
                        },
                        ty: Ty::Int,
                        span: e.span.clone(),
                        def_id: e.def_id,
                    })
                }
                IrExprKind::Block { stmts, expr: Some(tail) } => {
                    let t = project(tail, comp, vars)?;
                    Some(IrExpr {
                        kind: IrExprKind::Block {
                            stmts: stmts.clone(),
                            expr: Some(Box::new(t)),
                        },
                        ty: Ty::Int,
                        span: e.span.clone(),
                        def_id: e.def_id,
                    })
                }
                // `match found { some(b) => X, none => Y }` → `if ft != 0 then X[b:=fv] else Y`.
                IrExprKind::Match { subject, arms }
                    if matches!(&subject.kind, IrExprKind::Var { id } if *id == found_var)
                        && arms.len() == 2
                        && arms.iter().all(|a| a.guard.is_none()) =>
                {
                    project_found_match(e, arms, comp, vars)
                }
                _ => None,
            }
        }
        /// The `match found { some(b) => X, none => Y }` arm of `project` —
        /// `if ft != 0 then X[b:=fv] else Y`. Verbatim.
        fn project_found_match(
            e: &IrExpr,
            arms: &[almide_ir::IrMatchArm],
            comp: Comp,
            vars: OptFoldVars,
        ) -> Option<IrExpr> {
            let OptFoldVars { acc, .. } = vars;
            let fv = acc.found_val;
            let ft = acc.found_tag;

                    let some_arm = arms.iter().find(|a| matches!(a.pattern, IrPattern::Some { .. }))?;
                    let none_arm = arms
                        .iter()
                        .find(|a| matches!(a.pattern, IrPattern::None | IrPattern::Wildcard))?;
                    let some_body = match &some_arm.pattern {
                        IrPattern::Some { inner } => match &**inner {
                            IrPattern::Bind { var, .. } => subst_var(&some_arm.body, *var, fv),
                            IrPattern::Wildcard => some_arm.body.clone(),
                            _ => return None,
                        },
                        _ => return None,
                    };
                    let t = project(&some_body, comp, vars)?;
                    let el = project(&none_arm.body, comp, vars)?;
                    let cond = int_expr(
                        IrExprKind::BinOp {
                            op: BinOp::Neq,
                            left: Box::new(int_expr(IrExprKind::Var { id: ft }, e)),
                            right: Box::new(int_expr(IrExprKind::LitInt { value: 0 }, e)),
                        },
                        e,
                    );
                    Some(IrExpr {
                        kind: IrExprKind::If {
                            cond: Box::new(cond),
                            then: Box::new(t),
                            else_: Box::new(el),
                        },
                        ty: Ty::Int,
                        span: e.span.clone(),
                        def_id: e.def_id,
                    })
        }
        // The tail must be a projectable component tree (the gate) — checked up front so
        // the single-pass emitter below never leaves partial control flow on a decline.
        let acc = OptFoldAcc { acc: acc_var, found: found_var, found_tag: ft, found_val: fv };
        let vars = OptFoldVars { param: p_var, acc };
        if project(tail, Comp::C0, vars).is_none()
            || project(tail, Comp::C1Tag, vars).is_none()
            || project(tail, Comp::C1Val, vars).is_none()
        {
            return None;
        }

        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let vo_snapshot = self.value_of.clone();
        macro_rules! bail {
            () => {{
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                self.value_of = vo_snapshot;
                return None;
            }};
        }
        // Locals: s0 = seed.0; tag = 0; val = 0.
        let s0 = match self.lower_scalar_value(&init_elems[0]) {
            Some(v) => self.own_scalar_slot(v),
            None => bail!(),
        };
        let tloc = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: tloc, value: 0 });
        let vloc = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: vloc, value: 0 });
        self.value_of.insert(p_var, s0);
        self.value_of.insert(ft, tloc);
        self.value_of.insert(fv, vloc);

        // Source loop (same skeleton as the scalar-tuple fold).
        let list_v = match self
            .lower_call_args(std::slice::from_ref(xs))
            .ok()
            .and_then(|mut a| a.pop())
        {
            Some(CallArg::Handle(v)) => v,
            _ => bail!(),
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });
        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });
        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond_v, op: IntOp::Lt, a: i_v, b: len_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });
        let eight = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: eight, value: 8 });
        let i8_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: i8_v, op: IntOp::Mul, a: i_v, b: eight });
        let base_addr = self.load_addr(h, 12);
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: base_addr, b: i8_v });
        let elem = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(elem), args: vec![addr] });
        self.value_of.insert(params[1].0, elem);
        if let Some(iv) = fuse_index {
            self.value_of.insert(iv, i_v);
        }
        let body_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.in_defunc_body += 1;
        self.scalar_loop_depth += 1;
        let slots = OptFoldSlots { scalar: s0, tag: tloc, val: vloc };
        let emitted = self.emit_opt_tuple_fold_body(tail, acc, slots);
        self.scalar_loop_depth -= 1;
        self.in_defunc_body -= 1;
        self.in_frame -= 1;
        if emitted.is_none() {
            bail!();
        }
        self.drop_arm_locals(body_mark);
        // The step into a fresh value, then the counter's own slot: a value
        // defined twice renders as a second (shadowing) local on native.
        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);

        // Materialize the Option ONCE: a cap-1 len-as-tag block — store the payload,
        // then OVERWRITE len(@4) with the tag (0 → none, 1 → some; cap stays 1).
        let one2 = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one2, value: 1 });
        let opt = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: opt,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: one2 },
        });
        // A scalar payload (`vloc` is a scalar local): the native leg reads
        // the block as an `Option<i64>` built from the carried tag.
        crate::option_blocks::record(&self.fn_name, opt);
        let oh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(oh), args: vec![opt] });
        let pslot = self.load_addr(oh, 12);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![pslot, vloc] });
        let lslot = self.load_addr(oh, 4);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 4 }, dst: None, args: vec![lslot, tloc] });
        // The SCOPE owns the Option block; the tuple below only borrows it.
        self.live_heap_handles.push(opt);

        // The (scalar, Option) result tuple — slot1 is the BORROWED Option handle.
        let two = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: two, value: 2 });
        let tup = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: tup,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: two },
        });
        let th = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(th), args: vec![tup] });
        let s0slot = self.load_addr(th, 12);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![s0slot, s0] });
        let s1slot = self.load_addr(th, 20);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![s1slot, oh] });
        self.materialized_aggregates.insert(tup);
        self.last_call_had_unlifted_closure = false;
        Some(tup)
    }

    /// The tuple-LEAF arm of [`Self::emit_opt_tuple_fold_body`] — split for the
    /// complexity budget. Computes all three component values (they read the
    /// OLD locals), then SetLocals the three loop-carried locals together.
    fn emit_opt_tuple_fold_leaf(
        &mut self,
        elements: &[IrExpr],
        found_var: VarId,
        slots: OptFoldSlots,
    ) -> Option<()> {
        let OptFoldSlots { scalar: s0, tag: tloc, val: vloc } = slots;
        let n0 = self.lower_scalar_value(&elements[0])?;
        let (nt, nv) = match &elements[1].kind {
            IrExprKind::OptionNone => {
                let z0 = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: z0, value: 0 });
                let z1 = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: z1, value: 0 });
                (z0, z1)
            }
            IrExprKind::OptionSome { expr } => {
                let one = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: one, value: 1 });
                let v = self.lower_scalar_value(expr)?;
                (one, v)
            }
            IrExprKind::Var { id } if *id == found_var => (tloc, vloc),
            _ => return None,
        };
        self.ops.push(Op::SetLocal { local: s0, src: n0 });
        self.ops.push(Op::SetLocal { local: tloc, src: nt });
        self.ops.push(Op::SetLocal { local: vloc, src: nv });
        Some(())
    }

    /// SINGLE-PASS body emitter for the (scalar, Option[scalar]) fold: walk the tail as
    /// a UNIT control tree — Block statements and `if` conditions lower exactly ONCE —
    /// and at each tuple LEAF compute all three component values (scalar, tag, payload)
    /// before SetLocal-ing the three loop-carried locals together. A `state` leaf (the
    /// unchanged accumulator) emits nothing. The shape was pre-validated by `project`
    /// (the gate), so a `None` here only rolls back through the caller's marks.
    #[allow(clippy::too_many_arguments)]
    fn emit_opt_tuple_fold_body(
        &mut self,
        e: &IrExpr,
        acc: OptFoldAcc,
        slots: OptFoldSlots,
    ) -> Option<()> {
        let OptFoldAcc { acc: acc_var, found: found_var, found_tag: _ft, found_val: fv } = acc;
        let OptFoldSlots { tag: tloc, .. } = slots;
        use almide_ir::IrPattern;
        match &e.kind {
            // The unchanged-accumulator leaf (`some(_) => state`): all three locals keep
            // their values — no ops.
            IrExprKind::Var { id } if *id == acc_var => Some(()),
            // A tuple LEAF `(e0, none | some(x) | found)` — compute all three component
            // values FIRST (they read the OLD locals), then SetLocal together.
            IrExprKind::Tuple { elements } if elements.len() == 2 => {
                self.emit_opt_tuple_fold_leaf(elements, found_var, slots)
            }
            // A shared preamble Block: statements lower ONCE; per-iteration heap locals
            // (a `let id = bytes_to_string(…)` String) are freed within the frame.
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                let mark = self.live_heap_handles.len();
                self.in_frame += 1;
                let mut ok = true;
                for st in stmts {
                    if self.lower_stmt(st).is_err() {
                        ok = false;
                        break;
                    }
                }
                let r = if ok {
                    self.emit_opt_tuple_fold_body(tail, acc, slots)
                } else {
                    None
                };
                self.drop_arm_locals(mark);
                self.in_frame -= 1;
                r
            }
            // `if cond then A else B` — the cond lowers ONCE (its transient temps freed
            // in the cond frame); each arm recurses as a unit arm (no merged value).
            IrExprKind::If { cond, then, else_ } => {
                let c = self.lower_heap_result_cond(cond)?;
                self.ops.push(Op::IfThen { cond: c, dst: None });
                let t = self.emit_opt_tuple_fold_body(then, acc, slots);
                self.ops.push(Op::Else { val: None });
                let el = t.and_then(|_| {
                    self.emit_opt_tuple_fold_body(else_, acc, slots)
                });
                self.ops.push(Op::EndIf { val: None });
                el
            }
            // `match found { some(b) => X, none => Y }` — the tag local IS the cond
            // (0 = none / 1 = some); the some-arm binder rebinds to the payload var.
            IrExprKind::Match { subject, arms }
                if matches!(&subject.kind, IrExprKind::Var { id } if *id == found_var)
                    && arms.len() == 2
                    && arms.iter().all(|a| a.guard.is_none()) =>
            {
                let some_arm = arms.iter().find(|a| matches!(a.pattern, IrPattern::Some { .. }))?;
                let none_arm = arms
                    .iter()
                    .find(|a| matches!(a.pattern, IrPattern::None | IrPattern::Wildcard))?;
                let some_body = match &some_arm.pattern {
                    IrPattern::Some { inner } => match &**inner {
                        IrPattern::Bind { var, .. } => {
                            crate::lower::subst_var_ir(&some_arm.body, *var, fv)
                        }
                        IrPattern::Wildcard => some_arm.body.clone(),
                        _ => return None,
                    },
                    _ => return None,
                };
                self.ops.push(Op::IfThen { cond: tloc, dst: None });
                let t = self.emit_opt_tuple_fold_body(
                    &some_body, acc, slots,
                );
                self.ops.push(Op::Else { val: None });
                let el = t.and_then(|_| {
                    self.emit_opt_tuple_fold_body(
                        &none_arm.body, acc, slots,
                    )
                });
                self.ops.push(Op::EndIf { val: None });
                el
            }
            _ => None,
        }
    }
}
