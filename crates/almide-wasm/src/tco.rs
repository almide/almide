use wasm_encoder::reencode::{Reencode, RoundtripReencoder};
use wasm_encoder::{BlockType, Function, Instruction, ValType};

pub(crate) fn loop_convert(
    f: &Function,
    param_vts: &[ValType],
    ret: Option<ValType>,
    self_idx: u32,
    origin: &mut Vec<u32>,
) -> Option<Function> {
    let mut bytes = Vec::new();
    wasm_encoder::Encode::encode(f, &mut bytes);
    let mut off = 0;
    while bytes[off] & 0x80 != 0 {
        off += 1;
    }
    off += 1;
    let body = wasmparser::FunctionBody::new(wasmparser::BinaryReader::new(&bytes[off..], 0));
    let mut locals_reader = body.get_locals_reader().ok()?;
    let mut locals: Vec<(u32, ValType)> = Vec::new();
    for _ in 0..locals_reader.get_count() {
        let (n, t) = locals_reader.read().ok()?;
        locals.push((n, RoundtripReencoder.val_type(t).ok()?));
    }
    let mut found = false;
    {
        let mut ops = body.get_operators_reader().ok()?;
        while !ops.eof() {
            if let Ok(wasmparser::Operator::ReturnCall { function_index }) = ops.read()
                && function_index == self_idx
            {
                found = true;
                break;
            }
        }
    }
    if !found {
        return None;
    }

    let mut out = Function::new(locals);
    out.instructions().loop_(match ret {
        Some(vt) => BlockType::Result(vt),
        None => BlockType::Empty,
    });
    origin.clear();
    origin.push(0);
    let mut depth: u32 = 1;
    let mut ops = body.get_operators_reader().ok()?;
    let mut k: u32 = 0;
    while !ops.eof() {
        let op = ops.read().ok()?;
        k += 1;
        match &op {
            wasmparser::Operator::Block { .. }
            | wasmparser::Operator::Loop { .. }
            | wasmparser::Operator::If { .. } => depth += 1,
            wasmparser::Operator::End => {
                if depth == 1 {
                    out.instructions().end().end();
                    origin.extend([k - 1, k - 1]);
                    return Some(out);
                }
                depth -= 1;
            }
            wasmparser::Operator::ReturnCall { function_index }
                if *function_index == self_idx =>
            {
                for p in (0..param_vts.len() as u32).rev() {
                    out.instructions().local_set(p);
                }
                out.instructions().br(depth - 1);
                origin.extend(std::iter::repeat_n(k - 1, param_vts.len() + 1));
                continue;
            }
            _ => {}
        }
        let inst: Instruction = RoundtripReencoder.instruction(op).ok()?;
        out.instruction(&inst);
        origin.push(k - 1);
    }
    None
}
