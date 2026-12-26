use almide_base::intern::sym;
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrParam, IrProgram, ParamBorrow, VarId};
use almide_types::types::Ty;
use std::cell::Cell;

thread_local! {
    static SERVED: Cell<bool> = const { Cell::new(false) };
}

#[must_use = "the guard restores the previous state when dropped"]
pub struct ServedGuard(bool);

impl ServedGuard {
    pub fn set() -> Self {
        Self(SERVED.with(|c| c.replace(true)))
    }
}

impl Drop for ServedGuard {
    fn drop(&mut self) {
        SERVED.with(|c| c.set(self.0));
    }
}

pub fn overlap(ir: &mut IrProgram, orders: fn(&str, &str) -> bool) {
    if !SERVED.with(Cell::get) || almide_base::env::flag("ALMIDE_FAN_SEQUENTIAL") || !has_fan(ir) {
        return;
    }
    crate::fan_steps::rewrite(ir, orders);
}

fn has_fan(ir: &IrProgram) -> bool {
    struct Find(bool);
    impl almide_ir::visit::IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 = self.0 || matches!(e.kind, IrExprKind::Fan { .. }) || is_module_call(e, "fan", "map");
            if !self.0 {
                almide_ir::visit::walk_expr(self, e);
            }
        }
    }
    let mut find = Find(false);
    for f in ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter())) {
        almide_ir::visit::IrVisitor::visit_expr(&mut find, &f.body);
    }
    find.0
}

pub(crate) fn owned_param(var: VarId, name: &str, ty: Ty) -> IrParam {
    IrParam { var, ty, name: sym(name), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: Vec::new() }
}

pub(crate) fn list(t: Ty) -> Ty {
    Ty::list(t)
}

pub(crate) fn answer_ty() -> Ty {
    Ty::result(Ty::String, Ty::String)
}

pub(crate) fn request_ty() -> Ty {
    Ty::Tuple(vec![Ty::String, Ty::String, Ty::String, headers_ty()].into())
}

pub(crate) fn headers_ty() -> Ty {
    list(Ty::Tuple(vec![Ty::String, Ty::String].into()))
}

pub(crate) fn text(value: &str) -> IrExpr {
    at(IrExprKind::LitStr { value: value.to_string() }, Ty::String, None)
}

pub(crate) fn at(kind: IrExprKind, ty: Ty, span: Option<almide_ir::Span>) -> IrExpr {
    IrExpr { kind, ty, span, def_id: None }
}

pub(crate) fn module_call(module: &str, func: &str, args: Vec<IrExpr>, ty: Ty, span: Option<almide_ir::Span>) -> IrExpr {
    let target = CallTarget::Module { module: sym(module), func: sym(func), def_id: None };
    at(IrExprKind::Call { target, args, type_args: Vec::new() }, ty, span)
}

pub(crate) fn is_module_call(e: &IrExpr, m: &str, f: &str) -> bool {
    matches!(&e.kind, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        if module.as_str() == m && func.as_str() == f)
}

pub(crate) fn request_of(e: &IrExpr, ready: &dyn Fn(&IrExpr) -> bool) -> Option<IrExpr> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind else { return None };
    if module.as_str() != "http" || e.ty != answer_ty() || !args.iter().all(ready) {
        return None;
    }
    let no_headers = || at(IrExprKind::List { elements: Vec::new() }, headers_ty(), None);
    let parts = match (func.as_str(), args.as_slice()) {
        ("get", [url]) => vec![text("GET"), url.clone(), text(""), no_headers()],
        ("request", [method, url, body, headers]) => vec![method.clone(), url.clone(), body.clone(), headers.clone()],
        _ => return None,
    };
    Some(at(IrExprKind::Tuple { elements: parts }, request_ty(), e.span))
}
