use crate::cut_points::{Checks, CUT_CHECK};
use almide_base::intern::sym;
use almide_ir::meter_plan::INLINED_CALLBACK_MODULES;
use almide_ir::*;
use almide_types::types::constructor::TypeConstructorId as C;
use almide_types::types::Ty;

const CALLBACK_PREFIX: &str = "__cut_cb_";
pub(crate) const CUT_TEST: &str = "almide_rt_prim_budget_cut_test";

pub(crate) fn is_outlined_callback(name: &str) -> bool {
    name.starts_with(CALLBACK_PREFIX)
}

fn node(kind: IrExprKind, ty: &Ty, span: Option<Span>) -> IrExpr {
    IrExpr { kind, ty: ty.clone(), span, def_id: None }
}

fn empty_of(ty: &Ty, span: Option<Span>) -> Option<IrExpr> {
    let kind = match ty {
        Ty::Int => IrExprKind::LitInt { value: 0 },
        Ty::Float => IrExprKind::LitFloat { value: 0.0 },
        Ty::Bool => IrExprKind::LitBool { value: false },
        Ty::String => IrExprKind::LitStr { value: String::new() },
        Ty::Applied(C::List, _) => IrExprKind::List { elements: Vec::new() },
        Ty::Applied(C::Option, _) => IrExprKind::OptionNone,
        Ty::Applied(C::Map, _) => IrExprKind::EmptyMap,
        Ty::Applied(C::Result, a) => IrExprKind::ResultOk { expr: Box::new(empty_of(a.first()?, span)?) },
        Ty::Tuple(ts) => IrExprKind::Tuple { elements: ts.iter().map(|t| empty_of(t, span)).collect::<Option<_>>()? },
        _ => return None,
    };
    Some(node(kind, ty, span))
}

fn param(var: VarId, ty: &Ty) -> IrParam {
    crate::fan_requests::owned_param(var, "__cut_arg", ty.clone())
}

impl Checks<'_> {
    pub(crate) fn inlined_callbacks(&mut self, e: &mut IrExpr) {
        let IrExprKind::Call { target: CallTarget::Module { module, .. }, args, .. } = &mut e.kind else { return };
        if !self.on || !INLINED_CALLBACK_MODULES.contains(&module.as_str()) {
            return;
        }
        for a in args {
            self.outline(a);
        }
    }

    fn outline(&mut self, a: &mut IrExpr) {
        let IrExprKind::Lambda { params, body, .. } = &mut a.kind else { return };
        let taken = params.iter().map(|(v, _)| *v).collect();
        let captured = free_vars::free_vars(body, &taken);
        let written = captured.iter().any(|v| self.vars.get(*v).mutability == Mutability::Var);
        if written || body.ty == Ty::Unit || !self.reach.body_may_be_cut(body) {
            return;
        }
        let (ty, span) = (body.ty.clone(), body.span);
        let Some(empty) = empty_of(&ty, span) else { return };
        let mut moved = std::mem::take(&mut **body);
        let mut fn_params = Vec::new();
        let mut call_args = Vec::new();
        for (var, pty) in params.iter_mut() {
            let own = self.vars.alloc_like(*var, pty.clone(), Mutability::Let);
            fn_params.push(param(*var, pty));
            call_args.push(node(IrExprKind::Var { id: own }, pty, span));
            *var = own;
        }
        for var in captured {
            let vty = self.vars.get(var).ty.clone();
            let own = self.vars.alloc_like(var, vty.clone(), Mutability::Let);
            moved = substitute::substitute_var_in_expr(&moved, var, &node(IrExprKind::Var { id: own }, &vty, span));
            fn_params.push(param(own, &vty));
            call_args.push(node(IrExprKind::Var { id: var }, &vty, span));
        }
        let name = sym(&format!("{CALLBACK_PREFIX}{}_{}", self.owner, self.made.len()));
        let entry = self.check(CUT_CHECK, span);
        moved = node(IrExprKind::Block { stmts: vec![entry], expr: Some(Box::new(moved)) }, &ty, span);
        self.made.push(IrFunction {
            name, params: fn_params, ret_ty: ty.clone(), body: moved, is_effect: false, is_test: false, generics: None,
            extern_attrs: Vec::new(), export_attrs: Vec::new(), attrs: Vec::new(), visibility: IrVisibility::Private, doc: None,
            blank_lines_before: 0, def_id: None, module_origin: None,
            mutated_params: Vec::new(), // fresh-fn: a callback that writes a captured `var` is not outlined
        });
        let mut call = node(IrExprKind::Call { target: CallTarget::Named { name }, args: call_args, type_args: Vec::new() }, &ty, span);
        let first = self.held(&mut call);
        let test = node(IrExprKind::RuntimeCall { symbol: sym(CUT_TEST), args: Vec::new() }, &Ty::Int, span);
        let is_cut = IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(test), right: Box::new(node(IrExprKind::LitInt { value: 1 }, &Ty::Int, span)) };
        let value = IrExprKind::If { cond: Box::new(node(is_cut, &Ty::Bool, span)), then: Box::new(empty), else_: Box::new(call) };
        **body = node(IrExprKind::Block { stmts: vec![first], expr: Some(Box::new(node(value, &ty, span))) }, &ty, span);
    }
}
