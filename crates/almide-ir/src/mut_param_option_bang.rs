use almide_base::intern::sym;
use almide_lang::types::Ty;

use crate::visit_mut::{walk_expr_mut, IrMutVisitor};
use crate::*;

pub(crate) fn spell_option_exits(program: &mut IrProgram) {
    for f in program.functions.iter_mut() {
        spell_in_fn(f, &mut program.var_table);
    }
    for m in program.modules.iter_mut() {
        for f in m.functions.iter_mut() {
            spell_in_fn(f, &mut m.var_table);
        }
    }
}

fn spell_in_fn(func: &mut IrFunction, vt: &mut VarTable) {
    if func.mutated_params.is_empty() {
        return;
    }
    let exit = if func.is_effect || func.ret_ty.is_result() {
        Exit::Raise
    } else if func.ret_ty.is_option() {
        Exit::ReturnNone(func.ret_ty.clone())
    } else {
        return;
    };
    Speller { exit, vt }.visit_expr_mut(&mut func.body);
}

enum Exit {
    Raise,
    ReturnNone(Ty),
}

struct Speller<'a> {
    exit: Exit,
    vt: &'a mut VarTable,
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn text(value: &str) -> IrExpr {
    node(IrExprKind::LitStr { value: value.into() }, Ty::String)
}

impl Exit {
    fn arm(&self, ty: &Ty) -> IrExpr {
        match self {
            Exit::Raise => {
                let err = node(IrExprKind::ResultErr { expr: Box::new(text("none")) }, Ty::result(ty.clone(), Ty::String));
                node(IrExprKind::Unwrap { expr: Box::new(err) }, ty.clone())
            }
            Exit::ReturnNone(ret) => {
                let leave = IrStmtKind::Guard {
                    cond: node(IrExprKind::LitBool { value: false }, Ty::Bool),
                    else_: node(IrExprKind::OptionNone, ret.clone()),
                };
                let value = if *ty == Ty::Unit {
                    node(IrExprKind::Unit, Ty::Unit)
                } else {
                    let target = CallTarget::Named { name: sym("panic") };
                    let args = vec![text("internal: a none propagation returned")];
                    node(IrExprKind::Call { target, args, type_args: Vec::new() }, Ty::Never)
                };
                let stmts = vec![IrStmt { kind: leave, span: None }];
                node(IrExprKind::Block { stmts, expr: Some(Box::new(value)) }, ty.clone())
            }
        }
    }
}

impl IrMutVisitor for Speller<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if matches!(e.kind, IrExprKind::Lambda { .. }) {
            return;
        }
        walk_expr_mut(self, e);
        let (IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }) = &mut e.kind else { return };
        if !inner.ty.is_option() {
            return;
        }
        let operand = std::mem::replace(inner.as_mut(), node(IrExprKind::Unit, Ty::Unit));
        let ty = operand.ty.option_inner().filter(|t| !matches!(t, Ty::Unknown)).unwrap_or_else(|| e.ty.clone());
        let v = self.vt.alloc(sym("__mp_some"), ty.clone(), Mutability::Let, None);
        let arms = vec![
            IrMatchArm {
                pattern: IrPattern::Some { inner: Box::new(IrPattern::Bind { var: v, ty: ty.clone() }) },
                guard: None,
                body: node(IrExprKind::Var { id: v }, ty.clone()),
            },
            IrMatchArm { pattern: IrPattern::None, guard: None, body: self.exit.arm(&ty) },
        ];
        e.kind = IrExprKind::Match { subject: Box::new(operand), arms };
    }
}
