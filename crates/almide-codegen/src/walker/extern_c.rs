use almide_ir::annotations::HostFaceParam;

fn render_native_call(ctx: &RenderContext, func: &IrFunction, attr: &almide_lang::ast::ExternAttr, emit_name: &str) -> String {
    use types::render_type;
    let mod_name = attr.module.as_str();
    let fn_name = attr.function.as_str();
    let params: Vec<String> = func.params.iter()
        .map(|p| format!("{}: {}", p.name, extern_rust_param_type(ctx, p)))
        .collect();
    let mut before = String::new();
    let mut after = String::new();
    let args: Vec<String> = func.params.iter().map(|p| extern_rust_arg(p, &mut before, &mut after)).collect();
    let ret = render_type(ctx, &func.ret_ty);
    let call = format!("{}::{}({})", mod_name, fn_name, args.join(", "));
    let result = if matches!(func.ret_ty, Ty::Bytes) {
        "AlmideRcCow::from(AlmideList::<u8>::from(__almide_r))".to_string()
    } else if extern_rust_is_rc_cow(&func.ret_ty) {
        "__almide_r.into()".to_string()
    } else if extern_rust_host_differs(&func.ret_ty) {
        extern_rust_str_conv("&__almide_r", &func.ret_ty, false, 0)
    } else {
        "__almide_r".to_string()
    };
    let body = if before.is_empty() && after.is_empty() && result == "__almide_r" {
        format!("    {call}")
    } else {
        format!("{before}    let __almide_r = {call};\n{after}    {result}")
    };
    format!("fn {}({}) -> {} {{\n{}\n}}", emit_name, params.join(", "), ret, body)
}

fn extern_rust_has_str(ty: &Ty) -> bool {
    use almide_lang::types::TypeConstructorId as C;
    match ty {
        Ty::String => true,
        Ty::Applied(C::List | C::Set | C::Option | C::Result | C::Map, args) => args.iter().any(extern_rust_has_str),
        Ty::Tuple(elems) => elems.iter().any(extern_rust_has_str),
        _ => false,
    }
}

pub(super) fn extern_rust_host_differs(ty: &Ty) -> bool {
    use almide_lang::types::TypeConstructorId as C;
    match ty {
        Ty::String | Ty::Bytes | Ty::Applied(C::List, _) => true,
        Ty::Applied(C::Set | C::Option | C::Result | C::Map, args) => args.iter().any(extern_rust_host_differs),
        Ty::Tuple(elems) => elems.iter().any(extern_rust_host_differs),
        _ => false,
    }
}

fn extern_rust_str_conv(e: &str, ty: &Ty, to_host: bool, depth: usize) -> String {
    use almide_lang::types::TypeConstructorId as C;
    if !extern_rust_host_differs(ty) {
        return format!("({e}).clone()");
    }
    let x = format!("__x{depth}");
    let y = format!("__y{depth}");
    let inner = |e: &str, ty: &Ty| extern_rust_str_conv(e, ty, to_host, depth + 1);
    match ty {
        Ty::String if to_host => format!("({e}).to_string()"),
        Ty::String => format!("AlmideString::from(({e}).as_str())"),
        Ty::Bytes if to_host => format!("({e}).as_slice().to_vec()"),
        Ty::Bytes => format!("AlmideRcCow::from(AlmideList::<u8>::from(({e}).as_slice()))"),
        Ty::Applied(C::List, args) => format!("({e}).iter().map(|{x}| {}).collect::<{}<_>>()", inner(&x, &args[0]), if to_host { "Vec" } else { "AlmideList" }),
        Ty::Applied(C::Set, args) => format!("({e}).iter().map(|{x}| {}).collect::<AlmideSet<_>>()", inner(&x, &args[0])),
        Ty::Applied(C::Option, args) => format!("({e}).as_ref().map(|{x}| {})", inner(&x, &args[0])),
        Ty::Applied(C::Result, args) => format!(
            "match {e} {{ Ok({x}) => Ok({}), Err({x}) => Err({}) }}",
            inner(&x, &args[0]),
            inner(&x, &args[1])
        ),
        Ty::Applied(C::Map, args) => format!(
            "({e}).iter().map(|({x}, {y})| ({}, {})).collect::<AlmideMap<_, _>>()",
            inner(&x, &args[0]),
            inner(&y, &args[1])
        ),
        Ty::Tuple(elems) => {
            let parts: Vec<String> = elems.iter().enumerate().map(|(i, t)| inner(&format!("&{x}.{i}"), t)).collect();
            format!("{{ let {x} = {e}; ({},) }}", parts.join(", "))
        }
        _ => format!("({e}).clone()"),
    }
}

fn extern_rust_is_rc_cow(ty: &Ty) -> bool {
    use almide_lang::types::TypeConstructorId;
    matches!(ty, Ty::Bytes | Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _))
}

fn render_extern_c(ctx: &RenderContext, func: &IrFunction, attr: &almide_lang::ast::ExternAttr, emit_name: &str) -> String {
    use types::render_type;
    use almide_lang::types::extern_abi::{c_param_abi, c_return_abi, CConv};
    let lib = attr.module.as_str();
    let c_func = attr.function.as_str();
    let refuse = |what: String| format!(
        "compile_error!(\"@extern(c) fn `{}`: {what} has no C representation (E090)\");", func.name
    );

    let mut c_params = Vec::new();
    let mut wrapper_params = Vec::new();
    let mut prelude = String::new();
    let mut call_args = Vec::new();
    for p in &func.params {
        let name = p.name.as_str();
        let Some(abi) = c_param_abi(&p.ty) else {
            return refuse(format!("parameter `{name}: {}`", p.ty.display()));
        };
        if abi.conv == CConv::Region {
            c_params.push(format!("{name}: *mut u8, {name}_len: usize"));
            wrapper_params.push(format!("{name}: {}", render_type(ctx, &p.ty)));
            call_args.push(format!("{name}.base.wrapping_add({name}.off.max(0) as usize), {name}.len.max(0) as usize"));
            continue;
        }
        c_params.push(format!("{name}: {}", abi.c_ty));
        let (wrapper_ty, arg) = match abi.conv {
            CConv::Same => (render_type(ctx, &p.ty), name.to_string()),
            CConv::BoolAsI32 => (render_type(ctx, &p.ty), format!("if {name} {{ 1 }} else {{ 0 }}")),
            CConv::CString => {
                let c = format!("__{name}_cstr");
                prelude.push_str(&format!(
                    "    let {c} = std::ffi::CString::new({name}.split('\\0').next().unwrap_or_default()).unwrap_or_default();\n"
                ));
                ("&str".to_string(), format!("{c}.as_ptr() as *const u8"))
            }
            CConv::Region => unreachable!("a Region parameter is rendered above"),
        };
        wrapper_params.push(format!("{name}: {wrapper_ty}"));
        call_args.push(arg);
    }
    let Some(ret) = c_return_abi(&func.ret_ty) else {
        return refuse(format!("return type `{}`", func.ret_ty.display()));
    };
    let call = format!("{c_func}({})", call_args.join(", "));
    let mut extra_decls = String::new();
    let mut epilogue = String::new();
    let body = match ret.conv {
        CConv::BoolAsI32 => format!("{call} != 0"),
        CConv::Same | CConv::CString => call,
        CConv::Region => {
            let Some((len, release)) = region_clause(func) else {
                return refuse("a Region return without `@region(len = …, release = \"…\")`".to_string());
            };
            extra_decls = format!(" fn {release}(p: *mut u8);");
            epilogue = render_foreign_region(&render_type(ctx, &func.ret_ty), &len, &release);
            call
        }
    };
    let link = match lib {
        "c" | "m" => format!("#[cfg_attr(not(windows), link(name = \"{lib}\"))]"),
        _ => format!("#[link(name = \"{lib}\")]"),
    };
    let (bind, end) = if epilogue.is_empty() { ("", "") } else { ("let __almide_p: *mut u8 = ", ";") };
    // SAFETY: (of the emitted call) the program's own `@extern(c)` declaration
    // states the foreign signature, which no compiler can check against the C
    // side: it is trusted, and --profile critical refuses the declaration
    // itself (E100, #4008). The glue adds nothing beyond it: every argument is a value of the
    // declared C type (a CString kept alive in the wrapper for the call; a
    // Region's base + off and len, bounds-checked by the Region itself).
    let ret_value = format!("    {bind}unsafe {{ {body} }}{end}\n{epilogue}");
    format!(
        "{link}\nextern \"C\" {{ fn {c_func}({}) -> {};{extra_decls} }}\n\
         pub fn {emit_name}({}) -> {} {{\n{prelude}{ret_value}}}",
        c_params.join(", "), ret.c_ty, wrapper_params.join(", "), render_type(ctx, &func.ret_ty),
    )
}

fn region_clause(func: &IrFunction) -> Option<(String, String)> {
    use almide_lang::ast::AttrValue;
    let attr = func.attrs.iter().find(|a| a.name.as_str() == almide_lang::stdlib_info::REGION_ATTR)?;
    let arg = |key: &str| attr.args.iter().find(|a| a.name.is_some_and(|n| n.as_str() == key)).map(|a| &a.value);
    let len = match arg("len")? {
        AttrValue::Int { value } => format!("{value}i64"),
        AttrValue::Ident { name } => {
            func.params.iter().find(|p| p.name == *name)?;
            format!("({} as i64)", name.as_str())
        }
        _ => return None,
    };
    let release = match arg("release")? {
        AttrValue::String { value } => value.clone(),
        _ => return None,
    };
    Some((len, release))
}

fn render_foreign_region(region_ty: &str, len: &str, release: &str) -> String {
    let n = format!("    let __almide_n: i64 = if __almide_p.is_null() {{ 0 }} else {{ {len}.max(0) }};\n");
    // SAFETY: (of the emitted release) the guard runs this once, on the last
    // drop, with the pointer the foreign call returned — the contract the
    // program's `@region(release = …)` declares (ADR-0031 D6).
    let release_call = format!("|__almide_q: *mut u8| unsafe {{ {release}(__almide_q) }}");
    let keep = format!("almide_rt_ffi_release_guard(__almide_p, {release_call})");
    format!(
        "{n}    {region_ty} {{ owner: AlmideList::<u8>::new().into(), base: __almide_p, off: 0, len: __almide_n, writable: false, keep: {keep} }}\n"
    )
}

fn render_export_c(ctx: &RenderContext, func: &IrFunction, attr: &almide_lang::ast::ExportAttr) -> String {
    use almide_lang::types::{Ty, TypeConstructorId};
    use almide_lang::types::extern_abi::{c_export_param_abi, c_export_return_abi, CConv};

    let symbol = attr.symbol.as_str();
    let fn_name = func.name.as_str();
    let refuse = |what: String| format!(
        "compile_error!(\"@export(c) fn `{fn_name}`: {what} has no C representation (E090)\");"
    );

    let mut clean_func = func.clone();
    clean_func.export_attrs.clear();
    let almide_fn = render_function(ctx, &clean_func);

    let outs = export_c_out_params(func);
    let mut c_params = Vec::new();
    let mut call_args = Vec::new();
    let mut lends = String::new();
    let mut ends = String::new();

    for p in &func.params {
        let name = p.name.as_str();
        let Some(abi) = c_export_param_abi(&p.ty) else {
            return refuse(format!("parameter `{name}: {}`", p.ty.display()));
        };
        match abi.conv {
            CConv::Region => {
                let writable = outs.iter().any(|o| o == name);
                let ptr = if writable { "*mut u8" } else { "*const u8" };
                c_params.push(format!("{name}: {ptr}, {name}_len: usize"));
                let lent = format!("__almide_lent_{name}");
                lends.push_str(&format!("    let {lent} = {};\n", render_lent_region(&render_type(ctx, &p.ty), name, writable)));
                call_args.push(c_export_region_arg(p, &lent));
                ends.push_str(&format!("    almide_rt_ffi_lent_end(&{lent}.keep, \"{symbol}\", \"{name}\");\n"));
            }
            CConv::Same => {
                c_params.push(format!("{name}: {}", abi.c_ty));
                call_args.push(name.to_string());
            }
            CConv::BoolAsI32 => {
                c_params.push(format!("{name}: {}", abi.c_ty));
                call_args.push(format!("{name} != 0"));
            }
            CConv::CString => unreachable!("c_export_param_abi has no CString row"),
        }
    }

    let declared_ret = match &func.ret_ty {
        Ty::Applied(TypeConstructorId::Result, args) if func.is_effect && !args.is_empty() => &args[0],
        t => t,
    };
    let Some(ret) = c_export_return_abi(declared_ret) else {
        return refuse(format!("return type `{}`", declared_ret.display()));
    };
    let c_ret = ret.c_ty;
    let ret_value = match ret.conv {
        CConv::Same => "__almide_ret".to_string(),
        CConv::BoolAsI32 => "if __almide_ret { 1 } else { 0 }".to_string(),
        CConv::Region | CConv::CString => unreachable!("c_export_return_abi has no Region or CString row"),
    };

    let c_params_str = c_params.join(", ");
    let call = format!("{fn_name}({})", call_args.join(", "));
    let value = if func.is_effect {
        format!("match {call} {{ Ok(__almide_v) => __almide_v, Err(__almide_e) => {{ eprintln!(\"{{}}\", __almide_e); std::process::exit(1) }} }}")
    } else {
        call
    };

    let wrapper = format!(
        "#[export_name = \"{symbol}\"]\npub extern \"C\" fn __c_{fn_name}({c_params_str}) -> {c_ret} {{\n{lends}    let __almide_ret = {value};\n{ends}    {ret_value}\n}}",
    );

    format!("{}\n\n{}", almide_fn, wrapper)
}

fn export_c_out_params(func: &IrFunction) -> Vec<String> {
    use almide_lang::ast::AttrValue;
    func.attrs
        .iter()
        .filter(|a| a.name.as_str() == almide_lang::stdlib_info::REGION_ATTR)
        .flat_map(|a| a.args.iter())
        .filter(|a| a.name.is_some_and(|n| n.as_str() == "out"))
        .filter_map(|a| match &a.value {
            AttrValue::Ident { name } => Some(name.as_str().to_string()),
            _ => None,
        })
        .collect()
}

fn render_lent_region(region_ty: &str, name: &str, writable: bool) -> String {
    format!(
        "{region_ty} {{ owner: AlmideList::<u8>::new().into(), base: {name} as *mut u8, off: 0, \
         len: if {name}.is_null() {{ 0 }} else {{ i64::try_from({name}_len).unwrap_or(i64::MAX) }}, \
         writable: {writable}, keep: almide_rt_ffi_lent_keep() }}"
    )
}

fn callback_host_differs(ty: &Ty) -> bool {
    crate::pass_host_faces::host_spelling_differs(ty)
}

fn callback_host_type(ctx: &RenderContext, ty: &Ty) -> String {
    use almide_lang::types::TypeConstructorId as C;
    if !callback_host_differs(ty) {
        return types::render_type(ctx, ty);
    }
    let h = |t: &Ty| callback_host_type(ctx, t);
    match ty {
        Ty::Bytes => "AlmideRcCow<Vec<u8>>".to_string(),
        Ty::Applied(C::List, a) => format!("Vec<{}>", h(&a[0])),
        Ty::Applied(C::Set, a) => format!("AlmideSet<{}>", h(&a[0])),
        Ty::Applied(C::Option, a) => format!("Option<{}>", h(&a[0])),
        Ty::Applied(C::Result, a) => format!("Result<{}, {}>", h(&a[0]), h(&a[1])),
        Ty::Applied(C::Map, a) => format!("AlmideMap<{}, {}>", h(&a[0]), h(&a[1])),
        Ty::Tuple(elems) if elems.len() == 1 => format!("({},)", h(&elems[0])),
        Ty::Tuple(elems) => format!("({})", elems.iter().map(h).collect::<Vec<_>>().join(", ")),
        _ => types::render_type(ctx, ty),
    }
}

fn callback_face_conv(e: &str, ty: &Ty, to_host: bool, depth: usize) -> String {
    use almide_lang::types::TypeConstructorId as C;
    if !callback_host_differs(ty) {
        return format!("({e}).clone()");
    }
    let x = format!("__x{depth}");
    let y = format!("__y{depth}");
    let inner = |e: &str, ty: &Ty| callback_face_conv(e, ty, to_host, depth + 1);
    match ty {
        Ty::Bytes if to_host => format!("AlmideRcCow::from(({e})[..].to_vec())"),
        Ty::Bytes => format!("AlmideRcCow::from(AlmideList::<u8>::from(&({e})[..]))"),
        Ty::Applied(C::List, a) => format!("({e}).iter().map(|{x}| {}).collect::<{}<_>>()", inner(&x, &a[0]), if to_host { "Vec" } else { "AlmideList" }),
        Ty::Applied(C::Set, a) => format!("({e}).iter().map(|{x}| {}).collect::<AlmideSet<_>>()", inner(&x, &a[0])),
        Ty::Applied(C::Option, a) => format!("({e}).as_ref().map(|{x}| {})", inner(&x, &a[0])),
        Ty::Applied(C::Result, a) => format!("match {e} {{ Ok({x}) => Ok({}), Err({x}) => Err({}) }}", inner(&x, &a[0]), inner(&x, &a[1])),
        Ty::Applied(C::Map, a) => format!("({e}).iter().map(|({x}, {y})| ({}, {})).collect::<AlmideMap<_, _>>()", inner(&x, &a[0]), inner(&y, &a[1])),
        Ty::Tuple(elems) => {
            let parts: Vec<String> = elems.iter().enumerate().map(|(i, t)| inner(&format!("&{x}.{i}"), t)).collect();
            format!("{{ let {x} = {e}; ({},) }}", parts.join(", "))
        }
        _ => format!("({e}).clone()"),
    }
}

fn callback_face_ret(f: &IrFunction) -> Ty {
    if f.is_effect && f.ret_ty.result_ok_ty().is_none() { Ty::result(f.ret_ty.clone(), Ty::String) } else { f.ret_ty.clone() }
}

fn callback_face_applies(ctx: &RenderContext, f: &IrFunction) -> bool {
    let user_module = f.module_origin.as_deref().is_some_and(|o| !almide_lang::stdlib_info::is_any_stdlib(o));
    let plain = !f.is_test && f.extern_attrs.is_empty() && matches!(f.visibility, IrVisibility::Public)
        && f.generics.as_ref().is_none_or(|g| g.is_empty()) && f.ret_ty != Ty::Never;
    let crosses = |p: &IrParam| host_face_param(ctx, p) != HostFaceParam::Direct;
    user_module && plain && (f.params.iter().any(crosses) || callback_host_differs(&callback_face_ret(f)))
}

fn host_face_param(ctx: &RenderContext, p: &IrParam) -> HostFaceParam {
    *ctx.ann.host_face_params.get(&p.var).expect("HostFacePass publishes every fn param's host-face conversion")
}

fn render_callback_face(ctx: &RenderContext, f: &IrFunction, public: &str, inner: &str) -> String {
    use almide_lang::types::TypeConstructorId as C;
    let fn_ctx = fn_render_context(ctx, f);
    let (mut params, mut args, mut before, mut after) = (Vec::new(), Vec::new(), String::new(), String::new());
    for p in &f.params {
        let name = fn_ctx.param_ident(p);
        let mode = host_face_param(ctx, p);
        if mode == HostFaceParam::Direct {
            params.push(format!("{name}: {}", fn_param_type_str(&fn_ctx, p)));
            args.push(name);
            continue;
        }
        let host = callback_host_type(ctx, &p.ty);
        let local = format!("__almide_arg_{name}");
        match (mode, &p.ty) {
            (HostFaceParam::OwnList, _) => {
                params.push(format!("{name}: {host}"));
                args.push(format!("AlmideList::from({name})"));
            }
            (HostFaceParam::OwnCopy, _) => {
                params.push(format!("{name}: {host}"));
                args.push(callback_face_conv(&format!("&{name}"), &p.ty, false, 0));
            }
            (HostFaceParam::MutCopyBack, _) => {
                params.push(format!("{name}: &mut {host}"));
                before.push_str(&format!("    let mut {local} = {};\n", callback_face_conv(&format!("&*{name}"), &p.ty, false, 0)));
                after.push_str(&format!("    *{name} = {};\n", callback_face_conv(&format!("&{local}"), &p.ty, true, 0)));
                args.push(format!("&mut {local}"));
            }
            (HostFaceParam::SliceCopy, Ty::Applied(_, a)) => {
                params.push(format!("{name}: &[{}]", callback_host_type(ctx, &a[0])));
                before.push_str(&format!("    let {local}: AlmideList<_> = {name}.iter().map(|__x0| {}).collect();\n", callback_face_conv("__x0", &a[0], false, 1)));
                args.push(format!("&{local}[..]"));
            }
            _ => {
                params.push(format!("{name}: &{host}"));
                args.push(format!("&{}", callback_face_conv(&name, &p.ty, false, 0)));
            }
        }
    }
    let ret_ty = callback_face_ret(f);
    let ret = callback_host_type(ctx, &ret_ty);
    let result = match &ret_ty {
        Ty::Applied(C::List, a) if !callback_host_differs(&a[0]) => "Vec::from(__almide_r)".to_string(),
        t if callback_host_differs(t) => callback_face_conv("&__almide_r", t, true, 0),
        _ => "__almide_r".to_string(),
    };
    format!("pub fn {public}({}) -> {ret} {{\n{before}    let __almide_r = {inner}({});\n{after}    {result}\n}}", params.join(", "), args.join(", "))
}

fn rename_ident(text: &str, from: &str, to: &str) -> String {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(from) {
        let (head, tail) = rest.split_at(at);
        let whole = !head.chars().next_back().is_some_and(ident) && !tail[from.len()..].chars().next().is_some_and(ident)
            && !(out.chars().next_back().is_some_and(ident) && head.is_empty());
        out.push_str(head);
        out.push_str(if whole { to } else { from });
        rest = &tail[from.len()..];
    }
    out.push_str(rest);
    out
}

fn render_callback_faces(ctx: &RenderContext, program: &IrProgram, parts: &mut Vec<String>) {
    let faces: Vec<(String, String, &IrFunction)> = program.functions.iter()
        .filter(|f| callback_face_applies(ctx, f))
        .map(|f| {
            let public = module_fn_symbol(f.name.as_str(), f.module_origin.as_deref().unwrap_or_default());
            (format!("almd_{public}"), public, f)
        })
        .collect();
    if faces.is_empty() {
        return;
    }
    for part in parts.iter_mut() {
        for (inner, public, _) in &faces {
            if part.contains(public.as_str()) {
                *part = rename_ident(part, public, inner);
            }
        }
    }
    for (inner, public, f) in &faces {
        parts.push(render_callback_face(ctx, f, public, inner));
    }
}
