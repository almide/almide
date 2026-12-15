use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
use super::owned_source::{borrowed_var, scalar_read_of, takes_source_either_way};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct OwnedSourceHoistPass;

impl NanoPass for OwnedSourceHoistPass {
    fn name(&self) -> &str { "OwnedSourceHoist" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn depends_on(&self) -> Vec<&'static str> { vec!["BorrowInsertion"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["TailCallOpt", "CloneInsertion"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let IrProgram { functions, top_lets, modules, var_table, .. } = &mut program;
        let mut v = HoistVisitor { var_table, changed: false };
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
        let changed = v.changed;
        PassResult { program, changed }
    }
}

struct HoistVisitor<'a> {
    var_table: &'a mut VarTable,
    changed: bool,
}

impl IrMutVisitor for HoistVisitor<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        if hoistable(expr) {
            self.hoist(expr);
            self.changed = true;
        }
    }
}

fn hoistable(expr: &IrExpr) -> bool {
    let IrExprKind::RuntimeCall { symbol, args } = &expr.kind else { return false };
    if !takes_source_either_way(symbol.as_str()) { return false; }
    let Some(src) = args.first().and_then(borrowed_var) else { return false };
    let reads: Option<Vec<bool>> = args[1..].iter().map(|a| scalar_read_of(a, src)).collect();
    reads.is_some_and(|r| r.contains(&true))
}

fn stays_inline(arg: &IrExpr) -> bool {
    matches!(arg.kind, IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } | IrExprKind::Var { .. })
}

impl HoistVisitor<'_> {
    fn hoist(&mut self, expr: &mut IrExpr) {
        let IrExprKind::RuntimeCall { args, .. } = &mut expr.kind else { return };
        let mut stmts = Vec::new();
        for arg in args[1..].iter_mut().filter(|a| !stays_inline(a)) {
            let var = self.var_table.alloc_fresh("__src_arg", arg.ty.clone(), Mutability::Let, None);
            let value = std::mem::replace(arg, IrExpr { kind: IrExprKind::Var { id: var }, ty: arg.ty.clone(), span: arg.span, def_id: None });
            stmts.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: value.ty.clone(), value }, span: None });
        }
        let call = std::mem::take(expr);
        *expr = IrExpr { ty: call.ty.clone(), span: call.span, def_id: None, kind: IrExprKind::Block { stmts, expr: Some(Box::new(call)) } };
    }
}
