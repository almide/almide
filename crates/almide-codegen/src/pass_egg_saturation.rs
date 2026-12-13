use almide_ir::{walk_expr_mut, IrExpr, IrExprKind, IrMutVisitor, IrProgram, VarTable};

use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct EggSaturationPass;

impl NanoPass for EggSaturationPass {
    fn name(&self) -> &str { "EggSaturation" }
    fn targets(&self) -> Option<Vec<Target>> { None }

    fn run_before(&self) -> Vec<&'static str> { vec!["IntrinsicLowering", "StdlibLowering"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let rules = almide_egg_lab::fusion_rules();
        let mut v = EggVisitor { rules: &rules, vt: &mut program.var_table, changed: false };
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
        let changed = v.changed;
        PassResult { program, changed }
    }
}

struct EggVisitor<'a> {
    rules: &'a [egg::Rewrite<almide_egg_lab::AlmideExpr, ()>],
    vt: &'a mut VarTable,
    changed: bool,
}

impl<'a> IrMutVisitor for EggVisitor<'a> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);

        if let Some(fused) = fused_fma(expr) {
            *expr = fused;
            self.changed = true;
            return;
        }

        if !is_saturation_target(expr) {
            return;
        }

        if let Some(new_expr) = try_saturate(expr, self.rules, self.vt) {
            *expr = new_expr;
            self.changed = true;
        }
    }
}

fn matrix_call_args<'a>(e: &'a IrExpr, func: &str, arity: usize) -> Option<&'a [IrExpr]> {
    match &e.kind {
        IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func: f, .. }, args, .. }
            if module.as_str() == "matrix" && f.as_str() == func && args.len() == arity =>
        {
            Some(args)
        }
        _ => None,
    }
}

fn fused_fma(expr: &IrExpr) -> Option<IrExpr> {
    let (a, b) = match &expr.kind {
        IrExprKind::BinOp { op: almide_ir::BinOp::AddMatrix, left, right } => (&**left, &**right),
        IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "matrix" && func.as_str() == "__add" && args.len() == 2 =>
        {
            (&args[0], &args[1])
        }
        _ => return None,
    };
    let rhs = matrix_call_args(b, "scale", 2)?;
    let (fused, lhs) = matrix_call_args(a, "scale", 2)
        .map(|l| ("__fma", l))
        .or_else(|| matrix_call_args(a, "__fma", 4).map(|l| ("__fma3", l)))?;
    Some(IrExpr {
        kind: IrExprKind::Call {
            target: almide_ir::CallTarget::Module {
                module: almide_base::intern::sym("matrix"),
                func: almide_base::intern::sym(fused),
                def_id: None,
            },
            args: lhs.iter().chain(rhs).cloned().collect(),
            type_args: vec![],
        },
        ty: expr.ty.clone(),
        span: expr.span,
        def_id: None,
    })
}

fn is_saturation_target(expr: &IrExpr) -> bool {
    match &expr.kind {
        IrExprKind::Call { target: almide_ir::CallTarget::Module { module, .. }, .. } => module.as_str() == "matrix",
        IrExprKind::BinOp { op, .. } => is_matrix_operator(*op),
        _ => false,
    }
}

fn is_matrix_operator(op: almide_ir::BinOp) -> bool {
    matches!(op, almide_ir::BinOp::MulMatrix | almide_ir::BinOp::AddMatrix | almide_ir::BinOp::ScaleMatrix)
}

fn try_saturate(
    expr: &IrExpr,
    rules: &[egg::Rewrite<almide_egg_lab::AlmideExpr, ()>],
    vt: &mut VarTable,
) -> Option<IrExpr> {
    use egg::{Extractor, Runner};

    let mut bridge = almide_egg_lab::Bridge::new();
    let (rec, root) = bridge.lift(expr);
    let runner = Runner::default()
        .with_iter_limit(32)
        .with_node_limit(4_000)
        .with_expr(&rec)
        .run(rules);
    let canonical = runner.egraph.find(root);
    let extractor = Extractor::new(&runner.egraph, almide_egg_lab::FusionCost);
    let (_, best) = extractor.find_best(canonical);
    if !best.as_ref().iter().any(|n| matches!(n, almide_egg_lab::AlmideExpr::MatrixMulScaled(_))) {
        return None;
    }
    bridge.lower(&best, vt).ok()
}
