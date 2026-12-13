struct ForInBinder<'v> {
    var: VarId,
    var_tuple: Option<&'v [VarId]>,
}

struct RangeSpec {
    start: i64,
    end: i64,
    inclusive: bool,
}

enum LoopStep {
    Next,
    Break,
    Signal(Flow),
}

impl<'a> Interpreter<'a> {
    fn run_loop_body(&mut self, body: &[IrStmt], frame: &Scope) -> LoopStep {
        for stmt in body {
            match self.exec_stmt(stmt, frame) {
                Ok(()) => {}
                Err(Flow::Break) => return LoopStep::Break,
                Err(Flow::Continue) => return LoopStep::Next,
                Err(other) => return LoopStep::Signal(other),
            }
        }
        LoopStep::Next
    }

    fn bind_for_in_item(
        frame: &Scope,
        var: VarId,
        var_tuple: Option<&[VarId]>,
        item: Value,
    ) -> Option<Flow> {
        let Some(vars) = var_tuple else {
            frame.bind(var, item);
            return None;
        };
        match &item {
            Value::Tuple(elems) if elems.len() == vars.len() => {
                for (vid, ev) in vars.iter().zip(elems.iter()) {
                    frame.bind(*vid, ev.clone());
                }
                None
            }
            _ => Some(Flow::Abort(
                "internal: for-in tuple destructure shape mismatch".into(),
            )),
        }
    }

    fn eval_for_in(
        &mut self,
        var: VarId,
        var_tuple: Option<&[VarId]>,
        iterable: &IrExpr,
        body: &[IrStmt],
        scope: &Scope,
    ) -> Flow {
        let iter_v = val!(self.eval_expr(iterable, scope));
        let items: Vec<Value> = match &iter_v {
            Value::Range { start, end, inclusive } => {
                return self.eval_for_in_range(
                    ForInBinder { var, var_tuple },
                    RangeSpec { start: *start, end: *end, inclusive: *inclusive },
                    body,
                    scope,
                );
            }
            _ => match iter_v.as_iter_items() {
                Some(items) => items,
                None => {
                    return Flow::Abort(format!(
                        "internal: for-in over non-iterable {}",
                        iter_v.type_name()
                    ))
                }
            },
        };
        for item in items {
            if let Err(f) = self.step() {
                return f;
            }
            self.det_charge();
            if self.det_cut() {
                return Flow::Return(Value::Int(0));
            }
            let frame = scope.child();
            if let Some(abort) = Self::bind_for_in_item(&frame, var, var_tuple, item) {
                return abort;
            }
            match self.run_loop_body(body, &frame) {
                LoopStep::Next => {}
                LoopStep::Break => return Flow::val(Value::Unit),
                LoopStep::Signal(f) => return f,
            }
        }
        self.det_charge();
        Flow::val(Value::Unit)
    }

    fn eval_for_in_range(
        &mut self,
        binder: ForInBinder<'_>,
        range: RangeSpec,
        body: &[IrStmt],
        scope: &Scope,
    ) -> Flow {
        let ForInBinder { var, var_tuple } = binder;
        let RangeSpec { start, end, inclusive } = range;
        let Some(last) = crate::value::range_last(start, end, inclusive) else {
            self.det_charge();
            return Flow::val(Value::Unit);
        };
        let mut i = start;
        loop {
            if let Err(f) = self.step() {
                return f;
            }
            self.det_charge();
            if self.det_cut() {
                return Flow::Return(Value::Int(0));
            }
            let frame = scope.child();
            if var_tuple.is_some() {
                return Flow::Abort(
                    "internal: for-in tuple destructure shape mismatch".into(),
                );
            }
            frame.bind(var, Value::Int(i));
            match self.run_loop_body(body, &frame) {
                LoopStep::Next => {}
                LoopStep::Break => return Flow::val(Value::Unit),
                LoopStep::Signal(f) => return f,
            }
            if i == last {
                break;
            }
            i += 1;
        }
        self.det_charge();
        Flow::val(Value::Unit)
    }

    fn eval_while(&mut self, cond: &IrExpr, body: &[IrStmt], scope: &Scope) -> Flow {
        loop {
            if let Err(f) = self.step() {
                return f;
            }
            self.det_charge();
            if self.det_cut() {
                return Flow::Return(Value::Int(0));
            }
            let c = val!(self.eval_expr(cond, scope));
            match c {
                Value::Bool(true) => {}
                Value::Bool(false) => return Flow::val(Value::Unit),
                other => {
                    return Flow::Abort(format!(
                        "internal: while-condition is {} not Bool",
                        other.type_name()
                    ))
                }
            }
            let frame = scope.child();
            match self.run_loop_body(body, &frame) {
                LoopStep::Next => {}
                LoopStep::Break => return Flow::val(Value::Unit),
                LoopStep::Signal(f) => return f,
            }
        }
    }

    fn exec_stmt(&mut self, stmt: &IrStmt, scope: &Scope) -> Result<(), Flow> {
        if let Err(f) = self.step() {
            return Err(f);
        }
        match &stmt.kind {
            IrStmtKind::Bind { var, value, ty, .. } => {
                let v = self.eval_value(value, scope)?;
                if matches!(ty, almide_lang::types::Ty::Bytes) {
                    scope.bind_bytes(*var, v);
                } else {
                    scope.bind(*var, v);
                }
                Ok(())
            }
            IrStmtKind::BindDestructure { pattern, value } => {
                self.exec_stmt_destructure(pattern, value, scope)
            }
            IrStmtKind::Assign { var, value } => self.exec_stmt_assign(*var, value, scope),
            IrStmtKind::IndexAssign { target, index, value } => {
                self.exec_stmt_index_assign(*target, index, value, scope)
            }
            IrStmtKind::MapInsert { target, key, value } => {
                self.exec_stmt_map_insert(*target, key, value, scope)
            }
            IrStmtKind::FieldAssign { target, field, value } => {
                self.exec_stmt_field_assign(*target, *field, value, scope)
            }
            IrStmtKind::Guard { cond, else_ } => self.exec_stmt_guard(cond, else_, scope),
            IrStmtKind::Expr { expr } => {
                self.eval_value(expr, scope)?;
                Ok(())
            }
            IrStmtKind::Comment { .. } => Ok(()),

            IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => Ok(()),
            IrStmtKind::ListSwap { .. }
            | IrStmtKind::ListReverse { .. }
            | IrStmtKind::ListRotateLeft { .. }
            | IrStmtKind::ListCopySlice { .. } => unreachable!(
                "list peephole stmt is codegen-inserted (PeepholePass); interp runs pre-codegen"
            ),
        }
    }

    pub(crate) fn eval_value(&mut self, expr: &IrExpr, scope: &Scope) -> Result<Value, Flow> {
        match self.eval_expr(expr, scope) {
            Flow::Value(v) => Ok(v),
            other => Err(other),
        }
    }

    fn exec_stmt_destructure(
        &mut self,
        pattern: &almide_ir::IrPattern,
        value: &IrExpr,
        scope: &Scope,
    ) -> Result<(), Flow> {
        let v = self.eval_value(value, scope)?;
        let mut binds = Vec::new();
        if !self.try_match(pattern, &v, &mut binds) {
            return Err(Flow::Abort("internal: irrefutable destructure failed".into()));
        }
        for (id, val) in binds {
            scope.bind(id, val);
        }
        Ok(())
    }

    fn exec_stmt_assign(
        &mut self,
        var: almide_ir::VarId,
        value: &IrExpr,
        scope: &Scope,
    ) -> Result<(), Flow> {
        let v = self.eval_value(value, scope)?;
        if !scope.assign(var, v) {
            return Err(Flow::Abort(format!(
                "internal: assign to unbound variable {:?}",
                var
            )));
        }
        Ok(())
    }

    fn exec_stmt_guard(&mut self, cond: &IrExpr, else_: &IrExpr, scope: &Scope) -> Result<(), Flow> {
        match self.eval_value(cond, scope)? {
            Value::Bool(true) => Ok(()),
            Value::Bool(false) => match self.eval_expr(else_, scope) {
                Flow::Value(v) => Err(Flow::Return(v)),
                other => Err(other),
            },
            other => Err(Flow::Abort(format!(
                "internal: guard condition is {} not Bool",
                other.type_name()
            ))),
        }
    }

    fn exec_stmt_index_assign(
        &mut self,
        target: VarId,
        index: &IrExpr,
        value: &IrExpr,
        scope: &Scope,
    ) -> Result<(), Flow> {
        let iv = match self.eval_expr(index, scope) {
            Flow::Value(v) => v,
            other => return Err(other),
        };
        let vv = match self.eval_expr(value, scope) {
            Flow::Value(v) => v,
            other => return Err(other),
        };
        let Value::Int(i) = iv else {
            return Err(Flow::Abort(format!(
                "internal: malformed index-assign (index is {})",
                iv.type_name()
            )));
        };
        let addr_write = scope.with_slot(target, |slot| match slot {
            Value::Int(a) => Some(*a),
            _ => None,
        });
        if let Some(Some(addr)) = addr_write {
            let Value::Int(v) = vv else {
                return Err(Flow::Unsupported(
                    "index-assign of a non-scalar into an address-model list".into(),
                ));
            };
            let base = u32::try_from(addr)
                .map_err(|_| Flow::Abort("index-assign outside this heap's arena".into()))?;
            let count = self
                .heap
                .load(base + almide_layout::LEN.offset, 4)
                .ok_or_else(|| Flow::Abort("index-assign outside this heap's arena".into()))?;
            if i < 0 || i >= count {
                return Err(Flow::Abort("index out of bounds".into()));
            }
            return self
                .heap
                .store(base + almide_layout::PAYLOAD + (i as u32) * 8, 8, v)
                .ok_or_else(|| Flow::Abort("index-assign outside this heap's arena".into()));
        }
        let is_bytes = scope.is_bytes(target);
        scope
            .with_slot(target, |slot| match slot {
                Value::List(xs) => {
                    if i < 0 || (i as usize) >= xs.len() {
                        return Err(Flow::Abort("index out of bounds".into()));
                    }
                    let vv = match vv {
                        Value::Int(n) if is_bytes => Value::Int(n & 0xFF),
                        other => other,
                    };
                    Rc::make_mut(xs)[i as usize] = vv;
                    Ok(())
                }
                other => Err(Flow::Abort(format!(
                    "internal: malformed index-assign (target v{} slot is {})",
                    target.0,
                    other.type_name()
                ))),
            })
            .ok_or_else(|| Flow::Abort("internal: index-assign to unbound list".into()))?
    }

    fn exec_stmt_map_insert(
        &mut self,
        target: VarId,
        key: &IrExpr,
        value: &IrExpr,
        scope: &Scope,
    ) -> Result<(), Flow> {
        let kv = match self.eval_expr(key, scope) {
            Flow::Value(v) => v,
            other => return Err(other),
        };
        let vv = match self.eval_expr(value, scope) {
            Flow::Value(v) => v,
            other => return Err(other),
        };
        scope
            .with_slot(target, |slot| match slot {
                Value::Map(entries) => {
                    map_insert(Rc::make_mut(entries), kv, vv);
                    Ok(())
                }
                _ => Err(Flow::Abort("internal: map-insert on non-Map".into())),
            })
            .ok_or_else(|| Flow::Abort("internal: map-insert to unbound map".into()))?
    }

    fn exec_stmt_field_assign(
        &mut self,
        target: VarId,
        field: Sym,
        value: &IrExpr,
        scope: &Scope,
    ) -> Result<(), Flow> {
        let vv = match self.eval_expr(value, scope) {
            Flow::Value(v) => v,
            other => return Err(other),
        };
        scope
            .with_slot(target, |slot| match slot {
                Value::Record { fields, .. } => {
                    let fields = Rc::make_mut(fields);
                    if let Some(slot) = fields.iter_mut().find(|(k, _)| *k == field) {
                        slot.1 = vv;
                    } else {
                        fields.push((field, vv));
                    }
                    Ok(())
                }
                _ => Err(Flow::Abort("internal: field-assign on non-Record".into())),
            })
            .ok_or_else(|| Flow::Abort("internal: field-assign to unbound record".into()))?
    }
}
