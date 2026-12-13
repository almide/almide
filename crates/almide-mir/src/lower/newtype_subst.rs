fn subst(ty: &almide_lang::types::Ty, map: &std::collections::HashMap<String, almide_lang::types::Ty>) -> almide_lang::types::Ty {
    use almide_lang::types::Ty;
    match ty {
        Ty::Named(name, args) => subst_named(name, args, map),
        Ty::Applied(id, args) => {
            Ty::Applied(id.clone(), args.iter().map(|a| subst(a, map)).collect())
        }
        Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|a| subst(a, map)).collect()),
        Ty::Union(ts) => Ty::Union(ts.iter().map(|a| subst(a, map)).collect()),
        Ty::Record { fields } => Ty::Record { fields: subst_ty_fields(fields, map) },
        Ty::OpenRecord { fields } => Ty::OpenRecord { fields: subst_ty_fields(fields, map) },
        Ty::Fn { is_effect: _, params, ret } => Ty::Fn { is_effect: false, 
            params: params.iter().map(|a| subst(a, map)).collect(),
            ret: Box::new(subst(ret, map)),
        },
        Ty::Variant { name, cases } => subst_variant(*name, cases, map),
        Ty::ConstParam { name, ty } => {
            Ty::ConstParam { name: *name, ty: Box::new(subst(ty, map)) }
        }
        Ty::ConstValue { ty, value } => {
            Ty::ConstValue { ty: Box::new(subst(ty, map)), value: *value }
        }
        _ => ty.clone(),
    }
}

fn subst_named(
    name: &almide_lang::intern::Sym,
    args: &[almide_lang::types::Ty],
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
) -> almide_lang::types::Ty {
    use almide_lang::types::Ty;
    if args.is_empty() {
        if let Some(t) = map.get(name.as_str()) {
            return t.clone();
        }
    }
    Ty::Named(*name, args.iter().map(|a| subst(a, map)).collect())
}

fn subst_ty_fields(
    fields: &[(almide_lang::intern::Sym, almide_lang::types::Ty)],
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
) -> Vec<(almide_lang::intern::Sym, almide_lang::types::Ty)> {
    fields.iter().map(|(n, t)| (*n, subst(t, map))).collect()
}

fn subst_variant(
    name: almide_lang::intern::Sym,
    cases: &[almide_lang::types::VariantCase],
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
) -> almide_lang::types::Ty {
    use almide_lang::types::Ty;
    Ty::Variant {
        name,
        cases: cases.iter().map(|c| subst_variant_case(c, map)).collect(),
    }
}

fn subst_variant_case(
    c: &almide_lang::types::VariantCase,
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
) -> almide_lang::types::VariantCase {
    use almide_lang::types::VariantPayload;
    almide_lang::types::VariantCase {
        name: c.name,
        payload: match &c.payload {
            VariantPayload::Unit => VariantPayload::Unit,
            VariantPayload::Tuple(ts) => {
                VariantPayload::Tuple(ts.iter().map(|a| subst(a, map)).collect())
            }
            VariantPayload::Record(fs) => VariantPayload::Record(subst_ty_fields(fs, map)),
        },
    }
}

fn erase_newtypes_in_type_decls(
    type_decls: &mut [almide_ir::IrTypeDecl],
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
) {
    for td in type_decls.iter_mut() {
        erase_newtypes_in_one_type_decl(td, map);
    }
}

fn erase_newtypes_in_one_type_decl(
    td: &mut almide_ir::IrTypeDecl,
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
) {
    match &mut td.kind {
        almide_ir::IrTypeDeclKind::Record { fields } => {
            for f in fields.iter_mut() {
                f.ty = subst(&f.ty, map);
            }
        }
        almide_ir::IrTypeDeclKind::Variant { cases, .. } => {
            for c in cases.iter_mut() {
                erase_newtypes_in_variant_case(c, map);
            }
        }
        almide_ir::IrTypeDeclKind::Alias { .. } => {}
    }
}

fn erase_newtypes_in_variant_case(
    c: &mut almide_ir::IrVariantDecl,
    map: &std::collections::HashMap<String, almide_lang::types::Ty>,
) {
    match &mut c.kind {
        almide_ir::IrVariantKind::Unit => {}
        almide_ir::IrVariantKind::Tuple { fields } => {
            for t in fields.iter_mut() {
                *t = subst(t, map);
            }
        }
        almide_ir::IrVariantKind::Record { fields } => {
            for f in fields.iter_mut() {
                f.ty = subst(&f.ty, map);
            }
        }
    }
}
