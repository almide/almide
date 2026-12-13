impl<'a> Interpreter<'a> {
    fn eval_try_unwrap(&mut self, expr: &IrExpr, node_ty: &Ty, scope: &Scope) -> Flow {
        let v = val!(self.eval_expr(expr, scope));
        let mark = self.try_mark(node_ty, &expr.ty);
        self.try_unwrap_value_flag(v, mark)
    }

    pub(crate) fn try_mark(&self, node_ty: &Ty, operand_ty: &Ty) -> TryMark {
        let conv = if self.chan_str.get() { err_conv_into_string(operand_ty) } else { ErrConv::Keep };
        TryMark { opt_identity: marker_is_option_identity(node_ty), conv: self.typed_repr(conv, operand_ty) }
    }

    fn typed_repr(&self, conv: ErrConv, operand_ty: &Ty) -> ErrConv {
        let Some(err_ty) = (match operand_ty {
            Ty::Applied(_, a) if conv == ErrConv::Repr => a.get(1),
            _ => None,
        }) else {
            return conv;
        };
        if !self.mentions_sized_display(err_ty, 0) {
            return conv;
        }
        let mut tys = self.err_tys.borrow_mut();
        let i = tys.iter().position(|t| t == err_ty).unwrap_or_else(|| {
            tys.push(err_ty.clone());
            tys.len() - 1
        });
        ErrConv::ReprTyped(i as u32)
    }

    pub(crate) fn try_unwrap_value_flag(&mut self, v: Value, mark: TryMark) -> Flow {
        if mark.opt_identity {
            if let Value::Option(_) = v {
                return Flow::val(v);
            }
        }
        match v {
            Value::Result(Ok(inner)) => Flow::val(*inner),
            Value::Result(Err(e)) => Flow::Return(Value::Result(Err(mark.conv.apply(e, self)))),
            Value::Option(Some(inner)) => Flow::val(*inner),
            Value::Option(None) => {
                Flow::Return(Value::Result(Err(Box::new(Value::str("none".to_string())))))
            }
            other => Flow::val(other),
        }
    }

    fn eval_optional_chain(&mut self, expr: &IrExpr, field: Sym, scope: &Scope) -> Flow {
        let v = val!(self.eval_expr(expr, scope));
        match v {
            Value::Option(None) => Flow::val(Value::Option(None)),
            Value::Option(Some(inner)) => match self.eval_member(*inner, field) {
                Flow::Value(m) => Flow::val(Value::Option(Some(Box::new(m)))),
                other => other,
            },
            other => match self.eval_member(other, field) {
                Flow::Value(m) => Flow::val(Value::Option(Some(Box::new(m)))),
                other => other,
            },
        }
    }

    fn eval_record_literal(
        &mut self,
        name: &Option<Sym>,
        fields: &[(Sym, IrExpr)],
        ty: &Ty,
        scope: &Scope,
    ) -> Flow {
        let mut out = Vec::with_capacity(fields.len());
        for (k, v) in fields {
            out.push((*k, val!(self.eval_expr(v, scope))));
        }
        if let Some(n) = name {
            if let Some((ty_name, crate::dispatch::CtorKind::Record)) = self.variant_ctor(*n) {
                out = match self.fill_record_defaults(*n, out, scope) {
                    Ok(filled) => filled,
                    Err(flow) => return flow,
                };
                return Flow::val(Value::Variant {
                    ty: Some(ty_name),
                    ctor: *n,
                    payload: VariantPayload::Record(out),
                });
            }
        }
        let resolved_name;
        if let Some(n) = name {
            let key = almide_lang::stdlib_info::stdlib_owned_type_key(n.as_str());
            resolved_name = Some(if key == n.as_str() { *n } else { almide_base::intern::sym(key) });
        } else {
            match ty {
                Ty::Named(n, _) => resolved_name = Some(*n),
                Ty::Record { fields: ty_fields } | Ty::OpenRecord { fields: ty_fields } => {
                    let declared = self.named_records.lookup(ty_fields)
                        .map(|(shape, _)| (shape.name, shape.fields.iter().map(|(f, _)| *f).collect::<Vec<Sym>>()));
                    if let Some((ty_name, decl_order)) = declared {
                        let mut reordered = Vec::with_capacity(out.len());
                        for field in &decl_order {
                            if let Some(pos) = out.iter().position(|(k, _)| k == field) {
                                reordered.push(out.swap_remove(pos));
                            }
                        }
                        reordered.extend(out.drain(..));
                        out = reordered;
                        resolved_name = Some(ty_name);
                    } else {
                        out.sort_by(|a, b| a.0.cmp(&b.0));
                        resolved_name = None;
                    }
                }
                _ => resolved_name = None,
            }
        }
        if let Some(n) = resolved_name {
            out = match self.fill_record_defaults(n, out, scope) {
                Ok(filled) => filled,
                Err(flow) => return flow,
            };
        }
        Flow::val(Value::Record { name: resolved_name, fields: Rc::new(out) })
    }

    fn fill_record_defaults(
        &mut self,
        key: Sym,
        mut out: Vec<(Sym, Value)>,
        scope: &Scope,
    ) -> Result<Vec<(Sym, Value)>, Flow> {
        let Some(decl) = self.record_decls.get(&key).copied() else {
            return Ok(out);
        };
        let mut filled = Vec::with_capacity(decl.len());
        for f in decl {
            if let Some(pos) = out.iter().position(|(k, _)| *k == f.name) {
                filled.push(out.swap_remove(pos));
            } else if let Some(def) = &f.default {
                match self.eval_expr(def, scope) {
                    Flow::Value(v) => filled.push((f.name, v)),
                    other => return Err(other),
                }
            }
        }
        filled.extend(out);
        Ok(filled)
    }

    fn eval_spread_record(&mut self, base: &IrExpr, fields: &[(Sym, IrExpr)], scope: &Scope) -> Flow {
        let base_v = val!(self.eval_expr(base, scope));
        let (name, mut merged) = match base_v {
            Value::Record { name, fields } => (name, (*fields).clone()),
            other => {
                return Flow::Abort(format!(
                    "internal: spread base is {} not Record",
                    other.type_name()
                ))
            }
        };
        for (k, v) in fields {
            let vv = val!(self.eval_expr(v, scope));
            if let Some(slot) = merged.iter_mut().find(|(fk, _)| fk == k) {
                slot.1 = vv;
            } else {
                merged.push((*k, vv));
            }
        }
        Flow::val(Value::Record { name, fields: Rc::new(merged) })
    }

    fn eval_member(&mut self, object: Value, field: Sym) -> Flow {
        match object {
            Value::Record { fields, .. } => {
                match fields.iter().find(|(k, _)| *k == field) {
                    Some((_, v)) => Flow::val(v.clone()),
                    None => Flow::Abort(format!("internal: no field `{}` on record", field)),
                }
            }
            Value::Variant { payload: VariantPayload::Record(fields), .. } => {
                match fields.iter().find(|(k, _)| *k == field) {
                    Some((_, v)) => Flow::val(v.clone()),
                    None => Flow::Abort(format!("internal: no field `{}` on variant", field)),
                }
            }
            other => Flow::Abort(format!(
                "internal: member access `.{}` on {}",
                field,
                other.type_name()
            )),
        }
    }

    fn eval_index(&mut self, object: Value, index: Value) -> Flow {
        let i = match index {
            Value::Int(i) => i,
            other => {
                return Flow::Abort(format!(
                    "internal: list index is {} not Int",
                    other.type_name()
                ))
            }
        };
        match object {
            Value::List(xs) => {
                if i < 0 || (i as usize) >= xs.len() {
                    Flow::Abort("index out of bounds".into())
                } else {
                    Flow::val(xs[i as usize].clone())
                }
            }
            Value::Range { start, end, inclusive } => {
                let len = if inclusive {
                    (end.saturating_sub(start)).saturating_add(1)
                } else {
                    end.saturating_sub(start)
                };
                if len > 16 * 1024 * 1024 {
                    return Flow::Unsupported(
                        "indexed range beyond the interp materialization cap                          (both backends take the C-197 resource path)"
                            .into(),
                    );
                }
                if i < 0 || len <= 0 || i >= len {
                    Flow::Abort("index out of bounds".into())
                } else {
                    Flow::val(Value::Int(start + i))
                }
            }
            Value::Str(s) => {
                let _ = s;
                Flow::Unsupported("string index access".into())
            }
            Value::Int(addr) => {
                let Ok(base) = u32::try_from(addr) else {
                    return Flow::Abort("index out of bounds".into());
                };
                let Some(count) = self.heap.load(base + almide_layout::LEN.offset, 4) else {
                    return Flow::Abort(format!("internal: index access on Int (v-addr {addr})"));
                };
                if i < 0 || i >= count {
                    return Flow::Abort("index out of bounds".into());
                }
                match self.heap.load(base + almide_layout::PAYLOAD + (i as u32) * 8, 8) {
                    Some(v) => Flow::val(Value::Int(v)),
                    None => Flow::Abort("index out of bounds".into()),
                }
            }
            other => Flow::Abort(format!(
                "internal: index access on {}",
                other.type_name()
            )),
        }
    }

    fn eval_string_interp(&mut self, parts: &[IrStringPart], scope: &Scope) -> Flow {
        let mut out = String::new();
        for part in parts {
            match part {
                IrStringPart::Lit { value } => out.push_str(value),
                IrStringPart::Expr { expr } => {
                    let v = val!(self.eval_expr(expr, scope));
                    let v = if self.mentions_declared_repr(&expr.ty) {
                        match self.declared_repr_view(&v, &expr.ty) {
                            Ok(view) => view,
                            Err(flow) => return flow,
                        }
                    } else {
                        v
                    };
                    let v = if self.mentions_sized_display(&expr.ty, 0) {
                        self.sized_display_view(&v, &expr.ty)
                    } else {
                        v
                    };
                    out.push_str(&v.display_bare());
                }
            }
        }
        Flow::val(Value::str(out))
    }
}
