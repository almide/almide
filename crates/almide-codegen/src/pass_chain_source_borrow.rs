use std::collections::HashSet;

use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::*;

use super::pass::{NanoPass, PassResult, Target};
use super::use_kind::written_vars;

#[derive(Debug)]
pub(crate) struct ChainSourceBorrowPass;

impl NanoPass for ChainSourceBorrowPass {
    fn name(&self) -> &str { "ChainSourceBorrow" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn depends_on(&self) -> Vec<&'static str> { vec!["StreamFusion", "CloneInsertion"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["RustLowering"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut changed = false;
        let none = HashSet::new();
        let cells = program.codegen_annotations.shared_mut_vars.clone();
        for f in &mut program.functions {
            let slices = slice_params(&f.params);
            changed |= borrow_sources(&mut f.body, &slices, &cells);
        }
        for tl in &mut program.top_lets { changed |= borrow_sources(&mut tl.value, &none, &cells); }
        for m in &mut program.modules {
            for f in &mut m.functions {
                let slices = slice_params(&f.params);
                changed |= borrow_sources(&mut f.body, &slices, &cells);
            }
            for tl in &mut m.top_lets { changed |= borrow_sources(&mut tl.value, &none, &cells); }
        }
        PassResult { program, changed }
    }
}

fn slice_params(params: &[IrParam]) -> HashSet<VarId> {
    params.iter().filter(|p| p.borrow == ParamBorrow::RefSlice).map(|p| p.var).collect()
}

fn borrow_sources(body: &mut IrExpr, slices: &HashSet<VarId>, cells: &HashSet<VarId>) -> bool {
    struct V<'a> { slices: &'a HashSet<VarId>, cells: &'a HashSet<VarId>, changed: bool }
    impl IrMutVisitor for V<'_> {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            self.changed |= borrow_source(expr, self.slices, self.cells);
        }
    }
    let mut v = V { slices, cells, changed: false };
    v.visit_expr_mut(body);
    v.changed
}

fn root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => root(object),
        IrExprKind::Deref { expr } | IrExprKind::Borrow { expr, .. } => root(expr),
        _ => None,
    }
}

fn borrow_source(expr: &mut IrExpr, slices: &HashSet<VarId>, cells: &HashSet<VarId>) -> bool {
    let IrExprKind::IterChain { source, consume, steps, collector } = &mut expr.kind else { return false };
    let (id, strip_clone) = match &source.kind {
        IrExprKind::Clone { expr: inner } => match root(inner) { Some(id) => (id, true), None => return false },
        IrExprKind::Var { id } if *consume && slices.contains(id) => (*id, false),
        _ => return false,
    };
    let init = match &*collector {
        IterCollector::Fold { init, .. } => Some(&**init),
        _ => None,
    };
    let reaches_source = !cells.contains(&id)
        && steps.iter().filter_map(IterStep::lambda).chain(collector.lambda()).chain(init)
            .any(|e| written_vars(e).contains(&id) || super::pass_clone_interp::moves_var(e, id));
    if reaches_source {
        return false;
    }
    if strip_clone {
        let taken = std::mem::replace(&mut source.kind, IrExprKind::Unit);
        let IrExprKind::Clone { expr: inner } = taken else { unreachable!("checked above") };
        *source = inner;
    }
    *consume = false;
    true
}
