use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrFunction, IrParam, IrProgram, Mutability, ParamBorrow, VarTable,
};
use almide_types::types::extern_abi::is_region;
use almide_types::types::Ty;

pub(crate) fn split_region_params(ir: &IrProgram) -> Option<IrProgram> {
    let wants = |fs: &[IrFunction]| fs.iter().any(takes_region);
    if !wants(&ir.functions) && !ir.modules.iter().any(|m| wants(&m.functions)) {
        return None;
    }
    let mut out = ir.clone();
    split_in(&mut out.functions, &mut out.var_table);
    for m in &mut out.modules {
        split_in(&mut m.functions, &mut m.var_table);
    }
    Some(out)
}

fn is_wasm_import(f: &IrFunction) -> bool {
    matches!(f.body.kind, IrExprKind::Hole) && f.extern_attrs.iter().any(|a| a.target.as_str() == "wasm")
}

fn takes_region(f: &IrFunction) -> bool {
    is_wasm_import(f) && f.params.iter().any(|p| is_region(&p.ty))
}

fn expr(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn param(vars: &mut VarTable, name: String, ty: Ty) -> IrParam {
    let sym = almide_base::intern::sym(&name);
    let var = vars.alloc(sym, ty.clone(), Mutability::Let, None);
    IrParam {
        var,
        ty,
        name: sym,
        borrow: ParamBorrow::Own,
        is_mut: false,
        open_record: None,
        default: None,
        attrs: Vec::new(),
    }
}

fn split_in(functions: &mut Vec<IrFunction>, vars: &mut VarTable) {
    let mut stubs = Vec::new();
    for f in functions.iter_mut().filter(|f| takes_region(f)) {
        let stub_name = format!("__region_import_{}", f.name.as_str());
        let mut stub_params = Vec::new();
        let mut args = Vec::new();
        for p in &f.params {
            let var = expr(IrExprKind::Var { id: p.var }, p.ty.clone());
            if !is_region(&p.ty) {
                stub_params.push(param(vars, p.name.as_str().to_string(), p.ty.clone()));
                args.push(var);
                continue;
            }
            stub_params.push(param(vars, format!("{}_base", p.name.as_str()), Ty::Int));
            stub_params.push(param(vars, format!("{}_len", p.name.as_str()), Ty::Int));
            let field = |name: &str, ty: Ty| {
                expr(IrExprKind::Member { object: Box::new(var.clone()), field: almide_base::intern::sym(name) }, ty)
            };
            let start = IrExprKind::BinOp {
                op: almide_ir::BinOp::AddInt,
                left: Box::new(field("base", Ty::RawPtr)),
                right: Box::new(field("off", Ty::Int)),
            };
            args.push(expr(start, Ty::RawPtr));
            args.push(field("len", Ty::Int));
        }
        let mut stub = f.clone();
        stub.name = almide_base::intern::sym(&stub_name);
        stub.attrs.push(address_params_attr(&stub_params, f));
        stub.params = stub_params;
        stub.def_id = None;
        stub.extern_attrs.retain(|a| a.target.as_str() == "wasm");
        stubs.push(stub);
        f.extern_attrs.clear();
        f.body = expr(
            IrExprKind::Call {
                target: CallTarget::Named { name: almide_base::intern::sym(&stub_name) },
                args,
                type_args: Vec::new(),
            },
            f.ret_ty.clone(),
        );
    }
    functions.extend(stubs);
}

pub(crate) fn lend_region_params(ir: &IrProgram) -> Option<IrProgram> {
    let wants = |fs: &[IrFunction]| fs.iter().any(takes_lent_region);
    if !wants(&ir.functions) && !ir.modules.iter().any(|m| wants(&m.functions)) {
        return None;
    }
    let mut out = ir.clone();
    lend_in(&mut out.functions, &mut out.var_table);
    for m in &mut out.modules {
        lend_in(&mut m.functions, &mut m.var_table);
    }
    Some(out)
}

fn takes_lent_region(f: &IrFunction) -> bool {
    f.export_attrs.iter().any(|a| a.target.as_str() == "wasm") && f.params.iter().any(|p| is_region(&p.ty))
}

fn lend_in(functions: &mut Vec<IrFunction>, vars: &mut VarTable) {
    let mut wrappers = Vec::new();
    for f in functions.iter_mut().filter(|f| takes_lent_region(f)) {
        let mut w = f.clone();
        w.name = almide_base::intern::sym(&format!("__region_lend_{}", f.name.as_str()));
        let mut params = Vec::new();
        let mut args = Vec::new();
        for p in &f.params {
            if !is_region(&p.ty) {
                let q = param(vars, p.name.as_str().to_string(), p.ty.clone());
                args.push(expr(IrExprKind::Var { id: q.var }, q.ty.clone()));
                params.push(q);
                continue;
            }
            let base = param(vars, format!("{}_base", p.name.as_str()), Ty::RawPtr);
            let len = param(vars, format!("{}_len", p.name.as_str()), Ty::Int);
            args.push(expr(
                IrExprKind::Call {
                    target: CallTarget::Module {
                        module: almide_base::intern::sym("ffi"),
                        func: almide_base::intern::sym("__lend"),
                        def_id: None,
                    },
                    args: vec![
                        expr(IrExprKind::Var { id: base.var }, Ty::RawPtr),
                        expr(IrExprKind::Var { id: len.var }, Ty::Int),
                    ],
                    type_args: Vec::new(),
                },
                p.ty.clone(),
            ));
            params.push(base);
            params.push(len);
        }
        w.attrs = vec![address_params_attr(&params, f)];
        w.params = params;
        let call_ty = if f.is_effect {
            Ty::Applied(almide_types::types::TypeConstructorId::Result, vec![f.ret_ty.clone(), Ty::String].into())
        } else {
            f.ret_ty.clone()
        };
        let call = expr(IrExprKind::Call { target: CallTarget::Named { name: f.name }, args, type_args: Vec::new() }, call_ty);
        w.body = if f.is_effect { expr(IrExprKind::Unwrap { expr: Box::new(call) }, f.ret_ty.clone()) } else { call };
        w.export_attrs.retain(|a| a.target.as_str() == "wasm");
        w.extern_attrs.clear();
        w.def_id = None;
        w.doc = None;
        w.mutated_params.clear();
        w.visibility = almide_ir::IrVisibility::Public;
        f.export_attrs.retain(|a| a.target.as_str() != "wasm");
        f.visibility = almide_ir::IrVisibility::Mod;
        wrappers.push(w);
    }
    functions.extend(wrappers);
}

pub(crate) const REGION_EXPORT_ATTR: &str = "region_export";

pub(crate) fn is_region_export(f: &IrFunction) -> bool {
    f.attrs.iter().any(|a| a.name.as_str() == REGION_EXPORT_ATTR)
}

pub(crate) fn wrap_region_exports(ir: &IrProgram) -> Option<IrProgram> {
    let wants = |fs: &[IrFunction]| fs.iter().any(returns_region_export);
    if !wants(&ir.functions) && !ir.modules.iter().any(|m| wants(&m.functions)) {
        return None;
    }
    let mut out = ir.clone();
    wrap_in(&mut out.functions, &mut out.var_table);
    for m in &mut out.modules {
        wrap_in(&mut m.functions, &mut m.var_table);
    }
    Some(out)
}

fn returns_region_export(f: &IrFunction) -> bool {
    is_region(&f.ret_ty) && f.export_attrs.iter().any(|a| a.target.as_str() == "wasm")
}

fn wrap_in(functions: &mut Vec<IrFunction>, vars: &mut VarTable) {
    let mut wrappers = Vec::new();
    for f in functions.iter_mut().filter(|f| returns_region_export(f)) {
        let mut w = f.clone();
        w.name = almide_base::intern::sym(&format!("__region_export_{}", f.name.as_str()));
        w.params = f.params.iter().map(|p| param(vars, p.name.as_str().to_string(), p.ty.clone())).collect();
        let args = w.params.iter().map(|p| expr(IrExprKind::Var { id: p.var }, p.ty.clone())).collect();
        let call_ty = if f.is_effect {
            Ty::Applied(almide_types::types::TypeConstructorId::Result, vec![f.ret_ty.clone(), Ty::String].into())
        } else {
            f.ret_ty.clone()
        };
        let call = expr(
            IrExprKind::Call { target: CallTarget::Named { name: f.name }, args, type_args: Vec::new() },
            call_ty,
        );
        let region = if f.is_effect { expr(IrExprKind::Unwrap { expr: Box::new(call) }, f.ret_ty.clone()) } else { call };
        w.body = expr(
            IrExprKind::Call {
                target: CallTarget::Module {
                    module: almide_base::intern::sym("ffi"),
                    func: almide_base::intern::sym("__export_view"),
                    def_id: None,
                },
                args: vec![region],
                type_args: Vec::new(),
            },
            export_view_ty(),
        );
        w.ret_ty = export_view_ty();
        w.export_attrs.retain(|a| a.target.as_str() == "wasm");
        w.extern_attrs.clear();
        w.attrs = f.attrs.iter().filter(|a| a.name.as_str() == ADDRESS_PARAMS_ATTR).cloned().collect();
        w.attrs.push(almide_lang_attr(REGION_EXPORT_ATTR));
        w.def_id = None;
        w.doc = None;
        w.mutated_params.clear();
        w.visibility = almide_ir::IrVisibility::Public;
        f.export_attrs.retain(|a| a.target.as_str() != "wasm");
        f.visibility = almide_ir::IrVisibility::Mod;
        wrappers.push(w);
    }
    functions.extend(wrappers);
}

fn almide_lang_attr(name: &str) -> almide_lang::ast::Attribute {
    almide_lang::ast::Attribute { name: almide_base::intern::sym(name), args: Vec::new(), span: None }
}

fn export_view_ty() -> Ty {
    Ty::Named(almide_base::intern::sym("RegionExportView"), Vec::new().into())
}

const ADDRESS_PARAMS_ATTR: &str = "address_params";

fn address_params_attr(stub_params: &[IrParam], f: &IrFunction) -> almide_lang::ast::Attribute {
    let mut positions = Vec::new();
    let mut k = 0i64;
    for p in &f.params {
        if is_region(&p.ty) {
            positions.push(k);
            positions.push(k + 1);
            k += 2;
        } else {
            k += 1;
        }
    }
    debug_assert_eq!(k as usize, stub_params.len());
    almide_lang::ast::Attribute {
        name: almide_base::intern::sym(ADDRESS_PARAMS_ATTR),
        args: positions
            .into_iter()
            .map(|v| almide_lang::ast::AttrArg { name: None, value: almide_lang::ast::AttrValue::Int { value: v } })
            .collect(),
        span: None,
    }
}

pub(crate) fn address_params(f: &IrFunction) -> Vec<u32> {
    f.attrs
        .iter()
        .filter(|a| a.name.as_str() == ADDRESS_PARAMS_ATTR)
        .flat_map(|a| a.args.iter())
        .filter_map(|a| match a.value {
            almide_lang::ast::AttrValue::Int { value } => u32::try_from(value).ok(),
            _ => None,
        })
        .collect()
}
