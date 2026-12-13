fn desugar_bytes_index_calls(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    use almide_lang::intern::sym;
    struct S {
        changed: bool,
    }
    impl IrMutVisitor for S {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::IndexAccess { object, index } = &e.kind else {
                return;
            };
            if !matches!(object.ty, Ty::Bytes) || !matches!(e.ty, Ty::Int) {
                return;
            }
            *e = IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module {
                        module: sym("bytes"),
                        func: sym("index"),
                        def_id: None,
                    },
                    args: vec![(**object).clone(), (**index).clone()],
                    type_args: Vec::new(),
                },
                ty: e.ty.clone(),
                span: e.span.clone(),
                def_id: e.def_id,
            };
            self.changed = true;
        }
    }
    let mut s = S { changed: false };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

fn desugar_matrix_binops(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    use almide_lang::intern::sym;

    fn is_matrix_ty(t: &Ty) -> bool {
        matches!(t, Ty::Matrix)
            || matches!(t, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _))
    }

    fn matrix_scale_rewrite(op: &almide_ir::BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
        if !matches!(op, almide_ir::BinOp::ScaleMatrix) {
            return None;
        }
        let (m, k) = if is_matrix_ty(&left.ty) {
            (left.clone(), right.clone())
        } else {
            (right.clone(), left.clone())
        };
        let k = if matches!(k.ty, Ty::Int) {
            IrExpr {
                span: k.span,
                kind: IrExprKind::Call {
                    target: CallTarget::Module { module: sym("int"), func: sym("__raw_to_float"), def_id: None },
                    args: vec![k],
                    type_args: Vec::new(),
                },
                ty: Ty::Float,
                def_id: None,
            }
        } else {
            k
        };
        Some(IrExprKind::Call {
            target: CallTarget::Module { module: sym("matrix"), func: sym("scale"), def_id: None },
            args: vec![m, k],
            type_args: Vec::new(),
        })
    }

    fn matrix_binop_func_name(op: &almide_ir::BinOp) -> Option<&'static str> {
        Some(match op {
            almide_ir::BinOp::MulMatrix => "__mul",
            almide_ir::BinOp::AddMatrix => "__add",
            almide_ir::BinOp::SubMatrix => "__sub",
            almide_ir::BinOp::AddInt | almide_ir::BinOp::AddFloat => "__add",
            almide_ir::BinOp::SubInt | almide_ir::BinOp::SubFloat => "__sub",
            almide_ir::BinOp::DivInt | almide_ir::BinOp::DivFloat => "__div",
            almide_ir::BinOp::MulInt | almide_ir::BinOp::MulFloat => "__mul",
            _ => return None,
        })
    }

    fn matrix_binop_rewrite(op: &almide_ir::BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
        if let Some(k) = matrix_scale_rewrite(op, left, right) {
            return Some(k);
        }
        if !is_matrix_ty(&left.ty) || !is_matrix_ty(&right.ty) {
            return None;
        }
        let func = matrix_binop_func_name(op)?;
        let (func, args) = fused_fma(func, left, right).unwrap_or((func, vec![left.clone(), right.clone()]));
        Some(IrExprKind::Call {
            target: CallTarget::Module { module: sym("matrix"), func: sym(func), def_id: None },
            args,
            type_args: Vec::new(),
        })
    }

    fn matrix_call_args<'a>(e: &'a IrExpr, func: &str, arity: usize) -> Option<&'a [IrExpr]> {
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func: f, .. }, args, .. }
                if module.as_str() == "matrix" && f.as_str() == func && args.len() == arity =>
            {
                Some(args)
            }
            _ => None,
        }
    }

    fn fused_fma(func: &'static str, a: &IrExpr, b: &IrExpr) -> Option<(&'static str, Vec<IrExpr>)> {
        if func != "__add" {
            return None;
        }
        let rhs = matrix_call_args(b, "scale", 2)?;
        let (fused, lhs) = matrix_call_args(a, "scale", 2)
            .map(|l| ("__fma", l))
            .or_else(|| matrix_call_args(a, "__fma", 4).map(|l| ("__fma3", l)))?;
        Some((fused, lhs.iter().chain(rhs).cloned().collect()))
    }

    struct S {
        changed: bool,
    }
    impl IrMutVisitor for S {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::BinOp { op, left, right } = &e.kind else { return };
            if let Some(new_kind) = matrix_binop_rewrite(op, left, right) {
                e.kind = new_kind;
                self.changed = true;
            }
        }
    }
    let mut s = S { changed: false };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

fn desugar_bytes_index_assign(body: &IrExpr, params: &[IrParam]) -> Option<IrExpr> {
    use almide_ir::{walk_stmt_mut, IrMutVisitor};
    use almide_lang::intern::sym;
    struct S {
        bytes_vars: HashSet<VarId>,
        changed: bool,
    }
    impl IrMutVisitor for S {
        fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
            walk_stmt_mut(self, stmt);
            if let IrStmtKind::Bind { var, ty: Ty::Bytes, .. } = &stmt.kind {
                self.bytes_vars.insert(*var);
                return;
            }
            let IrStmtKind::IndexAssign { target, index, value } = &stmt.kind else {
                return;
            };
            if !self.bytes_vars.contains(target) {
                return;
            }
            let span = index.span;
            let seed = crate::lower::desugar_var_seed();
            let (ti, tv, tc) = (VarId(seed), VarId(seed + 1), VarId(seed + 2));
            let at = |kind| IrExpr { kind, ty: Ty::Int, span, def_id: None };
            let recv = || IrExpr {
                kind: IrExprKind::Var { id: *target },
                ty: Ty::Bytes,
                span,
                def_id: None,
            };
            let bytes_call = |func: &str, args: Vec<IrExpr>, ty: Ty| IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module { module: sym("bytes"), func: sym(func), def_id: None },
                    args,
                    type_args: Vec::new(),
                },
                ty,
                span,
                def_id: None,
            };
            let bind = |var, value: &IrExpr| IrStmt {
                kind: IrStmtKind::Bind { var, mutability: almide_ir::Mutability::Let, ty: Ty::Int, value: value.clone() },
                span,
            };
            let check = bytes_call("index", vec![recv(), at(IrExprKind::Var { id: ti })], Ty::Int);
            let store = bytes_call(
                "__set_u8",
                vec![recv(), at(IrExprKind::Var { id: ti }), at(IrExprKind::Var { id: tv })],
                Ty::Unit,
            );
            let stmts = vec![
                bind(ti, index),
                bind(tv, value),
                bind(tc, &check),
                IrStmt { kind: IrStmtKind::Expr { expr: store }, span },
            ];
            let block = IrExpr {
                kind: IrExprKind::Block { stmts, expr: None },
                ty: Ty::Unit,
                span,
                def_id: None,
            };
            stmt.kind = IrStmtKind::Expr { expr: block };
            self.changed = true;
        }
    }
    let mut s = S {
        bytes_vars: params.iter().filter(|p| matches!(p.ty, Ty::Bytes)).map(|p| p.var).collect(),
        changed: false,
    };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

fn desugar_list_slice_calls(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    use almide_lang::intern::sym;
    struct S {
        changed: bool,
    }
    impl IrMutVisitor for S {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::RuntimeCall { symbol, args } = &e.kind else {
                return;
            };
            if args.len() != 3 {
                return;
            }
            let (module, func) = match symbol.as_str() {
                "almide_rt_list_slice" if crate::lower::is_scalar_elem_list_ty(&e.ty) => {
                    ("list", "slice")
                }
                "almide_rt_bytes_slice" if matches!(e.ty, Ty::Bytes) => ("bytes", "slice"),
                _ => return,
            };
            *e = IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module {
                        module: sym(module),
                        func: sym(func),
                        def_id: None,
                    },
                    args: args.clone(),
                    type_args: Vec::new(),
                },
                ty: e.ty.clone(),
                span: e.span.clone(),
                def_id: e.def_id,
            };
            self.changed = true;
        }
    }
    let mut s = S { changed: false };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

fn desugar_optional_chain(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    use almide_lang::types::constructor::TypeConstructorId;
    struct S {
        changed: bool,
        next_var: u32,
    }
    impl IrMutVisitor for S {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::OptionalChain { expr, field } = &e.kind else {
                return;
            };
            let Ty::Applied(TypeConstructorId::Option, a) = &expr.ty else {
                return;
            };
            if a.len() != 1 {
                return;
            }
            let payload_ty = a[0].clone();
            let x = VarId(self.next_var);
            self.next_var += 1;
            let mk = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span: e.span.clone(), def_id: None };
            let field_ty = match &e.ty {
                Ty::Applied(TypeConstructorId::Option, fa) if fa.len() == 1 => fa[0].clone(),
                _ => return,
            };
            let x_read = mk(IrExprKind::Var { id: x }, payload_ty.clone());
            let member =
                mk(IrExprKind::Member { object: Box::new(x_read), field: *field }, field_ty);
            let some_body = mk(IrExprKind::OptionSome { expr: Box::new(member) }, e.ty.clone());
            let none_body = mk(IrExprKind::OptionNone, e.ty.clone());
            let arms = vec![
                almide_ir::IrMatchArm {
                    pattern: almide_ir::IrPattern::Some {
                        inner: Box::new(almide_ir::IrPattern::Bind { var: x, ty: payload_ty }),
                    },
                    guard: None,
                    body: some_body,
                },
                almide_ir::IrMatchArm { pattern: almide_ir::IrPattern::None, guard: None, body: none_body },
            ];
            let (stmts, subject) = if matches!(&expr.kind, IrExprKind::Var { .. }) {
                (Vec::new(), expr.clone())
            } else {
                let s_var = VarId(self.next_var);
                self.next_var += 1;
                let bind = IrStmt {
                    kind: IrStmtKind::Bind {
                        var: s_var,
                        mutability: almide_ir::Mutability::Let,
                        ty: expr.ty.clone(),
                        value: (**expr).clone(),
                    },
                    span: e.span.clone(),
                };
                let subj = mk(IrExprKind::Var { id: s_var }, expr.ty.clone());
                (vec![bind], Box::new(subj))
            };
            let match_expr = mk(IrExprKind::Match { subject, arms }, e.ty.clone());
            *e = if stmts.is_empty() {
                match_expr
            } else {
                mk(IrExprKind::Block { stmts, expr: Some(Box::new(match_expr)) }, e.ty.clone())
            };
            self.changed = true;
        }
    }
    let mut s = S { changed: false, next_var: crate::lower::desugar_var_seed() };
    let mut out = body.clone();
    s.visit_expr_mut(&mut out);
    s.changed.then_some(out)
}

fn unit_tail_result_abi_ty(func: &IrFunction, body: &IrExpr) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    fn tail_is_unit(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Block { expr: Some(t), .. } => tail_is_unit(t),
            IrExprKind::Block { expr: None, .. } => true,
            _ => matches!(e.ty, Ty::Unit | Ty::Never),
        }
    }
    let result_ty = match &func.ret_ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 && matches!(a[0], Ty::Unit) => {
            func.ret_ty.clone()
        }
        Ty::Unit
            if func.is_effect
                && func.name.as_str() != "main"
                && (crate::lower::AUTO_WRAP_ABI_FNS
                    .with(|s| s.borrow().contains(func.name.as_str()))
                    || !crate::lower::NEVER_ERR_LIFTED_FNS
                        .with(|s| s.borrow().contains(func.name.as_str()))) =>
        {
            Ty::result(Ty::Unit, Ty::String)
        }
        _ => return None,
    };
    tail_is_unit(body).then_some(result_ty)
}

/// The FULL ABI-effective body — BOTH root retypes the lowering applies before its
/// desugar ladder, in order: the `AUTO_WRAP_ABI_FNS` synthetic-Result retype
/// ([`auto_wrap_abi_body`]) and the unit-tail Result-ABI ok-wrap
/// (`unit_tail_result_abi_ty` + `wrap_unit_body_in_ok`). `pub` for the SAME
/// #1176 reason `auto_wrap_abi_body` is: the classify count-side must apply the
/// IDENTICAL retypes before `desugar_all`, or `desugar_loop_unwrap`'s
/// `Result[T, String]` root gate declines on the count side while the lowering
/// fires it — the rewrite's injected owned-copy concats then become MIR ops with
/// no counted IR node (a false `mir > ir` breach). The second retype's
/// registry-independent arm (a CAN-ERR declared-Unit effect fn ∉ NEVER_ERR) is
/// what the first alone misses: a `__almd_cont_*` continuation is
/// synthesized AFTER the registry fixpoint, so it sits in NEITHER set and the
/// lowering wraps it through exactly that arm (the fs_streaming false breach).
pub fn abi_effective_body(func: &IrFunction) -> Option<IrExpr> {
    let auto = auto_wrap_abi_body(func);
    let base: &IrExpr = auto.as_ref().unwrap_or(&func.body);
    if let Some(result_ty) = unit_tail_result_abi_ty(func, base) {
        return Some(wrap_unit_body_in_ok(base, result_ty));
    }
    auto
}

fn wrap_unit_body_in_ok(body: &IrExpr, result_ty: Ty) -> IrExpr {
    let mut branch = body.clone();
    match &mut branch.kind {
        IrExprKind::If { then, else_, .. } => {
            **then = wrap_unit_body_in_ok(then, result_ty.clone());
            **else_ = wrap_unit_body_in_ok(else_, result_ty.clone());
        }
        IrExprKind::Match { arms, .. } => for arm in arms {
            arm.body = wrap_unit_body_in_ok(&arm.body, result_ty.clone());
        },
        _ => return wrap_unit_block_in_ok(body, result_ty),
    }
    branch.ty = result_ty;
    branch
}

fn wrap_unit_block_in_ok(body: &IrExpr, result_ty: Ty) -> IrExpr {
    let (mut stmts, old_tail) = match &body.kind {
        IrExprKind::Block { stmts, expr } => (stmts.clone(), expr.as_deref().cloned()),
        _ => (Vec::new(), Some(body.clone())),
    };
    if let Some(t) = old_tail.as_ref().filter(|t| matches!(t.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })) {
        return IrExpr { kind: IrExprKind::Block { stmts,
            expr: Some(Box::new(wrap_unit_body_in_ok(t, result_ty.clone()))) },
            ty: result_ty, span: body.span, def_id: body.def_id };
    }
    if crate::lower::owned_tco_slots() {
        if let Some(t) = old_tail.as_ref().filter(|t| t.ty == result_ty
            && matches!(t.kind, IrExprKind::ResultErr { .. } | IrExprKind::ResultOk { .. }))
        {
            return IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(t.clone())) },
                ty: result_ty, span: body.span, def_id: body.def_id };
        }
    }
    if let Some(t) = old_tail {
        stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: t }, span: None });
    }
    let ok_unit = IrExpr {
        kind: IrExprKind::ResultOk {
            expr: Box::new(IrExpr {
                kind: IrExprKind::Unit,
                ty: Ty::Unit,
                span: None,
                def_id: None,
            }),
        },
        ty: result_ty.clone(),
        span: None,
        def_id: None,
    };
    IrExpr {
        kind: IrExprKind::Block { stmts, expr: Some(Box::new(ok_unit)) },
        ty: result_ty,
        span: body.span.clone(),
        def_id: body.def_id,
    }
}

fn apply_pre_lower_desugars(body: &IrExpr, params: &[almide_ir::IrParam]) -> Option<IrExpr> {
    crate::lower::reset_desugar_var_band();
    type Pass = fn(&IrExpr) -> Option<IrExpr>;
    const PASSES: &[Pass] = &[
        desugar_diverging_operands,
        desugar_diverging_value_branches,
        desugar_common_value_tail,
        desugar_assert_calls,
        desugar_map_access_calls,
        desugar_bytes_index_calls,
        desugar_matrix_binops,
        desugar_hof_chain_anf,
        desugar_heap_if_call_args,
        desugar_heap_qq_operands,
        desugar_mutable_global_projection_args,
        desugar_unwrap_or_unwrap_fallback,
    ];
    let mut cur: Option<IrExpr> = None;
    for pass in PASSES {
        if let Some(next) = pass(cur.as_ref().unwrap_or(body)) {
            cur = Some(next);
        }
    }
    if let Some(next) = desugar_bytes_index_assign(cur.as_ref().unwrap_or(body), params) {
        cur = Some(next);
    }
    for pass in [desugar_list_slice_calls as Pass, desugar_optional_chain as Pass] {
        if let Some(next) = pass(cur.as_ref().unwrap_or(body)) {
            cur = Some(next);
        }
    }
    cur
}

include!("mod_c_tail.rs");
