use almide_ir::*;
use crate::types::{Ty, TypeConstructorId};
use almide_base::intern::sym;

pub(super) fn auto_derive_encode(wk: &mut CodecWk, type_ty: &Ty, fields: &[IrFieldDecl]) -> IrFunction {
    let type_name = wk.type_name.to_string();
    let var = wk.vt.alloc(sym("_v"), type_ty.clone(), Mutability::Let, None);
    let value_ty = Ty::Named(sym("Value"), Default::default());

    let entries: Vec<(String, Ty, IrExpr)> = fields.iter()
        .filter(|f| crate::attr_vocab::codec_field_use(&f.attrs).encoded)
        .map(|f| {
        let field_access = IrExpr {
            kind: IrExprKind::Member {
                object: Box::new(IrExpr { kind: IrExprKind::Var { id: var }, ty: type_ty.clone(), span: None, def_id: None }),
                field: f.name,
            },
            ty: f.ty.clone(), span: None, def_id: None,
        };
        (f.alias.map(|a| a.to_string()).unwrap_or_else(|| f.name.to_string()), f.ty.clone(), field_access)
    }).collect();
    let pairs_list = build_object_arg(wk, &entries, &value_ty);

    let body = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: sym("value"), func: sym("object"), def_id: None },
            args: vec![pairs_list],
            type_args: vec![],
        },
        ty: value_ty.clone(), span: None, def_id: None,
    };

    IrFunction {
        name: sym(&format!("{}.encode", type_name)),
        params: vec![IrParam { var, ty: type_ty.clone(), name: sym("_v"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] }],
        ret_ty: value_ty,
        body,
        is_effect: false, is_test: false,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![], visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0,
        def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: derived codec worker, no params carry mut
    }
}

pub(super) fn build_object_arg(wk: &mut CodecWk, entries: &[(String, Ty, IrExpr)], value_ty: &Ty) -> IrExpr {
    let pair_ty = Ty::Tuple(vec![Ty::String, value_ty.clone()].into());
    let chunk_ty = Ty::list(pair_ty.clone());
    let mk_pair = |key: &str, val: IrExpr| IrExpr {
        kind: IrExprKind::Tuple { elements: vec![
            IrExpr { kind: IrExprKind::LitStr { value: key.to_string() }, ty: Ty::String, span: None, def_id: None },
            val,
        ]},
        ty: pair_ty.clone(), span: None, def_id: None,
    };

    let mut chunks: Vec<IrExpr> = vec![];
    let mut static_pairs: Vec<IrExpr> = vec![];
    for (key, field_ty, access) in entries {
        if field_ty.is_option() {
            if !static_pairs.is_empty() {
                chunks.push(IrExpr { kind: IrExprKind::List { elements: std::mem::take(&mut static_pairs) }, ty: chunk_ty.clone(), span: None, def_id: None });
            }
            let inner_ty = field_ty.inner().cloned().unwrap_or_else(|| field_ty.clone());
            let x = wk.vt.alloc(sym("_x"), inner_ty.clone(), Mutability::Let, None);
            let x_expr = IrExpr { kind: IrExprKind::Var { id: x }, ty: inner_ty.clone(), span: None, def_id: None };
            let enc_inner = enc_value_expr(wk, x_expr, &inner_ty, value_ty);
            let some_arm = IrMatchArm {
                pattern: IrPattern::Some { inner: Box::new(IrPattern::Bind { var: x, ty: inner_ty.clone() }) },
                guard: None,
                body: IrExpr {
                    kind: IrExprKind::List { elements: vec![mk_pair(key, enc_inner)] },
                    ty: chunk_ty.clone(), span: None, def_id: None,
                },
            };
            let none_arm = IrMatchArm {
                pattern: IrPattern::None,
                guard: None,
                body: IrExpr { kind: IrExprKind::List { elements: vec![] }, ty: chunk_ty.clone(), span: None, def_id: None },
            };
            chunks.push(IrExpr {
                kind: IrExprKind::Match { subject: Box::new(access.clone()), arms: vec![some_arm, none_arm] },
                ty: chunk_ty.clone(), span: None, def_id: None,
            });
        } else {
            let enc = enc_value_expr(wk, access.clone(), field_ty, value_ty);
            static_pairs.push(mk_pair(key, enc));
        }
    }
    if !static_pairs.is_empty() || chunks.is_empty() {
        chunks.push(IrExpr { kind: IrExprKind::List { elements: static_pairs }, ty: chunk_ty.clone(), span: None, def_id: None });
    }

    chunks
        .into_iter()
        .reduce(|acc, chunk| IrExpr {
            kind: IrExprKind::BinOp { op: BinOp::ConcatList, left: Box::new(acc), right: Box::new(chunk) },
            ty: chunk_ty.clone(), span: None, def_id: None,
        })
        .expect("chunks is never empty")
}

fn option_codec_fn(op: &str, inner: &Ty) -> String {
    match inner {
        Ty::Named(name, _) => format!("__{}_option_{}", op, name),
        _ => format!("__{}_option_{}", op, decode_func_suffix(inner)),
    }
}

fn is_value_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Named(name, _) if name.as_str() == "Value")
}

fn encode_field_value(field_expr: &IrExpr, field_ty: &Ty, value_ty: &Ty) -> IrExpr {
    if is_value_ty(field_ty) {
        return field_expr.clone();
    }
    let (module, func) = match field_ty {
        Ty::String => ("value", "string"),
        Ty::Int => ("value", "int"),
        Ty::Float => ("value", "float"),
        Ty::Bool => ("value", "bool"),
        Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => {
            let inner = &args[0];
            return IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Named { name: sym(&option_codec_fn("encode", inner)) },
                    args: vec![field_expr.clone()],
                    type_args: vec![],
                },
                ty: value_ty.clone(), span: None, def_id: None,
            };
        }
        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
            let inner = &args[0];
            if is_value_ty(inner) {
                return IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Module { module: sym("value"), func: sym("array"), def_id: None },
                        args: vec![field_expr.clone()],
                        type_args: vec![],
                    },
                    ty: value_ty.clone(), span: None, def_id: None,
                };
            }
            let func_name = if let Ty::Named(name, _) = inner {
                format!("__encode_list_{}", name)
            } else {
                format!("__encode_list_{}", decode_func_suffix(inner))
            };
            return IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Named { name: sym(&func_name) },
                    args: vec![field_expr.clone()],
                    type_args: vec![],
                },
                ty: value_ty.clone(), span: None, def_id: None,
            };
        }
        _ => {
            if let Ty::Named(name, _) = field_ty {
                return IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Named { name: sym(&format!("{}.encode", name)) },
                        args: vec![field_expr.clone()],
                        type_args: vec![],
                    },
                    ty: value_ty.clone(), span: None, def_id: None,
                };
            }
            ("value", "string")
        }
    };
    IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: sym(module), func: sym(func), def_id: None },
            args: vec![field_expr.clone()],
            type_args: vec![],
        },
        ty: value_ty.clone(), span: None, def_id: None,
    }
}

fn list_elem_suffix(elem: &Ty) -> String {
    if let Ty::Named(name, _) = elem { name.to_string() } else { decode_func_suffix(elem).to_string() }
}

fn is_container_ty(ty: &Ty) -> bool {
    matches!(ty,
        Ty::Applied(TypeConstructorId::Option, a) | Ty::Applied(TypeConstructorId::List, a)
        if a.len() == 1)
}

fn ty_mangle(ty: &Ty) -> String {
    match ty {
        Ty::Int => "int".into(),
        Ty::Float => "float".into(),
        Ty::Bool => "bool".into(),
        Ty::String => "string".into(),
        Ty::Named(n, _) => n.to_string(),
        Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => format!("opt_{}", ty_mangle(&a[0])),
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => format!("list_{}", ty_mangle(&a[0])),
        _ => "value".into(),
    }
}

pub(super) struct CodecWk<'a> {
    pub vt: &'a mut VarTable,
    pub type_name: &'a str,
    /// The type's name in a decode error message.
    pub display_name: &'a str,
    pub out: &'a mut Vec<IrFunction>,
    pub seen: &'a mut std::collections::HashSet<String>,
    /// Does the named type derive `Decode` — so it has a `T.__strict`
    /// walk the strict decode of an enclosing type enters (C-436)?
    pub strict_types: &'a dyn Fn(almide_base::intern::Sym) -> bool,
}

fn e_(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}
fn call_named_(name: &str, args: Vec<IrExpr>, ty: Ty) -> IrExpr {
    e_(IrExprKind::Call { target: CallTarget::Named { name: sym(name) }, args, type_args: vec![] }, ty)
}
fn call_mod_(m: &str, f: &str, args: Vec<IrExpr>, ty: Ty) -> IrExpr {
    e_(IrExprKind::Call { target: CallTarget::Module { module: sym(m), func: sym(f), def_id: None }, args, type_args: vec![] }, ty)
}
fn mk_worker_fn(name: &str, params: Vec<(VarId, &str, Ty)>, ret_ty: Ty, body: IrExpr) -> IrFunction {
    IrFunction {
        name: sym(name),
        params: params.into_iter().map(|(var, n, ty)| IrParam {
            var, ty, name: sym(n), borrow: ParamBorrow::Own, is_mut: false,
            open_record: None, default: None, attrs: vec![],
        }).collect(),
        ret_ty, body,
        is_effect: false, is_test: false,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![], visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0, def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: derived codec worker, no params carry mut
    }
}

fn enc_value_expr(wk: &mut CodecWk, expr: IrExpr, ty: &Ty, value_ty: &Ty) -> IrExpr {
    match ty {
        Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => {
            let inner = a[0].clone();
            if is_container_ty(&inner) || is_value_ty(&inner) {
                let x = wk.vt.alloc(sym("_x"), inner.clone(), Mutability::Let, None);
                let x_expr = e_(IrExprKind::Var { id: x }, inner.clone());
                let enc_inner = enc_value_expr(wk, x_expr, &inner, value_ty);
                e_(IrExprKind::Match {
                    subject: Box::new(expr),
                    arms: vec![
                        IrMatchArm {
                            pattern: IrPattern::Some { inner: Box::new(IrPattern::Bind { var: x, ty: inner }) },
                            guard: None, body: enc_inner,
                        },
                        IrMatchArm {
                            pattern: IrPattern::None, guard: None,
                            body: call_mod_("value", "null", vec![], value_ty.clone()),
                        },
                    ],
                }, value_ty.clone())
            } else {
                encode_field_value(&expr, ty, value_ty)
            }
        }
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && is_container_ty(&a[0]) => {
            let name = enc_list_worker(wk, ty, &a[0], value_ty);
            call_named_(&name, vec![expr], value_ty.clone())
        }
        _ => encode_field_value(&expr, ty, value_ty),
    }
}

fn enc_list_worker(wk: &mut CodecWk, list_ty: &Ty, elem: &Ty, value_ty: &Ty) -> String {
    let name = format!("{}.__enc_{}", wk.type_name, ty_mangle(list_ty));
    if !wk.seen.insert(name.clone()) {
        return name;
    }
    let go_name = format!("{}_go", name);
    let list_v = Ty::list(value_ty.clone());

    let xs_a = wk.vt.alloc(sym("_xs"), list_ty.clone(), Mutability::Let, None);
    let entry = mk_worker_fn(&name, vec![(xs_a, "_xs", list_ty.clone())], value_ty.clone(),
        call_named_(&go_name, vec![
            e_(IrExprKind::Var { id: xs_a }, list_ty.clone()),
            e_(IrExprKind::LitInt { value: 0 }, Ty::Int),
            e_(IrExprKind::List { elements: vec![] }, list_v.clone()),
        ], value_ty.clone()));

    let xs = wk.vt.alloc(sym("_xs"), list_ty.clone(), Mutability::Let, None);
    let i = wk.vt.alloc(sym("_i"), Ty::Int, Mutability::Let, None);
    let acc = wk.vt.alloc(sym("_acc"), list_v.clone(), Mutability::Let, None);
    let elem_expr = e_(IrExprKind::IndexAccess {
        object: Box::new(e_(IrExprKind::Var { id: xs }, list_ty.clone())),
        index: Box::new(e_(IrExprKind::Var { id: i }, Ty::Int)),
    }, elem.clone());
    let enc_elem = enc_value_expr(wk, elem_expr, elem, value_ty);
    let appended = e_(IrExprKind::BinOp {
        op: BinOp::ConcatList,
        left: Box::new(e_(IrExprKind::Var { id: acc }, list_v.clone())),
        right: Box::new(e_(IrExprKind::List { elements: vec![enc_elem] }, list_v.clone())),
    }, list_v.clone());
    let cond = e_(IrExprKind::BinOp {
        op: BinOp::Lt,
        left: Box::new(e_(IrExprKind::Var { id: i }, Ty::Int)),
        right: Box::new(call_mod_("list", "len", vec![e_(IrExprKind::Var { id: xs }, list_ty.clone())], Ty::Int)),
    }, Ty::Bool);
    let next_i = e_(IrExprKind::BinOp {
        op: BinOp::AddInt,
        left: Box::new(e_(IrExprKind::Var { id: i }, Ty::Int)),
        right: Box::new(e_(IrExprKind::LitInt { value: 1 }, Ty::Int)),
    }, Ty::Int);
    let go = mk_worker_fn(&go_name,
        vec![(xs, "_xs", list_ty.clone()), (i, "_i", Ty::Int), (acc, "_acc", list_v.clone())],
        value_ty.clone(),
        e_(IrExprKind::If {
            cond: Box::new(cond),
            then: Box::new(call_named_(&go_name, vec![
                e_(IrExprKind::Var { id: xs }, list_ty.clone()), next_i, appended,
            ], value_ty.clone())),
            else_: Box::new(call_mod_("value", "array", vec![e_(IrExprKind::Var { id: acc }, list_v)], value_ty.clone())),
        }, value_ty.clone()));

    wk.out.push(entry);
    wk.out.push(go);
    name
}

fn dec_result_expr(wk: &mut CodecWk, expr: IrExpr, ty: &Ty, value_ty: &Ty) -> IrExpr {
    let res_ty = Ty::result(ty.clone(), Ty::String);
    match ty {
        Ty::String => call_mod_("value", "as_string", vec![expr], res_ty),
        Ty::Int => call_mod_("value", "as_int", vec![expr], res_ty),
        Ty::Float => call_mod_("value", "as_float", vec![expr], res_ty),
        Ty::Bool => call_mod_("value", "as_bool", vec![expr], res_ty),
        _ if is_value_ty(ty) => e_(IrExprKind::ResultOk { expr: Box::new(expr) }, res_ty),
        Ty::Named(name, _) => call_named_(&format!("{}.decode", name), vec![expr], res_ty),
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => {
            let elem = &a[0];
            if is_value_ty(elem) {
                call_mod_("value", "as_array", vec![expr], res_ty)
            } else if is_container_ty(elem) {
                let name = dec_list_worker(wk, ty, elem, value_ty);
                call_named_(&name, vec![expr], res_ty)
            } else {
                call_named_(&format!("__decode_list_{}", list_elem_suffix(elem)), vec![expr], res_ty)
            }
        }
        Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => {
            let name = dec_opt_elem_worker(wk, &a[0], value_ty);
            call_named_(&name, vec![expr], res_ty)
        }
        _ => call_mod_("value", "as_string", vec![expr], res_ty),
    }
}

fn wrap_err_at(wk: &mut CodecWk, res: IrExpr, ok_ty: &Ty, seg: &str) -> IrExpr {
    let worker = err_at_worker(wk, ok_ty);
    let res_ty = Ty::result(ok_ty.clone(), Ty::String);
    call_named_(&worker, vec![
        res,
        e_(IrExprKind::LitStr { value: seg.to_string() }, Ty::String),
    ], res_ty)
}

fn err_at_index_worker(wk: &mut CodecWk, ok_ty: &Ty) -> String {
    let name = format!("{}.__erratidx_{}", wk.type_name, ty_mangle(ok_ty));
    if !wk.seen.insert(name.clone()) {
        return name;
    }
    let res_ty = Ty::result(ok_ty.clone(), Ty::String);
    let r = wk.vt.alloc(sym("_r"), res_ty.clone(), Mutability::Let, None);
    let iv = wk.vt.alloc(sym("_i"), Ty::Int, Mutability::Let, None);
    let ev = wk.vt.alloc(sym("_we"), Ty::String, Mutability::Let, None);
    let body = e_(IrExprKind::Match {
        subject: Box::new(e_(IrExprKind::Var { id: r }, res_ty.clone())),
        arms: vec![
            IrMatchArm {
                pattern: IrPattern::Ok { inner: Box::new(IrPattern::Wildcard) },
                guard: None,
                body: e_(IrExprKind::Var { id: r }, res_ty.clone()),
            },
            IrMatchArm {
                pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: ev, ty: Ty::String }) },
                guard: None,
                body: e_(IrExprKind::ResultErr { expr: Box::new(call_named_("__err_at_index", vec![
                    e_(IrExprKind::Var { id: ev }, Ty::String),
                    e_(IrExprKind::Var { id: iv }, Ty::Int),
                ], Ty::String)) }, res_ty.clone()),
            },
        ],
    }, res_ty.clone());
    let f = mk_worker_fn(&name, vec![(r, "_r", res_ty.clone()), (iv, "_i", Ty::Int)], res_ty, body);
    wk.out.push(f);
    name
}

fn err_at_worker(wk: &mut CodecWk, ok_ty: &Ty) -> String {
    let name = format!("{}.__erratw_{}", wk.type_name, ty_mangle(ok_ty));
    if !wk.seen.insert(name.clone()) {
        return name;
    }
    let res_ty = Ty::result(ok_ty.clone(), Ty::String);
    let r = wk.vt.alloc(sym("_r"), res_ty.clone(), Mutability::Let, None);
    let seg = wk.vt.alloc(sym("_seg"), Ty::String, Mutability::Let, None);
    let ev = wk.vt.alloc(sym("_we"), Ty::String, Mutability::Let, None);
    let body = e_(IrExprKind::Match {
        subject: Box::new(e_(IrExprKind::Var { id: r }, res_ty.clone())),
        arms: vec![
            IrMatchArm {
                pattern: IrPattern::Ok { inner: Box::new(IrPattern::Wildcard) },
                guard: None,
                body: e_(IrExprKind::Var { id: r }, res_ty.clone()),
            },
            IrMatchArm {
                pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: ev, ty: Ty::String }) },
                guard: None,
                body: e_(IrExprKind::ResultErr { expr: Box::new(call_named_("__err_at", vec![
                    e_(IrExprKind::Var { id: ev }, Ty::String),
                    e_(IrExprKind::Var { id: seg }, Ty::String),
                ], Ty::String)) }, res_ty.clone()),
            },
        ],
    }, res_ty.clone());
    let f = mk_worker_fn(&name, vec![(r, "_r", res_ty.clone()), (seg, "_seg", Ty::String)], res_ty, body);
    wk.out.push(f);
    name
}

fn wrap_try_err_at(wk: &mut CodecWk, expr: IrExpr, ok_ty: &Ty, seg: &str) -> IrExpr {
    if let IrExprKind::Try { expr: inner } = expr.kind {
        let wrapped = wrap_err_at(wk, *inner, ok_ty, seg);
        return e_(IrExprKind::Try { expr: Box::new(wrapped) }, ok_ty.clone());
    }
    IrExpr { kind: expr.kind, ..expr }
}

fn dec_field_expr(wk: &mut CodecWk, get_expr: IrExpr, ty: &Ty, value_ty: &Ty, seg: &str) -> IrExpr {
    if let Ty::Applied(TypeConstructorId::List, a) = ty
        && a.len() == 1
        && is_container_ty(&a[0])
    {
        let call = dec_result_expr(wk, get_expr, ty, value_ty);
        let wrapped = wrap_err_at(wk, call, ty, seg);
        return e_(IrExprKind::Try { expr: Box::new(wrapped) }, ty.clone());
    }
    let plain = decode_field_value(get_expr, ty, value_ty);
    wrap_try_err_at(wk, plain, ty, seg)
}

fn dec_list_worker(wk: &mut CodecWk, list_ty: &Ty, elem: &Ty, value_ty: &Ty) -> String {
    let name = format!("{}.__dec_{}", wk.type_name, ty_mangle(list_ty));
    if !wk.seen.insert(name.clone()) {
        return name;
    }
    let go_name = format!("{}_go", name);
    let list_v = Ty::list(value_ty.clone());
    let res_ty = Ty::result(list_ty.clone(), Ty::String);

    let v = wk.vt.alloc(sym("_v"), value_ty.clone(), Mutability::Let, None);
    let items_e = wk.vt.alloc(sym("_items"), list_v.clone(), Mutability::Let, None);
    let err_e = wk.vt.alloc(sym("_e"), Ty::String, Mutability::Let, None);
    let entry = mk_worker_fn(&name, vec![(v, "_v", value_ty.clone())], res_ty.clone(),
        e_(IrExprKind::Match {
            subject: Box::new(call_mod_("value", "as_array",
                vec![e_(IrExprKind::Var { id: v }, value_ty.clone())],
                Ty::result(list_v.clone(), Ty::String))),
            arms: vec![
                IrMatchArm {
                    pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: items_e, ty: list_v.clone() }) },
                    guard: None,
                    body: call_named_(&go_name, vec![
                        e_(IrExprKind::Var { id: items_e }, list_v.clone()),
                        e_(IrExprKind::LitInt { value: 0 }, Ty::Int),
                        e_(IrExprKind::List { elements: vec![] }, list_ty.clone()),
                    ], res_ty.clone()),
                },
                IrMatchArm {
                    pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: err_e, ty: Ty::String }) },
                    guard: None,
                    body: e_(IrExprKind::ResultErr { expr: Box::new(e_(IrExprKind::Var { id: err_e }, Ty::String)) }, res_ty.clone()),
                },
            ],
        }, res_ty.clone()));

    let items = wk.vt.alloc(sym("_items"), list_v.clone(), Mutability::Let, None);
    let i = wk.vt.alloc(sym("_i"), Ty::Int, Mutability::Let, None);
    let acc = wk.vt.alloc(sym("_acc"), list_ty.clone(), Mutability::Let, None);
    let x = wk.vt.alloc(sym("_x"), elem.clone(), Mutability::Let, None);
    let elem_expr = e_(IrExprKind::IndexAccess {
        object: Box::new(e_(IrExprKind::Var { id: items }, list_v.clone())),
        index: Box::new(e_(IrExprKind::Var { id: i }, Ty::Int)),
    }, value_ty.clone());
    let dec_elem = dec_result_expr(wk, elem_expr, elem, value_ty);
    let idx_worker = err_at_index_worker(wk, elem);
    let dec_elem = call_named_(&idx_worker, vec![
        dec_elem,
        e_(IrExprKind::Var { id: i }, Ty::Int),
    ], Ty::result(elem.clone(), Ty::String));
    let bind_x = IrStmt {
        kind: IrStmtKind::Bind {
            var: x, mutability: Mutability::Let, ty: elem.clone(),
            value: e_(IrExprKind::Try { expr: Box::new(dec_elem) }, elem.clone()),
        },
        span: None,
    };
    let appended = e_(IrExprKind::BinOp {
        op: BinOp::ConcatList,
        left: Box::new(e_(IrExprKind::Var { id: acc }, list_ty.clone())),
        right: Box::new(e_(IrExprKind::List { elements: vec![e_(IrExprKind::Var { id: x }, elem.clone())] }, list_ty.clone())),
    }, list_ty.clone());
    let cond = e_(IrExprKind::BinOp {
        op: BinOp::Lt,
        left: Box::new(e_(IrExprKind::Var { id: i }, Ty::Int)),
        right: Box::new(call_mod_("list", "len", vec![e_(IrExprKind::Var { id: items }, list_v.clone())], Ty::Int)),
    }, Ty::Bool);
    let next_i = e_(IrExprKind::BinOp {
        op: BinOp::AddInt,
        left: Box::new(e_(IrExprKind::Var { id: i }, Ty::Int)),
        right: Box::new(e_(IrExprKind::LitInt { value: 1 }, Ty::Int)),
    }, Ty::Int);
    let go = mk_worker_fn(&go_name,
        vec![(items, "_items", list_v), (i, "_i", Ty::Int), (acc, "_acc", list_ty.clone())],
        res_ty.clone(),
        e_(IrExprKind::If {
            cond: Box::new(cond),
            then: Box::new(e_(IrExprKind::Block {
                stmts: vec![bind_x],
                expr: Some(Box::new(call_named_(&go_name, vec![
                    e_(IrExprKind::Var { id: items }, Ty::list(value_ty.clone())), next_i, appended,
                ], res_ty.clone()))),
            }, res_ty.clone())),
            else_: Box::new(e_(IrExprKind::ResultOk {
                expr: Box::new(e_(IrExprKind::Var { id: acc }, list_ty.clone())),
            }, res_ty.clone())),
        }, res_ty.clone()));

    wk.out.push(entry);
    wk.out.push(go);
    name
}

fn dec_opt_elem_worker(wk: &mut CodecWk, inner: &Ty, value_ty: &Ty) -> String {
    let name = format!("{}.__dec_opt_elem_{}", wk.type_name, ty_mangle(inner));
    if !wk.seen.insert(name.clone()) {
        return name;
    }
    let opt_ty = Ty::option(inner.clone());
    let res_ty = Ty::result(opt_ty.clone(), Ty::String);
    let ev = wk.vt.alloc(sym("_e"), value_ty.clone(), Mutability::Let, None);
    let x = wk.vt.alloc(sym("_x"), inner.clone(), Mutability::Let, None);
    let er = wk.vt.alloc(sym("_er"), Ty::String, Mutability::Let, None);
    let is_null = e_(IrExprKind::BinOp {
        op: BinOp::Eq,
        left: Box::new(e_(IrExprKind::Var { id: ev }, value_ty.clone())),
        right: Box::new(call_mod_("value", "null", vec![], value_ty.clone())),
    }, Ty::Bool);
    let dec_inner = dec_result_expr(wk, e_(IrExprKind::Var { id: ev }, value_ty.clone()), inner, value_ty);
    let body = e_(IrExprKind::If {
        cond: Box::new(is_null),
        then: Box::new(e_(IrExprKind::ResultOk {
            expr: Box::new(e_(IrExprKind::OptionNone, opt_ty.clone())),
        }, res_ty.clone())),
        else_: Box::new(e_(IrExprKind::Match {
            subject: Box::new(dec_inner),
            arms: vec![
                IrMatchArm {
                    pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: x, ty: inner.clone() }) },
                    guard: None,
                    body: e_(IrExprKind::ResultOk {
                        expr: Box::new(e_(IrExprKind::OptionSome {
                            expr: Box::new(e_(IrExprKind::Var { id: x }, inner.clone())),
                        }, opt_ty.clone())),
                    }, res_ty.clone()),
                },
                IrMatchArm {
                    pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: er, ty: Ty::String }) },
                    guard: None,
                    body: e_(IrExprKind::ResultErr {
                        expr: Box::new(e_(IrExprKind::Var { id: er }, Ty::String)),
                    }, res_ty.clone()),
                },
            ],
        }, res_ty.clone())),
    }, res_ty.clone());
    wk.out.push(mk_worker_fn(&name, vec![(ev, "_e", value_ty.clone())], res_ty, body));
    name
}

fn opt_field_dec_worker(wk: &mut CodecWk, inner: &Ty, value_ty: &Ty) -> String {
    let name = format!("{}.__opt_dec_{}", wk.type_name, ty_mangle(inner));
    if !wk.seen.insert(name.clone()) {
        return name;
    }
    let opt_ty = Ty::option(inner.clone());
    let res_ty = Ty::result(opt_ty.clone(), Ty::String);
    let v = wk.vt.alloc(sym("_v"), value_ty.clone(), Mutability::Let, None);
    let key = wk.vt.alloc(sym("_key"), Ty::String, Mutability::Let, None);
    let fv = wk.vt.alloc(sym("_fv"), value_ty.clone(), Mutability::Let, None);
    let x = wk.vt.alloc(sym("_x"), inner.clone(), Mutability::Let, None);
    let er = wk.vt.alloc(sym("_er"), Ty::String, Mutability::Let, None);
    let ok_none = || e_(IrExprKind::ResultOk {
        expr: Box::new(e_(IrExprKind::OptionNone, opt_ty.clone())),
    }, res_ty.clone());
    let is_null = e_(IrExprKind::BinOp {
        op: BinOp::Eq,
        left: Box::new(e_(IrExprKind::Var { id: fv }, value_ty.clone())),
        right: Box::new(call_mod_("value", "null", vec![], value_ty.clone())),
    }, Ty::Bool);
    let dec_inner = dec_result_expr(wk, e_(IrExprKind::Var { id: fv }, value_ty.clone()), inner, value_ty);
    let present = e_(IrExprKind::If {
        cond: Box::new(is_null),
        then: Box::new(ok_none()),
        else_: Box::new(e_(IrExprKind::Match {
            subject: Box::new(dec_inner),
            arms: vec![
                IrMatchArm {
                    pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: x, ty: inner.clone() }) },
                    guard: None,
                    body: e_(IrExprKind::ResultOk {
                        expr: Box::new(e_(IrExprKind::OptionSome {
                            expr: Box::new(e_(IrExprKind::Var { id: x }, inner.clone())),
                        }, opt_ty.clone())),
                    }, res_ty.clone()),
                },
                IrMatchArm {
                    pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: er, ty: Ty::String }) },
                    guard: None,
                    body: e_(IrExprKind::ResultErr {
                        expr: Box::new(e_(IrExprKind::Var { id: er }, Ty::String)),
                    }, res_ty.clone()),
                },
            ],
        }, res_ty.clone())),
    }, res_ty.clone());
    let body = e_(IrExprKind::Match {
        subject: Box::new(call_mod_("value", "__field", vec![
            e_(IrExprKind::Var { id: v }, value_ty.clone()),
            e_(IrExprKind::Var { id: key }, Ty::String),
        ], Ty::result(value_ty.clone(), Ty::String))),
        arms: vec![
            IrMatchArm {
                pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: fv, ty: value_ty.clone() }) },
                guard: None, body: present,
            },
            IrMatchArm {
                pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) },
                guard: None, body: ok_none(),
            },
        ],
    }, res_ty.clone());
    wk.out.push(mk_worker_fn(&name,
        vec![(v, "_v", value_ty.clone()), (key, "_key", Ty::String)], res_ty, body));
    name
}

pub(super) fn decode_option_field_inline(wk: &mut CodecWk, payload: IrExpr, key: &str, inner_ty: &Ty, value_ty: &Ty) -> Option<IrExpr> {
    if is_container_ty(inner_ty) {
        let opt_ty = Ty::option(inner_ty.clone());
        let name = opt_field_dec_worker(wk, inner_ty, value_ty);
        return Some(e_(IrExprKind::Try { expr: Box::new(call_named_(&name, vec![
            payload,
            e_(IrExprKind::LitStr { value: key.to_string() }, Ty::String),
        ], Ty::result(opt_ty.clone(), Ty::String))) }, opt_ty));
    }
    if !is_value_ty(inner_ty) {
        return None;
    }
    let opt_ty = Ty::option(inner_ty.clone());
    let fv = wk.vt.alloc(sym("_fv"), value_ty.clone(), Mutability::Let, None);
    let fv_expr = IrExpr { kind: IrExprKind::Var { id: fv }, ty: value_ty.clone(), span: None, def_id: None };
    let field_call = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: sym("value"), func: sym("__field"), def_id: None },
            args: vec![payload, IrExpr { kind: IrExprKind::LitStr { value: key.to_string() }, ty: Ty::String, span: None, def_id: None }],
            type_args: vec![],
        },
        ty: Ty::result(value_ty.clone(), Ty::String), span: None, def_id: None,
    };
    Some(IrExpr {
        kind: IrExprKind::Match {
            subject: Box::new(field_call),
            arms: vec![
                IrMatchArm {
                    pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: fv, ty: value_ty.clone() }) },
                    guard: None,
                    body: IrExpr { kind: IrExprKind::OptionSome { expr: Box::new(fv_expr) }, ty: opt_ty.clone(), span: None, def_id: None },
                },
                IrMatchArm {
                    pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) },
                    guard: None,
                    body: IrExpr { kind: IrExprKind::OptionNone, ty: opt_ty.clone(), span: None, def_id: None },
                },
            ],
        },
        ty: opt_ty, span: None, def_id: None,
    })
}

include!("derive_codec_decode.rs");
include!("derive_codec_strict.rs");

include!("derive_codec_variant.rs");
include!("derive_codec_arity.rs");
