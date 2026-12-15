use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_lang::intern::sym;

fn is_plain(e: &IrExpr) -> bool {
    matches!(
        e.kind,
        IrExprKind::Var { .. }
            | IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
    )
}

fn is_heap_unwrap_or(e: &IrExpr) -> bool {
    matches!(e.kind, IrExprKind::UnwrapOr { .. }) && crate::lower::is_heap_ty(&e.ty)
}

fn elements_mut(e: &mut IrExpr) -> Option<Vec<&mut IrExpr>> {
    fn leaves<'a>(e: &'a mut IrExpr, out: &mut Vec<&'a mut IrExpr>) {
        if !matches!(e.kind, IrExprKind::Tuple { .. }) {
            out.push(e);
            return;
        }
        let IrExprKind::Tuple { elements } = &mut e.kind else { unreachable!() };
        for x in elements.iter_mut() {
            leaves(x, out);
        }
    }
    let mut out = Vec::new();
    match &mut e.kind {
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => {
            for x in elements.iter_mut() {
                leaves(x, &mut out);
            }
        }
        IrExprKind::MapLiteral { entries } => {
            for (k, v) in entries.iter_mut() {
                leaves(k, &mut out);
                leaves(v, &mut out);
            }
        }
        _ => return None,
    }
    Some(out)
}

fn bind_elements(e: &mut IrExpr, vt: &mut VarTable) -> Vec<IrStmt> {
    let Some(elems) = elements_mut(e) else { return Vec::new() };
    if !elems.iter().any(|x| is_heap_unwrap_or(x)) || !elems.iter().all(|x| is_plain(x) || is_heap_unwrap_or(x)) {
        return Vec::new();
    }
    let mut binds = Vec::new();
    for el in elems.into_iter().filter(|x| is_heap_unwrap_or(x)) {
        let ty = el.ty.clone();
        let var = vt.alloc(sym("__elem"), ty.clone(), Mutability::Let, None);
        let read = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span: el.span, def_id: None };
        let value = std::mem::replace(el, read);
        let span = value.span;
        binds.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span });
    }
    binds
}

struct Walk<'a> {
    vt: &'a mut VarTable,
}

impl IrMutVisitor for Walk<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        let stmts = bind_elements(e, self.vt);
        if !stmts.is_empty() {
            let ty = e.ty.clone();
            let span = e.span;
            let literal = std::mem::replace(e, IrExpr { kind: IrExprKind::Unit, ty: ty.clone(), span, def_id: None });
            *e = IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(literal)) }, ty, span, def_id: None };
        }
        walk_expr_mut(self, e);
    }
}

/// The program pass (shared chain: the pipeline and the corpus classifier run
/// it at the same point, before `hoist_block_call_args`).
pub fn bind_heap_unwrap_or_literal_elems(program: &mut almide_ir::IrProgram) {
    let almide_ir::IrProgram { functions, modules, var_table, .. } = program;
    for func in functions.iter_mut().chain(modules.iter_mut().flat_map(|m| m.functions.iter_mut())) {
        Walk { vt: &mut *var_table }.visit_expr_mut(&mut func.body);
    }
}
