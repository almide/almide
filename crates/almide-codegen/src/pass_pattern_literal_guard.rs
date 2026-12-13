use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct PatternLiteralGuardPass;

impl NanoPass for PatternLiteralGuardPass {
    fn name(&self) -> &str { "PatternLiteralGuard" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn run_before(&self) -> Vec<&'static str> { vec!["MatchSubject", "BorrowInsertion"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let IrProgram { functions, top_lets, modules, var_table, .. } = &mut program;
        let mut v = LiteralGuardVisitor { var_table, counter: 0 };
        for func in functions.iter_mut() {
            v.visit_expr_mut(&mut func.body);
        }
        for tl in top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
        for module in modules.iter_mut() {
            for func in module.functions.iter_mut() {
                v.visit_expr_mut(&mut func.body);
            }
            for tl in module.top_lets.iter_mut() {
                v.visit_expr_mut(&mut tl.value);
            }
        }
        PassResult { program, changed: true }
    }
}

struct LiteralGuardVisitor<'a> {
    var_table: &'a mut VarTable,
    counter: u32,
}

impl IrMutVisitor for LiteralGuardVisitor<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        if let IrExprKind::Match { arms, .. } = &mut expr.kind {
            for arm in arms.iter_mut() {
                self.rewrite_arm(arm);
            }
        }
    }
}

impl LiteralGuardVisitor<'_> {
    fn rewrite_arm(&mut self, arm: &mut IrMatchArm) {
        let mut conds: Vec<IrExpr> = Vec::new();
        descend_children(&mut arm.pattern, &mut |child| {
            self.hoist_str_literals(child, &mut conds);
        });

        if conds.is_empty() {
            return;
        }

        let mut acc = if let Some(g) = arm.guard.take() {
            let mut it = conds.into_iter();
            let first = it.next().expect("conds is non-empty");
            let combined = it.fold(first, and_expr);
            and_expr(g, combined)
        } else {
            let mut it = conds.into_iter();
            let first = it.next().expect("conds is non-empty");
            it.fold(first, and_expr)
        };
        acc.ty = Ty::Bool;
        arm.guard = Some(acc);
    }

    fn hoist_str_literals(&mut self, pat: &mut IrPattern, conds: &mut Vec<IrExpr>) {
        if let IrPattern::Literal { expr } = pat {
            if matches!(&expr.kind, IrExprKind::LitStr { .. }) {
                let lit = std::mem::replace(expr, IrExpr::default());
                let name = almide_base::intern::sym(&format!("__lit_guard_{}", self.counter));
                self.counter += 1;
                let var = self.var_table.alloc(name, Ty::String, Mutability::Let, None);
                *pat = IrPattern::Bind { var, ty: Ty::String };
                conds.push(eq_expr(
                    IrExpr { kind: IrExprKind::Var { id: var }, ty: Ty::String, span: None, def_id: None },
                    lit,
                ));
                return;
            }
        }
        descend_children(pat, &mut |child| self.hoist_str_literals(child, conds));
    }
}

fn descend_children(pat: &mut IrPattern, f: &mut dyn FnMut(&mut IrPattern)) {
    match pat {
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner }
        | IrPattern::As { inner, .. } => f(inner),
        IrPattern::Constructor { args, .. } => args.iter_mut().for_each(|a| f(a)),
        IrPattern::Tuple { elements } | IrPattern::List { elements, .. } => {
            elements.iter_mut().for_each(|e| f(e))
        }
        IrPattern::RecordPattern { fields, .. } => {
            for fp in fields.iter_mut() {
                if let Some(p) = fp.pattern.as_mut() {
                    f(p);
                }
            }
        }
        IrPattern::Wildcard
        | IrPattern::Bind { .. }
        | IrPattern::Literal { .. }
        | IrPattern::None => {}
    }
}

fn eq_expr(left: IrExpr, right: IrExpr) -> IrExpr {
    IrExpr {
        kind: IrExprKind::BinOp {
            op: BinOp::Eq,
            left: Box::new(left),
            right: Box::new(right),
        },
        ty: Ty::Bool,
        span: None,
        def_id: None,
    }
}

fn and_expr(left: IrExpr, right: IrExpr) -> IrExpr {
    IrExpr {
        kind: IrExprKind::BinOp {
            op: BinOp::And,
            left: Box::new(left),
            right: Box::new(right),
        },
        ty: Ty::Bool,
        span: None,
        def_id: None,
    }
}
