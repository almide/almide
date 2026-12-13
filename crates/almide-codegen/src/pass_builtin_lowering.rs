use almide_ir::*;
use almide_lang::types::Ty;
use almide_base::Span;
use almide_base::intern::Sym;
use super::pass::{NanoPass, PassResult, Target};
use std::collections::HashMap;
use std::cell::RefCell;

thread_local! {
    static MODULE_METHOD_FNS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static DECODE_BY_REF: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
    static NEWTYPE_CTORS: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
}

fn collect_newtype_ctors(program: &IrProgram) -> std::collections::HashSet<String> {
    program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .filter(|td| matches!(td.visibility, IrVisibility::Mod | IrVisibility::Private))
        .filter(|td| matches!(&td.kind, IrTypeDeclKind::Alias { target } if !matches!(target, Ty::Fn { .. })))
        .filter(|td| td.name.as_str().contains('.'))
        .map(|td| td.name.as_str().to_string())
        .collect()
}

fn collect_decode_by_ref(program: &IrProgram) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    let mut add = |f: &IrFunction, origin: Option<&str>| {
        let by_ref = f.name.ends_with(".decode")
            && f.params.first().is_some_and(|p| matches!(p.borrow, ParamBorrow::Ref)
                && matches!(&p.ty, Ty::Named(n, _) if n.as_str() == "Value"));
        if !by_ref { return; }
        let name = f.name.as_str();
        set.insert(name.to_string());
        if let Some(bare) = origin.and_then(|o| name.strip_prefix(&format!("{}.", o))) {
            set.insert(bare.to_string());
        } else if let Some(o) = origin {
            set.insert(format!("{}.{}", o, name));
        }
        let segs: Vec<&str> = name.split('.').collect();
        if segs.len() > 2 {
            set.insert(format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]));
        }
    };
    for f in &program.functions {
        add(f, f.module_origin.as_deref());
    }
    for m in &program.modules {
        let ident = m.versioned_name
            .map(|v| almide_base::names::module_ident(v.as_str()))
            .unwrap_or_else(|| almide_base::names::module_ident(m.name.as_str()));
        for f in &m.functions {
            add(f, Some(&ident));
        }
    }
    set
}

fn codec_value_arg(arg: IrExpr, by_ref: bool) -> IrExpr {
    let bare = match arg.kind {
        IrExprKind::Borrow { expr, as_str: false, mutable: false } => *expr,
        kind => IrExpr { kind, ..arg },
    };
    if by_ref {
        let ty = bare.ty.clone();
        IrExpr { kind: IrExprKind::Borrow { expr: Box::new(bare), as_str: false, mutable: false }, ty, span: None, def_id: None }
    } else {
        bare
    }
}

fn collect_module_method_fns(program: &IrProgram) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let add = |map: &mut HashMap<String, String>, name: &str, origin: &str| {
        if !name.contains('.') {
            return;
        }
        let rest = almide_base::names::strip_module_path(name, origin);
        let base = rest.unwrap_or(name).replace('.', "_");
        let symbol = format!("almide_rt_{}_{}", origin, base);
        map.insert(name.to_string(), symbol.clone());
        if let Some(bare) = rest {
            map.insert(bare.to_string(), symbol.clone());
        } else {
            map.insert(format!("{}.{}", origin, name), symbol.clone());
        }
        let segs: Vec<&str> = name.split('.').collect();
        if segs.len() > 2 {
            let tail = format!("{}.{}", segs[segs.len() - 2], segs[segs.len() - 1]);
            map.entry(tail).or_insert(symbol);
        }
    };
    for f in &program.functions {
        if let Some(origin) = &f.module_origin {
            add(&mut map, f.name.as_str(), origin);
        }
    }
    for m in &program.modules {
        let ident = m.versioned_name
            .map(|v| almide_base::names::module_ident(v.as_str()))
            .unwrap_or_else(|| almide_base::names::module_ident(m.name.as_str()));
        for f in &m.functions {
            add(&mut map, f.name.as_str(), &ident);
        }
    }
    map
}

#[derive(Debug)]
pub struct BuiltinLoweringPass;

impl NanoPass for BuiltinLoweringPass {
    fn name(&self) -> &str { "BuiltinLowering" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn depends_on(&self) -> Vec<&'static str> { vec!["ResultPropagation"] }
    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let method_fns = collect_module_method_fns(&program);
        MODULE_METHOD_FNS.with(|c| *c.borrow_mut() = method_fns);
        let newtype_ctors = collect_newtype_ctors(&program);
        NEWTYPE_CTORS.with(|c| *c.borrow_mut() = newtype_ctors);
        let by_ref = collect_decode_by_ref(&program);
        DECODE_BY_REF.with(|c| *c.borrow_mut() = by_ref);
        for func in &mut program.functions {
            func.body = rewrite_expr(std::mem::take(&mut func.body));
        }
        for tl in &mut program.top_lets {
            tl.value = rewrite_expr(std::mem::take(&mut tl.value));
        }
        for module in &mut program.modules {
            for func in &mut module.functions {
                func.body = rewrite_expr(std::mem::take(&mut func.body));
            }
            for tl in &mut module.top_lets {
                tl.value = rewrite_expr(std::mem::take(&mut tl.value));
            }
        }
        PassResult { program, changed: true }
    }
}

fn rewrite_call_list_codec(name: Sym, args: Vec<IrExpr>, type_args: Vec<Ty>, ty: Ty, span: Option<Span>) -> IrExpr {
    let type_name = if name.starts_with("__encode_list_") {
        &name["__encode_list_".len()..]
    } else {
        &name["__decode_list_".len()..]
    };
    let primitives = ["string", "int", "float", "bool"];
    if primitives.contains(&type_name) {
        let mut args = args;
        if name.starts_with("__decode_list_")
            && let Some(v) = args.pop()
        {
            args.push(codec_value_arg(v, true));
        }
        IrExpr { kind: IrExprKind::Call {
            target: CallTarget::Named { name: format!("almide_rt_{}", name).into() },
            args, type_args,
        }, ty, span, def_id: None }
    } else {
        let is_encode = name.starts_with("__encode");
        let codec_op = if is_encode { "encode" } else { "decode" };
        let codec_method = format!("{}.{}", type_name, codec_op);
        let func_ref = MODULE_METHOD_FNS
            .with(|c| c.borrow().get(&codec_method).cloned())
            .unwrap_or_else(|| format!("{}_{}", type_name, codec_op));
        let elem_ty = Ty::Named(type_name.into(), Default::default());
        let value_ty = Ty::Named("Value".into(), Default::default());
        use almide_lang::types::constructor::TypeConstructorId;
        let fn_ref_ty = if is_encode {
            Ty::Fn { is_effect: false, params: vec![elem_ty], ret: Box::new(value_ty) }
        } else {
            Ty::Fn { is_effect: false, 
                params: vec![value_ty],
                ret: Box::new(Ty::Applied(
                    TypeConstructorId::Result,
                    vec![elem_ty, Ty::String].into(),
                )),
            }
        };
        let by_ref = !is_encode && DECODE_BY_REF.with(|c| c.borrow().contains(&codec_method));
        let mut new_args = args;
        if !is_encode
            && let Some(v) = new_args.pop()
        {
            new_args.push(codec_value_arg(v, by_ref));
        }
        new_args.push(IrExpr {
            kind: IrExprKind::FnRef { name: func_ref.into() },
            ty: fn_ref_ty,
            span: None, def_id: None,
        });
        let rt_func = if is_encode {
            "almide_rt_value_encode_list"
        } else if by_ref {
            "almide_rt_value_decode_list_ref"
        } else {
            "almide_rt_value_decode_list"
        };
        IrExpr { kind: IrExprKind::Call {
            target: CallTarget::Named { name: rt_func.into() },
            args: new_args, type_args,
        }, ty, span, def_id: None }
    }
}

fn rewrite_call_option_codec(name: Sym, type_name: String, args: Vec<IrExpr>, type_args: Vec<Ty>, ty: Ty, span: Option<Span>) -> IrExpr {
    let type_name = type_name.as_str();
    let is_encode = name.starts_with("__encode");
    let codec_op = if is_encode { "encode" } else { "decode" };
    let codec_method = format!("{}.{}", type_name, codec_op);
    let func_ref = MODULE_METHOD_FNS
        .with(|c| c.borrow().get(&codec_method).cloned())
        .unwrap_or_else(|| format!("{}_{}", type_name, codec_op));
    let elem_ty = Ty::Named(type_name.into(), Default::default());
    let value_ty = Ty::Named("Value".into(), Default::default());
    use almide_lang::types::constructor::TypeConstructorId;
    let fn_ref_ty = if is_encode {
        Ty::Fn { is_effect: false, params: vec![elem_ty], ret: Box::new(value_ty) }
    } else {
        Ty::Fn { is_effect: false, 
            params: vec![value_ty],
            ret: Box::new(Ty::Applied(TypeConstructorId::Result, vec![elem_ty, Ty::String].into())),
        }
    };
    let by_ref = !is_encode && DECODE_BY_REF.with(|c| c.borrow().contains(&codec_method));
    let mut new_args = args;
    if !is_encode && !new_args.is_empty() {
        let v = new_args.remove(0);
        new_args.insert(0, codec_value_arg(v, by_ref));
    }
    new_args.push(IrExpr {
        kind: IrExprKind::FnRef { name: func_ref.into() },
        ty: fn_ref_ty, span: None, def_id: None,
    });
    let rt_func = if is_encode {
        "almide_rt_value_option_encode"
    } else if by_ref {
        "almide_rt_value_decode_option_custom_ref"
    } else {
        "almide_rt_value_decode_option_custom"
    };
    IrExpr { kind: IrExprKind::Call {
        target: CallTarget::Named { name: rt_func.into() },
        args: new_args, type_args,
    }, ty, span, def_id: None }
}

fn rewrite_call_named(name: Sym, args: Vec<IrExpr>, type_args: Vec<Ty>, ty: Ty, span: Option<Span>) -> IrExpr {
    if matches!(
        name.as_str(),
        "assert" | "assert_eq" | "assert_ne" | "assert_some" | "panic" | "println" | "eprintln"
    ) {
        return rewrite_call_as_macro(name, args, ty, span);
    }
    rewrite_call_rename(name, args, type_args, ty, span)
}

fn macro_lit(value: &str) -> IrExpr {
    IrExpr { kind: IrExprKind::LitStr { value: value.into() }, ty: Ty::String, span: None, def_id: None }
}

fn assert_site(span: &Option<Span>) -> Option<String> {
    span.as_ref().map(|s| format!("at line {}", s.line))
}

fn rewrite_call_as_macro(name: Sym, args: Vec<IrExpr>, ty: Ty, span: Option<Span>) -> IrExpr {
    if name == "assert" || name == "assert_eq" || name == "assert_ne" {
        let site = assert_site(&span);
        if name == "assert" && args.len() == 2 {
            let cond = args[0].clone();
            let msg = args[1].clone();
            let fmt = match &site {
                Some(at) => macro_lit(&format!("{{}} ({at})")),
                None => macro_lit("{}"),
            };
            return IrExpr { kind: IrExprKind::RustMacro { name, args: vec![cond, fmt, msg] }, ty, span, def_id: None };
        }
        let mut args = args;
        if args.len() == 2 {
            let l_ty = args[0].ty.clone();
            let r_ty = args[1].ty.clone();
            coerce_macro_arg(&mut args[1], &l_ty);
            coerce_macro_arg(&mut args[0], &r_ty);
        }
        if let Some(at) = site {
            args.push(macro_lit("{}"));
            args.push(macro_lit(&at));
        }
        return IrExpr { kind: IrExprKind::RustMacro { name, args }, ty, span, def_id: None };
    }
    if name == "assert_some" {
        return IrExpr { kind: IrExprKind::RustMacro {
            name: "assert".into(),
            args: vec![IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Method {
                        object: Box::new(args.into_iter().next().unwrap_or(IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None })),
                        method: "is_some".into(),
                    },
                    args: vec![],
                    type_args: vec![],
                },
                ty: Ty::Bool, span: None, def_id: None,
            }],
        }, ty, span, def_id: None };
    }
    if name == "panic" {
        let mut macro_args = vec![IrExpr { kind: IrExprKind::LitStr { value: "{}".into() }, ty: Ty::String, span: None, def_id: None }];
        macro_args.extend(args);
        return IrExpr { kind: IrExprKind::RustMacro { name: "almide_panic".into(), args: macro_args }, ty, span, def_id: None };
    }
    if name == "println" || name == "eprintln" {
        let mut macro_args = vec![IrExpr { kind: IrExprKind::LitStr { value: "{}".into() }, ty: Ty::String, span: None, def_id: None }];
        macro_args.extend(args);
        let name = if name == "println" { Sym::from("almide_println") } else { Sym::from("almide_eprintln") };
        return IrExpr { kind: IrExprKind::RustMacro { name, args: macro_args }, ty, span, def_id: None };
    }
    unreachable!("rewrite_call_as_macro reached with a non-macro builtin: {}", name)
}

fn rewrite_call_rename(name: Sym, args: Vec<IrExpr>, type_args: Vec<Ty>, ty: Ty, span: Option<Span>) -> IrExpr {
    if name.starts_with("__encode_list_") || name.starts_with("__decode_list_") {
        return rewrite_call_list_codec(name, args, type_args, ty, span);
    }
    if name.starts_with("__encode_option_") || name.starts_with("__decode_option_") {
        let type_name = if name.starts_with("__encode_option_") {
            &name["__encode_option_".len()..]
        } else {
            &name["__decode_option_".len()..]
        };
        let primitives = ["string", "int", "float", "bool"];
        if !primitives.contains(&type_name) {
            return rewrite_call_option_codec(name, type_name.to_string(), args, type_args, ty, span);
        }
    }
    if name.starts_with("__encode_") || name.starts_with("__decode_") || name.starts_with("__err_at") {
        return IrExpr { kind: IrExprKind::Call {
            target: CallTarget::Named { name: format!("almide_rt_{}", name).into() },
            args, type_args,
        }, ty, span, def_id: None };
    }
    if name.contains('.') && NEWTYPE_CTORS.with(|c| c.borrow().contains(name.as_str())) {
        return IrExpr { kind: IrExprKind::Call { target: CallTarget::Named { name }, args, type_args }, ty, span, def_id: None };
    }
    if name.contains('.') {
        let flat = name.replace('.', "_");
        let resolved = MODULE_METHOD_FNS
            .with(|c| c.borrow().get(name.as_str()).cloned())
            .unwrap_or(flat);
        return IrExpr { kind: IrExprKind::Call {
            target: CallTarget::Named { name: resolved.into() },
            args, type_args,
        }, ty, span, def_id: None };
    }

    IrExpr { kind: IrExprKind::Call { target: CallTarget::Named { name }, args, type_args }, ty, span, def_id: None }
}

fn rewrite_call_method(object: Box<IrExpr>, method: Sym, args: Vec<IrExpr>, type_args: Vec<Ty>, ty: Ty, span: Option<Span>) -> IrExpr {
    let object = Box::new(rewrite_expr(*object));

    if method == "encode" || method == "decode"
        || method.ends_with(".encode") || method.ends_with(".decode")
    {
        let flat_method = method.replace('.', "_");
        let call_name: String = if method.contains('.') {
            flat_method
        } else {
            let type_name = match &object.ty {
                Ty::Named(n, _) => n.to_string(),
                Ty::Variant { name, .. } => name.to_string(),
                _ => "Unknown".to_string(),
            };
            format!("{}_{}", type_name, method)
        };
        let mut call_args = vec![*object];
        call_args.extend(args);
        return IrExpr { kind: IrExprKind::Call {
            target: CallTarget::Named { name: call_name.into() },
            args: call_args, type_args,
        }, ty, span, def_id: None };
    }

    if method.contains('.') {
        let dot_pos = method.find('.').unwrap();
        let module_head = &method.as_str()[..dot_pos];
        let is_bundled = almide_lang::stdlib_info::is_any_stdlib(module_head);
        let flat = method.replace('.', "_");
        let name = if is_bundled {
            format!("almide_rt_{}", flat)
        } else {
            flat
        };
        let mut call_args = vec![*object];
        call_args.extend(args);
        return IrExpr { kind: IrExprKind::Call {
            target: CallTarget::Named { name: name.into() },
            args: call_args, type_args,
        }, ty, span, def_id: None };
    }

    IrExpr { kind: IrExprKind::Call {
        target: CallTarget::Method { object, method },
        args, type_args,
    }, ty, span, def_id: None }
}

fn rewrite_expr(expr: IrExpr) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;
    match expr.kind {
        IrExprKind::Call { target, args, type_args } => {
            let args: Vec<IrExpr> = args.into_iter().map(rewrite_expr).collect();
            match target {
                CallTarget::Named { name } => rewrite_call_named(name, args, type_args, ty, span),
                CallTarget::Method { object, method } => {
                    rewrite_call_method(object, method, args, type_args, ty, span)
                }
                CallTarget::Computed { callee } => IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Computed { callee: Box::new(rewrite_expr(*callee)) },
                        args,
                        type_args,
                    },
                    ty,
                    span,
                    def_id: None,
                },
                target => IrExpr {
                    kind: IrExprKind::Call { target, args, type_args },
                    ty,
                    span,
                    def_id: None,
                },
            }
        }
        kind => IrExpr { kind, ty, span, def_id: None }
            .map_children(&mut |e| rewrite_expr(e)),
    }
}

fn coerce_macro_arg(arg: &mut IrExpr, peer_ty: &Ty) {
    let sized = matches!(
        peer_ty,
        Ty::Int8 | Ty::Int16 | Ty::Int32
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float32
    );
    if !sized { return; }
    match &mut arg.kind {
        IrExprKind::LitInt { .. } if arg.ty == Ty::Int => {
            arg.ty = peer_ty.clone();
        }
        IrExprKind::LitFloat { .. } if arg.ty == Ty::Float => {
            arg.ty = peer_ty.clone();
        }
        IrExprKind::UnOp { op: UnOp::NegInt, operand } => {
            if matches!(&operand.kind, IrExprKind::LitInt { .. }) && operand.ty == Ty::Int {
                operand.ty = peer_ty.clone();
                arg.ty = peer_ty.clone();
            }
        }
        _ => {}
    }
}

