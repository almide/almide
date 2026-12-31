fn tco_post_dispatch(base_exprs: &[IrExpr], rk: VarId, ret_ty: &Ty) -> Option<IrExpr> {
    let mut post = base_exprs.last()?.clone();
    for (idx, base) in base_exprs.iter().enumerate().rev().skip(1) {
        post = tco_ir(
            IrExprKind::If {
                cond: Box::new(tco_eq_rk(rk, (idx + 1) as i64)),
                then: Box::new(base.clone()),
                else_: Box::new(post),
            },
            ret_ty.clone(),
        );
    }
    Some(post)
}

fn tco_state_inits(
    idx_var: Option<VarId>,
    result_slot: Option<(VarId, IrExpr)>,
    rk: VarId,
    ret_ty: &Ty,
) -> Vec<IrStmt> {
    let mut inits: Vec<IrStmt> = Vec::new();
    if let Some(iv) = idx_var {
        inits.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: iv,
                mutability: almide_ir::Mutability::Var,
                ty: Ty::Int,
                value: tco_ir(IrExprKind::LitInt { value: 0 }, Ty::Int),
            },
            span: None,
        });
    }
    if let Some((rv, empty)) = result_slot {
        inits.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: rv,
                mutability: almide_ir::Mutability::Var,
                ty: ret_ty.clone(),
                value: empty,
            },
            span: None,
        });
    }
    inits.push(IrStmt {
        kind: IrStmtKind::Bind {
            var: rk,
            mutability: almide_ir::Mutability::Var,
            ty: Ty::Int,
            value: tco_ir(IrExprKind::LitInt { value: 0 }, Ty::Int),
        },
        span: None,
    });
    inits
}

type TcoFieldsOf<'a> = &'a dyn Fn(&Ty) -> Option<(Vec<almide_lang::intern::Sym>, Vec<Ty>)>;

const TCO_SLOT_EMPTY_DEPTH: u8 = 8;

type TcoCasesOf<'a> = &'a dyn Fn(&Ty) -> Option<Vec<(almide_lang::intern::Sym, Vec<Ty>)>>;

#[derive(Clone, Copy)]
pub(crate) struct TcoDecls<'a> {
    pub(crate) fields_of: TcoFieldsOf<'a>,
    pub(crate) cases_of: TcoCasesOf<'a>,
}

fn tco_slot_empty(ty: &Ty, decls: TcoDecls<'_>, depth: u8) -> Option<IrExpr> {
    if let Some(e) = tco_empty_for(ty) {
        return Some(e);
    }
    if !crate::lower::owned_tco_slots() || depth == 0 {
        return None;
    }
    if let Some(cases) = (decls.cases_of)(ty) {
        return (0..depth).find_map(|d| {
            cases.iter().find_map(|(ctor, tys)| {
                let args = tys.iter().map(|t| tco_slot_empty(t, decls, d)).collect::<Option<Vec<_>>>()?;
                let target = CallTarget::Named { name: *ctor };
                Some(tco_ir(IrExprKind::Call { target, args, type_args: vec![] }, ty.clone()))
            })
        });
    }
    if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a) = ty {
        let ok = tco_slot_empty(a.first()?, decls, depth - 1)?;
        return Some(tco_ir(IrExprKind::ResultOk { expr: Box::new(ok) }, ty.clone()));
    }
    if let Ty::Tuple(tys) = ty {
        let elements = tys.iter().map(|t| tco_slot_empty(t, decls, depth - 1)).collect::<Option<Vec<_>>>()?;
        return Some(tco_ir(IrExprKind::Tuple { elements }, ty.clone()));
    }
    let name = match ty {
        Ty::Named(n, _) => Some(*n),
        Ty::Record { .. } => None,
        _ => return None,
    };
    let (names, tys) = (decls.fields_of)(ty)?;
    let fields = names
        .into_iter()
        .zip(tys.iter())
        .map(|(n, t)| Some((n, tco_slot_empty(t, decls, depth - 1)?)))
        .collect::<Option<Vec<_>>>()?;
    Some(tco_ir(IrExprKind::Record { name, fields }, ty.clone()))
}
