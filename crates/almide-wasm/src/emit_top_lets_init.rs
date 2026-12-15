use std::collections::HashSet;

use wasm_encoder::Function;


use crate::*;

pub(crate) fn lower(
    main_plan: FnPlan,
    init_lets: &[InitLet],
    ctx: &Ctx,
    pool: &mut Pool,
    main_calls: &mut HashSet<usize>,
) -> Result<Option<Function>, EmitError> {
    if !crate::host_exports::js_host() || init_lets.is_empty() {
        return Ok(None);
    }
    let plan = FnPlan {
        name: crate::host_exports::INIT_EXPORT.to_string(),
        witness_name: Some(crate::host_exports::INIT_EXPORT.to_string()),
        charge_entry: false,
        ..main_plan
    };
    crate::decline_site::reset_pending();
    let empty = almide_ir::IrExpr::default();
    lower_fn(&[], plan, &empty, init_lets, ctx, pool)
        .inspect_err(|_| crate::decline_site::set(Some(crate::decline_site::take_main_site())))
        .map(|(f, calls)| {
            main_calls.extend(calls);
            Some(crate::used_locals::declare_used(f, 0))
        })
}

pub(crate) fn place(
    init_fn: Option<Function>,
    main_index: u32,
    work: &FnWork,
    extra_fns: &mut Vec<(u32, Function)>,
    export_fns: &mut Vec<(String, u32)>,
) {
    if let Some(f) = init_fn {
        export_fns.push((crate::host_exports::INIT_EXPORT.to_string(), main_index + 1 + extra_fns.len() as u32));
        extra_fns.push((work.itype(Vec::new(), None), f));
    }
}
