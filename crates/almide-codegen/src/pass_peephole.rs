use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct PeepholePass;

impl NanoPass for PeepholePass {
    fn name(&self) -> &str { "Peephole" }
    fn targets(&self) -> Option<Vec<Target>> { None }

    fn depends_on(&self) -> Vec<&'static str> { vec!["CloneInsertion"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["RustLowering", "FanLowering"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut v = Peephole { changed: false };
        for func in &mut program.functions {
            v.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            v.visit_expr_mut(&mut tl.value);
        }
        for module in &mut program.modules {
            for func in &mut module.functions {
                v.visit_expr_mut(&mut func.body);
            }
            for tl in &mut module.top_lets {
                v.visit_expr_mut(&mut tl.value);
            }
        }
        PassResult { program, changed: v.changed }
    }
}

struct Peephole {
    changed: bool,
}

impl IrMutVisitor for Peephole {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        match &mut expr.kind {
            IrExprKind::Block { stmts, expr: tail } => {
                self.rewrite_stmts(stmts);
                if let Some(e) = tail { self.visit_expr_mut(e); }
            }
            IrExprKind::ForIn { iterable, body, .. } => {
                self.visit_expr_mut(iterable);
                self.rewrite_stmts(body);
            }
            IrExprKind::While { cond, body } => {
                self.visit_expr_mut(cond);
                self.rewrite_stmts(body);
            }
            _ => walk_expr_mut(self, expr),
        }

        self.local_rewrite(expr);
    }
}

impl Peephole {
    fn local_rewrite(&mut self, expr: &mut IrExpr) {
        if self.try_fuse_group_count(expr) { return; }
        self.try_rewrite_copy_loop(expr);
    }

    fn try_fuse_group_count(&mut self, expr: &mut IrExpr) -> bool {
        let IrExprKind::RuntimeCall { symbol, args } = &mut expr.kind else { return false };
        if symbol.as_str() != "almide_rt_map_map_values" || args.len() != 2 || !is_len_of_param(&args[1]) {
            return false;
        }
        let source = match &mut args[0].kind {
            IrExprKind::Borrow { expr, mutable: false, .. } => expr.as_mut(),
            _ => &mut args[0],
        };
        let IrExprKind::RuntimeCall { symbol: inner, args: group_args } = &mut source.kind else { return false };
        if inner.as_str() != "almide_rt_list_group_by" || group_args.len() != 2 {
            return false;
        }
        let group_args = std::mem::take(group_args);
        expr.kind = IrExprKind::RuntimeCall { symbol: almide_base::intern::sym("almide_rt_list_group_count"), args: group_args };
        self.changed = true;
        true
    }

    fn try_rewrite_copy_loop(&mut self, expr: &mut IrExpr) {
        let IrExprKind::ForIn { var, var_tuple, iterable, body } = &expr.kind else { return };
        if var_tuple.is_none() && body.len() == 1 {
            if let Some(copy) = try_detect_copy_loop(*var, iterable, &body[0]) {
                *expr = copy;
                self.changed = true;
            }
        }
    }

    fn rewrite_stmts(&mut self, stmts: &mut Vec<IrStmt>) {
        for stmt in stmts.iter_mut() {
            self.visit_stmt_exprs(stmt);
        }
        *stmts = self.collapse_idioms(std::mem::take(stmts));
    }

    fn visit_stmt_exprs(&mut self, stmt: &mut IrStmt) {
        match &mut stmt.kind {
            IrStmtKind::Bind { value: e, .. } | IrStmtKind::BindDestructure { value: e, .. }
            | IrStmtKind::Assign { value: e, .. } | IrStmtKind::FieldAssign { value: e, .. }
            | IrStmtKind::Expr { expr: e }
            | IrStmtKind::ListReverse { end: e, .. } | IrStmtKind::ListRotateLeft { end: e, .. }
            | IrStmtKind::ListCopySlice { len: e, .. } => self.visit_expr_mut(e),
            IrStmtKind::IndexAssign { index: a, value: b, .. }
            | IrStmtKind::MapInsert { key: a, value: b, .. }
            | IrStmtKind::Guard { cond: a, else_: b }
            | IrStmtKind::ListSwap { a, b, .. } => {
                self.visit_expr_mut(a);
                self.visit_expr_mut(b);
            }
            IrStmtKind::Comment { .. } | IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => {}
        }
    }

    fn collapse_idioms(&mut self, orig: Vec<IrStmt>) -> Vec<IrStmt> {
        let len = orig.len();
        let mut result = Vec::with_capacity(len);
        let mut i = 0;
        while i < len {
            if let Some(s) = self.try_three_stmt_idiom(&orig, i) {
                result.push(s);
                i += 3;
                continue;
            }
            if is_self_assign(&orig[i]) {
                i += 1;
                self.changed = true;
                continue;
            }
            result.push(orig[i].clone());
            i += 1;
        }
        result
    }

    fn try_three_stmt_idiom(&mut self, stmts: &[IrStmt], i: usize) -> Option<IrStmt> {
        let (a, b, c) = (stmts.get(i)?, stmts.get(i + 1)?, stmts.get(i + 2)?);
        let hit = try_detect_vec_init(a, b, c)
            .or_else(|| try_detect_reverse_block(a, b, c))
            .or_else(|| try_detect_rotate(a, b, c))
            .or_else(|| try_detect_swap(a, b, c))?;
        self.changed = true;
        Some(hit)
    }
}

fn is_self_assign(stmt: &IrStmt) -> bool {
    let IrStmtKind::Assign { var, value } = &stmt.kind else { return false };
    match &value.kind {
        IrExprKind::Var { id } => id == var,
        IrExprKind::Clone { expr } => matches!(&expr.kind, IrExprKind::Var { id } if id == var),
        _ => false,
    }
}

fn is_self_append(stmt: &IrStmt, x_var: &VarId, licm_var: &VarId) -> bool {
    let IrStmtKind::Assign { var: assign_var, value } = &stmt.kind else { return false };
    if assign_var != x_var {
        return false;
    }
    let IrExprKind::BinOp { op: BinOp::ConcatList, left, right } = &value.kind else { return false };
    read_var(left) == Some(*x_var) && read_var(right) == Some(*licm_var)
}

fn read_var(expr: &IrExpr) -> Option<VarId> {
    match &expr.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Clone { expr } => match &expr.kind {
            IrExprKind::Var { id } => Some(*id),
            _ => None,
        },
        _ => None,
    }
}

fn try_detect_vec_init(s1: &IrStmt, s2: &IrStmt, s3: &IrStmt) -> Option<IrStmt> {
    let IrStmtKind::Bind { var: x_var, mutability: Mutability::Var, value: init_val, ty } = &s1.kind else { return None; };
    let IrExprKind::List { elements } = &init_val.kind else { return None; };
    if !elements.is_empty() { return None; }

    let IrStmtKind::Bind { var: licm_var, value: licm_val, .. } = &s2.kind else { return None; };
    let single_val = match &licm_val.kind {
        IrExprKind::List { elements } if elements.len() == 1 => &elements[0],
        _ => return None,
    };

    let IrStmtKind::Expr { expr: for_expr } = &s3.kind else { return None; };
    let IrExprKind::ForIn { iterable, body, .. } = &for_expr.kind else { return None; };
    let IrExprKind::Range { start, end, inclusive: false } = &iterable.kind else { return None; };
    if !matches!(&start.kind, IrExprKind::LitInt { value: 0 }) { return None; }
    if body.len() != 1 { return None; }

    if !is_self_append(&body[0], x_var, licm_var) {
        return None;
    }

    let repeat_expr = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module {
                module: almide_base::intern::sym("list"),
                func: almide_base::intern::sym("repeat"),
                def_id: None,
            },
            args: vec![single_val.clone(), (**end).clone()],
            type_args: vec![],
        },
        ty: ty.clone(),
        span: s1.span, def_id: None,
    };

    Some(IrStmt {
        kind: IrStmtKind::Bind {
            var: *x_var,
            mutability: Mutability::Var,
            ty: ty.clone(),
            value: repeat_expr,
        },
        span: s1.span,
    })
}

fn try_detect_swap(s1: &IrStmt, s2: &IrStmt, s3: &IrStmt) -> Option<IrStmt> {
    let IrStmtKind::Bind { var: tmp_var, value: bind_val, .. } = &s1.kind else { return None; };
    let IrExprKind::IndexAccess { object: obj1, index: idx_a } = &bind_val.kind else { return None; };
    let IrExprKind::Var { id: xs_id } = &obj1.kind else { return None; };

    let IrStmtKind::IndexAssign { target: xs2, index: idx_a2, value: assign_val } = &s2.kind else { return None; };
    if xs2 != xs_id { return None; }
    let IrExprKind::IndexAccess { object: obj2, index: idx_b } = &assign_val.kind else { return None; };
    let IrExprKind::Var { id: xs3 } = &obj2.kind else { return None; };
    if xs3 != xs_id { return None; }

    let IrStmtKind::IndexAssign { target: xs4, index: idx_b2, value: tmp_val } = &s3.kind else { return None; };
    if xs4 != xs_id { return None; }
    let IrExprKind::Var { id: tmp_id } = &tmp_val.kind else { return None; };
    if tmp_id != tmp_var { return None; }

    if format!("{:?}", idx_a) != format!("{:?}", idx_a2) { return None; }
    if format!("{:?}", idx_b) != format!("{:?}", idx_b2) { return None; }

    Some(IrStmt {
        kind: IrStmtKind::ListSwap { target: *xs_id, a: (**idx_a).clone(), b: (**idx_b).clone() },
        span: s1.span,
    })
}

fn try_detect_reverse_block(s1: &IrStmt, s2: &IrStmt, s3: &IrStmt) -> Option<IrStmt> {
    let IrStmtKind::Bind { var: lo_id, value: lo_val, mutability: Mutability::Var, .. } = &s1.kind else { return None; };
    let IrExprKind::LitInt { value: 0 } = &lo_val.kind else { return None; };

    let IrStmtKind::Bind { var: hi_id, value: hi_val, mutability: Mutability::Var, .. } = &s2.kind else { return None; };

    let IrStmtKind::Expr { expr: while_expr } = &s3.kind else { return None; };
    let IrExprKind::While { cond, body } = &while_expr.kind else { return None; };
    if !is_lt_of(cond, lo_id, hi_id) {
        return None;
    }
    if body.len() != 5 {
        return None;
    }
    if !is_step_by_one(&body[3], lo_id, BinOp::AddInt) {
        return None;
    }
    if !is_step_by_one(&body[4], hi_id, BinOp::SubInt) {
        return None;
    }
    let xs_id = swapped_list(&body[0..3], lo_id, hi_id)?;

    Some(IrStmt {
        kind: IrStmtKind::ListReverse { target: xs_id, end: hi_val.clone() },
        span: s1.span,
    })
}

fn is_lt_of(cond: &IrExpr, lo_id: &VarId, hi_id: &VarId) -> bool {
    let IrExprKind::BinOp { op: BinOp::Lt, left, right } = &cond.kind else { return false };
    matches!(&left.kind, IrExprKind::Var { id } if id == lo_id)
        && matches!(&right.kind, IrExprKind::Var { id } if id == hi_id)
}

fn is_step_by_one(stmt: &IrStmt, v: &VarId, op: BinOp) -> bool {
    let IrStmtKind::Assign { var, value } = &stmt.kind else { return false };
    if var != v {
        return false;
    }
    let IrExprKind::BinOp { op: found, left, right } = &value.kind else { return false };
    *found == op
        && matches!(&left.kind, IrExprKind::Var { id } if id == v)
        && matches!(&right.kind, IrExprKind::LitInt { value: 1 })
}

fn swapped_list(stmts: &[IrStmt], lo_id: &VarId, hi_id: &VarId) -> Option<VarId> {
    let IrStmtKind::Bind { var: tmp_var, value: bind_val, .. } = &stmts[0].kind else { return None; };
    let IrExprKind::IndexAccess { object, index: swap_lo } = &bind_val.kind else { return None; };
    let IrExprKind::Var { id: xs_id } = &object.kind else { return None; };
    if !matches!(&swap_lo.kind, IrExprKind::Var { id } if id == lo_id) { return None; }

    let IrStmtKind::IndexAssign { target: xs2, index: a_lo, value: a_val } = &stmts[1].kind else { return None; };
    if xs2 != xs_id { return None; }
    if !matches!(&a_lo.kind, IrExprKind::Var { id } if id == lo_id) { return None; }
    let IrExprKind::IndexAccess { object: o2, index: a_hi } = &a_val.kind else { return None; };
    if !matches!(&o2.kind, IrExprKind::Var { id } if id == xs_id) { return None; }
    if !matches!(&a_hi.kind, IrExprKind::Var { id } if id == hi_id) { return None; }

    let IrStmtKind::IndexAssign { target: xs3, index: b_hi, value: tmp_val } = &stmts[2].kind else { return None; };
    if xs3 != xs_id { return None; }
    if !matches!(&b_hi.kind, IrExprKind::Var { id } if id == hi_id) { return None; }
    if !matches!(&tmp_val.kind, IrExprKind::Var { id } if id == tmp_var) { return None; }

    Some(*xs_id)
}

fn simple_zero_range_loop(stmt: &IrStmt) -> Option<(VarId, &IrExpr, &[IrStmt])> {
    let IrStmtKind::Expr { expr: for_expr } = &stmt.kind else { return None };
    let IrExprKind::ForIn { var, iterable, body, var_tuple } = &for_expr.kind else { return None };
    if var_tuple.is_some() || body.len() != 1 {
        return None;
    }
    let IrExprKind::Range { start, end, inclusive: false } = &iterable.kind else { return None };
    if !matches!(&start.kind, IrExprKind::LitInt { value: 0 }) {
        return None;
    }
    Some((*var, end, body))
}

fn is_shift_left_by_one(stmt: &IrStmt, xs_id: &VarId, loop_var: &VarId) -> bool {
    let IrStmtKind::IndexAssign { target, index, value } = &stmt.kind else { return false };
    if target != xs_id || !matches!(&index.kind, IrExprKind::Var { id } if id == loop_var) {
        return false;
    }
    let IrExprKind::IndexAccess { object, index: plus1 } = &value.kind else { return false };
    if !matches!(&object.kind, IrExprKind::Var { id } if id == xs_id) {
        return false;
    }
    let IrExprKind::BinOp { op: BinOp::AddInt, left, right } = &plus1.kind else { return false };
    matches!(&left.kind, IrExprKind::Var { id } if id == loop_var)
        && matches!(&right.kind, IrExprKind::LitInt { value: 1 })
}

fn try_detect_rotate(s1: &IrStmt, s2: &IrStmt, s3: &IrStmt) -> Option<IrStmt> {
    let IrStmtKind::Bind { var: p0_var, value: bind_val, .. } = &s1.kind else { return None; };
    let IrExprKind::IndexAccess { object: obj1, index: idx0 } = &bind_val.kind else { return None; };
    let IrExprKind::Var { id: xs_id } = &obj1.kind else { return None; };
    let IrExprKind::LitInt { value: 0 } = &idx0.kind else { return None; };

    let (loop_var, end, body) = simple_zero_range_loop(s2)?;
    if !is_shift_left_by_one(&body[0], xs_id, &loop_var) {
        return None;
    }

    let IrStmtKind::IndexAssign { target: xs3, index: r_idx, value: p0_val } = &s3.kind else { return None; };
    if xs3 != xs_id { return None; }
    if !matches!(&p0_val.kind, IrExprKind::Var { id } if id == p0_var) { return None; }

    if format!("{:?}", r_idx) != format!("{:?}", end) { return None; }

    Some(IrStmt {
        kind: IrStmtKind::ListRotateLeft { target: *xs_id, end: end.clone() },
        span: s1.span,
    })
}

fn try_detect_copy_loop(loop_var: VarId, iterable: &IrExpr, body_stmt: &IrStmt) -> Option<IrExpr> {
    let IrExprKind::Range { start, end, inclusive } = &iterable.kind else { return None; };
    if *inclusive { return None; }
    if !matches!(&start.kind, IrExprKind::LitInt { value: 0 }) { return None; }

    let IrStmtKind::IndexAssign { target: xs_id, index, value } = &body_stmt.kind else { return None; };
    if !matches!(&index.kind, IrExprKind::Var { id } if *id == loop_var) { return None; }

    let IrExprKind::IndexAccess { object, index: val_idx } = &value.kind else { return None; };
    let IrExprKind::Var { id: ys_id } = &object.kind else { return None; };
    if !matches!(&val_idx.kind, IrExprKind::Var { id } if *id == loop_var) { return None; }
    if xs_id == ys_id { return None; }

    Some(IrExpr {
        kind: IrExprKind::Block {
            stmts: vec![IrStmt {
                kind: IrStmtKind::ListCopySlice { dst: *xs_id, src: *ys_id, len: (**end).clone() },
                span: None,
            }],
            expr: Some(Box::new(IrExpr { kind: IrExprKind::Unit, ty: almide_lang::types::Ty::Unit, span: None, def_id: None })),
        },
        ty: almide_lang::types::Ty::Unit,
        span: None, def_id: None,
    })
}

fn is_len_of_param(lambda: &IrExpr) -> bool {
    let IrExprKind::Lambda { params, body, .. } = &lambda.kind else { return false };
    let [(param, _)] = params.as_slice() else { return false };
    let IrExprKind::RuntimeCall { symbol, args } = &body.kind else { return false };
    let [arg] = args.as_slice() else { return false };
    symbol.as_str() == "almide_rt_list_len" && read_var_through_wrappers(arg) == Some(*param)
}

fn read_var_through_wrappers(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Borrow { expr, .. } | IrExprKind::Clone { expr } => read_var_through_wrappers(expr),
        _ => None,
    }
}
