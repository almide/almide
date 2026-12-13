use std::collections::HashSet;
use almide_ir::*;
use almide_ir::annotations::VarStorage;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct VarStoragePass;

impl NanoPass for VarStoragePass {
    fn name(&self) -> &str { "VarStorage" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn depends_on(&self) -> Vec<&'static str> { vec!["CaptureClone"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let exclude = storage_exclusions(&program);
        let non_copy_var_binds = non_copy_var_binds(&program);
        let captured = lambda_captured_vars(&program);
        let ann = &mut program.codegen_annotations;
        let mut rc_cow: Vec<VarId> = non_copy_var_binds.into_iter()
            .filter(|v| !exclude.contains(v) && !ann.is_shared_mut(v) && captured.contains(v))
            .collect();
        rc_cow.sort_by_key(|v| v.0);
        for v in rc_cow {
            ann.var_storage.insert(v, VarStorage::RcCow);
        }
        PassResult { program, changed: false }
    }
}

fn storage_exclusions(program: &IrProgram) -> HashSet<VarId> {
    let mut exclude = HashSet::new();
    let top_lets = program.top_lets.iter().chain(program.modules.iter().flat_map(|m| m.top_lets.iter()));
    exclude.extend(top_lets.filter(|tl| tl.mutable).map(|tl| tl.var));
    let functions = program.functions.iter().chain(program.modules.iter().flat_map(|m| m.functions.iter()));
    exclude.extend(functions.flat_map(|f| f.params.iter().map(|p| p.var)));
    exclude
}

fn non_copy_var_binds(program: &IrProgram) -> HashSet<VarId> {
    struct Binds(HashSet<VarId>);
    impl IrVisitor for Binds {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            if let IrStmtKind::Bind { var, mutability: Mutability::Var, ty, .. } = &stmt.kind
                && !almide_ir::top_let_storage::rccow_copyish(ty)
            {
                self.0.insert(*var);
            }
            walk_stmt(self, stmt);
        }
    }
    let mut binds = Binds(HashSet::new());
    for f in every_function(program) { binds.visit_expr(&f.body); }
    binds.0
}

fn lambda_captured_vars(program: &IrProgram) -> HashSet<VarId> {
    struct Captures(HashSet<VarId>);
    impl IrVisitor for Captures {
        fn visit_expr(&mut self, expr: &IrExpr) {
            if let IrExprKind::Lambda { params, body, .. } = &expr.kind {
                let bound: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
                self.0.extend(almide_ir::free_vars::free_vars(body, &bound));
            }
            walk_expr(self, expr);
        }
    }
    let mut captures = Captures(HashSet::new());
    for f in every_function(program) { captures.visit_expr(&f.body); }
    captures.0
}

fn every_function(program: &IrProgram) -> impl Iterator<Item = &IrFunction> {
    program.functions.iter().chain(program.modules.iter().flat_map(|m| m.functions.iter()))
}
