#[path = "split_match.rs"]
mod split_match;
pub(crate) use split_match::{AT as SPLIT_AT, HEAD as SPLIT_HEAD, TAIL as SPLIT_TAIL};

pub(crate) const BYTES_GET_OR: &str = "get#or";
pub(crate) const BYTES_ROOM: &str = "room#";

use almide_base::intern::sym;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_types::types::constructor::TypeConstructorId;
use almide_types::types::Ty;

pub(crate) fn desugar(ir: &IrProgram) -> Option<IrProgram> {
    let mut out = ir.clone();
    let mut changed = false;
    {
        let mut v = Rewriter { vars: &mut out.var_table, changed: &mut changed, frame_err: None, in_main: false, string_channel: false };
        for f in out.functions.iter_mut() {
            v.frame_err = f.ret_ty.result_err_ty();
            v.in_main = f.name.as_str() == "main";
            v.string_channel = string_channel(f);
            v.visit_expr_mut(&mut f.body);
        }
        v.frame_err = None;
        v.in_main = false;
        v.string_channel = false;
        for tl in out.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    for m in out.modules.iter_mut() {
        let mut v = Rewriter { vars: &mut m.var_table, changed: &mut changed, frame_err: None, in_main: false, string_channel: false };
        for f in m.functions.iter_mut() {
            v.frame_err = f.ret_ty.result_err_ty();
            v.string_channel = string_channel(f);
            v.visit_expr_mut(&mut f.body);
        }
        v.frame_err = None;
        v.string_channel = false;
        for tl in m.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    changed.then_some(out)
}

struct Rewriter<'a> {
    vars: &'a mut VarTable,
    changed: &'a mut bool,
    frame_err: Option<Ty>,
    in_main: bool,
    string_channel: bool,
}

fn string_channel(f: &almide_ir::IrFunction) -> bool {
    if f.name.as_str() == "main" || f.is_test {
        return false;
    }
    match f.ret_ty.result_err_ty() {
        Some(err) => err == Ty::String,
        None => f.is_effect,
    }
}

impl IrMutVisitor for Rewriter<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        let (in_main, string_channel) = (self.in_main, self.string_channel);
        if matches!(e.kind, IrExprKind::Lambda { .. }) {
            self.in_main = false;
            self.string_channel = false;
        }
        walk_expr_mut(self, e);
        self.in_main = in_main;
        self.string_channel = string_channel;
        self.optional_chain(e);
        self.map_loop(e);
        self.matrix_op(e);
        self.bytes_get_or(e);
        self.hidden_cell(e);
        self.empty_list_eq(e);
        self.fan_arm_markers(e);
        *self.changed |= split_match::rewrite(self.vars, e);
    }
}

fn is_matrix(t: &Ty) -> bool {
    matches!(t, Ty::Matrix) || matches!(t, Ty::Applied(TypeConstructorId::Matrix, _))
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

fn fused_fma(func: &str, a: &IrExpr, b: &IrExpr) -> Option<IrExprKind> {
    if func != "__add" {
        return None;
    }
    let rhs = matrix_call_args(b, "scale", 2)?;
    let (fused, lhs) = matrix_call_args(a, "scale", 2)
        .map(|l| ("__fma", l))
        .or_else(|| matrix_call_args(a, "__fma", 4).map(|l| ("__fma3", l)))?;
    Some(module_call("matrix", fused, lhs.iter().chain(rhs).cloned().collect()))
}

fn module_call(module: &str, func: &str, args: Vec<IrExpr>) -> IrExprKind {
    IrExprKind::Call {
        target: CallTarget::Module { module: sym(module), func: sym(func), def_id: None },
        args,
        type_args: vec![],
    }
}

impl Rewriter<'_> {
    fn hidden_cell(&mut self, e: &mut IrExpr) {
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &mut e.kind else { return };
        let (module, func) = (module.as_str(), func.as_str());
        let span = e.span;
        let at = |kind, ty| IrExpr { kind, ty, span, def_id: None };
        let kind = match (module, func, args.as_mut_slice()) {
            ("list", f, [xs]) if f.starts_with("__to_string_") => IrExprKind::StringInterp {
                parts: vec![almide_ir::IrStringPart::Expr { expr: std::mem::take(xs) }],
            },
            ("list", f, [a, b]) if f.starts_with("__eq_") => IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(std::mem::take(a)),
                right: Box::new(std::mem::take(b)),
            },
            ("bytes", "__index", [b, i]) => {
                IrExprKind::IndexAccess { object: Box::new(std::mem::take(b)), index: Box::new(std::mem::take(i)) }
            }
            ("bytes", "__append", [b, v]) => {
                let one = at(IrExprKind::List { elements: vec![std::mem::take(v)] }, Ty::Applied(TypeConstructorId::List, vec![Ty::Int].into()));
                let tail = at(module_call("bytes", "from_list", vec![one]), Ty::Bytes);
                module_call("bytes", "__concat", vec![std::mem::take(b), tail])
            }
            _ => return,
        };
        e.kind = kind;
        *self.changed = true;
    }

    fn bytes_get_or(&mut self, e: &mut IrExpr) {
        let IrExprKind::UnwrapOr { expr, fallback } = &mut e.kind else { return };
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &mut expr.kind else { return };
        if module.as_str() != "bytes" || func.as_str() != "get" || args.len() != 2 {
            return;
        }
        if fallback.ty != Ty::Int || !matches!(fallback.kind, IrExprKind::LitInt { .. } | IrExprKind::Var { .. }) {
            return;
        }
        let mut operands = std::mem::take(args);
        operands.push(std::mem::take(&mut **fallback));
        e.kind = module_call("bytes", BYTES_GET_OR, operands);
        e.ty = Ty::Int;
        *self.changed = true;
    }

    fn fan_arm_markers(&mut self, e: &mut IrExpr) {
        let IrExprKind::Fan { exprs } = &mut e.kind else { return };
        if let [only] = exprs.as_mut_slice() && settles(only) {
            *e = std::mem::take(only);
            *self.changed = true;
            return;
        }
        for arm in exprs.iter_mut() {
            if let IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } = &mut arm.kind
                && let Some(err) = expr.ty.result_err_ty()
                && (err == Ty::String || self.in_main || self.string_channel || self.frame_err.as_ref() == Some(&err))
            {
                *arm = std::mem::take(&mut **expr);
                *self.changed = true;
            }
        }
    }

    fn empty_list_eq(&mut self, e: &mut IrExpr) {
        let IrExprKind::BinOp { op: op @ (almide_ir::BinOp::Eq | almide_ir::BinOp::Neq), left, right } = &mut e.kind else { return };
        let empty = |x: &IrExpr| matches!(&x.kind, IrExprKind::List { elements } if elements.is_empty());
        let xs = if empty(right) && !empty(left) {
            std::mem::take(&mut **left)
        } else if empty(left) && !empty(right) {
            std::mem::take(&mut **right)
        } else {
            return;
        };
        let op = *op;
        let span = e.span;
        let at = |kind, ty| IrExpr { kind, ty, span, def_id: None };
        let len = at(module_call("list", "len", vec![xs]), Ty::Int);
        e.kind = IrExprKind::BinOp { op, left: Box::new(len), right: Box::new(at(IrExprKind::LitInt { value: 0 }, Ty::Int)) };
        *self.changed = true;
    }

    fn matrix_op(&mut self, e: &mut IrExpr) {
        use almide_ir::BinOp as B;
        let IrExprKind::BinOp { op, left, right } = &mut e.kind else { return };
        let func = match op {
            B::ScaleMatrix => "scale",
            _ if !(is_matrix(&left.ty) && is_matrix(&right.ty)) => return,
            B::MulMatrix | B::MulInt | B::MulFloat => "__mul",
            B::AddMatrix | B::AddInt | B::AddFloat => "__add",
            B::SubMatrix | B::SubInt | B::SubFloat => "__sub",
            B::DivInt | B::DivFloat => "__div",
            _ => return,
        };
        let (mut a, mut b) = (std::mem::take(&mut **left), std::mem::take(&mut **right));
        if func == "scale" && !is_matrix(&a.ty) {
            std::mem::swap(&mut a, &mut b);
        }
        if func == "scale" && b.ty == Ty::Int {
            let span = b.span;
            b = IrExpr { kind: module_call("int", "__raw_to_float", vec![b]), ty: Ty::Float, span, def_id: None };
        }
        e.kind = fused_fma(func, &a, &b).unwrap_or_else(|| module_call("matrix", func, vec![a, b]));
        *self.changed = true;
    }

    fn optional_chain(&mut self, e: &mut IrExpr) {
        let IrExprKind::OptionalChain { expr, field } = &mut e.kind else { return };
        let Ty::Applied(TypeConstructorId::Option, inner) = &expr.ty else { return };
        let [payload_ty] = inner.as_slice() else { return };
        let Ty::Applied(TypeConstructorId::Option, out) = &e.ty else { return };
        let [field_ty] = out.as_slice() else { return };
        let (payload_ty, field_ty, field, span) = (payload_ty.clone(), field_ty.clone(), *field, e.span);
        let p = self.vars.alloc(sym("__chained"), payload_ty.clone(), Mutability::Let, span);
        let read = IrExpr {
            kind: IrExprKind::Member {
                object: Box::new(IrExpr { kind: IrExprKind::Var { id: p }, ty: payload_ty.clone(), span, def_id: None }),
                field,
            },
            ty: field_ty.clone(),
            span,
            def_id: None,
        };
        let lambda = IrExpr {
            kind: IrExprKind::Lambda { params: vec![(p, payload_ty.clone())], body: Box::new(read), lambda_id: None },
            ty: Ty::Fn { params: vec![payload_ty], ret: Box::new(field_ty), is_effect: false },
            span,
            def_id: None,
        };
        let subject = std::mem::take(&mut **expr);
        e.kind = module_call("option", "map", vec![subject, lambda]);
        *self.changed = true;
    }

    fn map_loop(&mut self, e: &mut IrExpr) {
        let IrExprKind::ForIn { var, var_tuple: var_tuple @ None, iterable, body } = &mut e.kind else {
            return;
        };
        let Ty::Applied(TypeConstructorId::Map, kv) = &iterable.ty else { return };
        let [kt, vt] = kv.as_slice() else { return };
        let (kt, vt) = (kt.clone(), vt.clone());
        let pair_ty = Ty::Tuple(vec![kt.clone(), vt.clone()].into());
        let span = iterable.span;
        let k = self.vars.alloc(sym("__entry_key"), kt.clone(), Mutability::Let, span);
        let v = self.vars.alloc(sym("__entry_value"), vt.clone(), Mutability::Let, span);
        let cursor = self.vars.alloc(sym("__entry"), pair_ty.clone(), Mutability::Let, span);
        let read = |id, ty| IrExpr { kind: IrExprKind::Var { id }, ty, span, def_id: None };
        let pair = IrExpr {
            kind: IrExprKind::Tuple { elements: vec![read(k, kt), read(v, vt)] },
            ty: pair_ty.clone(),
            span,
            def_id: None,
        };
        let bind = IrStmt {
            kind: IrStmtKind::Bind { var: *var, mutability: Mutability::Let, ty: pair_ty, value: pair },
            span,
        };
        body.insert(0, bind);
        *var = cursor;
        *var_tuple = Some(vec![k, v]);
        *self.changed = true;
    }
}

fn settles(arm: &IrExpr) -> bool {
    match &arm.kind {
        IrExprKind::Tuple { elements } => elements.iter().all(|a| a.ty.is_result()),
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } =>
            module.as_str() == "list" && func.as_str() == "map"
                && matches!(&arm.ty, Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && a[0].is_result()),
        _ => false,
    }
}
