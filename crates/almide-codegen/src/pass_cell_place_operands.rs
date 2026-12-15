use almide_ir::*;
use almide_ir::annotations::CodegenAnnotations;
use almide_ir::top_let_storage::TopLetStorage;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub(crate) struct CellPlaceOperandsPass;

impl NanoPass for CellPlaceOperandsPass {
    fn name(&self) -> &str { "CellPlaceOperands" }

    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["CaptureClone", "SharedCellBorrow", "TopLetStorage"] }

    fn run_before(&self) -> Vec<&'static str> { vec!["BorrowLowering"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let IrProgram { functions, top_lets, modules, var_table, codegen_annotations, .. } = &mut program;
        let mut v = Hoist { ann: codegen_annotations, vars: var_table, changed: false };
        for f in functions.iter_mut() {
            v.visit_expr_mut(&mut f.body);
        }
        for tl in top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
        for m in modules.iter_mut() {
            for f in m.functions.iter_mut() {
                v.visit_expr_mut(&mut f.body);
            }
            for tl in m.top_lets.iter_mut() {
                v.visit_expr_mut(&mut tl.value);
            }
        }
        let changed = v.changed;
        PassResult { program, changed }
    }
}

struct Hoist<'a> {
    ann: &'a CodegenAnnotations,
    vars: &'a mut VarTable,
    changed: bool,
}

impl Hoist<'_> {
    fn borrows_cell(&self, target: VarId) -> bool {
        self.ann.is_shared_mut(&target)
            || self.ann.global(target).is_some_and(|info| matches!(info.storage, TopLetStorage::RcRefCell))
    }

    fn before(&mut self, s: &mut IrStmt) -> Vec<IrStmt> {
        let target = match &s.kind {
            IrStmtKind::FieldAssign { target, .. } | IrStmtKind::IndexAssign { target, .. } | IrStmtKind::MapInsert { target, .. } => *target,
            _ => return Vec::new(),
        };
        if !self.borrows_cell(target) {
            return Vec::new();
        }
        let operands: Vec<&mut IrExpr> = match &mut s.kind {
            IrStmtKind::FieldAssign { value, .. } => vec![value],
            IrStmtKind::IndexAssign { index: at, value, .. } | IrStmtKind::MapInsert { key: at, value, .. } => vec![at, value],
            _ => unreachable!(),
        };
        let mut binds = Vec::new();
        for o in operands.into_iter().filter(|o| !settled(o) && !reads_other_var(o, target)) {
            let (ty, span) = (o.ty.clone(), o.span);
            let id = self.vars.alloc_fresh("__operand_before_cell_borrow", ty.clone(), Mutability::Let, span);
            let value = std::mem::replace(o, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
            binds.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
        }
        self.changed |= !binds.is_empty();
        binds
    }
}

fn reads_other_var(e: &IrExpr, target: VarId) -> bool {
    match &e.kind {
        IrExprKind::Var { id } => *id != target,
        IrExprKind::Clone { expr } | IrExprKind::Borrow { expr, .. } => reads_other_var(expr, target),
        _ => false,
    }
}

fn settled(e: &IrExpr) -> bool {
    matches!(
        e.kind,
        IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::Unit
            | IrExprKind::OptionNone
            | IrExprKind::EmptyMap
            | IrExprKind::FnRef { .. }
    )
}

impl IrMutVisitor for Hoist<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        if let IrExprKind::Block { stmts, .. } | IrExprKind::ForIn { body: stmts, .. } | IrExprKind::While { body: stmts, .. } = &mut e.kind {
            for mut s in std::mem::take(stmts) {
                stmts.extend(self.before(&mut s));
                stmts.push(s);
            }
        }
    }
}
