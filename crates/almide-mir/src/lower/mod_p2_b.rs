#[cfg(test)]
pub(crate) fn lower_body(body: &IrExpr, name: &str) -> Result<MirFunction, LowerError> {
    let mut ctx = LowerCtx::default();
    let ret = ctx.lower_body_into(body)?;
    Ok(MirFunction { name: name.to_string(), ops: ctx.ops, ret, ..Default::default() })
}

#[cfg(test)]
pub(crate) fn lower_body_all(body: &IrExpr, name: &str) -> Result<Vec<MirFunction>, LowerError> {
    let mut ctx = LowerCtx { fn_name: name.to_string(), ..Default::default() };
    let ret = ctx.lower_body_into(body)?;
    let lifted = std::mem::take(&mut ctx.lifted);
    let mut all =
        vec![MirFunction { name: name.to_string(), ops: ctx.ops, ret, ..Default::default() }];
    all.extend(lifted);
    Ok(all)
}

#[cfg(test)]
pub(crate) fn lower_body_with_globals(
    body: &IrExpr,
    name: &str,
    globals: HashMap<VarId, Ty>,
) -> Result<MirFunction, LowerError> {
    let mut ctx = LowerCtx { globals, ..Default::default() };
    let ret = ctx.lower_body_into(body)?;
    Ok(MirFunction { name: name.to_string(), ops: ctx.ops, ret, ..Default::default() })
}

#[derive(Default)]
pub(crate) struct LowerCtx {
    ops: Vec<Op>,
    in_interp: u32,
    value_of: HashMap<VarId, ValueId>,
    live_heap_handles: Vec<ValueId>,
    param_values: HashSet<ValueId>,
    next_value: u32,
    synth_eq_types: std::collections::BTreeSet<String>,
    synth_eq_fns: Vec<MirFunction>,
    in_frame: u32,
    range_counting_vars: HashMap<VarId, IrExpr>,
    in_defunc_body: u32,
    scalar_loop_depth: u32,
    unit_arm_depth: u32,
    pending_inplace_receiver: Option<(VarId, ValueId)>,
    globals: HashMap<VarId, Ty>,
    global_inits: HashMap<VarId, IrExpr>,
    value_shapes: Journaled<HashMap<ValueId, crate::lower::VariantShape>>,
    value_drops: Journaled<HashMap<ValueId, crate::lower::DropFacts>>,
    lifted: Vec<crate::MirFunction>,
    fn_name: String,
    closure_values: Journaled<HashSet<ValueId>>,
    lambda_bindings: HashMap<VarId, (Vec<(VarId, Ty)>, IrExpr)>,
    var_decl_tys: HashMap<VarId, Ty>,
    cell_vars: HashSet<VarId>,
    var_read_counts: HashMap<VarId, u32>,
    cell_of: HashMap<VarId, ValueId>,
    materialized_lists: Journaled<HashSet<ValueId>>,
    pub(crate) deferred_opaque_binds: HashSet<ValueId>,
    last_call_had_unlifted_closure: bool,
    value_handles: Journaled<HashSet<ValueId>>,
    value_elem_lists: Journaled<HashSet<ValueId>>,
    str_value_elem_lists: Journaled<HashSet<ValueId>>,
    materialized_aggregates: Journaled<HashSet<ValueId>>,
    record_masks: Journaled<HashMap<ValueId, Vec<usize>>>,
    pub(crate) aggregate_blocks: Journaled<std::collections::BTreeMap<ValueId, String>>,
    pub(crate) slot_origins: std::collections::BTreeMap<ValueId, ValueId>,
    binding_is_mutable: bool,
    borrow_release_roots: std::collections::HashSet<VarId>,
    synth_var_count: u32,
    binding_var: Option<VarId>,
    loop_reassigned_vars: std::collections::HashSet<VarId>,
    while_body_locals: Option<(u32, HashSet<VarId>)>,
    while_model_bound: Option<(Option<almide_ir::Span>, HashSet<VarId>)>,
    reassigned_vars: std::collections::HashSet<VarId>,
    record_layouts: RecordLayouts,
    variant_layouts: VariantLayouts,
    decl_ret_is_result: bool,
    ret_is_result_abi: bool,
    decl_ret_family: Option<crate::lower::ResultFamily>,
    decl_ret_ty_is_unit: bool,
    decl_fn_err: Option<Ty>,
    decl_ret_carrier: Option<Ty>,
    bang_dies: bool,
    linearized: u32,
    bang_refused: Option<(&'static str, Option<almide_ir::Span>)>,
}

/// Type NAME → (generic param names, declaration-ordered fields) — the VALUE-MODEL
/// field registry threaded into lowering (see [`LowerCtx::record_layouts`]).
pub type RecordLayouts =
    HashMap<String, (Vec<almide_lang::intern::Sym>, Vec<(almide_lang::intern::Sym, Ty)>)>;

/// One constructor of a variant type, as the value model sees it: its name, its `tag`
/// (the declaration index — `type E = Lit(Int) | Add(E,E) | Neg(E)` gives Lit=0, Add=1,
/// Neg=2), and its declaration-ordered fields. A TUPLE constructor's positional fields
/// are named `_0`, `_1`, … and a RECORD constructor keeps its declared names — the same
/// synthesis v0 (`emit_wasm` variant registration) uses, so the two backends agree on
/// field identity. A UNIT constructor has no fields.
#[derive(Clone, Debug)]
pub struct VariantCaseLayout {
    pub ctor: almide_lang::intern::Sym,
    pub tag: u32,
    pub fields: Vec<(almide_lang::intern::Sym, Ty)>,
}