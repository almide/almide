struct VariantMatchRoute {
    heap_res: bool,
    str_heap_bind: bool,
    opt_tuple_bind: bool,
    result_heap_err_bind: bool,
}

impl VariantMatchRoute {
    fn subject_drops_after(&self) -> bool {
        self.str_heap_bind || self.opt_tuple_bind || self.result_heap_err_bind
    }
}

fn is_heap_payload_bind(bind: &Option<(VarId, bool, Ty)>) -> bool {
    matches!(bind, Some((_, true, _)))
}

fn variant_match_entry_ok(subject: &IrExpr, arms: &[IrMatchArm]) -> bool {
    is_heap_ty(&subject.ty) && two_unguarded_arms(arms)
}

fn two_unguarded_arms(arms: &[IrMatchArm]) -> bool {
    arms.len() == 2 && arms.iter().all(|a| a.guard.is_none())
}

fn both_unit(a: &IrExpr, b: &IrExpr) -> bool {
    matches!(a.ty, Ty::Unit | Ty::Never) && matches!(b.ty, Ty::Unit | Ty::Never)
}

fn fill_once<T>(slot: &mut Option<T>, v: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(v);
    Some(())
}

fn result_ok_arm_bind(inner: &IrPattern, str_result: bool) -> Result<Option<(VarId, Ty)>, ()> {
    match inner {
        IrPattern::Bind { var, ty } if is_heap_ty(ty) == str_result => Ok(Some((*var, ty.clone()))),
        IrPattern::Wildcard => Ok(None),
        _ => Err(()),
    }
}

fn classify_variant_arm(
    arm: &IrMatchArm,
    flags: (bool, bool),
    filled: (bool, bool),
    bind: &dyn Fn(&IrPattern) -> Result<Option<(VarId, bool, Ty)>, ()>,
) -> Result<(bool, Option<(VarId, bool, Ty)>), ()> {
    let (is_option, is_result) = flags;
    let (then_filled, else_filled) = filled;
    match &arm.pattern {
        IrPattern::Some { inner } if is_option => bind(inner).map(|b| (true, b)),
        IrPattern::None if is_option => Ok((false, None)),
        IrPattern::Wildcard if is_option && !is_result => Ok((false, None)),
        IrPattern::Err { inner } if is_result => bind(inner).map(|b| (true, b)),
        IrPattern::Ok { inner } if is_result => bind(inner).map(|b| (false, b)),
        IrPattern::Wildcard if is_result && (then_filled != else_filled) => {
            Ok((!then_filled, None))
        }
        _ => Err(()),
    }
}

fn desugar_tuple_payload_arms(subject: &IrExpr, arms: &[IrMatchArm]) -> Option<Vec<IrMatchArm>> {
    if crate::lower::owned_tco_slots() {
        if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, args) = &subject.ty {
            if args.len() == 2 {
                return desugar_tuple_payload_arms_with(arms, Some((&args[0], &args[1])));
            }
        }
    }
    desugar_tuple_payload_arms_with(arms, None)
}

fn desugar_tuple_payload_arms_with(
    arms: &[IrMatchArm],
    payload_tys: Option<(&Ty, &Ty)>,
) -> Option<Vec<IrMatchArm>> {
    let with_err = payload_tys.is_some();
    let tuple_inner = |pat: &IrPattern| -> Option<Vec<IrPattern>> {
        match pat {
            IrPattern::Some { inner } | IrPattern::Ok { inner } => match &**inner {
                IrPattern::Tuple { elements } => Some(elements.clone()),
                _ => None,
            },
            IrPattern::Err { inner } if with_err => match &**inner {
                IrPattern::Tuple { elements } => Some(elements.clone()),
                _ => None,
            },
            _ => None,
        }
    };
    let has_tuple_payload = arms.iter().any(|a| tuple_inner(&a.pattern).is_some());
    if !has_tuple_payload {
        return None;
    }
    let mut next = crate::lower::desugar_var_seed();
    let mut out: Vec<IrMatchArm> = Vec::with_capacity(arms.len());
    for a in arms {
        let Some(elements) = tuple_inner(&a.pattern) else {
            out.push(a.clone());
            continue;
        };
        let p = VarId(next);
        next += 1;
        let tuple_ty = match (payload_tys, &a.pattern) {
            (Some((_, err_ty)), IrPattern::Err { .. }) => err_ty.clone(),
            (Some((ok_ty, _)), _) => ok_ty.clone(),
            (None, _) => Ty::Tuple(
                elements
                    .iter()
                    .map(|e| match e {
                        IrPattern::Bind { ty, .. } => ty.clone(),
                        _ => Ty::Unknown,
                    })
                    .collect(),
            ),
        };
        let p_inner = Box::new(IrPattern::Bind { var: p, ty: tuple_ty.clone() });
        let new_pat = match &a.pattern {
            IrPattern::Some { .. } => IrPattern::Some { inner: p_inner },
            IrPattern::Err { .. } => IrPattern::Err { inner: p_inner },
            _ => IrPattern::Ok { inner: p_inner },
        };
        let destr = IrStmt {
            kind: IrStmtKind::BindDestructure {
                pattern: IrPattern::Tuple { elements },
                value: IrExpr {
                    kind: IrExprKind::Var { id: p },
                    ty: tuple_ty,
                    span: None,
                    def_id: None,
                },
            },
            span: None,
        };
        let body = IrExpr {
            kind: IrExprKind::Block {
                stmts: vec![destr],
                expr: Some(Box::new(a.body.clone())),
            },
            ty: a.body.ty.clone(),
            span: a.body.span.clone(),
            def_id: a.body.def_id,
        };
        out.push(IrMatchArm { pattern: new_pat, guard: a.guard.clone(), body });
    }
    Some(out)
}
