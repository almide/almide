use std::collections::HashSet;
use almide_ir::*;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct RangeCountingVarsPass;

impl NanoPass for RangeCountingVarsPass {
    fn name(&self) -> &str { "RangeCountingVars" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["CloneInsertion", "IrLinkFlatten", "SharedCellBorrow"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut vars: HashSet<VarId> = HashSet::new();
        for func in &program.functions {
            vars.extend(range_counting_vars(&func.body));
        }
        for module in &program.modules {
            for func in &module.functions {
                vars.extend(range_counting_vars(&func.body));
            }
        }
        program.codegen_annotations.range_counting_vars = vars;
        PassResult { program, changed: false }
    }
}

pub(crate) fn range_counting_vars(body: &IrExpr) -> HashSet<VarId> {
    #[derive(Default)]
    struct Scan {
        cand: HashSet<VarId>,
        disqualified: HashSet<VarId>,
        head_read: HashSet<VarId>,
    }
    impl Scan {
        fn disqualify_reads(&mut self, e: &IrExpr) {
            struct Reads<'a>(&'a mut HashSet<VarId>);
            impl IrVisitor for Reads<'_> {
                fn visit_expr(&mut self, e: &IrExpr) {
                    if let IrExprKind::Var { id } = &e.kind {
                        self.0.insert(*id);
                    }
                    walk_expr(self, e);
                }
            }
            Reads(&mut self.disqualified).visit_expr(e);
        }
    }
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            match &stmt.kind {
                IrStmtKind::Bind { var, value, mutability, .. } => {
                    let lit_start_range = matches!(&value.kind, IrExprKind::Range { start, .. }
                        if matches!(start.kind, IrExprKind::LitInt { .. }));
                    if lit_start_range && matches!(mutability, Mutability::Let) {
                        if !self.cand.insert(*var) {
                            self.disqualified.insert(*var);
                        }
                    } else {
                        self.disqualified.insert(*var);
                    }
                    walk_stmt(self, stmt);
                }
                IrStmtKind::Assign { var, .. } => {
                    self.disqualified.insert(*var);
                    walk_stmt(self, stmt);
                }
                IrStmtKind::IndexAssign { target, .. } => {
                    self.disqualified.insert(*target);
                    walk_stmt(self, stmt);
                }
                _ => walk_stmt(self, stmt),
            }
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::ForIn { var_tuple, iterable, body, .. } = &e.kind {
                match (&iterable.kind, var_tuple.is_none()) {
                    (IrExprKind::Var { id }, true) => {
                        self.head_read.insert(*id);
                    }
                    _ => self.disqualify_reads(iterable),
                }
                for s in body {
                    self.visit_stmt(s);
                }
                return;
            }
            if let IrExprKind::Var { id } = &e.kind {
                self.disqualified.insert(*id);
            }
            walk_expr(self, e);
        }
    }
    let mut s = Scan::default();
    s.visit_expr(body);
    s.cand
        .into_iter()
        .filter(|v| !s.disqualified.contains(v) && s.head_read.contains(v))
        .collect()
}
