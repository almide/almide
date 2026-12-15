use crate::*;

#[allow(clippy::type_complexity)]
pub(crate) fn build_globals(
    ir: &IrProgram,
    types: &TypeTable,
) -> (HashMap<GVar, (u32, SliceTy)>, Vec<(VarId, SliceTy)>, Vec<InitLet>) {
    use almide_ir::top_let_storage::{
        build_global_tables_spaced, dependency_init_order_spaced,
    };
    let mut global_map: HashMap<GVar, (u32, SliceTy)> = HashMap::new();
    let mut global_decls: Vec<(VarId, SliceTy)> = Vec::new();
    {
        let mut next = G_FIXED_COUNT;
        let mut add = |space: u32,
                       tl: &IrTopLet,
                       map: &mut HashMap<GVar, (u32, SliceTy)>,
                       decls: &mut Vec<(VarId, SliceTy)>| {
            if let Some(sty) = slice_ty_of(&tl.ty, types) {
                map.insert((space, tl.var), (next, sty));
                decls.push((tl.var, sty));
                next += 1;
            }
        };
        for tl in &ir.top_lets {
            add(0, tl, &mut global_map, &mut global_decls);
        }
        for (i, m) in ir.modules.iter().enumerate() {
            for tl in &m.top_lets {
                add(i as u32 + 1, tl, &mut global_map, &mut global_decls);
            }
        }
    }
    let (_info, alias, _off) = build_global_tables_spaced(ir);
    for (&use_g, &decl_g) in &alias {
        if let Some(&slot) = global_map.get(&decl_g) {
            global_map.insert(use_g, slot);
        }
    }
    let init_order = dependency_init_order_spaced(ir, &alias);
    let mut init_by_var: HashMap<GVar, InitLet> = HashMap::new();
    for tl in &ir.top_lets {
        init_by_var.insert((0, tl.var), InitLet { space: 0, module: None, tl: tl.clone() });
    }
    for (i, m) in ir.modules.iter().enumerate() {
        for tl in &m.top_lets {
            init_by_var.insert(
                (i as u32 + 1, tl.var),
                InitLet { space: i as u32 + 1, module: Some(m.name.as_str().to_string()), tl: tl.clone() },
            );
        }
    }
    let init_lets: Vec<InitLet> =
        init_order.iter().filter_map(|g| init_by_var.get(g).cloned()).collect();
    (global_map, global_decls, init_lets)
}

pub(crate) fn frozen_globals(ir: &IrProgram) -> HashSet<GVar> {
    let mut frozen: HashSet<GVar> = HashSet::new();
    for (space, lets) in
        std::iter::once((0, &ir.top_lets)).chain(ir.modules.iter().enumerate().map(|(i, m)| (i as u32 + 1, &m.top_lets)))
    {
        frozen.extend(lets.iter().filter(|tl| !tl.mutable).map(|tl| (space, tl.var)));
    }
    let (_info, alias, _off) = almide_ir::top_let_storage::build_global_tables_spaced(ir);
    let uses: Vec<GVar> = alias.iter().filter(|(_, decl)| frozen.contains(decl)).map(|(&use_g, _)| use_g).collect();
    frozen.extend(uses);
    frozen
}

pub(crate) fn collect_program_fns(ir: &IrProgram) -> Vec<(&IrFunction, Option<String>, u32)> {
    let mut program_fns: Vec<(&IrFunction, Option<String>, u32)> = ir
        .functions
        .iter()
        .filter(|f| !f.is_test && f.name.as_str() != "main")
        .map(|f| (f, None, 0))
        .collect();
    for (i, m) in ir.modules.iter().enumerate() {
        for f in &m.functions {
            let is_surface = matches!(f.body.kind, IrExprKind::Hole) && f.extern_attrs.is_empty();
            if !f.is_test && !is_surface {
                program_fns.push((
                    f,
                    Some(format!("{}.{}", m.name.as_str(), f.name.as_str())),
                    i as u32 + 1,
                ));
            }
        }
    }

    program_fns
}
