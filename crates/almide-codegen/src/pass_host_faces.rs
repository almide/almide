use std::collections::HashMap;
use almide_ir::annotations::HostFaceParam;
use almide_ir::*;
use almide_lang::types::{Ty, TypeConstructorId as C};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct HostFacePass;

impl NanoPass for HostFacePass {
    fn name(&self) -> &str { "HostFace" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn barrier(&self) -> bool { true }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut out: HashMap<VarId, HostFaceParam> = HashMap::new();
        let module_fns = program.modules.iter().flat_map(|m| m.functions.iter());
        for func in program.functions.iter().chain(module_fns) {
            for p in &func.params {
                out.insert(p.var, face_param(p));
            }
        }
        program.codegen_annotations.host_face_params = out;
        PassResult { program, changed: false }
    }
}

fn face_param(p: &IrParam) -> HostFaceParam {
    if matches!(p.ty, Ty::Fn { .. }) || matches!(p.borrow, ParamBorrow::RefStr) || !host_spelling_differs(&p.ty) {
        return HostFaceParam::Direct;
    }
    match (p.borrow, &p.ty) {
        (ParamBorrow::Own, Ty::Applied(C::List, a)) if !host_spelling_differs(&a[0]) => HostFaceParam::OwnList,
        (ParamBorrow::Own, _) => HostFaceParam::OwnCopy,
        (ParamBorrow::RefMut, _) => HostFaceParam::MutCopyBack,
        (ParamBorrow::RefSlice, Ty::Applied(_, a)) if !a.is_empty() => HostFaceParam::SliceCopy,
        _ => HostFaceParam::RefCopy,
    }
}

pub(crate) fn host_spelling_differs(ty: &Ty) -> bool {
    match ty {
        Ty::Bytes | Ty::Applied(C::List, _) => true,
        Ty::Applied(C::Set | C::Option | C::Result | C::Map, args) => args.iter().any(host_spelling_differs),
        Ty::Tuple(elems) => elems.iter().any(host_spelling_differs),
        _ => false,
    }
}
