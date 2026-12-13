use almide_ir::runtime_use::{metered_boundary, metered_region_crosses, MeteredBoundary};
use almide_ir::*;
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct MeteredRegionDelegatePass;

impl NanoPass for MeteredRegionDelegatePass {
    fn name(&self) -> &str { "MeteredRegionDelegate" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn run_before(&self) -> Vec<&'static str> { vec!["BorrowInsertion"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        if program.codegen_annotations.meter_in_codegen {
            return PassResult { program, changed: false };
        }
        let mut changed = false;
        for func in program.functions.iter_mut() {
            if runtime_use::is_metered_region(func.name.as_str()) && metered_region_crosses(func) {
                func.body = delegate_body(func);
                changed = true;
            }
        }
        PassResult { program, changed }
    }
}

fn param_handover(ty: &Ty) -> &'static str {
    match metered_boundary(ty) {
        Some(MeteredBoundary::Bool) => "(({a}) as i64)",
        Some(MeteredBoundary::Str) => "&*{a}",
        Some(MeteredBoundary::IntList) => "&({a})[..]",
        _ => "{a}",
    }
}

fn delegate_body(func: &IrFunction) -> IrExpr {
    let mut args = Vec::with_capacity(func.params.len());
    let mut handed = Vec::with_capacity(func.params.len());
    for (i, p) in func.params.iter().enumerate() {
        let name = format!("a{i}");
        handed.push(param_handover(&p.ty).replace("{a}", &format!("{{{name}}}")));
        let var = IrExpr { kind: IrExprKind::Var { id: p.var }, ty: p.ty.clone(), span: func.body.span, def_id: None };
        args.push((almide_base::intern::sym(&name), var));
    }
    let call = format!("{}::{}({})", runtime_use::METERED_SPLICE_MODULE, func.name, handed.join(", "));
    let template = match metered_boundary(&func.ret_ty) {
        Some(MeteredBoundary::Bool) => format!("({call} != 0)"),
        _ => call,
    };
    IrExpr { kind: IrExprKind::InlineRust { template, args }, ty: func.ret_ty.clone(), span: func.body.span, def_id: None }
}
