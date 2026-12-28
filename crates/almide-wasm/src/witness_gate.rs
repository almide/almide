use almide_ir::{IrExpr, IrExprKind, IrStmtKind};

#[path = "witness_gate_callbacks.rs"]
mod callbacks;
use callbacks::inline_callback_subset;
#[path = "witness_gate_built.rs"]
mod built;
use built::built_value_subset;
#[path = "witness_gate_effect.rs"]
mod effect;
pub use effect::effect_subset;
#[path = "witness_gate_branch.rs"]
mod branch;

/// The phase-A/B1 subset gate: `None` = the body is straight-line and
/// every RC-affecting site is covered by the recorder hooks (bind,
/// call-argument, store, tail, epilogue / tail-release); `Some(reason)` =
/// out of subset, do not record. Deliberately conservative — admitting a
/// shape here without auditing its RC sites would let the witness
/// under-count real events, which is the one dishonesty the recorder
/// exists to rule out.
///
/// #2755 (step 4, the flat alphabet on temporaries): the value forms are
/// one recursive predicate, [`value_subset`]. A nested call argument, a
/// binary operator, a constructor (`some` / `ok` / `err` / a variant
/// case) and a `{ let …; v }` block (what arg_temps.rs makes of a call
/// operand) are admitted wherever a value is, because every RC site they
/// reach is already a hook: an inner call's arguments are the call
/// hooks', its owned result is the temporary the enclosing site records
/// (`im` into an owned param or a payload slot, `id` when parked for a
/// borrowed one), a payload store is `witness_store`, a nested bind is the
/// Bind hook, and a concat reads its operands without a credit.
pub fn straightline_subset(body: &IrExpr, ret_is_heap: bool) -> Option<String> {
    let (stmts, expr): (&[almide_ir::IrStmt], Option<&IrExpr>) = match &body.kind {
        IrExprKind::Block { stmts, expr } => (stmts, expr.as_deref()),
        _ => (&[], Some(body)),
    };
    if let Some(r) = stmts_subset(stmts) {
        return Some(r);
    }
    match expr.map(|t| &t.kind) {
        None | Some(IrExprKind::Unit) if !ret_is_heap => None,
        None => Some("tail:Unit-heap".into()),
        Some(IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. } | IrExprKind::LitFloat { .. })
            if ret_is_heap =>
        {
            Some("tail:scalar-lit-heap".into())
        }
        Some(IrExprKind::Block { .. }) => straightline_subset(expr?, ret_is_heap),
        Some(IrExprKind::If { cond, then, else_ }) => value_subset(cond)
            .map(|w| w.at("if-cond"))
            .or_else(|| straightline_subset(then, ret_is_heap))
            .or_else(|| straightline_subset(else_, ret_is_heap)),
        Some(IrExprKind::Match { subject, arms }) => match_head_subset(subject, arms).or_else(|| {
            arms.iter().find_map(|a| straightline_subset(&a.body, ret_is_heap))
        }),
        Some(IrExprKind::While { .. } | IrExprKind::ForIn { .. }) if !ret_is_heap => {
            stmt_body_subset(expr?).map(|w| w.at("tail"))
        }
        Some(_) => value_subset(expr?).map(|w| w.at("tail")),
    }
}

enum Why {
    Here(String),
    Deep(String),
}

impl Why {
    fn at(self, position: &str) -> String {
        match self {
            Why::Here(t) => format!("{position}:{t}"),
            Why::Deep(r) => r,
        }
    }

    fn inside(self, position: &str) -> Why {
        Why::Deep(self.at(position))
    }
}

fn write_subset(s: &IrStmtKind) -> Option<String> {
    match s {
        IrStmtKind::Assign { value, .. } => value_subset(value).map(|w| w.at("assign")),
        IrStmtKind::IndexAssign { index, value, .. } => {
            value_subset(index).or_else(|| value_subset(value)).map(|w| w.at("index-assign"))
        }
        IrStmtKind::FieldAssign { value, .. } => value_subset(value).map(|w| w.at("field-assign")),
        IrStmtKind::MapInsert { key, value, .. } => value_subset(key).or_else(|| value_subset(value)).map(|w| w.at("map-insert")),
        _ => None,
    }
}

fn guard_subset(cond: &IrExpr, else_: &IrExpr) -> Option<Why> {
    value_subset(cond).map(|w| w.inside("guard-cond")).or_else(|| {
        if ends_in_loop_ctl(else_) {
            stmt_body_subset(else_)
        } else {
            value_subset(else_)
        }
    })
}

fn stmts_subset(stmts: &[almide_ir::IrStmt]) -> Option<String> {
    for s in stmts {
        match &s.kind {
            IrStmtKind::Bind { value, .. } => {
                if let Some(w) = value_subset(value) {
                    return Some(w.at("rhs"));
                }
            }
            IrStmtKind::Expr { expr } if matches!(expr.kind, IrExprKind::Call { .. }) => {
                if let Some(w) = call_subset(expr) {
                    return Some(w.at("stmt:Expr"));
                }
            }
            IrStmtKind::Expr { expr }
                if matches!(
                    expr.kind,
                    IrExprKind::Unit
                        | IrExprKind::Var { .. }
                        | IrExprKind::If { .. }
                        | IrExprKind::Match { .. }
                        | IrExprKind::While { .. }
                        | IrExprKind::ForIn { .. }
                        | IrExprKind::Break
                        | IrExprKind::Continue
                        | IrExprKind::Block { .. }
                        | IrExprKind::Try { .. }
                        | IrExprKind::Unwrap { .. }
                ) =>
            {
                if let Some(w) = stmt_body_subset(expr) {
                    return Some(w.at("stmt:Expr"));
                }
            }
            IrStmtKind::Expr { expr } => return Some(format!("stmt:Expr:{}", expr_tag(expr))),
            IrStmtKind::Assign { .. }
            | IrStmtKind::IndexAssign { .. }
            | IrStmtKind::FieldAssign { .. }
            | IrStmtKind::MapInsert { .. } => {
                if let Some(why) = write_subset(&s.kind) {
                    return Some(why);
                }
            }
            IrStmtKind::Guard { cond, else_ } => {
                if let Some(w) = guard_subset(cond, else_) {
                    return Some(w.at("stmt:Guard"));
                }
            }
            IrStmtKind::BindDestructure { pattern, value } => {
                if pattern_has_named_rest(pattern, false) {
                    return Some("pattern:list-rest".into());
                }
                let subject = crate::rc_ownership::rc_tail(value);
                if !matches!(subject.kind, IrExprKind::Var { .. }) && !scalar_ty(&subject.ty) {
                    return Some(format!("destructure-subject:{}", tag(&subject.kind)));
                }
                if let Some(w) = value_subset(value) {
                    return Some(w.at("destructure-subject"));
                }
            }
            IrStmtKind::Comment { .. } => {}
            other => return Some(format!("stmt:{}", tag(other))),
        }
    }
    None
}

fn tag<T: std::fmt::Debug>(v: &T) -> String {
    format!("{v:?}").chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

fn expr_tag(e: &IrExpr) -> String {
    match &e.kind {
        IrExprKind::Call { target, .. } => format!("Call:{}", tag(target)),
        other => tag(other),
    }
}

fn scalar_ty(t: &almide_types::types::Ty) -> bool {
    use almide_types::types::Ty;
    matches!(
        t,
        Ty::Never
            | Ty::Int
            | Ty::Float
            | Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::UInt64
            | Ty::Float32
            | Ty::Float64
            | Ty::Bool
            | Ty::Unit
    )
}

fn value_subset(e: &IrExpr) -> Option<Why> {
    match &e.kind {
        IrExprKind::LitInt { .. }
        | IrExprKind::LitFloat { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::LitStr { .. }
        | IrExprKind::Unit
        | IrExprKind::Var { .. }
        | IrExprKind::OptionNone
        | IrExprKind::Lambda { .. }
        | IrExprKind::FnRef { .. } => None,
        IrExprKind::List { elements } => elements.iter().find_map(|x| value_subset(x).map(|w| w.inside("list-elem"))),
        IrExprKind::Tuple { elements } => elements.iter().find_map(|x| value_subset(x).map(|w| w.inside("tuple-elem"))),
        IrExprKind::EmptyMap
        | IrExprKind::MapLiteral { .. }
        | IrExprKind::Range { .. }
        | IrExprKind::ToOption { .. }
        | IrExprKind::SpreadRecord { .. } => built_value_subset(e),
        IrExprKind::Record { fields, .. } => {
            fields.iter().find_map(|(_, x)| value_subset(x).map(|w| w.inside("field")))
        }
        IrExprKind::StringInterp { parts } => parts.iter().find_map(|p| match p {
            almide_ir::IrStringPart::Expr { expr } => read_operand(expr, "interp-part"),
            almide_ir::IrStringPart::Lit { .. } => None,
        }),
        IrExprKind::Call { .. } => call_subset(e),
        IrExprKind::OptionSome { expr } | IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } => {
            value_subset(expr).map(|w| w.inside("payload"))
        }
        IrExprKind::BinOp { left, right, .. } => binop_subset(left, right),
        IrExprKind::UnOp { operand, .. } => value_subset(operand).map(|w| w.inside("operand")),
        IrExprKind::Block { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. } => branch::branch_value_subset(e),
        IrExprKind::UnwrapOr { .. } | IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } | IrExprKind::RuntimeCall { .. } => {
            extraction_or_rt_subset(e)
        }
        IrExprKind::IndexAccess { object, index } => index_subset(object, index),
        IrExprKind::MapAccess { object, key } => {
            [object, key].into_iter().find_map(|a| value_subset(a).map(|w| w.inside("call-arg")))
        }
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => slot_subset(e, object),
        IrExprKind::Fan { exprs } => exprs.iter().find_map(|x| value_subset(x).map(|w| w.inside("fan-arm"))),
        other => Some(Why::Here(tag(other))),
    }
}

fn index_subset(object: &IrExpr, index: &IrExpr) -> Option<Why> {
    use almide_types::types::{constructor::TypeConstructorId as TC, Ty};
    let core = crate::rc_ownership::rc_tail(object);
    if !crate::witness_unwrap::slot_read_of_var(object) {
        return Some(Why::Here(format!("IndexAccess-object:{}", tag(&core.kind))));
    }
    if !matches!(&core.ty, Ty::Applied(TC::List, _) | Ty::Bytes) {
        return Some(Why::Here("IndexAccess:non-list".into()));
    }
    value_subset(object).or_else(|| value_subset(index).map(|w| w.inside("index")))
}

fn slot_subset(e: &IrExpr, object: &IrExpr) -> Option<Why> {
    if !crate::witness_unwrap::slot_read_of_var(e) {
        let core = crate::rc_ownership::rc_tail(object);
        return Some(Why::Here(format!("{}-object:{}", tag(&e.kind), tag(&core.kind))));
    }
    value_subset(object)
}

const METER_PRIMS: &[&str] = &[
    "almide_rt_prim_budget_enter",
    "almide_rt_prim_budget_exit",
    "almide_rt_prim_budget_exhausted",
    "almide_rt_prim_budget_spend",
    crate::cut_points::CUT_CHECK,
    crate::cut_points::OP_BEFORE,
    crate::cut_points::OP_AFTER,
    crate::cut_points::WAIT_BEFORE,
    crate::cut_points::WAIT_AFTER,
    crate::cut_callbacks::CUT_TEST,
    "almide_rt_prim_timeout_enter",
    "almide_rt_prim_timeout_exit",
    "almide_rt_prim_timeout_hit",
    "almide_rt_prim_race_open",
    "almide_rt_prim_race_go",
    "almide_rt_prim_race_enter",
    "almide_rt_prim_race_exit",
    "almide_rt_prim_race_claim",
    "almide_rt_prim_race_close",
];

fn extraction_or_rt_subset(e: &IrExpr) -> Option<Why> {
    match &e.kind {
        IrExprKind::UnwrapOr { expr, fallback } => {
            if matches!(expr.kind, IrExprKind::Call { .. }) && result_ty(&expr.ty) {
                return call_subset(expr)
                    .map(|w| w.inside("unwrap-or-carrier"))
                    .or_else(|| value_subset(fallback).map(|w| w.inside("fallback")));
            }
            if !crate::witness_unwrap::slot_read_of_var(expr) && !matches!(expr.kind, IrExprKind::OptionNone) {
                return Some(Why::Here(format!("UnwrapOr-carrier:{}", tag(&crate::rc_ownership::rc_tail(expr).kind))));
            }
            value_subset(expr).or_else(|| value_subset(fallback).map(|w| w.inside("fallback")))
        }
        IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => match &expr.kind {
            IrExprKind::Var { .. } => None,
            IrExprKind::Call { .. } if carrier_ty(&expr.ty) => call_subset(expr).map(|w| w.inside("unwrap-operand")),
            IrExprKind::Call { .. } => call_subset(expr).map(|w| w.inside("unwrap-operand")),
            IrExprKind::ResultErr { .. } | IrExprKind::ResultOk { .. } | IrExprKind::OptionSome { .. } => {
                value_subset(expr).map(|w| w.inside("unwrap-operand"))
            }
            IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. }
                if crate::witness_unwrap::owned_carrier_leaves(expr) =>
            {
                value_subset(expr).map(|w| w.inside("unwrap-operand"))
            }
            _ => Some(Why::Here(tag(&e.kind))),
        },
        IrExprKind::RuntimeCall { symbol, args } if METER_PRIMS.contains(&symbol.as_str()) => {
            match args.iter().find(|a| !scalar_ty(&a.ty)) {
                Some(a) => Some(Why::Here(format!("RuntimeCall:{symbol}:heap-arg:{}", tag(&a.kind)))),
                None => args.iter().find_map(|a| value_subset(a).map(|w| w.inside("rt-arg"))),
            }
        }
        IrExprKind::RuntimeCall { symbol, .. } => Some(Why::Here(format!("RuntimeCall:{symbol}"))),
        other => Some(Why::Here(tag(other))),
    }
}

fn binop_subset(left: &IrExpr, right: &IrExpr) -> Option<Why> {
    if let Some(w) = read_operand(left, "operand") {
        return Some(w);
    }
    read_operand(right, "operand")
}

fn read_operand(x: &IrExpr, position: &str) -> Option<Why> {
    if scalar_ty(&x.ty) {
        return value_subset(x).map(|w| w.inside(position));
    }
    match &x.kind {
        IrExprKind::Var { .. } | IrExprKind::LitStr { .. } | IrExprKind::OptionNone => None,
        IrExprKind::IndexAccess { .. } | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } => {
            value_subset(x).map(|w| w.inside(position))
        }
        IrExprKind::UnwrapOr { fallback, .. }
            if matches!(fallback.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. }) =>
        {
            value_subset(x).map(|w| w.inside(position))
        }
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            stmts_subset(stmts).map(Why::Deep).or_else(|| read_operand(tail, position))
        }
        other => Some(Why::Deep(format!("heap-{position}:{}", tag(other)))),
    }
}

fn rc_free(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::LitInt { .. }
        | IrExprKind::LitFloat { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::LitStr { .. }
        | IrExprKind::Var { .. } => true,
        IrExprKind::BinOp { left, right, .. } => rc_free(left) && rc_free(right),
        IrExprKind::UnOp { operand, .. } => rc_free(operand),
        _ => false,
    }
}

fn call_subset(e: &IrExpr) -> Option<Why> {
    let IrExprKind::Call { target, args, .. } = &e.kind else {
        return Some(Why::Deep("call:not-a-call".into()));
    };
    match target {
        almide_ir::CallTarget::Named { name } => {
            if name.as_str() == "__is_null" && !args.iter().all(rc_free) {
                return Some(Why::Deep(format!("call:{name}-arg")));
            }
        }
        almide_ir::CallTarget::Module { module, func, .. } => {
            if args.iter().any(|a| matches!(crate::rc_ownership::rc_tail(a).kind, IrExprKind::Lambda { .. })) {
                return inline_callback_subset(module.as_str(), func.as_str(), args);
            }
        }
        almide_ir::CallTarget::Computed { callee } if matches!(callee.kind, IrExprKind::Member { .. }) => {
            let IrExprKind::Member { object, .. } = &callee.kind else { unreachable!() };
            if !matches!(object.kind, IrExprKind::Var { .. }) {
                return Some(Why::Deep(format!("callee:Member-of:{}", tag(&object.kind))));
            }
        }
        almide_ir::CallTarget::Computed { callee } => {
            if let Some(w) = value_subset(callee) {
                return Some(w.inside("callee"));
            }
        }
        other => return Some(Why::Deep(format!("call:target:{}", tag(other)))),
    }
    for a in args {
        if let Some(w) = value_subset(a) {
            return Some(w.inside("call-arg"));
        }
    }
    None
}

fn stmt_body_subset(e: &IrExpr) -> Option<Why> {
    match &e.kind {
        IrExprKind::Unit | IrExprKind::Break | IrExprKind::Continue | IrExprKind::Var { .. } => None,
        IrExprKind::While { cond, body } => value_subset(cond)
            .map(|w| w.inside("while-cond"))
            .or_else(|| stmts_subset(body).map(Why::Deep)),
        IrExprKind::ForIn { iterable, body, .. } => match &iterable.kind {
            IrExprKind::Range { start, end, .. } => value_subset(start).or_else(|| value_subset(end)),
            _ => value_subset(iterable),
        }
        .map(|w| w.inside("forin-iter"))
        .or_else(|| stmts_subset(body).map(Why::Deep)),
        IrExprKind::Call { .. } => call_subset(e),
        IrExprKind::Block { stmts, expr } => stmts_subset(stmts)
            .map(Why::Deep)
            .or_else(|| expr.as_deref().and_then(stmt_body_subset)),
        IrExprKind::If { cond, then, else_ } => value_subset(cond)
            .map(|w| w.inside("if-cond"))
            .or_else(|| stmt_body_subset(then))
            .or_else(|| stmt_body_subset(else_)),
        IrExprKind::Match { subject, arms } => match_head_subset(subject, arms)
            .map(Why::Deep)
            .or_else(|| arms.iter().find_map(|a| stmt_body_subset(&a.body))),
        IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => value_subset(e),
        IrExprKind::ResultErr { .. } => value_subset(e),
        other => Some(Why::Here(tag(other))),
    }
}

fn match_head_subset(subject: &IrExpr, arms: &[almide_ir::IrMatchArm]) -> Option<String> {
    if matches!(
        crate::rc_ownership::rc_tail(subject).kind,
        IrExprKind::Tuple { .. } | IrExprKind::Record { .. } | IrExprKind::StringInterp { .. }
    ) {
        return Some(format!("match-subject:{}", tag(&crate::rc_ownership::rc_tail(subject).kind)));
    }
    if let Some(w) = value_subset(subject) {
        return Some(w.at("match-subject"));
    }
    let core = crate::rc_ownership::rc_tail(subject);
    let builds = matches!(
        core.kind,
        IrExprKind::Tuple { .. }
            | IrExprKind::Record { .. }
            | IrExprKind::SpreadRecord { .. }
            | IrExprKind::OptionSome { .. }
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. }
            | IrExprKind::List { .. }
            | IrExprKind::MapLiteral { .. }
            | IrExprKind::StringInterp { .. }
    );
    if builds && crate::arg_temps::bindable_ty(&core.ty) {
        return Some("match-subject:fresh".into());
    }
    for a in arms {
        if pattern_has_named_rest(&a.pattern, a.guard.as_ref().is_none_or(|g| !binds_a_local(g))) {
            return Some("pattern:list-rest".into());
        }
        if let Some(w) = a.guard.as_ref().filter(|g| !rc_free(g)).and_then(value_subset) {
            return Some(w.at("match-guard"));
        }
    }
    None
}

pub(crate) fn binds_a_local(e: &IrExpr) -> bool {
    struct V(bool);
    impl almide_ir::visit::IrVisitor for V {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(
                e.kind,
                IrExprKind::Block { .. } | IrExprKind::Lambda { .. } | IrExprKind::ForIn { .. } | IrExprKind::Match { .. }
            ) {
                self.0 = true;
                return;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut v = V(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut v, e);
    v.0
}

fn pattern_has_named_rest(p: &almide_ir::IrPattern, arm_releases: bool) -> bool {
    use almide_ir::IrPattern as P;
    let any = |ps: &[P]| ps.iter().any(|q| pattern_has_named_rest(q, arm_releases));
    match p {
        P::List { elements, rest } => {
            rest.as_deref().is_some_and(|r| !matches!(r, P::Wildcard) && !(arm_releases && matches!(r, P::Bind { .. })))
                || any(elements)
        }
        P::As { inner, .. } | P::Some { inner } | P::Ok { inner } | P::Err { inner } => pattern_has_named_rest(inner, arm_releases),
        P::Constructor { args: ps, .. } | P::Tuple { elements: ps } => any(ps),
        P::RecordPattern { fields, .. } => {
            fields.iter().filter_map(|f| f.pattern.as_ref()).any(|q| pattern_has_named_rest(q, arm_releases))
        }
        P::Bind { .. } | P::Wildcard | P::Literal { .. } | P::None => false,
    }
}

fn ends_in_loop_ctl(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Break | IrExprKind::Continue => true,
        IrExprKind::Block { expr: Some(tail), .. } => ends_in_loop_ctl(tail),
        IrExprKind::Block { stmts, expr: None } => matches!(
            stmts.last().map(|s| &s.kind),
            Some(IrStmtKind::Expr { expr }) if ends_in_loop_ctl(expr)
        ),
        _ => false,
    }
}

fn carrier_ty(t: &almide_types::types::Ty) -> bool {
    use almide_types::types::constructor::TypeConstructorId as C;
    matches!(t, almide_types::types::Ty::Applied(C::Result | C::Option, _))
}

fn result_ty(t: &almide_types::types::Ty) -> bool {
    use almide_types::types::constructor::TypeConstructorId as C;
    matches!(t, almide_types::types::Ty::Applied(C::Result, _))
}

/// #2758: a top-let initializer lowered inline in `main`'s prologue: an
/// admissible value (its sites are the hooks'); the store into the global is
/// `witness_top_let`'s.
pub fn top_let_subset(value: &IrExpr) -> Option<String> {
    value_subset(value).map(|w| w.at("top-let"))
}
