fn resolve_module_from_ty(ty: &Ty, method: &str) -> Option<&'static str> {
    let candidates = almide_lang::stdlib_info::resolve_ufcs_candidates(method);
    if candidates.is_empty() {
        return None;
    }
    let module = ty.stdlib_module()?;
    candidates.contains(&module).then_some(module)
}

fn resolve_unresolved_ufcs(expr: IrExpr, siblings: &[String]) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;

    match &expr.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            if !args.is_empty()
            && !siblings.iter().any(|s| s == &**name)
            && !almide_lang::stdlib_info::resolve_ufcs_candidates(name).is_empty() =>
        {
            let IrExprKind::Call { target: CallTarget::Named { name }, args, type_args } = expr.kind else { unreachable!() };
            let args: Vec<IrExpr> = args.into_iter().map(|a| resolve_unresolved_ufcs(a, siblings)).collect();
            let module = resolve_module_from_ty(&args[0].ty, &name)
                .or_else(|| almide_lang::stdlib_info::resolve_ufcs_module(&name));
            if let Some(module) = module {
                return rewrite_expr(IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Module { module: module.to_string().into(), func: name, def_id: None },
                        args, type_args,
                    },
                    ty, span, def_id: None,
                });
            }
            return IrExpr {
                kind: IrExprKind::Call { target: CallTarget::Named { name }, args, type_args },
                ty, span, def_id: None,
            };
        }
        IrExprKind::Call { target: CallTarget::Method { method, .. }, .. }
            if !method.contains('.')
            && !almide_lang::stdlib_info::resolve_ufcs_candidates(method).is_empty() =>
        {
            let IrExprKind::Call { target: CallTarget::Method { object, method }, args, type_args } = expr.kind else { unreachable!() };
            let object = Box::new(resolve_unresolved_ufcs(*object, siblings));
            let args: Vec<IrExpr> = args.into_iter().map(|a| resolve_unresolved_ufcs(a, siblings)).collect();
            let module = resolve_module_from_ty(&object.ty, &method)
                .or_else(|| almide_lang::stdlib_info::resolve_ufcs_module(&method));
            if let Some(module) = module {
                let mut call_args = vec![*object];
                call_args.extend(args);
                return rewrite_expr(IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Module { module: module.to_string().into(), func: method, def_id: None },
                        args: call_args, type_args,
                    },
                    ty, span, def_id: None,
                });
            }
            return IrExpr {
                kind: IrExprKind::Call { target: CallTarget::Method { object, method }, args, type_args },
                ty, span, def_id: None,
            };
        }
        _ => {}
    }
    expr.map_children(&mut |e| resolve_unresolved_ufcs(e, siblings))
}

fn try_inline_intrinsic(module: &str, func: &str, args: &[IrExpr], ty: &Ty, span: Option<almide_base::Span>) -> Option<IrExpr> {
    try_inline_intrinsic_rounding(module, func, args, ty, span)
        .or_else(|| try_inline_intrinsic_trig(module, func, args, ty, span))
        .or_else(|| try_inline_intrinsic_inverse_trig(module, func, args, ty, span))
        .or_else(|| try_inline_intrinsic_exp_log(module, func, args, ty, span))
}

fn try_inline_intrinsic_rounding(module: &str, func: &str, args: &[IrExpr], ty: &Ty, span: Option<almide_base::Span>) -> Option<IrExpr> {
    let mk = |kind: IrExprKind| IrExpr { kind, ty: ty.clone(), span, def_id: None };
    match (module, func) {
        ("math", "sqrt") if args.len() >= 1 => {
            Some(mk(IrExprKind::Call {
                target: CallTarget::Method {
                    object: Box::new(args[0].clone()),
                    method: almide_base::intern::sym("sqrt"),
                },
                args: vec![],
                type_args: vec![],
            }))
        }
        ("math", "floor") if args.len() >= 1 => {
            Some(mk(IrExprKind::Call {
                target: CallTarget::Method {
                    object: Box::new(args[0].clone()),
                    method: almide_base::intern::sym("floor"),
                },
                args: vec![],
                type_args: vec![],
            }))
        }
        ("math", "ceil") if args.len() >= 1 => {
            Some(mk(IrExprKind::Call {
                target: CallTarget::Method {
                    object: Box::new(args[0].clone()),
                    method: almide_base::intern::sym("ceil"),
                },
                args: vec![],
                type_args: vec![],
            }))
        }
        ("math", "round") if args.len() >= 1 => {
            Some(mk(IrExprKind::Call {
                target: CallTarget::Method {
                    object: Box::new(args[0].clone()),
                    method: almide_base::intern::sym("round"),
                },
                args: vec![],
                type_args: vec![],
            }))
        }
        _ => None,
    }
}

fn try_inline_intrinsic_trig(module: &str, func: &str, args: &[IrExpr], ty: &Ty, span: Option<almide_base::Span>) -> Option<IrExpr> {
    let mk = |kind: IrExprKind| IrExpr { kind, ty: ty.clone(), span, def_id: None };
    match (module, func) {
        ("math", "sin") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("sin") },
            args: vec![], type_args: vec![],
        })),
        ("math", "cos") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("cos") },
            args: vec![], type_args: vec![],
        })),
        ("math", "tan") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("tan") },
            args: vec![], type_args: vec![],
        })),
        ("math", "asin") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("asin") },
            args: vec![], type_args: vec![],
        })),
        ("math", "acos") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("acos") },
            args: vec![], type_args: vec![],
        })),
        _ => None,
    }
}

fn try_inline_intrinsic_inverse_trig(module: &str, func: &str, args: &[IrExpr], ty: &Ty, span: Option<almide_base::Span>) -> Option<IrExpr> {
    let mk = |kind: IrExprKind| IrExpr { kind, ty: ty.clone(), span, def_id: None };
    match (module, func) {
        ("math", "atan") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("atan") },
            args: vec![], type_args: vec![],
        })),
        ("math", "atan2") if args.len() >= 2 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("atan2") },
            args: vec![args[1].clone()], type_args: vec![],
        })),
        _ => None,
    }
}

fn try_inline_intrinsic_exp_log(module: &str, func: &str, args: &[IrExpr], ty: &Ty, span: Option<almide_base::Span>) -> Option<IrExpr> {
    let mk = |kind: IrExprKind| IrExpr { kind, ty: ty.clone(), span, def_id: None };
    match (module, func) {
        ("math", "exp") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("exp") },
            args: vec![], type_args: vec![],
        })),
        ("math", "log") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("ln") },
            args: vec![], type_args: vec![],
        })),
        ("math", "log2") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("log2") },
            args: vec![], type_args: vec![],
        })),
        ("math", "log10") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("log10") },
            args: vec![], type_args: vec![],
        })),
        ("math", "__fpow") if args.len() >= 2 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("powf") },
            args: vec![args[1].clone()], type_args: vec![],
        })),
        ("math", "pi") => Some(mk(IrExprKind::LitFloat { value: std::f64::consts::PI })),
        ("math", "e") => Some(mk(IrExprKind::LitFloat { value: std::f64::consts::E })),
        ("math", "inf") => Some(mk(IrExprKind::LitFloat { value: f64::INFINITY })),
        ("math", "is_nan") if args.len() >= 1 => Some(mk(IrExprKind::Call {
            target: CallTarget::Method { object: Box::new(args[0].clone()), method: almide_base::intern::sym("is_nan") },
            args: vec![], type_args: vec![],
        })),
        _ => None,
    }
}

pub(crate) fn prepare_lambda(arg: IrExpr) -> IrExpr {
    let ty = arg.ty.clone();
    let span = arg.span;
    match arg.kind {
        IrExprKind::Lambda { params, body, lambda_id } => {
            let clone_stmts = build_clone_stmts_for_lambda(&params, &body);
            let wrapped_body = if clone_stmts.is_empty() {
                *body
            } else {
                let body_ty = body.ty.clone();
                let body_span = body.span;
                IrExpr {
                    kind: IrExprKind::Block { stmts: clone_stmts, expr: Some(body) },
                    ty: body_ty, span: body_span, def_id: None,
                }
            };
            IrExpr {
                kind: IrExprKind::Lambda { params, body: Box::new(wrapped_body), lambda_id },
                ty, span, def_id: None,
            }
        }
        _ => arg,
    }
}

pub(crate) fn prepare_lambda_borrowed(arg: IrExpr) -> IrExpr {
    let ty = arg.ty.clone();
    let span = arg.span;
    match arg.kind {
        IrExprKind::Lambda { params, body, lambda_id } => {
            let deref_stmts: Vec<IrStmt> = params.iter()
                .map(|(id, param_ty)| {
                    let is_copy = matches!(param_ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit);
                    let value = if is_copy {
                        IrExpr {
                            kind: IrExprKind::Deref {
                                expr: Box::new(IrExpr { kind: IrExprKind::Var { id: *id }, ty: param_ty.clone(), span: None, def_id: None }),
                            },
                            ty: param_ty.clone(), span: None, def_id: None,
                        }
                    } else {
                        IrExpr {
                            kind: IrExprKind::Clone {
                                expr: Box::new(IrExpr { kind: IrExprKind::Var { id: *id }, ty: param_ty.clone(), span: None, def_id: None }),
                            },
                            ty: param_ty.clone(), span: None, def_id: None,
                        }
                    };
                    IrStmt {
                        kind: IrStmtKind::Bind { var: *id, mutability: Mutability::Let, ty: param_ty.clone(), value },
                        span: None,
                    }
                }).collect();

            let wrapped_body = if deref_stmts.is_empty() {
                *body
            } else {
                let body_ty = body.ty.clone();
                let body_span = body.span;
                IrExpr {
                    kind: IrExprKind::Block { stmts: deref_stmts, expr: Some(body) },
                    ty: body_ty, span: body_span, def_id: None,
                }
            };
            IrExpr {
                kind: IrExprKind::Lambda { params, body: Box::new(wrapped_body), lambda_id },
                ty, span, def_id: None,
            }
        }
        _ => arg,
    }
}

fn prefix_intra_module_calls(expr: IrExpr, mod_name: &str, siblings: &[String], module: almide_base::intern::Sym, minted: &mut Vec<(almide_base::intern::Sym, (almide_base::intern::Sym, almide_base::intern::Sym))>) -> IrExpr {
    match &expr.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, .. }
            if siblings.iter().any(|s| s == &**name) =>
        {
            let IrExprKind::Call { target: CallTarget::Named { name }, args, type_args } = expr.kind else { unreachable!() };
            let dotted = name.contains('.');
            let mod_ident = almide_base::names::module_ident(mod_name);
            let stripped = if dotted { almide_base::names::strip_module_path(name.as_str(), &mod_ident).unwrap_or(name.as_str()) } else { name.as_str() };
            let sanitized = stripped.replace([' ', '-', '.'], "_");
            let prefixed = format!("almide_rt_{}_{}", mod_ident, sanitized);
            minted.push((almide_base::intern::sym(&prefixed), (module, name)));
            let args = args.into_iter().map(|a| prefix_intra_module_calls(a, mod_name, siblings, module, minted)).collect();
            return IrExpr {
                kind: IrExprKind::Call { target: CallTarget::Named { name: prefixed.into() }, args, type_args },
                ty: expr.ty, span: expr.span, def_id: None,
            };
        }
        IrExprKind::FnRef { name } if siblings.iter().any(|s| s == &**name) => {
            let dotted = name.contains('.');
            let mod_ident = almide_base::names::module_ident(mod_name);
            let stripped = if dotted { almide_base::names::strip_module_path(name.as_str(), &mod_ident).unwrap_or(name.as_str()) } else { name.as_str() };
            let base = stripped.replace([' ', '-', '.'], "_");
            let minted_name = almide_base::intern::sym(&format!("almide_rt_{}_{}", mod_ident, base));
            minted.push((minted_name, (module, *name)));
            return IrExpr {
                kind: IrExprKind::FnRef { name: minted_name },
                ty: expr.ty, span: expr.span, def_id: None,
            };
        }
        _ => {}
    }
    expr.map_children(&mut |e| prefix_intra_module_calls(e, mod_name, siblings, module, minted))
}

fn rewrite_module_names(expr: IrExpr, map: &std::collections::HashMap<String, String>) -> IrExpr {
    use almide_base::intern::sym;
    if let IrExprKind::Call { target: CallTarget::Module { module, .. }, .. } = &expr.kind {
        if map.contains_key(&**module) {
            let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, type_args } = expr.kind else { unreachable!() };
            let new_module = map.get(&*module).map(|v| sym(v)).unwrap_or(module);
            let args = args.into_iter().map(|a| rewrite_module_names(a, map)).collect();
            return IrExpr {
                kind: IrExprKind::Call { target: CallTarget::Module { module: new_module, func, def_id: None }, args, type_args },
                ty: expr.ty, span: expr.span, def_id: None,
            };
        }
    }
    expr.map_children(&mut |e| rewrite_module_names(e, map))
}

fn needs_type_annotation(ty: &Ty) -> bool {
    matches!(ty, Ty::Applied(_, _) | Ty::Named(_, _) | Ty::Record { .. } | Ty::OpenRecord { .. }
        | Ty::Variant { .. } | Ty::TypeVar(_))
}

fn build_clone_stmts_for_lambda(params: &[(VarId, Ty)], body: &IrExpr) -> Vec<IrStmt> {
    let non_copy: HashSet<VarId> = params.iter()
        .filter(|(_, t)| !matches!(t, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit))
        .map(|(id, _)| *id)
        .collect();
    if non_copy.is_empty() { return Vec::new(); }

    let uses = count_lambda_body_uses(body, &non_copy);

    params.iter()
        .filter(|(_, t)| !matches!(t, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit))
        .filter_map(|(id, param_ty)| {
            let count = uses.get(id).copied().unwrap_or(0);
            if count > 1 {
                Some(IrStmt {
                    kind: IrStmtKind::Bind {
                        var: *id,
                        mutability: Mutability::Let,
                        ty: param_ty.clone(),
                        value: IrExpr {
                            kind: IrExprKind::Clone {
                                expr: Box::new(IrExpr {
                                    kind: IrExprKind::Var { id: *id },
                                    ty: param_ty.clone(),
                                    span: None, def_id: None,
                                }),
                            },
                            ty: param_ty.clone(),
                            span: None, def_id: None,
                        },
                    },
                    span: None,
                })
            } else if count == 1 && needs_type_annotation(param_ty) {
                Some(IrStmt {
                    kind: IrStmtKind::Bind {
                        var: *id,
                        mutability: Mutability::Let,
                        ty: param_ty.clone(),
                        value: IrExpr {
                            kind: IrExprKind::Var { id: *id },
                            ty: param_ty.clone(),
                            span: None, def_id: None,
                        },
                    },
                    span: None,
                })
            } else {
                None
            }
        }).collect()
}

fn count_lambda_body_uses(expr: &IrExpr, targets: &HashSet<VarId>) -> HashMap<VarId, u32> {
    let mut counts = HashMap::new();
    count_lbu_expr(expr, targets, &mut counts, false);
    counts
}

fn count_lbu_expr(expr: &IrExpr, targets: &HashSet<VarId>, counts: &mut HashMap<VarId, u32>, in_multi: bool) {
    LbuCounter { targets, counts, in_multi }.visit_expr(expr);
}

struct LbuCounter<'a> {
    targets: &'a HashSet<VarId>,
    counts: &'a mut HashMap<VarId, u32>,
    in_multi: bool,
}

impl IrVisitor for LbuCounter<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Var { id } if self.targets.contains(id) => {
                *self.counts.entry(*id).or_insert(0) += if self.in_multi { 2 } else { 1 };
            }
            IrExprKind::ForIn { iterable, body, .. } => {
                self.visit_expr(iterable);
                let saved = std::mem::replace(&mut self.in_multi, true);
                for s in body { self.visit_stmt(s); }
                self.in_multi = saved;
            }
            IrExprKind::While { cond, body } => {
                let saved = std::mem::replace(&mut self.in_multi, true);
                self.visit_expr(cond);
                for s in body { self.visit_stmt(s); }
                self.in_multi = saved;
            }
            IrExprKind::Lambda { body, .. } => {
                let saved = std::mem::replace(&mut self.in_multi, true);
                self.visit_expr(body);
                self.in_multi = saved;
            }
            _ => walk_expr(self, expr),
        }
    }
}
