const BYTES_INPLACE_APPENDS: &[&str] = &[
    "push", "append_u8",
    "append_u16_le", "append_u16_be", "append_i16_le", "append_i16_be",
    "append_u32_le", "append_u32_be", "append_i32_le", "append_i32_be",
    "append_i64_le", "append_i64_be", "append_f32_le", "append_f32_be",
    "append_f64_le", "append_f64_be",
    "append_bool",
];

fn rewrite_inplace_mutation(expr: &IrExpr) -> Option<IrStmt> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &expr.kind
    else {
        return None;
    };
    let (module, func) = (module.as_str(), func.as_str());
    rewrite_bytes_append(module, func, args)
        .or_else(|| rewrite_push_concat(module, func, args))
        .or_else(|| rewrite_clear(module, func, args))
}

fn rewrite_bytes_append(module: &str, func: &str, args: &[IrExpr]) -> Option<IrStmt> {
    if module != "bytes"
        || !BYTES_INPLACE_APPENDS.contains(&func)
        || !matches!(args.len(), 2 | 3)
    {
        return None;
    }
    let IrExprKind::Var { id } = &args[0].kind else { return None };
    let fname = match func {
        "push" | "append_u8" => "append",
        _ => func,
    };
    let append = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: sym("bytes"), func: sym(fname), def_id: None },
            args: args.to_vec(),
            type_args: vec![],
        },
        ty: args[0].ty.clone(),
        span: None,
        def_id: None,
    };
    Some(IrStmt { kind: IrStmtKind::Assign { var: *id, value: append }, span: None })
}

fn rewrite_push_concat(module: &str, func: &str, args: &[IrExpr]) -> Option<IrStmt> {
    if func != "push" || !matches!(module, "list" | "string") || args.len() != 2 {
        return None;
    }
    let is_list = module == "list";
    let recv = args[0].clone();
    let rhs = if is_list {
        IrExpr {
            kind: IrExprKind::List { elements: vec![args[1].clone()] },
            ty: recv.ty.clone(),
            span: None,
            def_id: None,
        }
    } else {
        args[1].clone()
    };
    let concat = IrExpr {
        kind: IrExprKind::BinOp {
            op: if is_list { almide_ir::BinOp::ConcatList } else { almide_ir::BinOp::ConcatStr },
            left: Box::new(recv.clone()),
            right: Box::new(rhs),
        },
        ty: recv.ty.clone(),
        span: None,
        def_id: None,
    };
    write_rebuilt_place(&recv, concat)
}

fn rewrite_clear(module: &str, func: &str, args: &[IrExpr]) -> Option<IrStmt> {
    if func != "clear" || !matches!(module, "map" | "list" | "string" | "bytes") || args.len() != 1 {
        return None;
    }
    let ty = args[0].ty.clone();
    let kind = match module {
        "map" => IrExprKind::EmptyMap,
        "list" => IrExprKind::List { elements: vec![] },
        "string" => IrExprKind::LitStr { value: String::new() },
        _ => IrExprKind::Call {
            target: CallTarget::Module { module: sym("bytes"), func: sym("zeros"), def_id: None },
            args: vec![IrExpr {
                kind: IrExprKind::LitInt { value: 0 },
                ty: Ty::Int,
                span: None,
                def_id: None,
            }],
            type_args: vec![],
        },
    };
    let value = IrExpr { kind, ty, span: None, def_id: None };
    write_rebuilt_place(&args[0], value)
}

pub(crate) fn write_rebuilt_place(place: &IrExpr, value: IrExpr) -> Option<IrStmt> {
    let kind = match &place.kind {
        IrExprKind::Var { id } => IrStmtKind::Assign { var: *id, value },
        IrExprKind::Member { object, field } => {
            if let IrExprKind::Var { id } = object.kind {
                IrStmtKind::FieldAssign { target: id, field: *field, value }
            } else if crate::lower::owned_tco_slots() {
                let update = IrExpr {
                    kind: IrExprKind::SpreadRecord { base: object.clone(), fields: vec![(*field, value)] },
                    ty: object.ty.clone(), span: place.span, def_id: None,
                };
                return write_rebuilt_place(object, update);
            } else { return None; }
        }
        _ => return None,
    };
    Some(IrStmt { kind, span: place.span })
}

impl LowerCtx {
    pub(crate) fn lower_place_mutation(&mut self, target: VarId, span: Option<almide_ir::Span>) -> Result<(), LowerError> {
        let v = self.value_for(target)?;
        if self.param_values.contains(&v) {
            if crate::lower::owned_tco_slots() {
                let ty = self.var_decl_tys.get(&target).cloned().ok_or_else(||
                    LowerError::at(span, "native mutation target has no declared type"))?;
                let source = IrExpr { kind: IrExprKind::Var { id: target }, ty: ty.clone(), span: None, def_id: None };
                self.lower_bind_heap_var_alias(target, &ty, &source)?;
                self.ops.push(Op::MakeUnique { v: self.value_for(target)? });
                return Ok(());
            }
            let owned = self.fresh_value();
            self.ops.push(Op::Dup { dst: owned, src: v });
            self.ops.push(Op::MakeUnique { v: owned });
            self.live_heap_handles.push(owned);
            self.value_of.insert(target, owned);
            return Ok(());
        }
        self.ops.push(Op::MakeUnique { v });
        Ok(())
    }

}
