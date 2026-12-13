use almide_base::intern::sym;
use almide_ir::*;
use almide_lang::types::Ty;
use std::collections::HashMap;
use super::pass::{NanoPass, PassResult, Target};

const SMALL_LIMIT: i64 = 8;

#[derive(Debug)]
pub struct MatrixShapeSpecPass;

impl NanoPass for MatrixShapeSpecPass {
    fn name(&self) -> &str { "MatrixShapeSpec" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["EggSaturation"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["IntrinsicLowering", "StdlibLowering"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut changed = false;
        for func in &mut program.functions {
            let mut shapes = HashMap::new();
            if rewrite_expr(&mut func.body, &mut shapes) { changed = true; }
        }
        for module in &mut program.modules {
            for func in &mut module.functions {
                let mut shapes = HashMap::new();
                if rewrite_expr(&mut func.body, &mut shapes) { changed = true; }
            }
        }
        PassResult { program, changed }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dtype { F64 }

impl Dtype {
    fn rust_type(self) -> &'static str {
        match self { Dtype::F64 => "f64" }
    }
}

#[derive(Debug, Clone, Copy)]
struct Shape { rows: i64, cols: i64, dtype: Dtype }

fn match_module_call<'a>(expr: &'a IrExpr) -> Option<(&'a str, &'a str, &'a [IrExpr])> {
    if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &expr.kind {
        return Some((module.as_str(), func.as_str(), args.as_slice()));
    }
    None
}

fn infer_shape(expr: &IrExpr, shapes: &HashMap<VarId, Shape>) -> Option<Shape> {
    if let IrExprKind::Var { id } = &expr.kind {
        return shapes.get(id).copied();
    }
    let (module, func, args) = match_module_call(expr)?;
    if module != "matrix" { return None; }
    match func {
        "ones" | "zeros" if args.len() == 2 => {
            let r = lit_int(&args[0])?;
            let c = lit_int(&args[1])?;
            Some(Shape { rows: r, cols: c, dtype: Dtype::F64 })
        }
        "scale" | "__neg" if !args.is_empty() => {
            infer_shape(&args[0], shapes)
        }
        "__add" | "__sub" | "__div" | "__fma" | "__mul" if args.len() >= 2 => {
            infer_shape(&args[0], shapes)
        }
        "transpose" if !args.is_empty() => {
            let s = infer_shape(&args[0], shapes)?;
            Some(Shape { rows: s.cols, cols: s.rows, dtype: s.dtype })
        }
        _ => None,
    }
}

fn lit_int(expr: &IrExpr) -> Option<i64> {
    match &expr.kind {
        IrExprKind::LitInt { value } => Some(*value),
        _ => None,
    }
}

fn shape_is_small(m: i64, k: i64, n: i64) -> bool {
    m > 0 && k > 0 && n > 0
        && m <= SMALL_LIMIT && k <= SMALL_LIMIT && n <= SMALL_LIMIT
}

fn rewrite_expr_block(expr: &mut IrExpr, shapes: &mut HashMap<VarId, Shape>) -> bool {
    let IrExprKind::Block { stmts, expr: tail } = &mut expr.kind else { unreachable!() };
    let mut changed = false;
    for stmt in stmts.iter_mut() {
        changed |= rewrite_stmt(stmt, shapes);
    }
    if let Some(e) = tail {
        changed |= rewrite_expr(e, shapes);
    }
    changed
}

fn rewrite_expr_if(expr: &mut IrExpr, shapes: &mut HashMap<VarId, Shape>) -> bool {
    let IrExprKind::If { cond, then, else_ } = &mut expr.kind else { unreachable!() };
    let mut changed = rewrite_expr(cond, shapes);
    let snap = shapes.clone();
    changed |= rewrite_expr(then, shapes);
    *shapes = snap.clone();
    changed |= rewrite_expr(else_, shapes);
    *shapes = snap;
    changed
}

fn rewrite_expr_match(expr: &mut IrExpr, shapes: &mut HashMap<VarId, Shape>) -> bool {
    let IrExprKind::Match { subject, arms } = &mut expr.kind else { unreachable!() };
    let mut changed = rewrite_expr(subject, shapes);
    let snap = shapes.clone();
    for arm in arms {
        *shapes = snap.clone();
        if let Some(g) = &mut arm.guard {
            changed |= rewrite_expr(g, shapes);
        }
        changed |= rewrite_expr(&mut arm.body, shapes);
    }
    *shapes = snap;
    changed
}

fn rewrite_expr_lambda(expr: &mut IrExpr, shapes: &mut HashMap<VarId, Shape>) -> bool {
    let IrExprKind::Lambda { body, .. } = &mut expr.kind else { unreachable!() };
    let snap = shapes.clone();
    let changed = rewrite_expr(body, shapes);
    *shapes = snap;
    changed
}

fn try_unroll_small_matmul(expr: &mut IrExpr, shapes: &HashMap<VarId, Shape>) -> bool {
    let Some((module, func, args)) = match_module_call(expr) else { return false; };
    if module != "matrix" || args.len() != 2 { return false; }
    let dtype = match func {
        "__mul" => Some(Dtype::F64),
        _ => None,
    };
    let Some(dtype) = dtype else { return false; };
    let sa = infer_shape(&args[0], shapes);
    let sb = infer_shape(&args[1], shapes);
    let (Some(sa), Some(sb)) = (sa, sb) else { return false; };
    if sa.cols != sb.rows || !shape_is_small(sa.rows, sa.cols, sb.cols) {
        return false;
    }
    let new_kind = make_unrolled_mul(
        sa.rows, sa.cols, sb.cols, dtype, &args[0], &args[1], expr.ty.clone(), expr.span);
    let new_expr = IrExpr { kind: new_kind, ty: expr.ty.clone(), span: expr.span, def_id: None };
    *expr = new_expr;
    true
}

fn rewrite_expr(expr: &mut IrExpr, shapes: &mut HashMap<VarId, Shape>) -> bool {
    let mut changed = match &mut expr.kind {
        IrExprKind::Block { .. } => rewrite_expr_block(expr, shapes),
        IrExprKind::If { .. } => rewrite_expr_if(expr, shapes),
        IrExprKind::Match { .. } => rewrite_expr_match(expr, shapes),
        IrExprKind::Lambda { .. } => rewrite_expr_lambda(expr, shapes),
        IrExprKind::Call { args, .. } => {
            let mut c = false;
            for arg in args.iter_mut() { c |= rewrite_expr(arg, shapes); }
            c
        }
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => {
            let mut c = false;
            for e in elements { c |= rewrite_expr(e, shapes); }
            c
        }
        IrExprKind::BinOp { left, right, .. } => rewrite_expr(left, shapes) | rewrite_expr(right, shapes),
        IrExprKind::UnOp { operand, .. } => rewrite_expr(operand, shapes),
        IrExprKind::Record { fields, .. } => {
            let mut c = false;
            for (_, e) in fields { c |= rewrite_expr(e, shapes); }
            c
        }
        IrExprKind::LitInt { .. }
        | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::Unit
        | IrExprKind::Var { .. }
        | IrExprKind::FnRef { .. }
        | IrExprKind::Fan { .. }
        | IrExprKind::ForIn { .. }
        | IrExprKind::While { .. }
        | IrExprKind::Break
        | IrExprKind::Continue
        | IrExprKind::TailCall { .. }
        | IrExprKind::RuntimeCall { .. }
        | IrExprKind::MapLiteral { .. }
        | IrExprKind::EmptyMap
        | IrExprKind::SpreadRecord { .. }
        | IrExprKind::Range { .. }
        | IrExprKind::Member { .. }
        | IrExprKind::TupleIndex { .. }
        | IrExprKind::IndexAccess { .. }
        | IrExprKind::MapAccess { .. }
        | IrExprKind::StringInterp { .. }
        | IrExprKind::ResultOk { .. }
        | IrExprKind::ResultErr { .. }
        | IrExprKind::OptionSome { .. }
        | IrExprKind::OptionNone
        | IrExprKind::Try { .. }
        | IrExprKind::Unwrap { .. }
        | IrExprKind::UnwrapOr { .. }
        | IrExprKind::ToOption { .. }
        | IrExprKind::OptionalChain { .. }
       
        | IrExprKind::Clone { .. }
        | IrExprKind::Deref { .. }
        | IrExprKind::Borrow { .. }
        | IrExprKind::BoxNew { .. }
        | IrExprKind::RcWrap { .. }
        | IrExprKind::RustMacro { .. }
        | IrExprKind::ToVec { .. }
        | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. }
        | IrExprKind::ClosureCreate { .. }
        | IrExprKind::EnvLoad { .. }
        | IrExprKind::IterChain { .. }
        | IrExprKind::Hole
        | IrExprKind::Todo { .. } => false,
    };

    changed |= try_unroll_small_matmul(expr, shapes);

    changed
}

fn rewrite_stmt(stmt: &mut IrStmt, shapes: &mut HashMap<VarId, Shape>) -> bool {
    let mut changed = false;
    match &mut stmt.kind {
        IrStmtKind::Bind { var, value, .. } => {
            if rewrite_expr(value, shapes) { changed = true; }
            if let Some(s) = infer_shape(value, shapes) {
                shapes.insert(*var, s);
            } else {
                shapes.remove(var);
            }
        }
        IrStmtKind::Assign { var, value } => {
            if rewrite_expr(value, shapes) { changed = true; }
            shapes.remove(var);
        }
        IrStmtKind::Expr { expr } => {
            if rewrite_expr(expr, shapes) { changed = true; }
        }
        IrStmtKind::BindDestructure { .. }
        | IrStmtKind::IndexAssign { .. }
        | IrStmtKind::MapInsert { .. }
        | IrStmtKind::FieldAssign { .. }
        | IrStmtKind::Guard { .. }
        | IrStmtKind::Comment { .. }
        | IrStmtKind::RcInc { .. }
        | IrStmtKind::RcDec { .. }
        | IrStmtKind::ListSwap { .. }
        | IrStmtKind::ListReverse { .. }
        | IrStmtKind::ListRotateLeft { .. }
        | IrStmtKind::ListCopySlice { .. } => {}
    }
    changed
}

fn make_unrolled_mul(
    m: i64,
    k: i64,
    n: i64,
    dtype: Dtype,
    a: &IrExpr,
    b: &IrExpr,
    _ty: Ty,
    _span: Option<almide_base::Span>,
) -> IrExprKind {
    let ty_str = dtype.rust_type();

    let mut rows = Vec::with_capacity(m as usize);
    for i in 0..m {
        let mut cells = Vec::with_capacity(n as usize);
        for j in 0..n {
            let mut terms = Vec::with_capacity(k as usize);
            for p in 0..k {
                terms.push(format!(
                    "almide_rt_matrix_get(__almide_sa, {i}i64, {p}i64).unwrap_or(0.0) * almide_rt_matrix_get(__almide_sb, {p}i64, {j}i64).unwrap_or(0.0)",
                ));
            }
            let sum = if terms.is_empty() {
                format!("0.0{ty_str}")
            } else {
                terms.join(" + ")
            };
            cells.push(sum);
        }
        rows.push(format!("almide_list![{}]", cells.join(", ")));
    }

    let template = format!(
        "{{ let __almide_sa = &{{a}}; let __almide_sb = &{{b}}; AlmideRcCow::from(almide_rt_matrix_from_lists(&vec![{rows}])) }}",
        rows = rows.join(", "),
    );

    IrExprKind::InlineRust {
        template: template.into(),
        args: vec![
            (sym("a"), a.clone()),
            (sym("b"), b.clone()),
        ],
    }
}
