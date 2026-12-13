/// GUARD-ELSE → conditional (Phase A of the v1→v0 parity plan). `guard cond else E; rest`
/// is a CONDITIONAL EARLY EXIT: when `!cond`, `E` becomes the result (a function early
/// return, or a loop `continue`/`break`). v1 has no early-return op, so DEFERRING it
/// (always-continue) silently miscompiled the `!cond` path (`guard len>0 else err();
/// ok(x)` returned ok for the empty input). This PURE IR rewrite restructures the block
/// so the SAME control flow runs through the proven `if` machinery:
///
///   `{ pre…; guard cond else E; rest…; tail }`
///     → `{ pre…; if cond then { rest…; tail } else E' }`
///
/// where `E'` is `E` verbatim EXCEPT, in a LOOP-BODY statement list, a `continue` becomes
/// `()`: there `guard cond else continue; rest` means "skip the rest of THIS iteration when
/// `!cond`", which is exactly `if cond then { rest } else ()` — eliminating the `continue`
/// node so the scalar-loop path (which declines a body with `continue`/`break`) accepts it.
/// In a NESTED block (an `if` arm inside the loop) the `continue` stays verbatim: there
/// `rest` is not the rest of the iteration, so `()` would fall through (#4386). A `break` stays verbatim (it needs
/// real loop-exit — the residual guard-break shapes wall until break support lands). A
/// function-body guard's `E` (an `err(…)`/value) makes the `if` the block TAIL → the proven
/// heap/scalar-result-`if` handles the early-return value.
///
/// CALL-COUNT-INVARIANT: `cond`, `E`, and each `rest` statement appear EXACTLY ONCE before
/// and after (no duplication — `rest` nests in ONE arm), so `mir == ir` holds and the caps
/// gate stays exact without re-running. Recurses into every block (function body, loop
/// bodies, `if`/`match` arms) and handles CHAINED guards (a second guard in `rest` is
/// rewritten by the recursive call on the constructed then-block).
pub fn desugar_guard(body: &IrExpr) -> Option<IrExpr> {
    let mut changed = false;
    let rewritten = desugar_guard_rec(body.clone(), RET_POS, &mut changed);
    changed.then_some(rewritten)
}

/// Apply the FULL pre-lowering desugar fixpoint — the EXACT sequence (and order)
/// `lower_body_into` runs before it lowers a body: guard → beta-reduce → tuple-unwrap-or →
/// effect-unwrap → heap-branches, restarting from the top after each rewrite. The MIR the
/// lowering emits reflects this fully-desugared tree, so any consumer that must count calls /
/// interps 1:1 against the MIR (the caps `mir == ir` gate, the interp-coverage count in
/// classify_corpus) MUST read the SAME tree — otherwise a tail-duplicating rewrite (a
/// let-bound `match` pushing its continuation into each arm) duplicates a call in the MIR that
/// the under-desugared count never sees (the `option.unwrap_or((tuple)); f(r.0)` mir>ir breach).
/// This is the single "desugar-before-both" source of truth; callers use it instead of
/// hand-picking a subset of the desugars.
/// COMPACT IR pretty-printer for desugar debugging (env-gated via `ALMIDE_DBG_DESUGAR_FN`). Shows the
/// tree structure — `Block`, `Match`/`If` with per-arm patterns, `Call` targets, `Try`/`Unwrap`,
/// ctors, `Var`/`Lit` — concise enough to `diff` two desugared bodies (e.g. a derived-Codec
/// `decode` vs the proven separate-bind form) and pinpoint where they diverge. NOT used at
/// runtime; a pure diagnostic reachable through `dump_desugared_ir`.
pub fn dump_ir(e: &IrExpr) -> String {
    fn go(e: &IrExpr, ind: usize, out: &mut String) {
        use almide_ir::IrExprKind as K;
        match &e.kind {
            K::Block { .. } | K::Match { .. } | K::If { .. } => go_control(e, ind, out),
            _ => go_value(e, ind, out),
        }
    }
    fn go_control(e: &IrExpr, ind: usize, out: &mut String) {
        use almide_ir::{IrExprKind as K, IrStmtKind as S};
        let pad = "  ".repeat(ind);
        match &e.kind {
            K::Block { stmts, expr } => {
                out.push_str(&format!("{pad}Block\n"));
                for s in stmts {
                    match &s.kind {
                        S::Bind { var, value, .. } => {
                            out.push_str(&format!("{pad}  let v{}=\n", var.0));
                            go(value, ind + 2, out);
                        }
                        S::Expr { expr } => {
                            out.push_str(&format!("{pad}  expr\n"));
                            go(expr, ind + 2, out);
                        }
                        other => out.push_str(&format!("{pad}  stmt({other:?})\n")),
                    }
                }
                if let Some(t) = expr {
                    out.push_str(&format!("{pad}  tail\n"));
                    go(t, ind + 2, out);
                }
            }
            K::Match { subject, arms } => {
                out.push_str(&format!("{pad}Match\n{pad}  subj\n"));
                go(subject, ind + 2, out);
                for a in arms {
                    out.push_str(&format!("{pad}  arm {:?} =>\n", a.pattern));
                    go(&a.body, ind + 2, out);
                }
            }
            K::If { cond, then, else_ } => {
                out.push_str(&format!("{pad}If\n{pad}  cond\n"));
                go(cond, ind + 2, out);
                out.push_str(&format!("{pad}  then\n"));
                go(then, ind + 2, out);
                out.push_str(&format!("{pad}  else\n"));
                go(else_, ind + 2, out);
            }
            _ => unreachable!("caller matched the control forms"),
        }
    }
    fn go_value(e: &IrExpr, ind: usize, out: &mut String) {
        use almide_ir::IrExprKind as K;
        let pad = "  ".repeat(ind);
        match &e.kind {
            K::Call { target, args, .. } => {
                out.push_str(&format!("{pad}Call({})\n", crate::lower::call_target_kind(target)));
                for a in args {
                    go(a, ind + 1, out);
                }
            }
            K::Try { expr } => {
                out.push_str(&format!("{pad}Try\n"));
                go(expr, ind + 1, out);
            }
            K::Unwrap { expr } => {
                out.push_str(&format!("{pad}Unwrap\n"));
                go(expr, ind + 1, out);
            }
            K::ResultOk { expr } => {
                out.push_str(&format!("{pad}Ok\n"));
                go(expr, ind + 1, out);
            }
            K::ResultErr { expr } => {
                out.push_str(&format!("{pad}Err\n"));
                go(expr, ind + 1, out);
            }
            K::Record { name, fields } => {
                out.push_str(&format!("{pad}Record({:?}, {} fields)\n", name, fields.len()));
                for f in fields {
                    go(&f.1, ind + 1, out);
                }
            }
            K::Var { id } => out.push_str(&format!("{pad}v{}\n", id.0)),
            K::UnwrapOr { expr, fallback } => {
                out.push_str(&format!("{pad}UnwrapOr\n{pad}  val\n"));
                go(expr, ind + 2, out);
                out.push_str(&format!("{pad}  else\n"));
                go(fallback, ind + 2, out);
            }
            K::IndexAccess { object, index } => {
                out.push_str(&format!("{pad}Index\n"));
                go(object, ind + 1, out);
                go(index, ind + 1, out);
            }
            K::Member { object, field } => {
                out.push_str(&format!("{pad}Member(.{})\n", field.as_str()));
                go(object, ind + 1, out);
            }
            other => out.push_str(&format!("{pad}{}\n", crate::lower::kind_name(other))),
        }
    }
    let mut s = String::new();
    go(e, 0, &mut s);
    s
}

/// Env-gated desugar dump: when `ALMIDE_DBG_DESUGAR_FN == fn_name`, print the fully-desugared body so the
/// derived-Codec `decode` chain can be diffed against the proven separate-bind form. No-op otherwise.
pub fn dump_desugared_ir(
    fn_name: &str,
    body: &IrExpr,
    layouts: &crate::lower::VariantLayouts,
    record_layouts: &crate::lower::RecordLayouts,
) {
    if !crate::trace::enabled_for("ALMIDE_DBG_DESUGAR_FN", fn_name) {
        return;
    }
    let desugared = desugar_all(body, fn_name == "main", layouts, record_layouts, &[]);
    if crate::trace::enabled("ALMIDE_DBG_DESUGAR_RAW") {
        crate::trace::trace("ALMIDE_DBG_DESUGAR_FN", || format!("=== RAW {fn_name} ===\n{desugared:#?}"));
    } else {
        crate::trace::trace("ALMIDE_DBG_DESUGAR_FN", || format!(
            "=== DESUGARED {fn_name} ===\n{}", dump_ir(&desugared)));
    }
}

/// Resolve a UFCS / derived-method `Call`/`TailCall` whose target is `CallTarget::Method
/// { object, method }` to the concrete free function it names — the SAME resolution the v0
/// emitter does at emit time (`emit_wasm/calls_p2.rs`'s `Method` catch-all): a `Ty::Named(T)`
/// receiver → the derived/user fn `T.method` (`p.encode()` → `Person.encode(p)`), an
/// already-qualified `method` (contains '.') → that name verbatim. The receiver becomes the
/// FIRST argument, matching v0 (`emit_expr(object)` then the args). An unresolvable Method
/// (a non-`Named` receiver with a bare method — e.g. a stdlib UFCS the frontend left as Method)
/// is LEFT in place, so it still walls honestly rather than resolving to a bogus name. Run in
/// BOTH the real lowering (`lower_body_into`) and the `count_ir_calls` gate (`desugar_all`) so
/// `mir == ir` holds by construction. Returns `None` when no Method was rewritten.
pub fn desugar_method_calls(
    body: &IrExpr,
    record_layouts: &crate::lower::RecordLayouts,
) -> Option<IrExpr> {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    use almide_ir::{CallTarget, IrExpr, IrExprKind};
    use almide_lang::types::Ty;

    struct V<'a> {
        changed: bool,
        record_layouts: &'a crate::lower::RecordLayouts,
    }
    impl IrMutVisitor for V<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let (target, args) = match &mut e.kind {
                IrExprKind::Call { target, args, .. } => (target, args),
                IrExprKind::TailCall { target, args } => (target, args),
                _ => return,
            };
            if let Some(field_ty) = self.named_fn_field_ty(target) {
                rewrite_to_field_call(target, field_ty);
                self.changed = true;
                return;
            }
            if structural_record_receiver(target) {
                let Some(field_ty) = structural_fn_field_ty(target) else { return };
                rewrite_to_field_call(target, field_ty);
                self.changed = true;
                return;
            }
            let Some(name) = resolved_free_fn_name(target) else { return };
            if let CallTarget::Method { object, .. } = target {
                let obj = (**object).clone();
                let mut new_args = Vec::with_capacity(args.len() + 1);
                new_args.push(obj);
                new_args.append(args);
                *args = new_args;
            }
            *target = CallTarget::Named {
                name: almide_lang::intern::sym(&name),
            };
            self.changed = true;
        }
    }

    impl V<'_> {
        fn named_fn_field_ty(&self, target: &CallTarget) -> Option<Ty> {
            let CallTarget::Method { object, method } = target else { return None };
            if method.as_str().contains('.') {
                return None;
            }
            let Ty::Named(n, _) = &object.ty else { return None };
            crate::lower::canonical_record_key(self.record_layouts, n.as_str())
                .and_then(|k| self.record_layouts.get(k))
                .and_then(|(_names, fields)| {
                    fields
                        .iter()
                        .find(|(fname, _)| fname == method)
                        .map(|(_, t)| t.clone())
                })
                .filter(|t| matches!(t, Ty::Fn { .. }))
        }
    }

    fn rewrite_to_field_call(target: &mut CallTarget, field_ty: Ty) {
        if let CallTarget::Method { object, method } = &*target {
            let callee = IrExpr {
                kind: IrExprKind::Member { object: object.clone(), field: *method },
                ty: field_ty,
                span: None,
                def_id: None,
            };
            *target = CallTarget::Computed { callee: Box::new(callee) };
        }
    }

    fn structural_record_receiver(target: &CallTarget) -> bool {
        matches!(target,
            CallTarget::Method { object, .. }
                if matches!(&object.ty, Ty::Record { .. } | Ty::OpenRecord { .. }))
    }

    fn structural_fn_field_ty(target: &CallTarget) -> Option<Ty> {
        let CallTarget::Method { object, method } = target else { return None };
        match &object.ty {
            Ty::Record { fields } | Ty::OpenRecord { fields } => fields
                .iter()
                .find(|(n, _)| *n == *method)
                .map(|(_, t)| t.clone()),
            _ => None,
        }
    }

    fn resolved_free_fn_name(target: &CallTarget) -> Option<String> {
        let CallTarget::Method { object, method } = target else { return None };
        if method.as_str().contains('.') {
            return Some(method.as_str().to_string());
        }
        if let Ty::Named(n, _) = &object.ty {
            return Some(format!("{}.{}", n.as_str(), method.as_str()));
        }
        Some(method.as_str().to_string())
    }

    let mut v = V { changed: false, record_layouts };
    let mut out = body.clone();
    v.visit_expr_mut(&mut out);
    if v.changed {
        Some(out)
    } else {
        None
    }
}

/// `list.sort_by(xs, (x) => key)` → `list.sort_by_keys(xs, list.map(xs, (x) => key))` —
/// v0's `sort_by_cached_key` semantics made structural (C-055: the key fn runs ONCE PER
/// ELEMENT, n calls, on BOTH targets). The map leg then takes the DEFUNC inline path, so
/// a side-effectful key (`(x) => { calls = calls + 1; x }` — sort_by_call_count) mutates
/// its capture DIRECTLY and correctly; the sort itself is the closure-free
/// `list.sort_by_keys` self-host. Gated to a Var/literal source (no double evaluation),
/// an INLINE single-param lambda, and Int elements/keys (the self-host's domain).
pub fn desugar_sort_by_cached_keys(body: &IrExpr) -> Option<IrExpr> {
    if crate::lower::owned_tco_slots() { return None; }
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    use almide_lang::intern::sym;
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    struct V {
        changed: bool,
    }
    impl IrMutVisitor for V {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let hit = matches!(&e.kind,
                IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                if module.as_str() == "list" && func.as_str() == "sort_by" && args.len() == 2
                    && matches!(&args[0].kind, IrExprKind::Var { .. } | IrExprKind::List { .. })
                    && matches!(&args[0].ty, Ty::Applied(TypeConstructorId::List, a)
                        if a.len() == 1 && matches!(a[0], Ty::Int))
                    && matches!(&args[1].kind, IrExprKind::Lambda { params, .. } if params.len() == 1)
                    && matches!(&args[1].ty, Ty::Fn { ret, .. } if **ret == Ty::Int));
            if !hit {
                return;
            }
            let IrExprKind::Call { args, .. } = &e.kind else { unreachable!() };
            let xs = args[0].clone();
            let lam = args[1].clone();
            let keys = IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module { module: sym("list"), func: sym("map"), def_id: None },
                    args: vec![xs.clone(), lam],
                    type_args: vec![],
                },
                ty: xs.ty.clone(),
                span: e.span.clone(),
                def_id: None,
            };
            e.kind = IrExprKind::Call {
                target: CallTarget::Module {
                    module: sym("list"),
                    func: sym("sort_by_keys"),
                    def_id: None,
                },
                args: vec![xs, keys],
                type_args: vec![],
            };
            self.changed = true;
        }
    }
    let mut v = V { changed: false };
    let mut out = body.clone();
    v.visit_expr_mut(&mut out);
    if v.changed {
        Some(out)
    } else {
        None
    }
}

pub fn desugar_all(
    body: &IrExpr,
    unit_main: bool,
    layouts: &crate::lower::VariantLayouts,
    record_layouts: &crate::lower::RecordLayouts,
    params: &[almide_ir::IrParam],
) -> IrExpr {
    let mut cur = body.clone();
    while let Some(r) = desugar_all_try_one_pass(&cur, unit_main, layouts, record_layouts, params)
    {
        cur = r;
    }
    cur
}

fn desugar_all_try_one_pass(
    cur: &IrExpr,
    unit_main: bool,
    layouts: &crate::lower::VariantLayouts,
    record_layouts: &crate::lower::RecordLayouts,
    params: &[almide_ir::IrParam],
) -> Option<IrExpr> {
    desugar_all_try_call_access_passes(cur, unit_main, layouts, record_layouts, params)
        .or_else(|| desugar_all_try_match_branch_passes(cur, unit_main, layouts))
}

fn desugar_all_try_call_access_passes(
    cur: &IrExpr,
    unit_main: bool,
    layouts: &crate::lower::VariantLayouts,
    record_layouts: &crate::lower::RecordLayouts,
    params: &[almide_ir::IrParam],
) -> Option<IrExpr> {
    desugar_method_calls(cur, record_layouts)
        .or_else(|| desugar_assert_calls(cur))
        .or_else(|| desugar_map_access_calls(cur))
        .or_else(|| desugar_bytes_index_calls(cur))
        .or_else(|| desugar_matrix_binops(cur))
        .or_else(|| desugar_bytes_index_assign(cur, params))
        .or_else(|| desugar_list_slice_calls(cur))
        .or_else(|| desugar_optional_chain(cur))
        .or_else(|| desugar_guard(cur))
        .or_else(|| desugar_beta_reduce(cur))
        .or_else(|| desugar_tuple_unwrap_or(cur))
        .or_else(|| desugar_effect_unwrap(cur, unit_main, false, layouts))
}

fn desugar_all_try_match_branch_passes(
    cur: &IrExpr,
    unit_main: bool,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    (if unit_main { desugar_unit_main_err_arms(cur) } else { None })
        .or_else(|| desugar_sort_by_cached_keys(cur))
        .or_else(|| desugar_to_option_calls(cur))
        .or_else(|| desugar_result_combinator_to_match(cur))
        .or_else(|| desugar_offtype_testing_asserts(cur))
        .or_else(|| crate::lower::desugar_heap_if_call_args(cur))
        .or_else(|| crate::lower::desugar_mutable_global_projection_args(cur))
        .or_else(|| desugar_heap_branches(cur, layouts))
        .or_else(|| desugar_scalar_tuple_literal_match(cur))
        .or_else(|| desugar_scalar_guard_match(cur))
        .or_else(|| desugar_tuple_variant_match(cur))
        .or_else(|| desugar_tuple_variant_match_deep(cur, layouts))
        .or_else(|| desugar_tuple_empty_list_match(cur))
        .or_else(|| desugar_fan_block(cur))
        .or_else(|| desugar_record_destructure_match(cur))
        .or_else(|| desugar_list_pattern_match(cur))
        .or_else(|| desugar_variant_guard_match(cur, layouts))
        .or_else(|| desugar_prune_unreachable_arms(cur))
}

fn rewrite_guard_stmt_list(
    body: Vec<almide_ir::IrStmt>,
    changed: &mut bool,
) -> Vec<almide_ir::IrStmt> {
    use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind};
    let Some(i) = body
        .iter()
        .position(|s| matches!(s.kind, IrStmtKind::Guard { .. }))
    else {
        return body;
    };
    if let IrStmtKind::Guard { else_, .. } = &body[i].kind {
        if loop_exit_else(else_.clone()).is_none() {
            return body;
        }
    }
    *changed = true;
    let mut pre = body;
    let rest = pre.split_off(i + 1);
    let guard = pre.pop().expect("guard at index i");
    let (cond, else_, gspan) = match guard.kind {
        IrStmtKind::Guard { cond, else_ } => (cond, else_, guard.span),
        _ => unreachable!("position() found a Guard"),
    };
    let then_block = IrExpr {
        kind: IrExprKind::Block { stmts: rewrite_guard_stmt_list(rest, changed), expr: None },
        ty: Ty::Unit,
        span: gspan,
        def_id: None,
    };
    let else_branch = loop_exit_else(else_).expect("checked above");
    let if_expr = IrExpr {
        kind: IrExprKind::If {
            cond: Box::new(cond),
            then: Box::new(then_block),
            else_: Box::new(else_branch),
        },
        ty: Ty::Unit,
        span: gspan,
        def_id: None,
    };
    pre.push(IrStmt { kind: IrStmtKind::Expr { expr: if_expr }, span: gspan });
    pre
}

fn loop_exit_else(e: almide_ir::IrExpr) -> Option<almide_ir::IrExpr> {
    use almide_ir::{IrExpr, IrExprKind, IrStmtKind};
    let unit = |span, def_id| IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id };
    match e.kind {
        IrExprKind::Continue => Some(unit(e.span, e.def_id)),
        IrExprKind::Break => Some(e),
        IrExprKind::Block { mut stmts, expr } => {
            let last = match expr {
                Some(tail) => *tail,
                None => match stmts.pop()?.kind {
                    IrStmtKind::Expr { expr } => expr,
                    _ => return None,
                },
            };
            let exit = loop_exit_else(last)?;
            if stmts.is_empty() {
                return Some(exit);
            }
            if !matches!(exit.kind, IrExprKind::Unit) {
                stmts.push(almide_ir::IrStmt { span: exit.span, kind: IrStmtKind::Expr { expr: exit } });
            }
            Some(IrExpr { kind: IrExprKind::Block { stmts, expr: None }, ty: Ty::Unit, span: e.span, def_id: e.def_id })
        }
        _ => None,
    }
}

fn desugar_guard_rec(e: IrExpr, at: GuardPos, changed: &mut bool) -> IrExpr {
    use almide_ir::{IrExprKind, IrStmtKind};
    let e = map_guard_positions(e, at, &mut |c, at| desugar_guard_rec(c, at, changed));
    if let IrExprKind::ForIn { var, var_tuple, iterable, body } = e.kind {
        let new_body = tail_loop_continues(rewrite_guard_stmt_list(body, changed), changed);
        return IrExpr {
            kind: IrExprKind::ForIn { var, var_tuple, iterable, body: new_body },
            ty: e.ty,
            span: e.span,
            def_id: e.def_id,
        };
    }
    if let IrExprKind::While { cond, body } = e.kind {
        let new_body = tail_loop_continues(rewrite_guard_stmt_list(body, changed), changed);
        return IrExpr {
            kind: IrExprKind::While { cond, body: new_body },
            ty: e.ty,
            span: e.span,
            def_id: e.def_id,
        };
    }
    let IrExprKind::Block { stmts, expr } = &e.kind else {
        return e;
    };
    let Some(i) = stmts
        .iter()
        .position(|s| matches!(s.kind, IrStmtKind::Guard { .. }))
    else {
        return e;
    };
    if matches!(&stmts[i].kind, IrStmtKind::Guard { else_, .. } if !at.restructures(else_)) {
        return e;
    }
    *changed = true;
    let ty = e.ty.clone();
    let span = e.span.clone();
    let def_id = e.def_id;
    let mut pre = stmts.clone();
    let rest = pre.split_off(i + 1);
    let guard = pre.pop().expect("guard at index i");
    let (cond, else_) = match guard.kind {
        IrStmtKind::Guard { cond, else_ } => (cond, else_),
        _ => unreachable!("position() found a Guard"),
    };
    let then_block = desugar_guard_rec(
        IrExpr {
            kind: IrExprKind::Block { stmts: rest, expr: expr.clone() },
            ty: ty.clone(),
            span,
            def_id,
        },
        at,
        changed,
    );
    let else_branch = else_;
    let if_expr = IrExpr {
        kind: IrExprKind::If {
            cond: Box::new(cond),
            then: Box::new(then_block),
            else_: Box::new(else_branch),
        },
        ty: ty.clone(),
        span,
        def_id,
    };
    IrExpr {
        kind: IrExprKind::Block { stmts: pre, expr: Some(Box::new(if_expr)) },
        ty,
        span,
        def_id,
    }
}

/// `let v = { s…; tail }` — a let bound to a BLOCK — is FLATTENED to `s…; let v = tail`, hoisting the
/// inner statements into the enclosing block. REQUIRED so the inline-accumulator desugar sees the real
/// accumulator value: the let-bound-`if` pre-desugar turns `let new_acc = if c then { let b1=…; acc+
/// [..,b1] } else …` into a `let new_acc = { let b1=…; acc+[..,b1] }` arm, whose value is a Block (not a
/// ConcatList), so the inline skips it. Flattening yields `let b1=…; let new_acc = acc+[..,b1]` — now
/// the inline + the TCO admit it. VarIds are unique (no shadow), so hoisting the inner lets is sound.
/// base64 decode_chunks's nested byte-extraction; toml accumulators.
pub fn desugar_flatten_let_block(body: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    enum Target {
        Bind { var: VarId, ty: Ty, mutability: almide_ir::Mutability },
        Destructure { pattern: almide_ir::IrPattern },
    }
    let (i, target, inner_stmts, inner_tail) =
        stmts.iter().enumerate().find_map(|(i, s)| match &s.kind {
            IrStmtKind::Bind { var, ty, value, mutability } => match &value.kind {
                IrExprKind::Block { stmts: inner, expr: Some(it) } => Some((
                    i,
                    Target::Bind { var: *var, ty: ty.clone(), mutability: *mutability },
                    inner.clone(),
                    (**it).clone(),
                )),
                _ => None,
            },
            IrStmtKind::BindDestructure { pattern, value } => match &value.kind {
                IrExprKind::Block { stmts: inner, expr: Some(it) } => Some((
                    i,
                    Target::Destructure { pattern: pattern.clone() },
                    inner.clone(),
                    (**it).clone(),
                )),
                _ => None,
            },
            _ => None,
        })?;
    let mut new_stmts = stmts[..i].to_vec();
    new_stmts.extend(inner_stmts);
    new_stmts.push(IrStmt {
        kind: match target {
            Target::Bind { var, ty, mutability } => {
                IrStmtKind::Bind { var, ty, value: inner_tail, mutability }
            }
            Target::Destructure { pattern } => {
                IrStmtKind::BindDestructure { pattern, value: inner_tail }
            }
        },
        span: None,
    });
    new_stmts.extend_from_slice(&stmts[i + 1..]);
    Some(IrExpr {
        kind: IrExprKind::Block { stmts: new_stmts, expr: tail.clone() },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

include!("desugar_tail_guards.rs");
