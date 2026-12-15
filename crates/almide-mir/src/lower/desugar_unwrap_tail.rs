fn desugar_tail_effect_unwrap(
    tail: &IrExpr,
    next_var: &mut u32,
    unit_main: bool,
    ret_is_result: bool,
) -> Option<IrExpr> {
    use almide_ir::{IrMatchArm, IrPattern};
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    match &tail.kind {
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }
            if unit_main && matches!(tail.ty, Ty::Unit)
                && matches!(&expr.ty, Ty::Applied(TypeConstructorId::Result, a)
                    if a.len() == 2 && matches!(a[0], Ty::Unit)) =>
        {
            let cont = mk_at(tail, IrExprKind::Unit, Ty::Unit);
            build_unwrap_match((**expr).clone(),
                IrPattern::Ok { inner: Box::new(IrPattern::Wildcard) },
                cont, tail, next_var, true)
        }
        IrExprKind::Block { .. } => {
            desugar_effect_unwrap_inner(tail, next_var, unit_main, ret_is_result)
        }
        IrExprKind::Unwrap { expr } if !unit_main && unwraps_nested_carrier(&expr.ty, &tail.ty) => {
            let v = VarId(*next_var);
            *next_var += 1;
            let cont = mk_at(tail, IrExprKind::Var { id: v }, tail.ty.clone());
            let ok = IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: v, ty: tail.ty.clone() }) };
            build_unwrap_match((**expr).clone(), ok, cont, tail, next_var, false)
        }
        IrExprKind::Unwrap { expr }
            if ret_is_result
                && matches!(&expr.ty,
                    Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1) =>
        {
            let Ty::Applied(TypeConstructorId::Option, a) = &expr.ty else { unreachable!() };
            let payload_ty = a[0].clone();
            let result_ty = Ty::result(payload_ty.clone(), Ty::String);
            let v = VarId(*next_var);
            *next_var += 1;
            let none_arm = IrMatchArm {
                pattern: IrPattern::None,
                guard: None,
                body: IrExpr {
                    kind: IrExprKind::ResultErr {
                        expr: Box::new(IrExpr {
                            kind: IrExprKind::LitStr { value: "none".into() },
                            ty: Ty::String,
                            span: tail.span,
                            def_id: None,
                        }),
                    },
                    ty: result_ty.clone(),
                    span: tail.span,
                    def_id: None,
                },
            };
            let some_arm = IrMatchArm {
                pattern: IrPattern::Some {
                    inner: Box::new(IrPattern::Bind { var: v, ty: payload_ty.clone() }),
                },
                guard: None,
                body: IrExpr {
                    kind: IrExprKind::ResultOk {
                        expr: Box::new(IrExpr {
                            kind: IrExprKind::Var { id: v },
                            ty: payload_ty,
                            span: tail.span,
                            def_id: None,
                        }),
                    },
                    ty: result_ty.clone(),
                    span: tail.span,
                    def_id: None,
                },
            };
            Some(IrExpr {
                kind: IrExprKind::Match {
                    subject: Box::new((**expr).clone()),
                    arms: vec![none_arm, some_arm],
                },
                ty: result_ty,
                span: tail.span,
                def_id: tail.def_id,
            })
        }
        IrExprKind::ForIn { .. } | IrExprKind::While { .. } if unit_main => {
            desugar_unit_main_loop(tail, next_var, ret_is_result)
        }
        IrExprKind::If { cond, then, else_ } => {
            let nt = desugar_tail_effect_unwrap(then, next_var, unit_main, ret_is_result);
            let ne = desugar_tail_effect_unwrap(else_, next_var, unit_main, ret_is_result);
            if nt.is_none() && ne.is_none() {
                return None;
            }
            Some(IrExpr {
                kind: IrExprKind::If {
                    cond: cond.clone(),
                    then: Box::new(nt.unwrap_or_else(|| (**then).clone())),
                    else_: Box::new(ne.unwrap_or_else(|| (**else_).clone())),
                },
                ty: tail.ty.clone(),
                span: tail.span,
                def_id: tail.def_id,
            })
        }
        IrExprKind::Match { subject, arms } => {
            let mut changed = false;
            let new_arms: Vec<almide_ir::IrMatchArm> = arms
                .iter()
                .map(|a| match desugar_tail_effect_unwrap(&a.body, next_var, unit_main, ret_is_result) {
                    Some(nb) => {
                        changed = true;
                        almide_ir::IrMatchArm {
                            pattern: a.pattern.clone(),
                            guard: a.guard.clone(),
                            body: nb,
                        }
                    }
                    None => a.clone(),
                })
                .collect();
            if !changed {
                return None;
            }
            Some(IrExpr {
                kind: IrExprKind::Match { subject: subject.clone(), arms: new_arms },
                ty: tail.ty.clone(),
                span: tail.span,
                def_id: tail.def_id,
            })
        }
        _ => None,
    }
}

fn unwraps_nested_carrier(operand: &almide_lang::types::Ty, value: &almide_lang::types::Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    use almide_lang::types::Ty;
    match (operand, value) {
        (Ty::Applied(TC::Option, o), Ty::Applied(TC::Option, _)) => o.len() == 1 && &o[0] == value,
        (Ty::Applied(TC::Result, o), Ty::Applied(TC::Result, v)) => {
            o.len() == 2 && v.len() == 2 && &o[0] == value && o[1] == v[1]
        }
        _ => false,
    }
}
