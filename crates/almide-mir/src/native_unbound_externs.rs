use almide_ir::{IrExprKind, IrFunction, IrProgram};
use std::collections::HashSet;

fn unbound(f: &IrFunction) -> bool {
    !f.extern_attrs.is_empty()
        && crate::native_foreign::selected(f).is_none()
        && matches!(f.body.kind, IrExprKind::Hole)
}

pub(crate) fn prune_unreached(ir: &mut IrProgram) {
    if crate::native_test_harness::active() { return; }
    let mut tainted: HashSet<String> = ir.functions.iter().filter(|f| unbound(f)).map(|f| f.name.to_string()).collect();
    if tainted.is_empty() { return; }
    let calls: Vec<(String, HashSet<String>)> = ir.functions.iter()
        .map(|f| (f.name.to_string(), almide_codegen::reachability::called_names(&f.body)))
        .collect();
    loop {
        let before = tainted.len();
        for (name, called) in &calls {
            if !tainted.contains(name) && called.iter().any(|c| tainted.contains(c)) {
                tainted.insert(name.clone());
            }
        }
        if tainted.len() == before { break; }
    }
    let reached = almide_codegen::reachability::reachable_native_program(ir);
    ir.functions.retain(|f| !tainted.contains(f.name.as_str()) || reached.contains(f.name.as_str()));
}
