pub(super) fn auto_derive_decode(wk: &mut CodecWk, type_ty: &Ty, fields: &[IrFieldDecl]) -> IrFunction {
    let type_name = wk.type_name.to_string();
    let value_ty = Ty::Named(sym("Value"), Default::default());
    let result_ty = Ty::result(type_ty.clone(), Ty::String);
    let var_v = wk.vt.alloc(sym("_v"), value_ty.clone(), Mutability::Let, None);

    let mut stmts = Vec::new();
    let mut field_vars = Vec::new();
    let key_name = |f: &IrFieldDecl| -> String { f.alias.map(|a| a.to_string()).unwrap_or_else(|| f.name.to_string()) };

    for f_decl in fields {
        let secret_inner = crate::secret_type::secret_payload(&f_decl.ty).cloned();
        let f_owned;
        let f = match &secret_inner {
            Some(a) => {
                f_owned = IrFieldDecl {
                    ty: a.clone(),
                    default: f_decl.default.clone().map(|d| e_(IrExprKind::Member { object: Box::new(d), field: sym("hidden") }, a.clone())),
                    ..f_decl.clone()
                };
                &f_owned
            }
            None => f_decl,
        };
        let is_option = f.ty.is_option();
        let has_default = f.default.is_some();
        let inner_ty = f.ty.inner().cloned().unwrap_or_else(|| f.ty.clone());
        let field_var = wk.vt.alloc(sym(&format!("_f_{}", f.name)), f_decl.ty.clone(), Mutability::Let, None);

        let get_field_call = IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Module { module: sym("value"), func: sym("__field"), def_id: None },
                args: vec![
                    IrExpr { kind: IrExprKind::Var { id: var_v }, ty: value_ty.clone(), span: None, def_id: None },
                    IrExpr { kind: IrExprKind::LitStr { value: key_name(f) }, ty: Ty::String, span: None, def_id: None },
                ],
                type_args: vec![],
            },
            ty: Ty::result(value_ty.clone(), Ty::String), span: None, def_id: None,
        };

        let decode_expr = if !crate::attr_vocab::codec_field_use(&f.attrs).decoded {
            let mut default_expr = f.default.clone().unwrap_or(IrExpr { kind: IrExprKind::Unit, ty: f.ty.clone(), span: None, def_id: None });
            if matches!(default_expr.ty, Ty::Unknown) { default_expr.ty = f.ty.clone(); }
            default_expr
        } else if is_option {
            let payload = IrExpr { kind: IrExprKind::Var { id: var_v }, ty: value_ty.clone(), span: None, def_id: None };
            if let Some(inline) = decode_option_field_inline(wk, payload.clone(), &key_name(f), &inner_ty, &value_ty) {
                inline
            } else {
            IrExpr {
                kind: IrExprKind::Try { expr: Box::new(IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Named { name: sym(&option_codec_fn("decode", &inner_ty)) },
                        args: vec![
                            payload,
                            IrExpr { kind: IrExprKind::LitStr { value: key_name(f) }, ty: Ty::String, span: None, def_id: None },
                        ],
                        type_args: vec![],
                    },
                    ty: Ty::result(f.ty.clone(), Ty::String), span: None, def_id: None,
                })},
                ty: f.ty.clone(), span: None, def_id: None,
            }
            }
        } else if has_default {
            let mut default_expr = f.default.clone().unwrap_or(IrExpr { kind: IrExprKind::Unit, ty: f.ty.clone(), span: None, def_id: None });
            if matches!(default_expr.ty, Ty::Unknown) { default_expr.ty = f.ty.clone(); }
            let suffix = decode_func_suffix(&f.ty);
            if suffix == "value" {
                let fv = wk.vt.alloc(sym(&format!("_dv_{}", f.name)), value_ty.clone(), Mutability::Let, None);
                let fv_expr = e_(IrExprKind::Var { id: fv }, value_ty.clone());
                let is_null = e_(IrExprKind::BinOp {
                    op: BinOp::Eq,
                    left: Box::new(fv_expr.clone()),
                    right: Box::new(call_mod_("value", "null", vec![], value_ty.clone())),
                }, Ty::Bool);
                let decoded = dec_field_expr(wk, fv_expr, &f.ty, &value_ty, &key_name(f));
                IrExpr {
                    kind: IrExprKind::Match {
                        subject: Box::new(get_field_call),
                        arms: vec![
                            IrMatchArm {
                                pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: fv, ty: value_ty.clone() }) },
                                guard: None,
                                body: e_(IrExprKind::If {
                                    cond: Box::new(is_null),
                                    then: Box::new(default_expr.clone()),
                                    else_: Box::new(decoded),
                                }, f.ty.clone()),
                            },
                            IrMatchArm {
                                pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) },
                                guard: None,
                                body: default_expr,
                            },
                        ],
                    },
                    ty: f.ty.clone(), span: None, def_id: None,
                }
            } else {
            IrExpr {
                kind: IrExprKind::Try { expr: Box::new(IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Named { name: sym(&format!("__decode_default_{}", suffix)) },
                        args: vec![
                            IrExpr { kind: IrExprKind::Var { id: var_v }, ty: value_ty.clone(), span: None, def_id: None },
                            IrExpr { kind: IrExprKind::LitStr { value: key_name(f) }, ty: Ty::String, span: None, def_id: None },
                            default_expr,
                        ],
                        type_args: vec![],
                    },
                    ty: Ty::result(f.ty.clone(), Ty::String), span: None, def_id: None,
                })},
                ty: f.ty.clone(), span: None, def_id: None,
            }
            }
        } else {
            let get_and_try = IrExpr {
                kind: IrExprKind::Try { expr: Box::new(get_field_call) },
                ty: value_ty.clone(), span: None, def_id: None,
            };
            dec_field_expr(wk, get_and_try, &f.ty, &value_ty, &key_name(f))
        };

        let decode_expr = match &secret_inner {
            Some(_) => e_(IrExprKind::Record {
                name: Some(sym(crate::secret_type::SECRET_TYPE.1)),
                fields: vec![(sym("hidden"), decode_expr)],
            }, f_decl.ty.clone()),
            None => decode_expr,
        };
        stmts.push(IrStmt {
            kind: IrStmtKind::Bind { var: field_var, mutability: Mutability::Let, ty: f_decl.ty.clone(), value: decode_expr },
            span: None,
        });
        field_vars.push((f.name, field_var, f_decl.ty.clone()));
    }

    let record_name = match type_ty {
        Ty::Named(n, _) => *n,
        _ => sym(&type_name),
    };
    let record = IrExpr {
        kind: IrExprKind::Record {
            name: Some(record_name),
            fields: field_vars.iter().map(|(name, var, ty)| {
                (*name, IrExpr { kind: IrExprKind::Var { id: *var }, ty: ty.clone(), span: None, def_id: None })
            }).collect(),
        },
        ty: type_ty.clone(), span: None, def_id: None,
    };

    let body = IrExpr {
        kind: IrExprKind::Block {
            stmts,
            expr: Some(Box::new(IrExpr {
                kind: IrExprKind::ResultOk { expr: Box::new(record) },
                ty: result_ty.clone(), span: None, def_id: None,
            })),
        },
        ty: result_ty.clone(), span: None, def_id: None,
    };

    let codec_slots = almide_lang::ast::Attribute {
        name: sym("codec_slots"),
        args: fields.iter().filter(|f| crate::attr_vocab::codec_field_use(&f.attrs).encoded).map(|f| almide_lang::ast::AttrArg {
            name: None,
            value: almide_lang::ast::AttrValue::String { value: key_name(f) },
        }).collect(),
        span: None,
    };

    IrFunction {
        name: sym(&format!("{}.decode", type_name)),
        params: vec![IrParam { var: var_v, ty: value_ty, name: sym("_v"), borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![] }],
        ret_ty: result_ty,
        body,
        is_effect: false, is_test: false,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![codec_slots], visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0,
        def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: derived codec worker, no params carry mut
    }
}

fn decode_func_suffix(ty: &Ty) -> &'static str {
    use almide_lang::types::constructor::TypeConstructorId;
    match ty {
        Ty::String => "string",
        Ty::Int => "int",
        Ty::Float => "float",
        Ty::Bool => "bool",
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => match &a[0] {
            Ty::String => "list_string",
            Ty::Int => "list_int",
            Ty::Float => "list_float",
            Ty::Bool => "list_bool",
            _ => "value",
        },
        _ => "value",
    }
}

fn decode_field_value(get_field_expr: IrExpr, field_ty: &Ty, _value_ty: &Ty) -> IrExpr {
    if is_value_ty(field_ty) {
        return get_field_expr;
    }
    let (module, func) = match field_ty {
        Ty::String => ("value", "as_string"),
        Ty::Int => ("value", "as_int"),
        Ty::Float => ("value", "as_float"),
        Ty::Bool => ("value", "as_bool"),
        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
            let inner = &args[0];
            if is_value_ty(inner) {
                return IrExpr {
                    kind: IrExprKind::Try { expr: Box::new(IrExpr {
                        kind: IrExprKind::Call {
                            target: CallTarget::Module { module: sym("value"), func: sym("as_array"), def_id: None },
                            args: vec![get_field_expr],
                            type_args: vec![],
                        },
                        ty: Ty::result(field_ty.clone(), Ty::String), span: None, def_id: None,
                    })},
                    ty: field_ty.clone(), span: None, def_id: None,
                };
            }
            let func_name = if let Ty::Named(name, _) = inner {
                format!("__decode_list_{}", name)
            } else {
                format!("__decode_list_{}", decode_func_suffix(inner))
            };
            return IrExpr {
                kind: IrExprKind::Try { expr: Box::new(IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Named { name: sym(&func_name) },
                        args: vec![get_field_expr],
                        type_args: vec![],
                    },
                    ty: Ty::result(field_ty.clone(), Ty::String), span: None, def_id: None,
                })},
                ty: field_ty.clone(), span: None, def_id: None,
            };
        }
        _ => {
            if let Ty::Named(name, _) = field_ty {
                return IrExpr {
                    kind: IrExprKind::Try { expr: Box::new(IrExpr {
                        kind: IrExprKind::Call {
                            target: CallTarget::Named { name: sym(&format!("{}.decode", name)) },
                            args: vec![get_field_expr],
                            type_args: vec![],
                        },
                        ty: Ty::result(field_ty.clone(), Ty::String), span: None, def_id: None,
                    })},
                    ty: field_ty.clone(), span: None, def_id: None,
                };
            }
            ("value", "as_string")
        }
    };
    IrExpr {
        kind: IrExprKind::Try { expr: Box::new(IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Module { module: sym(module), func: sym(func), def_id: None },
                args: vec![get_field_expr],
                type_args: vec![],
            },
            ty: Ty::result(field_ty.clone(), Ty::String), span: None, def_id: None,
        })},
        ty: field_ty.clone(), span: None, def_id: None,
    }
}
