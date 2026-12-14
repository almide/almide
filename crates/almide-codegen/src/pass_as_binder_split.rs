use almide_base::intern::sym;
use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
use almide_ir::top_let_storage::clone_free;
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub(crate) struct AsBinderSplitPass;

impl NanoPass for AsBinderSplitPass {
    fn name(&self) -> &str { "AsBinderSplit" }

    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["ListPatternLowering"] }

    fn run_before(&self) -> Vec<&'static str> { vec!["ConcretizeTypes", "PatternLiteralGuard", "MatchSubject", "BorrowInsertion"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut v = Split { changed: false };
        for func in program.functions.iter_mut() {
            v.visit_expr_mut(&mut func.body);
        }
        for tl in program.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
        for module in program.modules.iter_mut() {
            for func in module.functions.iter_mut() {
                v.visit_expr_mut(&mut func.body);
            }
            for tl in module.top_lets.iter_mut() {
                v.visit_expr_mut(&mut tl.value);
            }
        }
        PassResult { changed: v.changed, program }
    }
}

struct Split {
    changed: bool,
}

impl IrMutVisitor for Split {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        let IrExprKind::Match { arms, .. } = &mut expr.kind else { return };
        let result_ty = expr.ty.clone();
        for arm in arms.iter_mut() {
            while let Some((var, ty, inner)) = take_moving_as(&mut arm.pattern) {
                self.changed = true;
                let mut body = rematch(var, &ty, inner.clone(), std::mem::take(&mut arm.body), fell_through(&result_ty), &result_ty);
                self.visit_expr_mut(&mut body);
                arm.body = body;
                if let Some(guard) = arm.guard.take() {
                    let mut guard = rematch(var, &ty, inner, guard, lit_false(), &Ty::Bool);
                    self.visit_expr_mut(&mut guard);
                    arm.guard = Some(guard);
                }
            }
        }
    }
}

fn take_moving_as(pat: &mut IrPattern) -> Option<(VarId, Ty, IrPattern)> {
    if let IrPattern::As { var, ty, inner } = pat {
        if binds_non_copy(inner) {
            let original = (**inner).clone();
            **inner = without_binders(original.clone());
            return Some((*var, ty.clone(), original));
        }
    }
    match pat {
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } | IrPattern::As { inner, .. } => {
            take_moving_as(inner)
        }
        IrPattern::Constructor { args: elements, .. } | IrPattern::Tuple { elements } => {
            elements.iter_mut().find_map(take_moving_as)
        }
        IrPattern::List { elements, rest } => {
            elements.iter_mut().find_map(take_moving_as).or_else(|| rest.as_deref_mut().and_then(take_moving_as))
        }
        IrPattern::RecordPattern { fields, .. } => fields.iter_mut().filter_map(|f| f.pattern.as_mut()).find_map(take_moving_as),
        IrPattern::Wildcard | IrPattern::Bind { .. } | IrPattern::Literal { .. } | IrPattern::None => None,
    }
}

fn binds_non_copy(pat: &IrPattern) -> bool {
    match pat {
        IrPattern::Bind { ty, .. } => !clone_free(ty),
        IrPattern::As { ty, inner, .. } => !clone_free(ty) || binds_non_copy(inner),
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => binds_non_copy(inner),
        IrPattern::Constructor { args: elements, .. } | IrPattern::Tuple { elements } => elements.iter().any(binds_non_copy),
        IrPattern::List { elements, rest } => elements.iter().any(binds_non_copy) || rest.as_deref().is_some_and(binds_non_copy),
        IrPattern::RecordPattern { fields, .. } => fields.iter().any(|f| f.pattern.as_ref().is_none_or(binds_non_copy)),
        IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => false,
    }
}

fn without_binders(pat: IrPattern) -> IrPattern {
    match pat {
        IrPattern::Bind { .. } => IrPattern::Wildcard,
        IrPattern::As { inner, .. } => without_binders(*inner),
        IrPattern::Some { inner } => IrPattern::Some { inner: Box::new(without_binders(*inner)) },
        IrPattern::Ok { inner } => IrPattern::Ok { inner: Box::new(without_binders(*inner)) },
        IrPattern::Err { inner } => IrPattern::Err { inner: Box::new(without_binders(*inner)) },
        IrPattern::Constructor { name, args } => IrPattern::Constructor { name, args: args.into_iter().map(without_binders).collect() },
        IrPattern::Tuple { elements } => IrPattern::Tuple { elements: elements.into_iter().map(without_binders).collect() },
        IrPattern::List { elements, rest } => IrPattern::List {
            elements: elements.into_iter().map(without_binders).collect(),
            rest: rest.map(|r| Box::new(without_binders(*r))),
        },
        IrPattern::RecordPattern { name, fields, rest } => IrPattern::RecordPattern {
            name,
            fields: fields
                .into_iter()
                .map(|f| IrFieldPattern { name: f.name, pattern: Some(f.pattern.map_or(IrPattern::Wildcard, without_binders)) })
                .collect(),
            rest,
        },
        other @ (IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None) => other,
    }
}

fn rematch(var: VarId, ty: &Ty, inner: IrPattern, body: IrExpr, otherwise: IrExpr, result_ty: &Ty) -> IrExpr {
    let whole = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span: None, def_id: None };
    let subject = IrExpr { kind: IrExprKind::Clone { expr: Box::new(whole) }, ty: ty.clone(), span: None, def_id: None };
    let span = body.span;
    IrExpr {
        kind: IrExprKind::Match {
            subject: Box::new(subject),
            arms: vec![
                IrMatchArm { pattern: inner, guard: None, body },
                IrMatchArm { pattern: IrPattern::Wildcard, guard: None, body: otherwise },
            ],
        },
        ty: result_ty.clone(),
        span,
        def_id: None,
    }
}

fn lit_false() -> IrExpr {
    IrExpr { kind: IrExprKind::LitBool { value: false }, ty: Ty::Bool, span: None, def_id: None }
}

fn fell_through(result_ty: &Ty) -> IrExpr {
    if matches!(result_ty, Ty::Unit) {
        return IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None };
    }
    let message = IrExpr {
        kind: IrExprKind::LitStr { value: "internal: an as-pattern rematch fell through".into() },
        ty: Ty::String,
        span: None,
        def_id: None,
    };
    IrExpr {
        kind: IrExprKind::Call { target: CallTarget::Named { name: sym("panic") }, args: vec![message], type_args: Vec::new() },
        ty: Ty::Never,
        span: None,
        def_id: None,
    }
}
