//! Operands of an own-place write bound first (#5024).
//!
//! `m[k] = v` renders as `m.insert(k, v)`. When `v` (or `k`) calls a fn that
//! takes `m` as a `mut` argument, that is `m.insert(k, grow(&mut m))`: two
//! mutable borrows of `m`, which rustc refuses (E0499). The IR already has the
//! rule for this shape (#5018, `almide_ir::call_writes`): when an operand of
//! `r.f = v`, `xs[i] = v` or `m[k] = v` can write the statement's own target,
//! the operands are bound first, in source order. The wasm route and the
//! verified native route run it; this pass runs the same rule on the standard
//! codegen. Its call half stays off: a `mut` argument here is `&mut`, never a
//! copy taken ahead of the call.
//!
//! Before `UnifyVarTables`: the rule allocates its temporaries in the table
//! of the module the statement is in.
use almide_ir::IrProgram;

use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub(crate) struct OwnPlaceOperandsPass;

impl NanoPass for OwnPlaceOperandsPass {
    fn name(&self) -> &str { "OwnPlaceOperands" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let changed = almide_ir::call_writes::hoist_operands_before_own_places(&mut program);
        PassResult { program, changed }
    }
}
