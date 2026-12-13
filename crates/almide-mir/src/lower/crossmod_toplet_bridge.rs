pub(crate) fn module_origin_key(m: &almide_ir::IrModule) -> String {
    almide_base::names::module_ident(m.versioned_name.unwrap_or(m.name).as_str())
}

#[allow(clippy::type_complexity)]
pub(crate) fn bridge_cross_module_toplets_build_lookup(
    ir: &almide_ir::IrProgram,
) -> (
    std::collections::HashMap<(String, String), Option<(Ty, &almide_ir::IrExpr, bool, almide_ir::VarId)>>,
    std::collections::HashMap<String, Option<(Ty, &almide_ir::IrExpr, bool, almide_ir::VarId)>>,
) {
    use std::collections::HashMap;
    let mut by_name: HashMap<(String, String), Option<(Ty, &almide_ir::IrExpr, bool, almide_ir::VarId)>> =
        HashMap::new();
    let mut by_bare: HashMap<String, Option<(Ty, &almide_ir::IrExpr, bool, almide_ir::VarId)>> = HashMap::new();
    for m in &ir.modules {
        let local: HashMap<u32, (&Ty, &almide_ir::IrExpr)> =
            m.top_lets.iter().map(|t| (t.var.0, (&t.ty, &t.value))).collect();
        for tl in &m.top_lets {
            let Some(info) = m.var_table.entries.get(tl.var.0 as usize) else { continue };
            let mutable = matches!(info.mutability, almide_ir::Mutability::Var);
            let (mut ty, mut init) = (&tl.ty, &tl.value);
            let mut hops = 0;
            while hops < 4 {
                let almide_ir::IrExprKind::Var { id } = &init.kind else { break };
                let Some((t2, i2)) = local.get(&id.0) else { break };
                if matches!(ty, Ty::Unknown) {
                    ty = t2;
                }
                init = i2;
                hops += 1;
            }
            if matches!(ty, Ty::Unknown) && !matches!(init.ty, Ty::Unknown) {
                ty = &init.ty;
            }
            let refined_opt;
            if let Some(r) = refine_option_toplet_ty(ty, init) {
                refined_opt = r;
                ty = &refined_opt;
            }
            fn expr_has_var(e: &almide_ir::IrExpr) -> bool {
                use almide_ir::visit::{walk_expr, IrVisitor};
                struct V(bool);
                impl IrVisitor for V {
                    fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
                        if matches!(e.kind, almide_ir::IrExprKind::Var { .. }) {
                            self.0 = true;
                        }
                        walk_expr(self, e);
                    }
                }
                let mut v = V(false);
                v.visit_expr(e);
                v.0
            }
            let entry = if !mutable && expr_has_var(init) {
                Option::None
            } else {
                Some((ty.clone(), init, mutable, tl.var))
            };
            by_name
                .entry((module_origin_key(m), info.name.as_str().to_uppercase()))
                .and_modify(|e| *e = Option::None)
                .or_insert(entry.clone());
            by_bare
                .entry(info.name.as_str().to_uppercase())
                .and_modify(|e| *e = Option::None)
                .or_insert(entry);
        }
    }
    (by_name, by_bare)
}
