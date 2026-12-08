use almide_ir::IrProgram;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub(crate) struct OwnPlaceOperandsPass;

impl NanoPass for OwnPlaceOperandsPass {
    fn name(&self) -> &str { "OwnPlaceOperands" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn run_before(&self) -> Vec<&'static str> { vec!["UnifyVarTables"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let changed = almide_ir::call_writes::hoist_operands_before_mut_places(&mut program);
        PassResult { program, changed }
    }
}
