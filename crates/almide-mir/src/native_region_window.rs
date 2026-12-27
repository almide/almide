use std::collections::BTreeMap;

use crate::lower::LowerError;
use crate::{MirFunction, Op, PrimKind, ValueId};

pub(crate) fn window_fns(ir: &almide_ir::IrProgram) -> BTreeMap<String, Option<almide_ir::Span>> {
    ir.functions.iter().filter(|f| f.is_region_window()).map(|f| (f.name.as_str().to_string(), f.body.span)).collect()
}

pub(crate) fn bracket_windows(
    functions: &mut [MirFunction],
    windows: &BTreeMap<String, Option<almide_ir::Span>>,
) -> Result<(), LowerError> {
    for f in functions.iter_mut() {
        let Some(span) = windows.get(crate::charge_probe::base_name(&f.name)) else { continue };
        if f.ops.iter().any(|op| matches!(op, Op::Return { .. } | Op::LoopStart | Op::IfThen { .. })) {
            return Err(LowerError::at(*span, format!("native: region window `{}` is not straight-line MIR", f.name)));
        }
        let mark = fresh_value(f);
        f.ops.insert(0, Op::Prim { kind: PrimKind::RegionSave, dst: Some(mark), args: Vec::new() });
        f.call_moves = f.call_moves.iter().map(|i| i + 1).collect();
        f.ops.push(Op::Prim { kind: PrimKind::RegionRestore, dst: None, args: vec![mark] });
    }
    Ok(())
}

fn fresh_value(f: &MirFunction) -> ValueId {
    let w = crate::certificate::name_witness(f);
    let top = w.defined.iter().chain(&w.used).map(|v| v.0).max().map_or(0, |m| m + 1);
    ValueId(top)
}
