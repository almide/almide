use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut, walk_stmt_mut};
use super::pass::{NanoPass, PassResult, Target};

const RUNTIME_PREFIX: &str = "almide_rt_";

#[derive(Debug)]
pub struct NormalizeRuntimeCallsPass;

impl NanoPass for NormalizeRuntimeCallsPass {
    fn name(&self) -> &str { "NormalizeRuntimeCalls" }

    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["BuiltinLowering", "DecodeSlotHint", "DecodeErrFrame"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        struct Rewriter;
        impl IrMutVisitor for Rewriter {
            fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
                walk_expr_mut(self, expr);
                let IrExprKind::Call { target, args, .. } = &mut expr.kind else { return };
                let CallTarget::Named { name } = target else { return };
                if !name.as_str().starts_with(RUNTIME_PREFIX) { return }
                let symbol = *name;
                let args = std::mem::take(args);
                expr.kind = IrExprKind::RuntimeCall { symbol, args };
            }
            fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
                walk_stmt_mut(self, stmt);
            }
        }

        let mut rw = Rewriter;
        for func in &mut program.functions {
            rw.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            rw.visit_expr_mut(&mut tl.value);
        }
        for mi in 0..program.modules.len() {
            for fi in 0..program.modules[mi].functions.len() {
                let mut body = std::mem::replace(
                    &mut program.modules[mi].functions[fi].body,
                    IrExpr::default(),
                );
                rw.visit_expr_mut(&mut body);
                program.modules[mi].functions[fi].body = body;
            }
            for ti in 0..program.modules[mi].top_lets.len() {
                let mut val = std::mem::replace(
                    &mut program.modules[mi].top_lets[ti].value,
                    IrExpr::default(),
                );
                rw.visit_expr_mut(&mut val);
                program.modules[mi].top_lets[ti].value = val;
            }
        }
        PassResult { program, changed: true }
    }
}
