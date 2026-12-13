use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut, walk_stmt_mut, walk_pattern_mut};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct UnifyVarTablesPass;

struct VarIdShifter {
    offset: u32,
}

impl VarIdShifter {
    #[inline]
    fn shift(&self, id: &mut VarId) {
        id.0 += self.offset;
    }
}

impl IrMutVisitor for VarIdShifter {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        match &mut expr.kind {
            IrExprKind::Var { id } => self.shift(id),
            IrExprKind::Lambda { params, .. } => {
                for (id, _) in params.iter_mut() { self.shift(id); }
            }
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.shift(var);
                if let Some(vt) = var_tuple {
                    for id in vt.iter_mut() { self.shift(id); }
                }
            }
            IrExprKind::ClosureCreate { captures, .. } => {
                for (id, _) in captures.iter_mut() { self.shift(id); }
            }
            _ => {}
        }
        walk_expr_mut(self, expr);
    }

    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        match &mut stmt.kind {
            IrStmtKind::Bind { var, .. }
            | IrStmtKind::Assign { var, .. } => self.shift(var),
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. } => self.shift(target),
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.shift(dst);
                self.shift(src);
            }
            _ => {}
        }
        walk_stmt_mut(self, stmt);
    }

    fn visit_pattern_mut(&mut self, p: &mut IrPattern) {
        if let IrPattern::Bind { var, .. } = p {
            self.shift(var);
        }
        walk_pattern_mut(self, p);
    }
}

impl NanoPass for UnifyVarTablesPass {
    fn name(&self) -> &str { "UnifyVarTables" }
    fn targets(&self) -> Option<Vec<Target>> { None }

    fn barrier(&self) -> bool { true }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut any_merged = false;
        for module in program.modules.iter_mut() {
            if module.var_table.entries.is_empty() { continue; }
            let offset = program.var_table.entries.len() as u32;
            let mut shifter = VarIdShifter { offset };

            for func in module.functions.iter_mut() {
                for p in func.params.iter_mut() {
                    shifter.shift(&mut p.var);
                }
                shifter.visit_expr_mut(&mut func.body);
            }
            for tl in module.top_lets.iter_mut() {
                shifter.shift(&mut tl.var);
                shifter.visit_expr_mut(&mut tl.value);
            }
            for td in module.type_decls.iter_mut() {
                for f in field_decls_mut(&mut td.kind) {
                    if let Some(d) = f.default.as_mut() {
                        shifter.visit_expr_mut(d);
                    }
                }
            }

            let drained: Vec<VarInfo> = std::mem::take(&mut module.var_table.entries);
            program.var_table.entries.extend(drained);
            any_merged = true;
        }
        PassResult { program, changed: any_merged }
    }
}

fn field_decls_mut(kind: &mut IrTypeDeclKind) -> Vec<&mut IrFieldDecl> {
    match kind {
        IrTypeDeclKind::Record { fields } => fields.iter_mut().collect(),
        IrTypeDeclKind::Variant { cases, .. } => cases.iter_mut()
            .flat_map(|c| match &mut c.kind {
                IrVariantKind::Record { fields } => fields.iter_mut().collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}
