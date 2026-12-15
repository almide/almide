use almide_ir::*;
use crate::types::Ty;
use almide_base::intern::{Sym, sym};
use super::LowerCtx;
use super::derive_codec::{
    auto_derive_encode, auto_derive_decode, auto_derive_decode_strict, CodecWk,
    auto_derive_record_strict, auto_derive_variant_strict,
    auto_derive_variant_encode, auto_derive_variant_decode,
    derive_container_helpers,
};

pub(super) fn generate_auto_derives(ctx: &mut LowerCtx, type_decls: &[IrTypeDecl], existing_fns: &[IrFunction]) -> Vec<IrFunction> {
    let fn_names: std::collections::HashSet<&str> = existing_fns.iter().map(|f| &*f.name).collect();
    let mut auto = Vec::new();

    for td in type_decls {
        let derives = match &td.deriving {
            Some(d) => d,
            None => continue,
        };
        let type_ty = Ty::Named(td.name, Default::default());
        let bare = almide_lang::stdlib_info::strip_root_type_scope(td.name.as_str());
        let root_shadow;
        let td = if bare == td.name.as_str() {
            td
        } else {
            root_shadow = IrTypeDecl { name: sym(bare), ..td.clone() };
            &root_shadow
        };
        let fields = match &td.kind {
            IrTypeDeclKind::Record { fields } => Some(fields.clone()),
            _ => None,
        };

        for conv in derives {
            if crate::canonicalize::protocols::is_codec_family(conv.as_str()) { continue; }
            let fn_name = format!("{}.{}", td.name, conv.to_lowercase());
            if fn_names.contains(fn_name.as_str()) { continue; }
            auto.extend(derive_one(ctx, td, &type_ty, fields.as_deref(), conv));
        }
        let (enc, dec) = crate::canonicalize::protocols::codec_directions(derives);
        if enc || dec {
            auto.extend(derive_codec(ctx, td, &type_ty, fields.as_deref(), &fn_names, CodecDirs { encode: enc, decode: dec }));
        }
    }
    auto
}

fn derive_one(
    ctx: &mut LowerCtx,
    td: &IrTypeDecl,
    type_ty: &Ty,
    fields: Option<&[IrFieldDecl]>,
    conv: &str,
) -> Vec<IrFunction> {
    match conv {
        "Repr" => {
            if let Some(f) = fields {
                vec![auto_derive_repr(&mut ctx.var_table, &td.name, type_ty, f)]
            } else if matches!(&td.kind, IrTypeDeclKind::Variant { .. }) {
                vec![auto_derive_variant_repr(&mut ctx.var_table, &td.name, type_ty)]
            } else {
                Vec::new()
            }
        }
        "Eq" => derive_eq(ctx, td, type_ty, fields),
        _ => Vec::new(),
    }
}

fn derive_eq(
    ctx: &mut LowerCtx,
    td: &IrTypeDecl,
    type_ty: &Ty,
    fields: Option<&[IrFieldDecl]>,
) -> Vec<IrFunction> {
    if let Some(fields) = fields {
        return vec![auto_derive_eq(&mut ctx.var_table, &td.name, type_ty, fields)];
    }
    if matches!(&td.kind, IrTypeDeclKind::Variant { .. }) {
        return vec![auto_derive_variant_eq(&mut ctx.var_table, &td.name, type_ty)];
    }
    Vec::new()
}

#[derive(Copy, Clone)]
struct CodecDirs {
    encode: bool,
    decode: bool,
}

fn derive_codec(
    ctx: &mut LowerCtx,
    td: &IrTypeDecl,
    type_ty: &Ty,
    fields: Option<&[IrFieldDecl]>,
    fn_names: &std::collections::HashSet<&str>,
    dirs: CodecDirs,
) -> Vec<IrFunction> {
    let mut out = Vec::new();
    let wants = |suffix: &str| {
        let derived = if suffix == "encode" { dirs.encode } else { dirs.decode };
        derived && !fn_names.contains(format!("{}.{}", td.name, suffix).as_str())
    };
    let mut workers = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let ctx_env = ctx.env;
    let mut strict_from = (0, 0);
    let mut strict_to = (0, 0);
    {
        let strict_types = |n: Sym| {
            let bare = n.as_str().rsplit('.').next().unwrap_or(n.as_str());
            [n, sym(bare)].iter().filter_map(|k| ctx_env.type_protocols.get(k)).flatten()
                .any(|p| crate::canonicalize::protocols::codec_directions(&[*p]).1)
        };
        let display_name = if ctx.test_file { almide_ir::declared_type_name(td.name.as_str()) } else { td.name.as_str() };
        let mut wk = CodecWk {
            vt: &mut ctx.var_table,
            type_name: td.name.as_str(),
            display_name,
            out: &mut workers,
            seen: &mut seen,
            strict_types: &strict_types,
        };
        match (fields, &td.kind) {
            (Some(fields), _) => {
                let holds_secret = fields.iter().any(|f| crate::secret_type::holds_secret(ctx_env, &f.ty));
                if wants("encode") && !holds_secret {
                    out.push(auto_derive_encode(&mut wk, type_ty, fields));
                }
                if wants("decode") {
                    out.push(auto_derive_decode(&mut wk, type_ty, fields));
                }
                strict_from = (out.len(), wk.out.len());
                if dirs.decode {
                    out.push(auto_derive_record_strict(&mut wk, fields));
                }
                if wants(crate::canonicalize::protocols::STRICT_DECODE_METHOD) {
                    out.push(auto_derive_decode_strict(&mut wk, type_ty));
                }
                strict_to = (out.len(), wk.out.len());
            }
            (None, IrTypeDeclKind::Variant { cases, .. }) => {
                if wants("encode") {
                    out.push(auto_derive_variant_encode(&mut wk, type_ty, cases));
                }
                if wants("decode") {
                    out.push(auto_derive_variant_decode(&mut wk, type_ty, cases));
                }
                strict_from = (out.len(), wk.out.len());
                if dirs.decode {
                    out.push(auto_derive_variant_strict(&mut wk, cases));
                }
                if wants(crate::canonicalize::protocols::STRICT_DECODE_METHOD) {
                    out.push(auto_derive_decode_strict(&mut wk, type_ty));
                }
                strict_to = (out.len(), wk.out.len());
            }
            (None, _) => {}
        }
    }
    let stamp = |f: &mut IrFunction| f.attrs.push(almide_lang::ast::Attribute { name: sym(almide_ir::ON_DEMAND_ATTR), args: vec![], span: None });
    out[strict_from.0..strict_to.0].iter_mut().for_each(stamp);
    workers[strict_from.1..strict_to.1].iter_mut().for_each(stamp);
    out.append(&mut workers);
    if !fn_names.contains(format!("__encode_list_{}", td.name).as_str()) {
        let no_encode = !dirs.encode || fields.is_some_and(|fs| fs.iter().any(|f| crate::secret_type::holds_secret(ctx_env, &f.ty)));
        let no_decode = !dirs.decode;
        let is_enc = |n: &str| n.starts_with("__encode_") || n.ends_with(".__list_enc_go");
        let is_dec = |n: &str| n.starts_with("__decode_") || n.ends_with(".__list_dec_go") || n.ends_with(".__list_dec_at");
        out.extend(derive_container_helpers(&mut ctx.var_table, &td.name, type_ty)
            .into_iter()
            .filter(|f| !(no_encode && is_enc(f.name.as_str()) || no_decode && is_dec(f.name.as_str()))));
    }
    out
}

fn auto_derive_repr(vt: &mut VarTable, type_name: &str, type_ty: &Ty, fields: &[IrFieldDecl]) -> IrFunction {
    let var = vt.alloc(sym("_v"), type_ty.clone(), Mutability::Let, None);

    let mut parts = vec![IrStringPart::Lit { value: format!("{} {{ ", declared_type_name(type_name)) }];
    for (i, f) in fields.iter().enumerate() {
        if i > 0 { parts.push(IrStringPart::Lit { value: ", ".to_string() }); }
        parts.push(IrStringPart::Lit { value: format!("{}: ", f.name) });
        let field_access = IrExpr {
            kind: IrExprKind::Member { object: Box::new(IrExpr { kind: IrExprKind::Var { id: var }, ty: type_ty.clone(), span: None, def_id: None }), field: f.name },
            ty: f.ty.clone(), span: None, def_id: None,
        };
        parts.push(IrStringPart::Expr { expr: field_access });
    }
    parts.push(IrStringPart::Lit { value: " }".to_string() });

    IrFunction {
        name: sym(&format!("{}.repr", type_name)),
        params: vec![IrParam { var, ty: type_ty.clone(), name: sym("_v"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] }],
        ret_ty: Ty::String,
        body: IrExpr { kind: IrExprKind::StringInterp { parts }, ty: Ty::String, span: None, def_id: None },
        is_effect: false, is_test: false,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![], visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0,
        def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: derived repr/eq worker, no params carry mut
    }
}

fn auto_derive_variant_repr(vt: &mut VarTable, type_name: &str, type_ty: &Ty) -> IrFunction {
    let var = vt.alloc(sym("_v"), type_ty.clone(), Mutability::Let, None);
    let parts = vec![IrStringPart::Expr {
        expr: IrExpr { kind: IrExprKind::Var { id: var }, ty: type_ty.clone(), span: None, def_id: None },
    }];
    IrFunction {
        name: sym(&format!("{}.repr", type_name)),
        params: vec![IrParam { var, ty: type_ty.clone(), name: sym("_v"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] }],
        ret_ty: Ty::String,
        body: IrExpr { kind: IrExprKind::StringInterp { parts }, ty: Ty::String, span: None, def_id: None },
        is_effect: false, is_test: false,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![], visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0,
        def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: derived repr/eq worker, no params carry mut
    }
}

fn auto_derive_variant_eq(vt: &mut VarTable, type_name: &str, type_ty: &Ty) -> IrFunction {
    let var_a = vt.alloc(sym("_a"), type_ty.clone(), Mutability::Let, None);
    let var_b = vt.alloc(sym("_b"), type_ty.clone(), Mutability::Let, None);

    let body = IrExpr {
        kind: IrExprKind::BinOp {
            op: BinOp::Eq,
            left: Box::new(IrExpr { kind: IrExprKind::Var { id: var_a }, ty: type_ty.clone(), span: None, def_id: None }),
            right: Box::new(IrExpr { kind: IrExprKind::Var { id: var_b }, ty: type_ty.clone(), span: None, def_id: None }),
        },
        ty: Ty::Bool,
        span: None, def_id: None,
    };

    IrFunction {
        name: sym(&format!("{}.eq", type_name)),
        params: vec![
            IrParam { var: var_a, ty: type_ty.clone(), name: sym("_a"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] },
            IrParam { var: var_b, ty: type_ty.clone(), name: sym("_b"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] },
        ],
        ret_ty: Ty::Bool,
        body,
        is_effect: false, is_test: false,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![], visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0,
        def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: derived repr/eq worker, no params carry mut
    }
}

fn auto_derive_eq(vt: &mut VarTable, type_name: &str, type_ty: &Ty, fields: &[IrFieldDecl]) -> IrFunction {
    let var_a = vt.alloc(sym("_a"), type_ty.clone(), Mutability::Let, None);
    let var_b = vt.alloc(sym("_b"), type_ty.clone(), Mutability::Let, None);

    let mk_var = |id: VarId, ty: &Ty| IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span: None, def_id: None };
    let mk_field = |var: VarId, field: Sym, ty: &Ty| IrExpr {
        kind: IrExprKind::Member { object: Box::new(mk_var(var, type_ty)), field },
        ty: ty.clone(), span: None, def_id: None,
    };

    let body = fields.iter()
        .map(|f| IrExpr {
            kind: IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(mk_field(var_a, f.name, &f.ty)), right: Box::new(mk_field(var_b, f.name, &f.ty)) },
            ty: Ty::Bool, span: None, def_id: None,
        })
        .reduce(|prev, cmp| IrExpr {
            kind: IrExprKind::BinOp { op: BinOp::And, left: Box::new(prev), right: Box::new(cmp) },
            ty: Ty::Bool, span: None, def_id: None,
        });

    IrFunction {
        name: sym(&format!("{}.eq", type_name)),
        params: vec![
            IrParam { var: var_a, ty: type_ty.clone(), name: sym("_a"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] },
            IrParam { var: var_b, ty: type_ty.clone(), name: sym("_b"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] },
        ],
        ret_ty: Ty::Bool,
        body: body.unwrap_or(IrExpr { kind: IrExprKind::LitBool { value: true }, ty: Ty::Bool, span: None, def_id: None }),
        is_effect: false, is_test: false,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![], visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0,
        def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: derived repr/eq worker, no params carry mut
    }
}
