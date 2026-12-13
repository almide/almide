impl<'a> Interpreter<'a> {
    fn eval_match(&mut self, subject: &IrExpr, arms: &[IrMatchArm], raises: bool, scope: &Scope) -> Flow {
        let subj = val!(self.eval_expr(subject, scope));
        for arm in arms {
            let mut binds = Vec::new();
            if self.try_match(&arm.pattern, &subj, &mut binds) {
                let frame = scope.child();
                for (id, v) in &binds {
                    frame.bind(*id, v.clone());
                }
                if let Some(guard) = &arm.guard {
                    match self.eval_expr(guard, &frame) {
                        Flow::Value(Value::Bool(true)) => {}
                        Flow::Value(Value::Bool(false)) => continue,
                        Flow::Value(other) => {
                            return Flow::Abort(format!(
                                "internal: match guard is {} not Bool",
                                other.type_name()
                            ))
                        }
                        other => return other,
                    }
                }
                return match self.eval_expr(&arm.body, &frame) {
                    Flow::Value(v @ Value::Result(Err(_)))
                        if raises && matches!(arm.body.kind, IrExprKind::ResultErr { .. }) =>
                    {
                        Flow::Return(v)
                    }
                    other => other,
                };
            }
        }
        Flow::Abort(format!(
            "internal: non-exhaustive match (no arm matched scrutinee {subj:?})"
        ))
    }

    fn try_match(
        &mut self,
        pattern: &IrPattern,
        value: &Value,
        binds: &mut Vec<(VarId, Value)>,
    ) -> bool {
        if let Some(m) = self.try_match_leaf(pattern, value, binds) { return m; }
        if let Some(m) = self.try_match_container(pattern, value, binds) { return m; }
        if let Some(m) = self.try_match_variant(pattern, value, binds) { return m; }
        false
    }

    fn try_match_leaf(
        &mut self,
        pattern: &IrPattern,
        value: &Value,
        binds: &mut Vec<(VarId, Value)>,
    ) -> Option<bool> {
        Some(match pattern {
            IrPattern::Wildcard => true,
            IrPattern::Bind { var, .. } => {
                binds.push((*var, value.clone()));
                true
            }
            IrPattern::Literal { expr } => {
                let scope = Scope::root();
                match self.eval_expr(expr, &scope) {
                    Flow::Value(lit) => &lit == value,
                    _ => false,
                }
            }
            _ => return None,
        })
    }

    fn try_match_container(
        &mut self,
        pattern: &IrPattern,
        value: &Value,
        binds: &mut Vec<(VarId, Value)>,
    ) -> Option<bool> {
        Some(match pattern {
            IrPattern::Tuple { elements } => match value {
                Value::Tuple(items) if items.len() == elements.len() => elements
                    .iter()
                    .zip(items.iter())
                    .all(|(p, v)| self.try_match(p, v, binds)),
                _ => false,
            },
            IrPattern::As { var, inner, .. } => {
                binds.push((*var, value.clone()));
                self.try_match(inner, value, binds)
            }
            IrPattern::List { elements, rest } => match value.as_iter_items() {
                Some(items) if rest.is_some() && items.len() >= elements.len() => {
                    let prefix_ok = elements
                        .iter()
                        .zip(items.iter())
                        .all(|(p, v)| self.try_match(p, v, binds));
                    if prefix_ok
                        && let Some(r) = rest
                        && let IrPattern::Bind { var, .. } = r.as_ref()
                    {
                        let tail: Vec<Value> = items[elements.len()..].to_vec();
                        binds.push((*var, Value::List(std::rc::Rc::new(tail))));
                    }
                    prefix_ok
                }
                Some(items) if rest.is_none() && items.len() == elements.len() => elements
                    .iter()
                    .zip(items.iter())
                    .all(|(p, v)| self.try_match(p, v, binds)),
                _ => false,
            },
            _ => return None,
        })
    }

    fn try_match_variant(
        &mut self,
        pattern: &IrPattern,
        value: &Value,
        binds: &mut Vec<(VarId, Value)>,
    ) -> Option<bool> {
        Some(match pattern {
            IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
                match carrier_payload(pattern, value) {
                    Some(v) => self.try_match(inner, v, binds),
                    None => false,
                }
            }
            IrPattern::None => matches!(value, Value::Option(None)),
            IrPattern::Constructor { name, args } => self.try_match_ctor(name, args, value, binds),
            IrPattern::RecordPattern { name, fields, rest } => {
                self.try_match_record(name, fields, *rest, value, binds)
            }
            _ => return None,
        })
    }

    fn try_match_ctor(
        &mut self,
        name: &str,
        args: &[IrPattern],
        value: &Value,
        binds: &mut Vec<(VarId, Value)>,
    ) -> bool {
        if let [inner] = args
            && self.newtype_ctors.contains(&almide_base::intern::sym(name))
        {
            return self.try_match(inner, value, binds);
        }
        let Value::Variant { ctor, payload, .. } = value else { return false };
        if ctor.as_str() != name {
            return false;
        }
        match payload {
            VariantPayload::Unit => args.is_empty(),
            VariantPayload::Tuple(items) if items.len() == args.len() => args
                .iter()
                .zip(items.iter())
                .all(|(p, v)| self.try_match(p, v, binds)),
            _ => false,
        }
    }

    fn try_match_record(
        &mut self,
        name: &str,
        fields: &[IrFieldPattern],
        rest: bool,
        value: &Value,
        binds: &mut Vec<(VarId, Value)>,
    ) -> bool {
        let Some((obj_name, obj_fields)) = record_shape(value) else { return false };
        if !name.is_empty() && obj_name.is_none_or(|n| n.as_str() != name) {
            return false;
        }
        if !rest && fields.len() != obj_fields.len() {
            return false;
        }
        fields.iter().all(|fp| self.try_match_field(fp, obj_fields, binds))
    }

    fn try_match_field(
        &mut self,
        fp: &IrFieldPattern,
        obj_fields: &[(Sym, Value)],
        binds: &mut Vec<(VarId, Value)>,
    ) -> bool {
        let fname = fp.name.as_str();
        let Some((_, fv)) = obj_fields.iter().find(|(k, _)| k.as_str() == fname) else {
            return false;
        };
        match &fp.pattern {
            Some(sub) => self.try_match(sub, fv, binds),
            None => true,
        }
    }

    fn eval_binop(&mut self, op: BinOp, left: &IrExpr, right: &IrExpr, scope: &Scope) -> Flow {
        match op {
            BinOp::And => {
                let l = val!(self.eval_expr(left, scope));
                return match l {
                    Value::Bool(false) => Flow::val(Value::Bool(false)),
                    Value::Bool(true) => self.eval_expr(right, scope),
                    other => Flow::Abort(format!(
                        "internal: `and` on {}",
                        other.type_name()
                    )),
                };
            }
            BinOp::Or => {
                let l = val!(self.eval_expr(left, scope));
                return match l {
                    Value::Bool(true) => Flow::val(Value::Bool(true)),
                    Value::Bool(false) => self.eval_expr(right, scope),
                    other => Flow::Abort(format!("internal: `or` on {}", other.type_name())),
                };
            }
            _ => {}
        }

        let l = val!(self.eval_expr(left, scope));
        let r = val!(self.eval_expr(right, scope));
        let (l, r) = if matches!(op, BinOp::Eq | BinOp::Neq) {
            let sync = |v: Value, ty: &Ty| -> Result<Value, String> {
                let dynamic = match ty { Ty::Named(n, _) | Ty::Variant { name: n, .. } => n.as_str() == "Value", _ => false };
                if !dynamic { return Ok(v); }
                let canonical = Ty::Named(almide_base::intern::sym("Value"), vec![].into());
                match self.sync_value(&v, &canonical)? {
                    Some(value) => Ok(value),
                    None if matches!(v, Value::Int(_)) => Err("Value equality: no faithful arena read-back".into()),
                    None => Ok(v),
                }
            };
            let l = match sync(l, &left.ty) { Ok(v) => v, Err(e) => return Flow::Unsupported(e) };
            let r = match sync(r, &right.ty) { Ok(v) => v, Err(e) => return Flow::Unsupported(e) };
            (l, r)
        } else { (l, r) };
        if let Some(f) = self.eval_matrix_binop(op, &left.ty, &right.ty, &l, &r) {
            return f;
        }
        if matches!(left.ty, Ty::UInt64) || matches!(right.ty, Ty::UInt64) {
            if let Some(f) = Self::apply_binop_unsigned(op, &l, &r) {
                return f;
            }
        }
        if let Some(flow) = Self::narrow_div_overflow(op, &l, &r, &left.ty, &right.ty) {
            return flow;
        }
        let out = self.apply_binop(op, l, r);
        let out = if matches!(left.ty, Ty::Float32) || matches!(right.ty, Ty::Float32) {
            match out {
                Flow::Value(Value::Float(f)) => Flow::val(Value::Float(f as f32 as f64)),
                other => other,
            }
        } else {
            out
        };
        Self::narrow_wrap_flow(out, op, &left.ty, &right.ty)
    }

    fn narrow_div_overflow(op: BinOp, l: &Value, r: &Value, lt: &Ty, rt: &Ty) -> Option<Flow> {
        use BinOp::*;
        if !matches!(op, DivInt | ModInt) {
            return None;
        }
        let width = |t: &Ty| match t {
            Ty::Int8 => Some(8u32),
            Ty::Int16 => Some(16),
            Ty::Int32 => Some(32),
            _ => None,
        };
        let bits = width(lt).or_else(|| width(rt))?;
        let (Value::Int(a), Value::Int(b)) = (l, r) else { return None };
        let min = -(1i64 << (bits - 1));
        (*a == min && *b == -1).then(|| Flow::Abort("integer overflow".to_string()))
    }

    pub(crate) fn narrow_wrap_flow(flow: Flow, op: BinOp, lt: &Ty, rt: &Ty) -> Flow {
        use BinOp::*;
        if !matches!(op, AddInt | SubInt | MulInt | PowInt) {
            return flow;
        }
        let width = |t: &Ty| match t {
            Ty::Int8 => Some((8u32, true)),
            Ty::Int16 => Some((16, true)),
            Ty::Int32 => Some((32, true)),
            Ty::UInt8 => Some((8, false)),
            Ty::UInt16 => Some((16, false)),
            Ty::UInt32 => Some((32, false)),
            _ => None,
        };
        let Some((bits, signed)) = width(lt).or_else(|| width(rt)) else { return flow };
        let Flow::Value(Value::Int(v)) = flow else { return flow };
        let shift = 64 - bits;
        let wrapped = if signed { (v << shift) >> shift } else { (v as u64 & ((1u64 << bits) - 1)) as i64 };
        Flow::val(Value::Int(wrapped))
    }

    fn apply_binop_unsigned(op: BinOp, l: &Value, r: &Value) -> Option<Flow> {
        use BinOp::*;
        let (Value::Int(a), Value::Int(b)) = (l, r) else { return None };
        let (ua, ub) = (*a as u64, *b as u64);
        Some(match op {
            DivInt => match ua.checked_div(ub) {
                Some(v) => Flow::val(Value::Int(v as i64)),
                None => Flow::Abort(div_msg(*b)),
            },
            ModInt => match ua.checked_rem(ub) {
                Some(v) => Flow::val(Value::Int(v as i64)),
                None => Flow::Abort(div_msg(*b)),
            },
            Lt => Flow::val(Value::Bool(ua < ub)),
            Lte => Flow::val(Value::Bool(ua <= ub)),
            Gt => Flow::val(Value::Bool(ua > ub)),
            Gte => Flow::val(Value::Bool(ua >= ub)),
            _ => return None,
        })
    }

    pub(crate) fn apply_binop(&mut self, op: BinOp, l: Value, r: Value) -> Flow {
        use BinOp::*;
        match op {
            AddInt | SubInt | MulInt | DivInt | ModInt | PowInt => apply_binop_int(op, l, r),
            AddFloat | SubFloat | MulFloat | DivFloat | ModFloat | PowFloat => {
                apply_binop_float(op, l, r)
            }
            ConcatStr | ConcatList => self.apply_binop_concat(op, l, r),
            Eq | Neq | Lt | Gt | Lte | Gte => apply_binop_compare(op, l, r),
            MulMatrix | AddMatrix | SubMatrix | ScaleMatrix => {
                Flow::Unsupported("matrix arithmetic".into())
            }
            And | Or => unreachable!("short-circuited above"),
        }
    }

    fn apply_binop_concat(&mut self, op: BinOp, l: Value, r: Value) -> Flow {
        let (l, r) = match op {
            BinOp::ConcatStr => (self.coerce_block_str(l), self.coerce_block_str(r)),
            BinOp::ConcatList => (self.coerce_block_list(l), self.coerce_block_list(r)),
            _ => (l, r),
        };
        match (op, l, r) {
            (BinOp::ConcatStr, Value::Str(a), Value::Str(b)) => {
                let out = format!("{}{}", a, b);
                if self.det_in_user.get() {
                    self.det_fuel
                        .set(self.det_fuel.get().wrapping_sub(1 + (out.len() as i64 >> 4)));
                    if self.det_cut() {
                        return Flow::Return(Value::Int(0));
                    }
                }
                Flow::val(Value::str(out))
            }
            (BinOp::ConcatList, a, b)
                if matches!(a, Value::List(_) | Value::Range { .. })
                    && matches!(b, Value::List(_) | Value::Range { .. }) =>
            {
                let (Some(mut v), Some(tail)) = (a.as_iter_items(), b.as_iter_items()) else {
                    return Flow::Unsupported(
                        "range concat beyond the interp materialization cap                          (both backends take the C-197 resource path)"
                            .into(),
                    );
                };
                v.extend(tail);
                Flow::val(Value::list(v))
            }
            (op, a, b) => {
                let what = if matches!(op, BinOp::ConcatStr) { "string" } else { "list" };
                Flow::Abort(format!(
                    "internal: {} concat on {} and {}",
                    what,
                    a.type_name(),
                    b.type_name()
                ))
            }
        }
    }

    fn eval_unop(&mut self, op: UnOp, v: Value) -> Flow {
        match (op, v) {
            (UnOp::NegInt, Value::Int(n)) => Flow::val(Value::Int(n.wrapping_neg())),
            (UnOp::NegFloat, Value::Float(f)) => Flow::val(Value::Float(-f)),
            (UnOp::Not, Value::Bool(b)) => Flow::val(Value::Bool(!b)),
            (op, v) => Flow::Abort(format!(
                "internal: unop {:?} on {}",
                op,
                v.type_name()
            )),
        }
    }

    fn var_name(&self, id: VarId) -> String {
        if (id.0 as usize) < self.program.var_table.len() {
            self.program.var_table.get(id).name.to_string()
        } else {
            format!("v{}", id.0)
        }
    }
}

pub(crate) fn map_insert(entries: &mut Vec<(Value, Value)>, key: Value, value: Value) {
    if let Some(slot) = entries.iter_mut().find(|(k, _)| crate::value::key_eq(k, &key)) {
        slot.1 = value;
    } else {
        entries.push((key, value));
    }
}

fn int2(l: Value, r: Value, f: impl FnOnce(i64, i64) -> Flow) -> Flow {
    match (l, r) {
        (Value::Int(a), Value::Int(b)) => f(a, b),
        (a, b) => Flow::Abort(format!(
            "internal: int op on {} and {}",
            a.type_name(),
            b.type_name()
        )),
    }
}

fn float2(l: Value, r: Value, f: impl FnOnce(f64, f64) -> f64) -> Flow {
    match (l, r) {
        (Value::Float(a), Value::Float(b)) => Flow::val(Value::Float(f(a, b))),
        (a, b) => Flow::Abort(format!(
            "internal: float op on {} and {}",
            a.type_name(),
            b.type_name()
        )),
    }
}

fn int_pow(base: i64, exp: i64) -> Option<i64> {
    if exp < 0 {
        return None;
    }
    let (mut result, mut b, mut e) = (1i64, base, exp as u64);
    while e > 0 {
        if e & 1 == 1 {
            result = result.wrapping_mul(b);
        }
        e >>= 1;
        if e > 0 {
            b = b.wrapping_mul(b);
        }
    }
    Some(result)
}

fn div_msg(divisor: i64) -> String {
    if divisor == 0 {
        "division by zero".to_string()
    } else {
        "integer overflow".to_string()
    }
}

fn apply_binop_int(op: BinOp, l: Value, r: Value) -> Flow {
    use BinOp::*;
    match op {
        AddInt => int2(l, r, |a, b| Flow::val(Value::Int(a.wrapping_add(b)))),
        SubInt => int2(l, r, |a, b| Flow::val(Value::Int(a.wrapping_sub(b)))),
        MulInt => int2(l, r, |a, b| Flow::val(Value::Int(a.wrapping_mul(b)))),
        DivInt => int2(l, r, |a, b| match a.checked_div(b) {
            Some(v) => Flow::val(Value::Int(v)),
            None => Flow::Abort(div_msg(b)),
        }),
        ModInt => int2(l, r, |a, b| match a.checked_rem(b) {
            Some(v) => Flow::val(Value::Int(v)),
            None => Flow::Abort(div_msg(b)),
        }),
        PowInt => int2(l, r, |a, b| match int_pow(a, b) {
            Some(v) => Flow::val(Value::Int(v)),
            None => Flow::Abort("negative exponent".to_string()),
        }),
        op => Flow::Abort(format!("internal: no rule for binop {:?}", op)),
    }
}

fn apply_binop_float(op: BinOp, l: Value, r: Value) -> Flow {
    use BinOp::*;
    match op {
        AddFloat => float2(l, r, |a, b| a + b),
        SubFloat => float2(l, r, |a, b| a - b),
        MulFloat => float2(l, r, |a, b| a * b),
        DivFloat => float2(l, r, |a, b| a / b),
        ModFloat => float2(l, r, |a, b| a % b),
        PowFloat => float2(l, r, crate::vendored_libm::almide_rt_libm_pow),
        op => Flow::Abort(format!("internal: no rule for binop {:?}", op)),
    }
}

fn apply_binop_compare(op: BinOp, l: Value, r: Value) -> Flow {
    use BinOp::*;
    use std::cmp::Ordering;
    match op {
        Eq => return Flow::val(Value::Bool(l == r)),
        Neq => return Flow::val(Value::Bool(l != r)),
        _ => {}
    }
    let Some(ord) = l.partial_cmp_val(&r) else {
        return Flow::val(Value::Bool(false));
    };
    let res = match op {
        Lt => ord == Ordering::Less,
        Gt => ord == Ordering::Greater,
        Lte => ord != Ordering::Greater,
        Gte => ord != Ordering::Less,
        op => return Flow::Abort(format!("internal: no rule for binop {:?}", op)),
    };
    Flow::val(Value::Bool(res))
}

fn carrier_payload<'v>(pattern: &IrPattern, value: &'v Value) -> Option<&'v Value> {
    match (pattern, value) {
        (IrPattern::Some { .. }, Value::Option(Some(v)))
        | (IrPattern::Ok { .. }, Value::Result(Ok(v)))
        | (IrPattern::Err { .. }, Value::Result(Err(v))) => Some(v.as_ref()),
        _ => None,
    }
}

fn record_shape(value: &Value) -> Option<(Option<Sym>, &Vec<(Sym, Value)>)> {
    match value {
        Value::Record { name, fields } => Some((*name, fields)),
        Value::Variant { ctor, payload: VariantPayload::Record(fields), .. } => {
            Some((Some(*ctor), fields))
        }
        _ => None,
    }
}
