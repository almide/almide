use std::rc::Rc;

use almide_base::intern::Sym;
use almide_ir::{
    BinOp, CallTarget, IrExpr, IrExprKind, IrFieldPattern, IrMatchArm, IrPattern, IrStmt,
    IrStmtKind, IrStringPart, UnOp, VarId,
};
use almide_lang::types::Ty;

use crate::env::Scope;
use crate::value::{Closure, Value, VariantPayload};
use crate::{Flow, Interpreter};

macro_rules! val {
    ($flow:expr) => {
        match $flow {
            Flow::Value(v) => v,
            other => return ::core::convert::From::from(other),
        }
    };
}

impl<'a> Interpreter<'a> {
    pub(crate) fn eval_expr(&mut self, expr: &IrExpr, scope: &Scope) -> Flow {
        if let Err(f) = self.step() {
            return f;
        }
        if let Some(flow) = self.eval_expr_literal(expr, scope) { return flow; }
        if let Some(flow) = self.eval_expr_operator(expr, scope) { return flow; }
        if let Some(flow) = self.eval_expr_control(expr, scope) { return flow; }
        if let Some(flow) = self.eval_expr_call(expr, scope) { return flow; }
        if let Some(flow) = self.eval_expr_collection(expr, scope) { return flow; }
        if let Some(flow) = self.eval_expr_function(expr, scope) { return flow; }
        if let Some(flow) = self.eval_expr_variant(expr, scope) { return flow; }
        if let Some(flow) = self.eval_expr_misc(expr, scope) { return flow; }
        Flow::Abort(format!("interp: no evaluation rule for {:?}", std::mem::discriminant(&expr.kind)))
    }

    fn eval_expr_literal(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::LitInt { value } => Flow::val(Value::Int(*value)),
            IrExprKind::LitFloat { value } => Flow::val(Value::Float(
                if matches!(expr.ty, almide_lang::types::Ty::Float32) {
                    *value as f32 as f64
                } else {
                    *value
                },
            )),
            IrExprKind::LitStr { value } => Flow::val(Value::str(value.clone())),
            IrExprKind::LitBool { value } => Flow::val(Value::Bool(*value)),
            IrExprKind::Unit => Flow::val(Value::Unit),
            IrExprKind::Var { id } => match scope.get(*id) {
                Some(v) => Flow::val(v),
                None => Flow::Abort(format!(
                    "internal: unbound variable {:?} ({})",
                    id,
                    self.var_name(*id)
                )),
            },
            IrExprKind::FnRef { name } => {
                let hop = !self.take_library_callback(expr) || !self.det_entry_exempt(*name);
                self.fn_ref_value(*name, hop)
            }
            _ => return None,
        })
    }

    fn eval_expr_operator(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::BinOp { op, left, right } => self.eval_binop(*op, left, right, scope),
            IrExprKind::UnOp { op, operand } => {
                let v = val!(self.eval_expr(operand, scope));
                if crate::surface::is_matrix_ty(&operand.ty) {
                    return Some(self.dispatch_module_resolved(
                        almide_base::intern::sym("matrix"),
                        almide_base::intern::sym("__neg"),
                        vec![v],
                    ));
                }
                let flow = self.eval_unop(*op, v);
                if matches!(op, UnOp::NegInt) {
                    Self::narrow_wrap_flow(flow, BinOp::SubInt, &operand.ty, &operand.ty)
                } else {
                    flow
                }
            }
            _ => return None,
        })
    }

    fn eval_expr_control(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::If { cond, then, else_ } => self.eval_if(cond, then, else_, scope),
            IrExprKind::Match { subject, arms } => self.eval_match(subject, arms, !expr.ty.is_result(), scope),
            IrExprKind::Block { stmts, expr } => self.eval_block(stmts, expr.as_deref(), scope),
            IrExprKind::Fan { exprs } => self.eval_fan(exprs, scope),
            IrExprKind::ForIn { var, var_tuple, iterable, body } => {
                self.eval_for_in(*var, var_tuple.as_deref(), iterable, body, scope)
            }
            IrExprKind::While { cond, body } => self.eval_while(cond, body, scope),
            IrExprKind::Break => Flow::Break,
            IrExprKind::Continue => Flow::Continue,
            _ => return None,
        })
    }

    fn eval_if(&mut self, cond: &IrExpr, then: &IrExpr, else_: &IrExpr, scope: &Scope) -> Flow {
        let c = val!(self.eval_expr(cond, scope));
        match c {
            Value::Bool(true) => self.eval_expr(then, scope),
            Value::Bool(false) => self.eval_expr(else_, scope),
            other => Flow::Abort(format!(
                "internal: if-condition is {} not Bool",
                other.type_name()
            )),
        }
    }

    fn eval_fan(&mut self, exprs: &[IrExpr], scope: &Scope) -> Flow {
        let mut out = Vec::with_capacity(exprs.len());
        let mut first_err: Option<Box<Value>> = None;
        for e in exprs {
            let e = match &e.kind {
                IrExprKind::Unwrap { expr } if expr.ty.is_result() => &**expr,
                _ => e,
            };
            let v = match self.eval_expr(e, scope) {
                Flow::Value(v) => v,
                Flow::Return(err @ Value::Result(Err(_))) => err,
                other => return other,
            };
            match v {
                Value::Result(Ok(payload)) => out.push(*payload),
                Value::Result(Err(payload)) => {
                    if first_err.is_none() {
                        first_err = Some(payload);
                    }
                    out.push(Value::Unit);
                }
                other => out.push(other),
            }
        }
        if let Some(payload) = first_err {
            return Flow::Return(Value::Result(Err(payload)));
        }
        let mut it = out.into_iter();
        match (it.next(), it.next()) {
            (Some(only), None) => Flow::val(only),
            (first, second) => Flow::val(Value::tuple(
                first.into_iter().chain(second).chain(it).collect(),
            )),
        }
    }

    fn eval_expr_call(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::Call { target, args, .. } => {
                self.call_result_ty = Some(expr.ty.clone());
                let flow = self.eval_call(target, args, scope);
                self.lift_unless_intrinsic_stub(target, &expr.ty, flow)
            }
            IrExprKind::TailCall { target, args } => {
                self.call_result_ty = Some(expr.ty.clone());
                let flow = self.eval_call(target, args, scope);
                self.lift_unless_intrinsic_stub(target, &expr.ty, flow)
            }
            _ => return None,
        })
    }

    fn lift_unless_intrinsic_stub(&self, target: &CallTarget, ty: &Ty, flow: Flow) -> Flow {
        let callee = match target {
            CallTarget::Module { module, func, .. } => self.module_fns.get(&(*module, *func)).copied(),
            CallTarget::Named { name } => self
                .program
                .modules
                .get((self.cur_space.get() as usize).wrapping_sub(1))
                .and_then(|m| self.module_fns.get(&(m.name, *name)).copied()),
            _ => None,
        };
        match callee {
            Some(d) if matches!(d.body.kind, IrExprKind::Hole) && !d.ret_ty.is_result() => flow,
            _ => lift_to_declared_carrier(ty, flow),
        }
    }

    fn eval_expr_collection(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::List { elements } => self.eval_seq_literal(elements, Value::list, scope),
            IrExprKind::Tuple { elements } => self.eval_seq_literal(elements, Value::tuple, scope),
            IrExprKind::MapLiteral { entries } => self.eval_map_literal(entries, scope),
            IrExprKind::EmptyMap => Flow::val(Value::Map(Rc::new(Vec::new()))),
            IrExprKind::Record { name, fields } => {
                self.eval_record_literal(name, fields, &expr.ty, scope)
            }
            IrExprKind::SpreadRecord { base, fields } => {
                self.eval_spread_record(base, fields, scope)
            }
            IrExprKind::Range { start, end, inclusive } => {
                self.eval_range(start, end, *inclusive, scope)
            }

            IrExprKind::Member { object, field } => {
                let o = val!(self.eval_expr(object, scope));
                self.eval_member(o, *field)
            }
            IrExprKind::TupleIndex { object, index } => {
                let o = val!(self.eval_expr(object, scope));
                tuple_index(o, *index)
            }
            IrExprKind::IndexAccess { object, index } => {
                let o = val!(self.eval_expr(object, scope));
                let i = val!(self.eval_expr(index, scope));
                self.eval_index(o, i)
            }
            IrExprKind::MapAccess { object, key } => {
                let o = val!(self.eval_expr(object, scope));
                let k = val!(self.eval_expr(key, scope));
                map_lookup(o, k)
            }

            _ => return None,
        })
    }

    fn eval_seq_literal(
        &mut self,
        elements: &[IrExpr],
        build: fn(Vec<Value>) -> Value,
        scope: &Scope,
    ) -> Flow {
        let mut out = Vec::with_capacity(elements.len());
        for e in elements {
            out.push(val!(self.eval_expr(e, scope)));
        }
        Flow::val(build(out))
    }

    fn eval_map_literal(&mut self, entries: &[(IrExpr, IrExpr)], scope: &Scope) -> Flow {
        let mut out: Vec<(Value, Value)> = Vec::with_capacity(entries.len());
        for (k, v) in entries {
            let kv = val!(self.eval_expr(k, scope));
            let vv = val!(self.eval_expr(v, scope));
            map_insert(&mut out, kv, vv);
        }
        Flow::val(Value::Map(Rc::new(out)))
    }

    fn eval_expr_function(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::Lambda { params, body, .. } => {
                let clo = Closure {
                    params: params.iter().map(|(v, _)| *v).collect(),
                    body: Rc::new((**body).clone()),
                    captured: scope.clone(),
                    ret_ty: match &expr.ty {
                        Ty::Fn { ret, .. } => Some((**ret).clone()),
                        _ => None,
                    },
                    hop: !self.take_library_callback(expr),
                    in_user: self.det_in_user.get(),
                };
                Flow::val(Value::Closure(Rc::new(clo)))
            }
            IrExprKind::StringInterp { parts } => self.eval_string_interp(parts, scope),
            _ => return None,
        })
    }

    fn eval_expr_variant(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::ResultOk { expr } => {
                let v = val!(self.eval_expr(expr, scope));
                Flow::val(Value::Result(Ok(Box::new(v))))
            }
            IrExprKind::ResultErr { expr } => {
                let v = val!(self.eval_expr(expr, scope));
                Flow::val(Value::Result(Err(Box::new(v))))
            }
            IrExprKind::OptionSome { expr } => {
                let v = val!(self.eval_expr(expr, scope));
                Flow::val(Value::Option(Some(Box::new(v))))
            }
            IrExprKind::OptionNone => Flow::val(Value::Option(None)),
            IrExprKind::Try { expr: op } | IrExprKind::Unwrap { expr: op } => {
                self.eval_try_unwrap(op, &expr.ty, scope)
            }
            IrExprKind::UnwrapOr { expr, fallback } => {
                self.eval_unwrap_or(expr, fallback, scope)
            }
            IrExprKind::ToOption { expr } => {
                let v = val!(self.eval_expr(expr, scope));
                match v {
                    Value::Result(Ok(inner)) => Flow::val(Value::Option(Some(inner))),
                    Value::Result(Err(_)) => Flow::val(Value::Option(None)),
                    opt @ Value::Option(_) => Flow::val(opt),
                    other => Flow::val(other),
                }
            }
            IrExprKind::OptionalChain { expr, field } => {
                self.eval_optional_chain(expr, *field, scope)
            }

            _ => return None,
        })
    }

    fn eval_range(&mut self, start: &IrExpr, end: &IrExpr, inclusive: bool, scope: &Scope) -> Flow {
        let s = val!(self.eval_expr(start, scope));
        let e = val!(self.eval_expr(end, scope));
        match (s, e) {
            (Value::Int(s), Value::Int(e)) => {
                Flow::val(Value::Range { start: s, end: e, inclusive })
            }
            _ => Flow::Abort("internal: range bounds must be Int".into()),
        }
    }

    fn eval_unwrap_or(&mut self, expr: &IrExpr, fallback: &IrExpr, scope: &Scope) -> Flow {
        let v = val!(self.eval_expr(expr, scope));
        match v {
            Value::Option(Some(inner)) => Flow::val(*inner),
            Value::Option(None) => self.eval_expr(fallback, scope),
            Value::Result(Ok(inner)) => Flow::val(*inner),
            Value::Result(Err(_)) => self.eval_expr(fallback, scope),
            other => Flow::val(other),
        }
    }

    fn eval_expr_misc(&mut self, expr: &IrExpr, scope: &Scope) -> Option<Flow> {
        Some(match &expr.kind {
            IrExprKind::Hole => Flow::Unsupported(
                "typed hole `_` (native panics with exit 101; no panic model here) \
                 — or an intrinsic-stub body that escaped dispatch's filter"
                    .into(),
            ),
            IrExprKind::Todo { message } => Flow::Unsupported(format!(
                "todo({message:?}) (native panics with exit 101; no panic model here)"
            )),
            IrExprKind::RuntimeCall { symbol, args }
                if symbol.as_str().starts_with("almide_rt_prim_budget_")
                    || symbol.as_str().starts_with("almide_rt_prim_timeout_")
                    || symbol.as_str().starts_with(&almide_ir::runtime_use::race_prim("")) =>
            {
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(val!(self.eval_expr(a, scope)));
                }
                self.budget_prim_rt(symbol.as_str(), &vals)
            }
            IrExprKind::RuntimeCall { .. } | IrExprKind::Clone { .. }
            | IrExprKind::Deref { .. } | IrExprKind::Borrow { .. }
            | IrExprKind::BoxNew { .. } | IrExprKind::RcWrap { .. }
            | IrExprKind::RustMacro { .. } | IrExprKind::ToVec { .. }
            | IrExprKind::RenderedCall { .. } | IrExprKind::InlineRust { .. }
            | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
            | IrExprKind::IterChain { .. } => unreachable_post_cut(&expr.kind),
            _ => return None,
        })
    }
}

include!("eval_loops_stmts.rs");
include!("eval_match.rs");
include!("eval_access.rs");
include!("eval_spine.rs");

fn tuple_index(o: Value, index: usize) -> Flow {
    let (Value::Tuple(items) | Value::List(items)) = o else {
        return Flow::Abort(format!("internal: tuple-index on {} ", o.type_name()));
    };
    match items.get(index) {
        Some(v) => Flow::val(v.clone()),
        None => Flow::Abort("index out of bounds".into()),
    }
}

fn map_lookup(o: Value, k: Value) -> Flow {
    let Value::Map(entries) = o else {
        return Flow::Abort(format!("internal: map-access on {}", o.type_name()));
    };
    let found = entries.iter().find(|(ek, _)| crate::value::key_eq(ek, &k));
    Flow::val(Value::Option(found.map(|(_, v)| Box::new(v.clone()))))
}

fn unreachable_post_cut(kind: &IrExprKind) -> ! {
    let (node, pass) = match kind {
        IrExprKind::RuntimeCall { .. } => ("RuntimeCall", "IntrinsicLowering"),
        IrExprKind::Clone { .. } => ("Clone", "CloneInsertion"),
        IrExprKind::Deref { .. } => ("Deref", "BoxDeref"),
        IrExprKind::Borrow { .. } => ("Borrow", "BorrowInsertion"),
        IrExprKind::BoxNew { .. } => ("BoxNew", "BoxDeref"),
        IrExprKind::RcWrap { .. } => ("RcWrap", "ClosureConversion"),
        IrExprKind::RustMacro { .. } => ("RustMacro", "BuiltinLowering"),
        IrExprKind::ToVec { .. } => ("ToVec", "StdlibLowering"),
        IrExprKind::RenderedCall { .. } => ("RenderedCall", "StdlibLowering"),
        IrExprKind::InlineRust { .. } => ("InlineRust", "StdlibLowering"),
        IrExprKind::ClosureCreate { .. } => ("ClosureCreate", "ClosureConversion"),
        IrExprKind::EnvLoad { .. } => ("EnvLoad", "ClosureConversion"),
        IrExprKind::IterChain { .. } => ("IterChain", "StdlibLowering"),
        other => unreachable!("{:?} is not a codegen-inserted node", std::mem::discriminant(other)),
    };
    unreachable!("{} is codegen-inserted ({}); interp runs pre-codegen", node, pass)
}

fn lift_to_declared_carrier(ty: &Ty, flow: Flow) -> Flow {
    if !ty.is_result() {
        return flow;
    }
    match flow {
        Flow::Value(Value::Result(r)) => Flow::Value(Value::Result(r)),
        Flow::Value(v) => Flow::Value(Value::Result(Ok(Box::new(v)))),
        other => other,
    }
}

pub(crate) fn marker_is_option_identity(node_ty: &Ty) -> bool {
    matches!(node_ty,
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a) if a.len() == 1)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ErrConv {
    Keep,
    Repr,
    ReprTyped(u32),
    Join,
}

impl ErrConv {
    pub(crate) fn apply(self, e: Box<Value>, interp: &crate::Interpreter<'_>) -> Box<Value> {
        match self {
            ErrConv::Keep => e,
            ErrConv::Repr => Box::new(Value::str(e.almide_repr())),
            ErrConv::ReprTyped(i) => {
                let ty = interp.err_tys.borrow().get(i as usize).cloned();
                let shown = match ty {
                    Some(t) => interp.sized_display_view(&e, &t),
                    None => *e,
                };
                Box::new(Value::str(shown.almide_repr()))
            }
            ErrConv::Join => match &*e {
                Value::List(xs) => Box::new(Value::str(
                    xs.iter().map(|x| x.display_bare()).collect::<Vec<_>>().join(", "),
                )),
                _ => e,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct TryMark {
    pub(crate) opt_identity: bool,
    pub(crate) conv: ErrConv,
}

pub(crate) fn err_conv_into_string(operand_ty: &Ty) -> ErrConv {
    use almide_lang::types::constructor::TypeConstructorId as C;
    let Ty::Applied(C::Result, a) = operand_ty else { return ErrConv::Keep };
    match a.get(1) {
        None | Some(Ty::String) | Some(Ty::Unknown) | Some(Ty::TypeVar(_)) => ErrConv::Keep,
        Some(Ty::Applied(C::List, e)) if matches!(e.first(), Some(Ty::String)) => ErrConv::Join,
        Some(_) => ErrConv::Repr,
    }
}
