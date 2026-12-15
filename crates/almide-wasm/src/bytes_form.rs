use almide_ir::IrExpr;

use super::{byte_form_of, byte_k};

#[derive(Clone, Copy)]
pub(crate) enum ByteForm<'e> {
    Copy(&'e IrExpr),
    Widen(&'e IrExpr),
}

impl ByteForm<'_> {
    pub(crate) fn stage(self) -> almide_ir::fusion::Stage {
        almide_ir::fusion::Stage { pure: true, total: true, short_circuits: false }
    }
}

pub(crate) fn byte_form(e: &IrExpr) -> Option<ByteForm<'_>> {
    let almide_ir::IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func, .. }, args, .. } = &e.kind
    else {
        return None;
    };
    (module.as_str() == "bytes").then(|| byte_form_of(func.as_str(), args)).flatten()
}

pub(crate) fn widened_byte_walk(e: &IrExpr) -> Option<(&IrExpr, Vec<&IrExpr>)> {
    let ByteForm::Widen(mut block) = byte_form(e)? else { return None };
    let mut consumed = vec![e];
    while let Some(ByteForm::Copy(src)) = byte_form(block) {
        consumed.push(block);
        block = src;
    }
    Some((block, consumed))
}

pub(crate) fn emit_widened_byte(i: &mut wasm_encoder::InstructionSink<'_>, base: u32, idx: u32) {
    i.local_get(base).local_get(idx).i32_add().i64_load8_u(byte_k(0));
}
