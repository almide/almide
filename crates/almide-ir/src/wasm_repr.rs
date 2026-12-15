use almide_lang::types::Ty;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WasmRepr {
    I32,
    I64,
    F64,
    Void,
}

fn ty_wasm_repr(ty: &Ty) -> WasmRepr {
    match ty {
        Ty::Int => WasmRepr::I64,
        Ty::Float => WasmRepr::F64,
        Ty::Bool => WasmRepr::I32,
        Ty::Unit | Ty::Never => WasmRepr::Void,
        _ => WasmRepr::I32,
    }
}

/// Check if two types have the same WASM value representation.
pub fn wasm_types_compatible(a: &Ty, b: &Ty) -> bool {
    ty_wasm_repr(a) == ty_wasm_repr(b)
}
