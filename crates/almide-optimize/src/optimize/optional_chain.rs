use almide_base::intern::sym;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::*;
use almide_lang::types::{constructor::TypeConstructorId, is_heap_ty, Ty};

/// Rewrite every concrete-typed `OptionalChain` into a synthesized-helper call.
pub fn desugar_optional_chains(program: &mut IrProgram) {
    let mut counter: u32 = 0;

    {
        let IrProgram { functions, top_lets, var_table, .. } = &mut *program;
        let mut d = ChainDesugarer { vt: var_table, counter: &mut counter, new_funcs: Vec::new() };
        for func in functions.iter_mut() {
            d.visit_expr_mut(&mut func.body);
        }
        for tl in top_lets.iter_mut() {
            d.visit_expr_mut(&mut tl.value);
        }
        let lifted = d.new_funcs;
        functions.extend(lifted);
    }

    for module in program.modules.iter_mut() {
        let IrModule { functions, top_lets, var_table, .. } = &mut *module;
        let mut d = ChainDesugarer { vt: var_table, counter: &mut counter, new_funcs: Vec::new() };
        for func in functions.iter_mut() {
            d.visit_expr_mut(&mut func.body);
        }
        for tl in top_lets.iter_mut() {
            d.visit_expr_mut(&mut tl.value);
        }
        let lifted = d.new_funcs;
        functions.extend(lifted);
    }
}

struct ChainDesugarer<'a> {
    vt: &'a mut VarTable,
    counter: &'a mut u32,
    new_funcs: Vec<IrFunction>,
}

impl IrMutVisitor for ChainDesugarer<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let (subj_ty, payload_ty, field_ty, field) = {
            let IrExprKind::OptionalChain { expr, field } = &e.kind else {
                return;
            };
            let Ty::Applied(TypeConstructorId::Option, subj_args) = &expr.ty else {
                return;
            };
            let [payload_ty] = subj_args.as_slice() else {
                return;
            };
            let Ty::Applied(TypeConstructorId::Option, res_args) = &e.ty else {
                return;
            };
            let [field_ty] = res_args.as_slice() else {
                return;
            };
            if payload_ty.has_unresolved_deep() || field_ty.has_unresolved_deep() {
                return;
            }
            if is_heap_ty(field_ty) {
                return;
            }
            (expr.ty.clone(), payload_ty.clone(), field_ty.clone(), *field)
        };
        let res_ty = e.ty.clone();
        let span = e.span;

        let id = *self.counter;
        *self.counter = id + 1;
        let func_name = sym(&format!("__almd_optchain_{}", id));
        let subj_var = self.vt.alloc(sym("ocs_subj"), subj_ty.clone(), Mutability::Let, span);
        let payload_var = self.vt.alloc(sym("ocs_payload"), payload_ty.clone(), Mutability::Let, span);

        let mk = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span, def_id: None };
        let payload_read = mk(IrExprKind::Var { id: payload_var }, payload_ty.clone());
        let member = mk(IrExprKind::Member { object: Box::new(payload_read), field }, field_ty);
        let some_body = mk(IrExprKind::OptionSome { expr: Box::new(member) }, res_ty.clone());
        let none_body = mk(IrExprKind::OptionNone, res_ty.clone());
        let subj_read = mk(IrExprKind::Var { id: subj_var }, subj_ty.clone());
        let arms = vec![
            IrMatchArm {
                pattern: IrPattern::Some {
                    inner: Box::new(IrPattern::Bind { var: payload_var, ty: payload_ty }),
                },
                guard: None,
                body: some_body,
            },
            IrMatchArm { pattern: IrPattern::None, guard: None, body: none_body },
        ];
        let body = mk(IrExprKind::Match { subject: Box::new(subj_read), arms }, res_ty.clone());

        self.new_funcs.push(IrFunction {
            name: func_name,
            params: vec![IrParam {
                var: subj_var,
                ty: subj_ty,
                name: sym("ocs_subj"),
                borrow: ParamBorrow::Own,
                is_mut: false,
                open_record: None,
                default: None,
                attrs: vec![],
            }],
            ret_ty: res_ty.clone(),
            body,
            is_effect: false,
            is_test: false,
            generics: None,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            visibility: IrVisibility::Private,
            doc: None,
            blank_lines_before: 0,
            def_id: None,
            mutated_params: vec![], // fresh-fn: lifted helper owns fresh non-mut params
            module_origin: None,
        });

        let IrExprKind::OptionalChain { expr, .. } = std::mem::replace(
            &mut e.kind,
            IrExprKind::OptionNone,
        ) else {
            unreachable!("checked above");
        };
        e.kind = IrExprKind::Call {
            target: CallTarget::Named { name: func_name },
            args: vec![*expr],
            type_args: vec![],
        };
    }
}
