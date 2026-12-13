fn c_export(f: &IrFunction) -> Option<&almide_lang::ast::ExportAttr> {
    f.export_attrs.iter().find(|a| a.target.as_str() == "c")
}

pub(crate) fn is_c_export(f: &IrFunction) -> bool {
    c_export(f).is_some()
}

fn export_scalar(ty: &Ty, param: bool) -> Option<CAbi> {
    let abi = if param { c_export_param_abi(ty) } else { c_export_return_abi(ty) }?;
    let adapted = scalar_host_type(ty).is_some() || *ty == Ty::RawPtr || (!param && *ty == Ty::Unit);
    (adapted && matches!(abi.conv, CConv::Same | CConv::BoolAsI32)).then_some(abi)
}

pub(crate) fn check_exports(ir: &IrProgram) -> Result<(), LowerError> {
    for f in ir.functions.iter().chain(ir.modules.iter().flat_map(|m| &m.functions)).filter(|f| is_c_export(f)) {
        let refuse = |what: String| LowerError::at(
            f.body.span,
            format!("native: @export(c) fn `{}`: {what} is outside the scalar C rows the native rungs adapt", f.name),
        );
        if let Some(p) = f.params.iter().find(|p| p.is_mut || (export_scalar(&p.ty, true).is_none() && !is_region(&p.ty))) {
            return Err(refuse(format!("parameter `{}: {}`", p.name, p.ty.display())));
        }
        if export_scalar(&f.ret_ty, false).is_none() {
            return Err(refuse(format!("return type `{}`", f.ret_ty.display())));
        }
    }
    Ok(())
}

pub(crate) fn render_exports(ir: &IrProgram, sigs: &NativeSigs, mir: &[MirFunction]) -> Result<String, LowerError> {
    let mut out = String::new();
    for f in &ir.functions {
        if let Some(attr) = c_export(f) {
            let owned: Vec<bool> = match mir.iter().find(|m| m.name == f.name.as_str()) {
                Some(m) => m.params.iter().map(|p| m.owned_params.contains(&p.value) || m.inout_params.contains(&p.value)).collect(),
                None => vec![false; f.params.len()],
            };
            out.push_str(&export_adapter(f, attr.symbol.as_str(), sigs, &owned)?);
        }
    }
    Ok(out)
}

fn export_adapter(f: &IrFunction, symbol: &str, sigs: &NativeSigs, owned: &[bool]) -> Result<String, LowerError> {
    let unrendered = || wall(format!("native: @export(c) fn `{}` has no rendered scalar signature", f.name));
    let (kinds, result) = sigs.get(f.name.as_str()).filter(|(k, _)| k.len() == f.params.len()).ok_or_else(unrendered)?;
    let mut c_params = Vec::new();
    let mut args = Vec::new();
    let mut lends = String::new();
    let mut ends = String::new();
    for (j, (p, kind)) in f.params.iter().zip(kinds).enumerate() {
        if is_region(&p.ty) {
            let writable = export_out_params(f).iter().any(|o| o == p.name.as_str());
            let (record, block) = lent_export_region(j, *kind, writable, owned.get(j).copied().unwrap_or(false))?;
            c_params.push(format!("a{j}: {}, a{j}_len: usize", if writable { "*mut u8" } else { "*const u8" }));
            lends.push_str(&format!("    let {block} = almide_rt_ffi_block_lend(a{j} as *const u8, a{j}_len);\n"));
            args.push(record);
            ends.push_str(&format!("    almide_rt_ffi_block_lent_end(&{block}, a{j} as *mut u8, {writable}, {symbol:?}, {:?});\n", p.name.as_str()));
            continue;
        }
        let abi = export_scalar(&p.ty, true).ok_or_else(unrendered)?;
        c_params.push(format!("a{j}: {}", abi.c_ty));
        let host = if abi.conv == CConv::BoolAsI32 { format!("(a{j} != 0)") } else { format!("a{j}") };
        args.push(match kind.narrow_rust() {
            Some(rust) if rust == abi.c_ty => host,
            Some(_) => return Err(unrendered()),
            None => convert(&format!("&{host}"), &p.ty, crate::render_native_closure::owned_nty(*kind), false, 0)?,
        });
    }
    let abi = export_scalar(&f.ret_ty, false).ok_or_else(unrendered)?;
    let value = export_value(f, *result)?;
    let returned = if abi.conv == CConv::BoolAsI32 { "__almide_host as i32" } else { "__almide_host" };
    let name = crate::render_native::mangle(f.name.as_str());
    Ok(format!(
        "#[export_name = {symbol:?}]\npub extern \"C\" fn __c_{name}({}) -> {} {{\n{lends}    let __almide_ret = {name}({});\n{ends}    let __almide_host = {value};\n    {returned}\n}}\n",
        c_params.join(", "), abi.c_ty, args.join(", "),
    ))
}

fn export_value(f: &IrFunction, result: Option<NativeSigKind>) -> Result<String, LowerError> {
    let Some(sig) = result else { return Ok("__almide_ret".to_string()) };
    if sig.narrow_rust().is_some() {
        return Ok("__almide_ret".to_string());
    }
    let kind = crate::render_native_closure::owned_nty(sig);
    let carrier = matches!(kind, NTy::Res | NTy::ResStr)
        || matches!(kind, NTy::Rec(i) if crate::render_native_rec::result_payloads(i).is_some());
    if !(f.is_effect && carrier) {
        return convert("&__almide_ret", &f.ret_ty, kind, true, 0);
    }
    let lifted = Ty::result(f.ret_ty.clone(), Ty::String);
    let host = convert("&__almide_ret", &lifted, kind, true, 0)?;
    Ok(format!(
        "match {host} {{ Ok(__almide_v) => __almide_v, Err(__almide_e) => {{ eprintln!(\"{{}}\", __almide_e); almide_host_exit(1) }} }}"
    ))
}

fn is_region(ty: &Ty) -> bool {
    almide_lang::types::extern_abi::is_region(ty)
}

fn export_out_params(f: &IrFunction) -> Vec<String> {
    use almide_lang::ast::AttrValue;
    f.attrs.iter()
        .filter(|a| a.name.as_str() == almide_lang::stdlib_info::REGION_ATTR)
        .flat_map(|a| a.args.iter())
        .filter(|a| a.name.is_some_and(|n| n.as_str() == "out"))
        .filter_map(|a| match &a.value { AttrValue::Ident { name } => Some(name.as_str().to_string()), _ => None })
        .collect()
}

fn lent_export_region(j: usize, kind: NativeSigKind, writable: bool, owned: bool) -> Result<(String, String), LowerError> {
    let (NTy::Rec(i) | NTy::RecRef(i)) = crate::render_native_closure::owned_nty(kind) else {
        return Err(wall(format!("native: an @export(c) Region parameter must be the ffi record, not {kind:?}")));
    };
    let (base, off, len) = lent_region(NTy::Rec(i))?;
    let (_, fields) = crate::render_native_rec::record_fields(i)
        .ok_or_else(|| wall("native: an @export(c) Region parameter must be the ffi record"))?;
    let w = fields.iter().position(|(n, t)| n == "writable" && matches!(t, NTy::Bool | NTy::I64))
        .ok_or_else(|| wall("native: an @export(c) Region parameter must be the ffi record"))?;
    let writable_value = if fields[w].1 == NTy::Bool { writable.to_string() } else { i64::from(writable).to_string() };
    let block = format!("__almide_lent{j}");
    let mut values = Vec::new();
    for (k, (_, t)) in fields.iter().enumerate() {
        values.push(match k {
            k if k == base => format!("f{k}: {block}.clone()"),
            k if k == off => format!("f{k}: 0"),
            k if k == len => format!("f{k}: i64::try_from(a{j}_len).unwrap_or(i64::MAX)"),
            k if k == w => format!("f{k}: {writable_value}"),
            k if crate::render_native_rec::has_default(*t) => format!("f{k}: Default::default()"),
            _ => return Err(wall("native: an @export(c) Region parameter's ffi record has a field with no default")),
        });
    }
    let record = format!("{} {{ {} }}", crate::render_native_rec::struct_name(i), values.join(", "));
    Ok((if owned { record } else { format!("&{record}") }, block))
}
