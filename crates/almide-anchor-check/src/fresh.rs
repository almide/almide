use wasmparser::Operator as Op;

use crate::decode::Body;

/// One proposal: the function's position among the defined functions, the
/// access instruction's ordinal in it, and the three byte strings.
pub struct Fresh {
    pub func: usize,
    pub access: usize,
    pub pre: Vec<u8>,
    pub mid: Vec<u8>,
    pub tail: Vec<u8>,
}

/// [`fresh`] of the module `wasm`, decoded and validated here.
pub fn shipped(wasm: &[u8], alloc: u32) -> Result<Vec<Fresh>, String> {
    let bodies = crate::decode(wasm)?;
    Ok(fresh(wasm, &bodies, alloc))
}

fn base(b: &Body<'_>, p: usize) -> Option<(u32, usize)> {
    match &b.ops[p] {
        Op::LocalGet { local_index } => Some((*local_index, p)),
        Op::I32Add if p >= 2 => match (&b.ops[p - 2], &b.ops[p - 1]) {
            (Op::LocalGet { local_index }, Op::I32Const { .. }) | (Op::I32Const { .. }, Op::LocalGet { local_index }) => Some((*local_index, p - 2)),
            _ => None,
        },
        _ => None,
    }
}

/// Every access of `bodies` whose address is a local plus a constant, where
/// the latest assignment of that local before it is `i32.const n ; call
/// alloc ; local.set` (or `local.tee`) at the access's own control depth and
/// nothing in between leaves that depth's block. `wasm` is the module the
/// bodies were decoded from.
pub fn fresh(wasm: &[u8], bodies: &[Body<'_>], alloc: u32) -> Vec<Fresh> {
    let mut out = Vec::new();
    for (func, b) in bodies.iter().enumerate() {
        let end_of = |k: usize| b.at.get(k + 1).copied().unwrap_or(b.end);
        for (k, op) in b.ops.iter().enumerate() {
            if !crate::window::is_access(op) {
                continue;
            }
            let Some((x, s0)) = b.args[k].first().copied().flatten().and_then(|p| base(b, p)) else { continue };
            let assigns = |t: &usize| matches!(&b.ops[*t], Op::LocalSet { local_index } | Op::LocalTee { local_index } if *local_index == x);
            let Some(j) = (0..s0).rev().find(assigns) else { continue };
            if j < 2 || b.depth[j] != b.depth[k] || b.depth[j - 2] != b.depth[j] || (j..=k).any(|t| b.depth[t] < b.depth[j]) {
                continue;
            }
            let allocated = matches!(&b.ops[j - 1], Op::Call { function_index } if *function_index == alloc) && matches!(&b.ops[j - 2], Op::I32Const { .. });
            if !allocated || !crate::window::reads(b, s0, k) {
                continue;
            }
            out.push(Fresh {
                func,
                access: k,
                pre: wasm[b.at[j - 2]..end_of(j)].to_vec(),
                mid: wasm[end_of(j)..b.at[s0]].to_vec(),
                tail: wasm[b.at[s0]..end_of(k)].to_vec(),
            });
        }
    }
    out
}
