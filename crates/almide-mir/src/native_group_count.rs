use almide_ir::{visit_mut::{walk_expr_mut, IrMutVisitor}, *};
use almide_lang::{intern::sym, types::{Ty, TypeConstructorId as C}};

pub(crate) fn expand(ir: &mut IrProgram) {
    if almide_ir::meter_plan::program_has_regions(ir) { return; }
    for f in &mut ir.functions { Count.visit_expr_mut(&mut f.body); }
}

struct Count;

impl IrMutVisitor for Count {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let Some(args) = counted_groups(e) else { return; };
        let target = CallTarget::Module { module: sym("list"), func: sym("__group_count"), def_id: None };
        e.kind = IrExprKind::Call { target, args, type_args: Vec::new() };
    }
}

fn counted_groups(e: &IrExpr) -> Option<Vec<IrExpr>> {
    let [groups, count] = module_call(e, "map", "map")? else { return None; };
    let IrExprKind::Lambda { params, body, .. } = &count.kind else { return None; };
    let [(group, _)] = params.as_slice() else { return None; };
    let [counted] = module_call(body, "list", "len")? else { return None; };
    if !matches!(counted.kind, IrExprKind::Var { id } if id == *group) { return None; }
    let grouped = module_call(groups, "list", "group_by")?;
    let [_, key] = grouped else { return None; };
    let admitted = matches!(key.kind, IrExprKind::Lambda { .. })
        && matches!(&e.ty, Ty::Applied(C::Map, kv) if matches!(kv.as_slice(), [Ty::String | Ty::Int, Ty::Int]));
    admitted.then(|| grouped.to_vec())
}

fn module_call<'e>(e: &'e IrExpr, module: &str, func: &str) -> Option<&'e [IrExpr]> {
    let IrExprKind::Call { target: CallTarget::Module { module: m, func: f, .. }, args, .. } = &e.kind else { return None; };
    (m.as_str() == module && f.as_str() == func).then_some(args.as_slice())
}
