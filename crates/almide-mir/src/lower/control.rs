use super::*;
use crate::{CallArg, IntOp, Op, ValueId};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrMatchArm, IrPattern, IrStmt, VarId,
};
use almide_lang::types::Ty;

pub(in crate::lower) enum VariantArmKind {
    Ctor { tag: i64, binds: Vec<(usize, VarId, bool, Ty)> },
    Wildcard,
    BindAll { var: VarId },
}

impl LowerCtx {
    pub(crate) fn lower_branch(&mut self, expr: &IrExpr) -> Result<(), LowerError> {
        match &expr.kind {
            IrExprKind::If { .. } => {
                self.lower_branch_if(expr)
            }
            IrExprKind::Match { .. } => {
                self.lower_branch_match(expr)
            }
            other => Err(LowerError::Unsupported(format!(
                "lower_branch on a non-branch {}",
                kind_name(other)
            ))),
        }
    }

    fn lower_branch_if(&mut self, expr: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::If { cond, then, else_ } = &expr.kind else { unreachable!() };
        if crate::lower::expr_contains_call(then) || crate::lower::expr_contains_call(else_)
        {
            fn operand_desc(e: &IrExpr) -> String {
                match &e.kind {
                    IrExprKind::Call { target, .. } => {
                        let callee = match target {
                            almide_ir::CallTarget::Named { name, .. } => {
                                name.as_str().to_string()
                            }
                            almide_ir::CallTarget::Module { module, func, .. } => {
                                format!("{}.{}", module.as_str(), func.as_str())
                            }
                            almide_ir::CallTarget::Method { method, .. } => {
                                format!(".{}", method.as_str())
                            }
                            almide_ir::CallTarget::Computed { .. } => "<computed>".into(),
                        };
                        format!("Call[{callee}]")
                    }
                    other => kind_name(other).to_string(),
                }
            }
            let cond_desc = match &cond.kind {
                IrExprKind::BinOp { op, left, right } => {
                    format!(
                        "{op:?} over {:?}; {} vs {}",
                        left.ty,
                        operand_desc(left),
                        operand_desc(right)
                    )
                }
                other => format!("{} of {:?}", kind_name(other), cond.ty),
            };
            return Err(LowerError::Unsupported(format!(
                "if over an unresolvable condition ({cond_desc}) with a call-bearing \
                 arm cannot take the both-arms linearization (it would run the \
                 untaken arm's effects) not in this brick"
            )));
        }
        self.record_elided_calls(cond);
        self.linearized += 1;
        let arms = self.lower_branch_arm(None, then).and_then(|()| self.lower_branch_arm(None, else_));
        self.linearized -= 1;
        arms
    }

    fn lower_branch_match(&mut self, expr: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::Match { subject, arms } = &expr.kind else { unreachable!() };
        if is_heap_ty(&subject.ty)
            && matches!(subject.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })
            && arms.iter().any(|a| arm_has_call_or_assign(&a.body))
        {
            let tmp = VarId(crate::lower::desugar_var_seed());
            self.lower_bind(tmp, &subject.ty, subject)?;
            let var = IrExpr { kind: IrExprKind::Var { id: tmp }, ty: subject.ty.clone(), span: subject.span, def_id: None };
            let kind = IrExprKind::Match { subject: Box::new(var), arms: arms.clone() };
            return self.lower_branch_match(&IrExpr { kind, ..expr.clone() });
        }
        let payload_bound = self.some_tuple_arms_as_binds(&subject.ty, arms);
        let arms = payload_bound.as_ref().unwrap_or(arms);
        let subject_value: Option<ValueId> = if is_heap_ty(&subject.ty) {
            match self.lower_call_args(std::slice::from_ref(subject))?.into_iter().next() {
                Some(CallArg::Handle(v)) => Some(v),
                _ => None,
            }
        } else {
            self.record_elided_calls(subject);
            None
        };
        if let Some(v) = subject_value {
            self.seed_match_subject_read_shape(subject, v)?;
        }
        if self.custom_variant_type_name(&subject.ty).is_some() {
            return self.lower_custom_variant_unit_match(&subject.ty, subject_value, arms);
        }
        if self.try_lower_variant_match(subject_value, arms) {
            return Ok(());
        }
        if self.try_lower_result_match(subject_value, arms, subject) {
            return Ok(());
        }
        if arms.iter().any(|a| a.guard.is_some()) {
            return Err(LowerError::Unsupported(
                "match arm guard cannot be faithfully lowered (the linearization runs \
                 every arm, losing the guard's conditional selection) not in this brick"
                    .into(),
            ));
        }
        fn arm_has_call_or_assign(e: &IrExpr) -> bool {
            use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
            struct C(bool);
            impl IrVisitor for C {
                fn visit_expr(&mut self, e: &IrExpr) {
                    if matches!(
                        e.kind,
                        IrExprKind::Call { .. }
                            | IrExprKind::TailCall { .. }
                            | IrExprKind::RuntimeCall { .. }
                    ) {
                        self.0 = true;
                    }
                    walk_expr(self, e);
                }
                fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
                    if matches!(
                        s.kind,
                        IrStmtKind::Assign { .. }
                            | IrStmtKind::IndexAssign { .. }
                            | IrStmtKind::FieldAssign { .. }
                            | IrStmtKind::MapInsert { .. }
                    ) {
                        self.0 = true;
                    }
                    walk_stmt(self, s);
                }
            }
            let mut c = C(false);
            c.visit_expr(e);
            c.0
        }
        if arms.iter().any(|a| arm_has_call_or_assign(&a.body)) {
            return Err(LowerError::Unsupported(
                "match over an UNTRACKED subject with a call- or assignment-bearing arm \
                 cannot take the both-arms linearization (it would run the untaken \
                 arm's effects) not in this brick".into(),
            ));
        }
        self.linearized += 1;
        let lowered = arms.iter().try_for_each(|arm| self.lower_branch_arm(Some((&arm.pattern, subject_value)), &arm.body));
        self.linearized -= 1;
        lowered
    }

    fn seed_match_subject_read_shape(&mut self, subject: &IrExpr, v: ValueId) -> Result<(), LowerError> {
        self.seed_match_subject_field_shape(subject, v);
        self.seed_match_subject_option_call_shape(subject, v);
        self.seed_match_subject_result_call_shape(subject, v);
        self.wall_match_subject_never_err_lifted_call(subject)?;
        self.seed_match_subject_user_call_shape(subject, v);
        Ok(())
    }

    fn seed_match_subject_field_shape(&mut self, subject: &IrExpr, v: ValueId) {
        if matches!(&subject.kind,
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::IndexAccess { .. })
        {
            use almide_lang::types::constructor::TypeConstructorId;
            if matches!(&subject.ty, Ty::Applied(TypeConstructorId::Option, _)) {
                self.value_shapes.insert(v, crate::lower::VariantShape::Option);
                if crate::lower::is_heap_elem_list_ty(&subject.ty) {
                    self.value_drops.entry(v).or_default().flat_elems = true;
                }
            } else if crate::lower::is_result_ty(&subject.ty) {
                self.value_shapes.insert(v, crate::lower::VariantShape::ResultScalar);
                if crate::lower::is_heap_elem_list_ty(&subject.ty) {
                    self.value_drops.entry(v).or_default().flat_elems = true;
                }
            }
        }
    }

    fn seed_match_subject_option_call_shape(&mut self, subject: &IrExpr, v: ValueId) {
        if is_self_host_option_call(subject) {
            self.value_shapes.insert(v, crate::lower::VariantShape::Option);
            if crate::lower::is_heap_elem_list_ty(&subject.ty) {
                self.value_drops.entry(v).or_default().flat_elems = true;
            }
            use almide_lang::types::constructor::TypeConstructorId;
            if let Ty::Applied(TypeConstructorId::Option, oa) = &subject.ty {
                if oa.len() == 1 {
                    if let Ty::Tuple(tys) = &oa[0] {
                        if tys.len() == 2
                            && matches!(tys[0], Ty::String)
                            && !is_heap_ty(&tys[1])
                        {
                            self.value_drops.entry(v).or_default().named_route = Some("opt_str_int".to_string());
                        }
                    }
                }
            }
        }
    }

    fn seed_match_subject_result_call_shape(&mut self, subject: &IrExpr, v: ValueId) {
        if is_self_host_result_call(subject) || is_self_host_result_str_call(subject) {
            self.seed_variant_value_shape(v, &subject.ty);
        }
    }

    fn wall_match_subject_never_err_lifted_call(&mut self, subject: &IrExpr) -> Result<(), LowerError> {
        if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &subject.kind {
            if (crate::lower::NEVER_ERR_LIFTED_FNS.with(|s| s.borrow().contains(name.as_str()))
                || crate::lower::is_unstripped_declared_option_call(subject))
                && !crate::lower::AUTO_WRAP_ABI_FNS.with(|s| s.borrow().contains(name.as_str()))
            {
                return Err(LowerError::Unsupported(
                    "match over a never-err effect-fn call with a non-`ok(x)` Ok pattern \
                     (ok(_)/structured/guarded) not in this brick — the effect-fn returns a \
                     raw value, so there is no Result tag to dispatch on (the heap-effect-fn \
                     error-model frontier)".into(),
                ));
            }
        }
        Ok(())
    }

    fn seed_match_subject_user_call_shape(&mut self, subject: &IrExpr, v: ValueId) {
        let result_call_subject = match &subject.kind {
            IrExprKind::Call { target: CallTarget::Named { .. }, .. } => true,
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } =>
                crate::purity::is_pure(module.as_str(), func.as_str()),
            IrExprKind::Call { target: CallTarget::Computed { .. }, .. } => true,
            _ => false,
        };
        if !result_call_subject {
            return;
        }
        self.seed_match_subject_user_call_option_shape(subject, v);
        self.seed_match_subject_user_call_result_shape(subject, v);
    }

    fn seed_match_subject_user_call_option_shape(&mut self, subject: &IrExpr, v: ValueId) {
        if let Ty::Applied(
            almide_lang::types::constructor::TypeConstructorId::Option,
            a,
        ) = &subject.ty
        {
            if a.len() == 1 {
                self.value_shapes.insert(v, crate::lower::VariantShape::Option);
                if let Some(rn) = self.record_or_anon_drop_type_name(&a[0]) {
                    self.value_drops.entry(v).or_default().named_route = Some(format!("optrec:{rn}"));
                    self.value_drops.entry(v).or_default().flat_elems = true;
                } else if is_heap_ty(&a[0]) {
                    self.value_drops.entry(v).or_default().flat_elems = true;
                }
            }
        }
    }

    fn seed_match_subject_user_call_result_shape(&mut self, subject: &IrExpr, v: ValueId) {
        if !crate::lower::is_result_ty(&subject.ty) {
            return;
        }
        if Self::is_heap_ok_result(&subject.ty) {
            self.value_shapes.insert(v, crate::lower::VariantShape::ResultHeapOk);
            if crate::lower::is_str_int_result_ty(&subject.ty) {
                self.value_drops.entry(v).or_default().str_int_result = true;
            } else if crate::lower::is_value_int_result_ty(&subject.ty) {
                self.value_drops.entry(v).or_default().value_int_result = true;
            } else if crate::lower::is_list_str_int_result_ty(&subject.ty) {
                self.value_drops.entry(v).or_default().list_str_int_result = true;
            } else if crate::lower::is_list_value_int_result_ty(&subject.ty) {
                self.value_drops.entry(v).or_default().list_value_int_result = true;
            } else {
                self.value_drops.entry(v).or_default().flat_elems = true;
            }
        } else {
            self.value_shapes.insert(v, crate::lower::VariantShape::ResultScalar);
            if let Ty::Applied(
                almide_lang::types::constructor::TypeConstructorId::Result,
                a,
            ) = &subject.ty
            {
                if a.len() == 2 && !is_heap_ty(&a[0]) && is_heap_ty(&a[1]) {
                    self.value_drops.entry(v).or_default().flat_elems = true;
                }
            }
        }
    }

    fn lower_branch_arm_tail(&mut self, tail: &IrExpr) -> Result<(), LowerError> {
            match &tail.kind {
                IrExprKind::Call { .. } if matches!(tail.ty, Ty::Unit | Ty::Never) => {
                    self.lower_stmt_expr(tail)?
                }
                IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } if matches!(tail.ty, Ty::Unit) => {
                    self.lower_effect_call(tail)?
                }
                IrExprKind::If { cond, then, else_ }
                    if self.try_lower_unit_if(cond, then, else_) => {}
                IrExprKind::Match { subject, arms }
                    if self.try_lower_unit_match_arm_tail(tail, subject, arms) => {}
                IrExprKind::If { .. } | IrExprKind::Match { .. } => self.lower_branch(tail)?,
                IrExprKind::ForIn { var, var_tuple, iterable, body } => {
                    self.lower_for_in(*var, var_tuple, iterable, body)?
                }
                IrExprKind::While { cond, body } => self.lower_while(cond, body)?,
                IrExprKind::Block { .. } => self.lower_branch_arm(None, tail)?,
                other => {
                    if crate::lower::strict_values()
                        && matches!(tail.ty, Ty::Unit | Ty::Never)
                        && contains_any_call(tail)
                    {
                        return Err(LowerError::at(
                            tail.span,
                            format!(
                                "a unit-typed arm tail ({}) with calls reached \
                                 the deferred-value path — the arm would lower \
                                 to zero ops and drop the effect (the #1124 \
                                 class); this tail shape needs its own \
                                 dispatch arm",
                                crate::lower::kind_name(other)
                            ),
                        ));
                    }
                    if crate::lower::strict_values()
                        && self.unit_arm_depth > 0
                        && matches!(
                            tail.ty,
                            Ty::Applied(
                                almide_lang::types::constructor::TypeConstructorId::Result
                                    | almide_lang::types::constructor::TypeConstructorId::Option,
                                _
                            )
                        )
                    {
                        return Err(LowerError::at(
                            tail.span,
                            format!(
                                "a Result/Option-typed arm tail ({}) in an executed \
                                 unit branch has no value channel — a `guard … else \
                                 err(…)` inside a statement `if` is a function \
                                 early-return the executed branch cannot express \
                                 (#1537); deferring it would drop the err and fall \
                                 through",
                                crate::lower::kind_name(other)
                            ),
                        ));
                    }
                    self.record_elided_calls(tail)
                }
        }
        Ok(())
    }

    pub(crate) fn lower_branch_arm(
        &mut self,
        pattern: Option<(&IrPattern, Option<ValueId>)>,
        body: &IrExpr,
    ) -> Result<(), LowerError> {
        let (stmts, tail): (&[IrStmt], Option<&IrExpr>) = match &body.kind {
            IrExprKind::Block { stmts, expr } => (stmts, expr.as_deref()),
            _ => (&[], Some(body)),
        };
        let mark = self.live_heap_handles.len();
        if let Some((pat, subject)) = pattern {
            self.bind_pattern(pat, subject)?;
        }
        self.in_frame += 1;
        let result = (|| {
            for stmt in stmts { self.lower_stmt(stmt)?; }
            if let Some(tail) = tail { self.lower_branch_arm_tail(tail)?; }
            Ok(())
        })();
        self.in_frame -= 1;
        result?;
        self.drop_arm_locals(mark);
        Ok(())
    }

    pub(crate) fn try_lower_scalar_if(
        &mut self,
        cond: &IrExpr,
        then: &IrExpr,
        else_: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if is_heap_ty(result_ty) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let dst = self.fresh_value();
        if let Some(cond_v) = self.lower_scalar_value(cond) {
            self.ops.push(Op::IfThen { cond: cond_v, dst: Some(dst) });
            if let Some(then_val) = self.lower_scalar_arm(then) {
                self.ops.push(Op::Else { val: Some(then_val) });
                if let Some(else_val) = self.lower_scalar_arm(else_) {
                    self.ops.push(Op::EndIf { val: Some(else_val) });
                    return Some(dst);
                }
            }
        }
        self.ops.truncate(ops_mark);
        self.live_heap_handles.truncate(lhh_mark);
        None
    }

}
pub(crate) fn contains_any_call(expr: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Finder {
        found: bool,
    }
    impl IrVisitor for Finder {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.found {
                return;
            }
            match &e.kind {
                IrExprKind::Call { .. }
                | IrExprKind::RuntimeCall { .. }
                | IrExprKind::RenderedCall { .. } => self.found = true,
                _ => walk_expr(self, e),
            }
        }
    }
    let mut f = Finder { found: false };
    f.visit_expr(expr);
    f.found
}

include!("control_b.rs");

include!("control_bool_match.rs");
