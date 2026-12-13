mod branch_lift;
mod dce;
mod optional_chain;
mod propagate;
mod sink_inline;
mod value_fuse;

use almide_ir::*;

/// Run all optimization passes on an IR program.
/// Requires use-counts to be computed (done by `lower_program`).
pub fn optimize_program(program: &mut IrProgram) {
    let ablate = almide_base::env::flag("ALMIDE_DISABLE_OPT");
    let only = almide_base::env::var("ALMIDE_ONLY_PASS");
    if let Some(name) = only.as_deref() {
        if !matches!(name, "fold" | "dce" | "propagate" | "sink") {
            panic!("ALMIDE_ONLY_PASS={name} names no pass (fold | dce | propagate | sink)");
        }
    }
    let run = |pass: &str| -> bool {
        if ablate {
            return false;
        }
        match only.as_deref() {
            Some(name) => name == pass,
            None => true,
        }
    };

    if run("sink") {
        sink_inline::inline_list_sinks(program);
    }

    value_fuse::stamp_kernels(program);
    if !ablate {
        value_fuse::fuse_value_round_trips(program);
    }

    if run("fold") {
        constant_fold(program);

        compute_use_counts(program);
    }

    if run("dce") {
        dce::eliminate_dead_code(program);
    }

    if run("propagate") {
        propagate::constant_propagate(program);
    }

    refold_unsigned_lane(program);

    compute_use_counts(program);

    if run("dce") {
        dce::eliminate_dead_code(program);
    }

    optional_chain::desugar_optional_chains(program);

    branch_lift::lift_heap_branch_binds(program);

    compute_use_counts(program);
}

fn constant_fold(program: &mut IrProgram) {
    for f in &mut program.functions {
        fold_expr(&mut f.body);
    }
    for m in &mut program.modules {
        for f in &mut m.functions {
            fold_expr(&mut f.body);
        }
    }
    let fold_top_let = |tl: &mut IrTopLet,
                            env: &mut std::collections::HashMap<VarId, IrExprKind>| {
        subst_const_vars(&mut tl.value, env);
        fold_expr(&mut tl.value);
        if !tl.mutable
            && matches!(
                tl.value.kind,
                IrExprKind::LitInt { .. }
                    | IrExprKind::LitFloat { .. }
                    | IrExprKind::LitBool { .. }
            )
        {
            env.insert(tl.var, tl.value.kind.clone());
        }
    };
    let mut env: std::collections::HashMap<VarId, IrExprKind> =
        std::collections::HashMap::new();
    for tl in &mut program.top_lets {
        fold_top_let(tl, &mut env);
    }
    for m in &mut program.modules {
        let mut env: std::collections::HashMap<VarId, IrExprKind> =
            std::collections::HashMap::new();
        for tl in &mut m.top_lets {
            fold_top_let(tl, &mut env);
        }
    }
}

fn subst_const_vars(slot: &mut IrExpr, env: &std::collections::HashMap<VarId, IrExprKind>) {
    if env.is_empty() {
        return;
    }
    fn go(mut expr: IrExpr, env: &std::collections::HashMap<VarId, IrExprKind>) -> IrExpr {
        expr = expr.map_children(&mut |e| go(e, env));
        if let IrExprKind::Var { id } = &expr.kind {
            if let Some(lit) = env.get(id) {
                expr.kind = lit.clone();
            }
        }
        expr
    }
    let placeholder =
        IrExpr { kind: IrExprKind::Unit, ty: slot.ty.clone(), span: None, def_id: None };
    let taken = std::mem::replace(slot, placeholder);
    *slot = go(taken, env);
}

fn fold_expr(expr: &mut IrExpr) {
    match &mut expr.kind {
        IrExprKind::BinOp { .. } | IrExprKind::UnOp { .. } => fold_expr_binop(expr),
        IrExprKind::Block { .. } | IrExprKind::If { .. }
        | IrExprKind::ForIn { .. } | IrExprKind::While { .. } => fold_expr_control(expr),
        IrExprKind::Match { .. } => fold_expr_match(expr),
        IrExprKind::Call { .. } => fold_expr_call(expr),
        IrExprKind::List { .. } | IrExprKind::Tuple { .. } | IrExprKind::Record { .. }
        | IrExprKind::SpreadRecord { .. } | IrExprKind::Range { .. } | IrExprKind::IndexAccess { .. }
        | IrExprKind::MapAccess { .. } | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
        | IrExprKind::MapLiteral { .. } | IrExprKind::StringInterp { .. } => fold_expr_containers(expr),
        IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. } | IrExprKind::OptionSome { .. }
        | IrExprKind::Try { .. } => fold_expr_wrap(expr),
        IrExprKind::Lambda { body, .. } => fold_expr(body),
        _ => {}
    }

    let replacement = try_fold(expr);
    if let Some(new_expr) = replacement {
        *expr = new_expr;
    }
}

fn fold_expr_binop(expr: &mut IrExpr) {
    match &mut expr.kind {
        IrExprKind::BinOp { left, right, .. } => {
            fold_expr(left);
            fold_expr(right);
        }
        IrExprKind::UnOp { operand, .. } => fold_expr(operand),
        _ => unreachable!(),
    }
}

fn fold_expr_control(expr: &mut IrExpr) {
    match &mut expr.kind {
        IrExprKind::Block { stmts, expr: tail } => {
            for s in stmts { fold_stmt(s); }
            if let Some(t) = tail { fold_expr(t); }
        }
        IrExprKind::If { cond, then, else_ } => {
            fold_expr(cond);
            fold_expr(then);
            fold_expr(else_);
        }
        IrExprKind::ForIn { iterable, body, .. } => {
            fold_expr(iterable);
            for s in body { fold_stmt(s); }
        }
        IrExprKind::While { cond, body } => {
            fold_expr(cond);
            for s in body { fold_stmt(s); }
        }
        _ => unreachable!(),
    }
}

fn fold_expr_match(expr: &mut IrExpr) {
    let IrExprKind::Match { subject, arms } = &mut expr.kind else { unreachable!() };
    fold_expr(subject);
    for a in arms {
        if let Some(g) = &mut a.guard { fold_expr(g); }
        fold_expr(&mut a.body);
    }
}

fn fold_expr_call(expr: &mut IrExpr) {
    let IrExprKind::Call { target, args, .. } = &mut expr.kind else { unreachable!() };
    if let CallTarget::Method { object, .. } | CallTarget::Computed { callee: object } = target {
        fold_expr(object);
    }
    for a in args { fold_expr(a); }
}

fn fold_expr_containers(expr: &mut IrExpr) {
    match &mut expr.kind {
        IrExprKind::List { .. } | IrExprKind::Tuple { .. } | IrExprKind::Record { .. }
        | IrExprKind::SpreadRecord { .. } | IrExprKind::MapLiteral { .. } => fold_expr_containers_literals(expr),
        IrExprKind::Range { .. } | IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }
        | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
        | IrExprKind::StringInterp { .. } => fold_expr_containers_access(expr),
        _ => unreachable!(),
    }
}

fn fold_expr_containers_literals(expr: &mut IrExpr) {
    match &mut expr.kind {
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => {
            for e in elements { fold_expr(e); }
        }
        IrExprKind::Record { fields, .. } => {
            for (_, v) in fields { fold_expr(v); }
        }
        IrExprKind::SpreadRecord { base, fields } => {
            fold_expr(base);
            for (_, v) in fields { fold_expr(v); }
        }
        IrExprKind::MapLiteral { entries } => {
            for (k, v) in entries { fold_expr(k); fold_expr(v); }
        }
        _ => unreachable!(),
    }
}

fn fold_expr_containers_access(expr: &mut IrExpr) {
    match &mut expr.kind {
        IrExprKind::Range { start, end, .. } => {
            fold_expr(start);
            fold_expr(end);
        }
        IrExprKind::IndexAccess { object, index } => {
            fold_expr(object);
            fold_expr(index);
        }
        IrExprKind::MapAccess { object, key } => {
            fold_expr(object);
            fold_expr(key);
        }
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => {
            fold_expr(object);
        }
        IrExprKind::StringInterp { parts } => {
            for p in parts {
                if let IrStringPart::Expr { expr: e } = p { fold_expr(e); }
            }
        }
        _ => unreachable!(),
    }
}

fn fold_expr_wrap(expr: &mut IrExpr) {
    let (IrExprKind::ResultOk { expr: e } | IrExprKind::ResultErr { expr: e }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::Try { expr: e }
) = &mut expr.kind else { unreachable!() };
    fold_expr(e);
}

fn try_fold(expr: &IrExpr) -> Option<IrExpr> {
    match &expr.kind {
        IrExprKind::BinOp { op, left, right } => {
            let arith_ty =
                if matches!(expr.ty, almide_lang::types::Ty::UInt64) { &expr.ty } else { &left.ty };
            let folded_kind = try_fold_binop(*op, &left.kind, &right.kind, arith_ty);
            folded_kind.map(|kind| IrExpr { kind, ty: expr.ty.clone(), span: expr.span, def_id: None })
        }

        IrExprKind::UnOp { op, operand } => {
            let folded_kind = try_fold_unop(*op, &operand.kind, &expr.ty);
            folded_kind.map(|kind| IrExpr { kind, ty: expr.ty.clone(), span: expr.span, def_id: None })
        }

        IrExprKind::If { cond, then, else_ } => {
            match &cond.kind {
                IrExprKind::LitBool { value: true }  => Some(then.as_ref().clone()),
                IrExprKind::LitBool { value: false } => Some(else_.as_ref().clone()),
                _ => None,
            }
        }

        _ => None,
    }
}

fn refold_unsigned_lane(program: &mut IrProgram) {
    struct V;
    impl almide_ir::IrMutVisitor for V {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            almide_ir::visit_mut::walk_expr_mut(self, expr);
            if !matches!(expr.ty, almide_lang::types::Ty::UInt64) {
                return;
            }
            let IrExprKind::BinOp { op, left, right } = &expr.kind else { return };
            let (IrExprKind::LitInt { value: a }, IrExprKind::LitInt { value: b }) =
                (&left.kind, &right.kind)
            else {
                return;
            };
            if let Some(k) = try_fold_binop_int(*op, *a, *b, &expr.ty) {
                expr.kind = k;
            }
        }
    }
    use almide_ir::IrMutVisitor;
    for f in &mut program.functions {
        V.visit_expr_mut(&mut f.body);
    }
    for tl in &mut program.top_lets {
        V.visit_expr_mut(&mut tl.value);
    }
    for m in &mut program.modules {
        for f in &mut m.functions {
            V.visit_expr_mut(&mut f.body);
        }
        for tl in &mut m.top_lets {
            V.visit_expr_mut(&mut tl.value);
        }
    }
}

fn try_fold_binop(
    op: BinOp,
    left: &IrExprKind,
    right: &IrExprKind,
    left_ty: &almide_lang::types::Ty,
) -> Option<IrExprKind> {
    match (left, right) {
        (IrExprKind::LitInt { value: a }, IrExprKind::LitInt { value: b }) => {
            try_fold_binop_int(op, *a, *b, left_ty)
        }
        (IrExprKind::LitFloat { value: a }, IrExprKind::LitFloat { value: b }) => try_fold_binop_float(op, *a, *b),
        (IrExprKind::LitStr { value: a }, IrExprKind::LitStr { value: b }) => try_fold_binop_str(op, a, b),
        (IrExprKind::LitBool { value: a }, IrExprKind::LitBool { value: b }) => try_fold_binop_bool(op, *a, *b),
        _ => None,
    }
}

fn try_fold_binop_int(
    op: BinOp,
    a: i64,
    b: i64,
    left_ty: &almide_lang::types::Ty,
) -> Option<IrExprKind> {
    if matches!(left_ty, almide_lang::types::Ty::UInt64) {
        return fold_uint64_binop(op, a as u64, b as u64);
    }
    fold_signed_binop(op, a, b, left_ty)
}

fn fold_uint64_binop(op: BinOp, ua: u64, ub: u64) -> Option<IrExprKind> {
    let (a, b) = (ua as i64, ub as i64);
    let int = |value: i64| Some(IrExprKind::LitInt { value });
    let bool_ = |value: bool| Some(IrExprKind::LitBool { value });
    match op {
        BinOp::AddInt => int(a.wrapping_add(b)),
        BinOp::SubInt => int(a.wrapping_sub(b)),
        BinOp::MulInt => int(a.wrapping_mul(b)),
        BinOp::DivInt if ub != 0 => int((ua / ub) as i64),
        BinOp::ModInt if ub != 0 => int((ua % ub) as i64),
        BinOp::Lt => bool_(ua < ub),
        BinOp::Lte => bool_(ua <= ub),
        BinOp::Gt => bool_(ua > ub),
        BinOp::Gte => bool_(ua >= ub),
        _ => None,
    }
}

fn fold_signed_binop(
    op: BinOp,
    a: i64,
    b: i64,
    left_ty: &almide_lang::types::Ty,
) -> Option<IrExprKind> {
    let int = |v: i64| Some(IrExprKind::LitInt { value: narrow_to_width(v, left_ty) });
    let bool_ = |value: bool| Some(IrExprKind::LitBool { value });
    match op {
        BinOp::AddInt => int(a.wrapping_add(b)),
        BinOp::SubInt => int(a.wrapping_sub(b)),
        BinOp::MulInt => int(a.wrapping_mul(b)),
        BinOp::DivInt if b != 0 && b != -1 => a.checked_div(b).and_then(int),
        BinOp::ModInt if b != 0 && b != -1 => a.checked_rem(b).and_then(int),
        BinOp::Lt => bool_(a < b),
        BinOp::Lte => bool_(a <= b),
        BinOp::Gt => bool_(a > b),
        BinOp::Gte => bool_(a >= b),
        _ => None,
    }
}

fn narrow_to_width(v: i64, ty: &almide_lang::types::Ty) -> i64 {
    use almide_lang::types::Ty;
    match ty {
        Ty::Int8 => v as i8 as i64,
        Ty::Int16 => v as i16 as i64,
        Ty::Int32 => v as i32 as i64,
        Ty::UInt8 => v as u8 as i64,
        Ty::UInt16 => v as u16 as i64,
        Ty::UInt32 => v as u32 as i64,
        _ => v,
    }
}

fn try_fold_binop_float(op: BinOp, a: f64, b: f64) -> Option<IrExprKind> {
    match op {
        BinOp::AddFloat => Some(IrExprKind::LitFloat { value: a + b }),
        BinOp::SubFloat => Some(IrExprKind::LitFloat { value: a - b }),
        BinOp::MulFloat => Some(IrExprKind::LitFloat { value: a * b }),
        BinOp::DivFloat if b != 0.0 => Some(IrExprKind::LitFloat { value: a / b }),
        _ => None,
    }
}

fn try_fold_binop_str(op: BinOp, a: &str, b: &str) -> Option<IrExprKind> {
    match op {
        BinOp::ConcatStr => Some(IrExprKind::LitStr { value: format!("{}{}", a, b) }),
        _ => None,
    }
}

fn try_fold_binop_bool(op: BinOp, a: bool, b: bool) -> Option<IrExprKind> {
    match op {
        BinOp::And => Some(IrExprKind::LitBool { value: a && b }),
        BinOp::Or  => Some(IrExprKind::LitBool { value: a || b }),
        _ => None,
    }
}

fn try_fold_unop(op: UnOp, operand: &IrExprKind, ty: &almide_lang::types::Ty) -> Option<IrExprKind> {
    match (op, operand) {
        (UnOp::NegInt,   IrExprKind::LitInt   { value }) => Some(IrExprKind::LitInt   { value: narrow_to_width(value.wrapping_neg(), ty) }),
        (UnOp::NegFloat, IrExprKind::LitFloat { value }) => Some(IrExprKind::LitFloat { value: -value }),
        (UnOp::Not,      IrExprKind::LitBool  { value }) => Some(IrExprKind::LitBool  { value: !value }),
        _ => None,
    }
}

fn fold_stmt(stmt: &mut IrStmt) {
    match &mut stmt.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. }
        | IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. } => fold_expr(value),
        IrStmtKind::IndexAssign { index, value, .. } => {
            fold_expr(index);
            fold_expr(value);
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            fold_expr(key);
            fold_expr(value);
        }
        IrStmtKind::ListSwap { a, b, .. } => {
            fold_expr(a);
            fold_expr(b);
        }
        IrStmtKind::ListReverse { end, .. } | IrStmtKind::ListRotateLeft { end, .. } => {
            fold_expr(end);
        }
        IrStmtKind::ListCopySlice { len, .. } => {
            fold_expr(len);
        }
        IrStmtKind::Guard { cond, else_ } => {
            fold_expr(cond);
            fold_expr(else_);
        }
        IrStmtKind::Expr { expr } => fold_expr(expr),
        IrStmtKind::Comment { .. } | IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::dce::dce_stmts;
    use almide_lang::types::Ty;

    fn lit_int(v: i64) -> IrExpr {
        IrExpr { kind: IrExprKind::LitInt { value: v }, ty: Ty::Int, span: None, def_id: None, }
    }

    fn lit_str(v: &str) -> IrExpr {
        IrExpr { kind: IrExprKind::LitStr { value: v.to_string() }, ty: Ty::String, span: None, def_id: None }
    }

    fn lit_bool(v: bool) -> IrExpr {
        IrExpr { kind: IrExprKind::LitBool { value: v }, ty: Ty::Bool, span: None, def_id: None }
    }

    #[test]
    fn a_minus_one_divisor_is_never_folded() {
        for (min, ty) in [(i64::MIN, Ty::Int), (i64::from(i32::MIN), Ty::Int32), (i64::from(i8::MIN), Ty::Int8)] {
            assert!(fold_signed_binop(BinOp::DivInt, min, -1, &ty).is_none(), "{ty:?} MIN / -1 folded");
            assert!(fold_signed_binop(BinOp::ModInt, min, -1, &ty).is_none(), "{ty:?} MIN % -1 folded");
        }
        assert!(fold_signed_binop(BinOp::DivInt, 7, -1, &Ty::Int).is_none());
        assert!(fold_signed_binop(BinOp::DivInt, 7, 0, &Ty::Int).is_none());
        assert!(matches!(fold_signed_binop(BinOp::DivInt, 7, 2, &Ty::Int), Some(IrExprKind::LitInt { value: 3 })));
        assert!(matches!(fold_signed_binop(BinOp::ModInt, -7, 2, &Ty::Int), Some(IrExprKind::LitInt { value: -1 })));
    }

    #[test]
    fn fold_int_add() {
        let mut e = IrExpr {
            kind: IrExprKind::BinOp {
                op: BinOp::AddInt,
                left: Box::new(lit_int(1)),
                right: Box::new(lit_int(2)),
            },
            ty: Ty::Int,
            span: None, def_id: None,
        };
        fold_expr(&mut e);
        assert!(matches!(e.kind, IrExprKind::LitInt { value: 3 }));
    }

    #[test]
    fn fold_str_concat() {
        let mut e = IrExpr {
            kind: IrExprKind::BinOp {
                op: BinOp::ConcatStr,
                left: Box::new(lit_str("a")),
                right: Box::new(lit_str("b")),
            },
            ty: Ty::String,
            span: None, def_id: None,
        };
        fold_expr(&mut e);
        assert!(matches!(e.kind, IrExprKind::LitStr { ref value } if value == "ab"));
    }

    #[test]
    fn fold_not_true() {
        let mut e = IrExpr {
            kind: IrExprKind::UnOp {
                op: UnOp::Not,
                operand: Box::new(lit_bool(true)),
            },
            ty: Ty::Bool,
            span: None, def_id: None,
        };
        fold_expr(&mut e);
        assert!(matches!(e.kind, IrExprKind::LitBool { value: false }));
    }

    #[test]
    fn fold_if_true() {
        let mut e = IrExpr {
            kind: IrExprKind::If {
                cond: Box::new(lit_bool(true)),
                then: Box::new(lit_int(10)),
                else_: Box::new(lit_int(20)),
            },
            ty: Ty::Int,
            span: None, def_id: None,
        };
        fold_expr(&mut e);
        assert!(matches!(e.kind, IrExprKind::LitInt { value: 10 }));
    }

    #[test]
    fn fold_if_false() {
        let mut e = IrExpr {
            kind: IrExprKind::If {
                cond: Box::new(lit_bool(false)),
                then: Box::new(lit_int(10)),
                else_: Box::new(lit_int(20)),
            },
            ty: Ty::Int,
            span: None, def_id: None,
        };
        fold_expr(&mut e);
        assert!(matches!(e.kind, IrExprKind::LitInt { value: 20 }));
    }

    #[test]
    fn dce_removes_unused_pure_binding() {
        let mut var_table = VarTable::new();
        let x = var_table.alloc("x".into(), Ty::Int, Mutability::Let, None);

        let mut stmts = vec![
            IrStmt {
                kind: IrStmtKind::Bind {
                    var: x,
                    mutability: Mutability::Let,
                    ty: Ty::Int,
                    value: lit_int(42),
                },
                span: None,
            },
        ];
        dce_stmts(&mut stmts, &var_table);
        assert!(stmts.is_empty());
    }

    #[test]
    fn dce_keeps_used_binding() {
        let mut var_table = VarTable::new();
        let x = var_table.alloc("x".into(), Ty::Int, Mutability::Let, None);
        var_table.increment_use(x);

        let mut stmts = vec![
            IrStmt {
                kind: IrStmtKind::Bind {
                    var: x,
                    mutability: Mutability::Let,
                    ty: Ty::Int,
                    value: lit_int(42),
                },
                span: None,
            },
        ];
        dce_stmts(&mut stmts, &var_table);
        assert_eq!(stmts.len(), 1);
    }

    #[test]
    fn dce_keeps_impure_unused_binding() {
        let mut var_table = VarTable::new();
        let x = var_table.alloc("x".into(), Ty::Int, Mutability::Let, None);

        let mut stmts = vec![
            IrStmt {
                kind: IrStmtKind::Bind {
                    var: x,
                    mutability: Mutability::Let,
                    ty: Ty::Int,
                    value: IrExpr {
                        kind: IrExprKind::Call {
                            target: CallTarget::Named { name: "expensive".into() },
                            args: vec![],
                            type_args: vec![],
                        },
                        ty: Ty::Int,
                        span: None, def_id: None,
                    },
                },
                span: None,
            },
        ];
        dce_stmts(&mut stmts, &var_table);
        assert_eq!(stmts.len(), 1);
    }
}
