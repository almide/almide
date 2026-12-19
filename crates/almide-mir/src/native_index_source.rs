use almide_ir::visit_mut::walk_expr_mut;
use almide_ir::{IrExpr, IrExprKind, IrMutVisitor, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};

pub(crate) fn expand(ir: &mut IrProgram) {
    for f in &mut ir.functions {
        NameSource { vars: &mut ir.var_table }.visit_expr_mut(&mut f.body);
    }
}

struct NameSource<'a> {
    vars: &'a mut VarTable,
}

fn name_source(e: &mut IrExpr, indexed: bool, vars: &mut VarTable) -> Option<IrStmt> {
    let heap = crate::lower::is_heap_ty(&e.ty);
    match &mut e.kind {
        IrExprKind::IndexAccess { object, .. } if indexes(object) > usize::from(!heap) => Some(bind_to_name(object, vars)),
        IrExprKind::IndexAccess { object, .. } => name_source(object, true, vars),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => name_source(object, indexed, vars),
        IrExprKind::Var { .. } | IrExprKind::List { .. } => None,
        _ => indexed.then(|| bind_to_name(e, vars)),
    }
}

fn indexes(e: &IrExpr) -> usize {
    match &e.kind {
        IrExprKind::IndexAccess { object, .. } => 1 + indexes(object),
        _ => 0,
    }
}

fn bind_to_name(e: &mut IrExpr, vars: &mut VarTable) -> IrStmt {
    let (ty, span) = (e.ty.clone(), e.span);
    let var = vars.alloc_fresh("index_source", ty.clone(), Mutability::Let, span);
    let name = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None };
    let value = std::mem::replace(e, name);
    IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span }
}

impl IrMutVisitor for NameSource<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if let Some(bind) = name_source(e, false, self.vars) {
            let (ty, span) = (e.ty.clone(), e.span);
            let read = std::mem::replace(e, IrExpr { kind: IrExprKind::Unit, ty: ty.clone(), span, def_id: None });
            *e = IrExpr { kind: IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(read)) }, ty, span, def_id: None };
        }
        walk_expr_mut(self, e);
    }
}
