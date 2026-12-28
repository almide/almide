impl<'a> Interpreter<'a> {
    fn eval_module_call(
        &mut self,
        module: Sym,
        func: Sym,
        args: &[IrExpr],
        scope: &Scope,
    ) -> Flow {
        if almide_ir::meter_plan::INLINED_CALLBACK_MODULES.contains(&module.as_str()) {
            let written = args.iter().filter(|a| matches!(a.kind, IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. }));
            self.library_callbacks.borrow_mut().extend(written.map(|a| a as *const IrExpr as usize));
        }
        if crate::dispatch::is_hof(module.as_str(), func.as_str()) {
            return self.eval_hof(module, func, args, scope);
        }

        if crate::hofs::is_inplace_mutating_op(module.as_str(), func.as_str()) {
            return self.eval_inplace_mutation(module, func, args, scope);
        }

        if module.as_str() == "fan" && func.as_str() == "any" {
            return self.eval_fan_any(args, scope);
        }

        let mut evaled = Vec::with_capacity(args.len());
        for a in args {
            evaled.push(val!(self.eval_expr(a, scope)));
        }
        if let Some(flow) = self.eval_numeric_carrier(module, func, args, &evaled) {
            return flow;
        }
        if let Some(flow) = self.eval_io_stream_write(module, func, args, &evaled) {
            return flow;
        }
        if module.as_str() == "value" && func.as_str() == "__set_path_steps" {
            let pure = almide_base::intern::sym("__set_path_pure");
            let Some(def) = self.bundled_fn(module, pure) else {
                return self.dispatch_module_resolved(module, pure, evaled);
            };
            let mut synced = Vec::with_capacity(evaled.len());
            for (v, p) in evaled.iter().zip(&def.params) {
                match self.sync_value(v, &p.ty) {
                    Ok(r) => synced.push(r.unwrap_or_else(|| v.clone())),
                    Err(why) => return Flow::Unsupported(why),
                }
            }
            let depth = std::mem::replace(&mut self.pool_depth, 0);
            let root = self.root_scope();
            let flow = self.call_function(def, synced, &root);
            let flow = self.sync_block_return(def, flow);
            self.pool_depth = depth;
            return flow;
        }
        if module.as_str() == "prim" && func.as_str() == "handle" {
            self.handle_arg_ty = args.first().map(|a| a.ty.clone());
        }
        self.container_arg_tys = Some(args.iter().map(|a| a.ty.clone()).collect());
        self.bundled_mut_gated = None;
        let flow = self.dispatch_module_resolved(module, func, evaled);
        match self.bundled_mut_gated.take() {
            Some((m, def, evaled)) if m == module && def.name == func && matches!(flow, Flow::Unsupported(_)) => {
                self.finish_lowered_fn_call(def, args, evaled, scope)
            }
            _ => flow,
        }
    }

    fn eval_fan_any(&mut self, args: &[IrExpr], scope: &Scope) -> Flow {
        let [thunks_expr] = args else {
            return Flow::Unsupported(format!(
                "fan.any with {} args (thunk-list ABI takes 1)",
                args.len()
            ));
        };
        let thunks_val = val!(self.eval_expr(thunks_expr, scope));
        let Value::List(thunks) = thunks_val else {
            return Flow::Unsupported("fan.any over a non-list thunk carrier".to_string());
        };
        for t in thunks.iter() {
            let Value::Closure(clo) = t else {
                return Flow::Unsupported("fan.any arm that is not a thunk closure".to_string());
            };
            let v = val!(self.apply_closure(clo, Vec::new()));
            match v {
                ok @ Value::Result(Ok(_)) => return Flow::val(ok),
                Value::Result(Err(_)) => {}
                pure => return Flow::val(Value::Result(Ok(Box::new(pure)))),
            }
        }
        Flow::val(Value::Result(Err(Box::new(Value::str(
            "fan.any: all candidates failed".to_string(),
        )))))
    }

    fn eval_inplace_mutation(
        &mut self,
        module: Sym,
        func: Sym,
        args: &[IrExpr],
        scope: &Scope,
    ) -> Flow {
        let (m, f) = (module.as_str(), func.as_str());
        let call_ty = self.call_result_ty.take();
        if !crate::inplace::writes_back(m, f) {
            return Flow::Unsupported(format!(
                "in-place byte-level buffer write `{m}.{f}` (writes a scalar into a \
                 buffer at an offset; each carries its own bounds rule and byte \
                 order — issue #1021)"
            ));
        }
        let Some(recv) = args.first().and_then(crate::inplace::receiver_var) else {
            return self.eval_inplace_on_temporary(m, f, args, scope, call_ty.as_ref());
        };
        let mut rest = Vec::with_capacity(args.len().saturating_sub(1));
        for a in &args[1..] {
            rest.push(val!(self.eval_expr(a, scope)));
        }
        if let Some(Some(msg)) = scope.with_slot(recv, |slot| crate::inplace::put_out_of_range(m, f, slot, &rest)) {
            return self.put_abort(msg);
        }
        match scope.with_slot(recv, |slot| {
            crate::inplace::apply(m, f, slot, rest).map(|out| moved_back(m, f, out, slot, call_ty.as_ref()))
        }) {
            Some(Some(out)) => Flow::val(out),
            Some(None) => Flow::Abort(format!("internal: malformed `{m}.{f}` receiver or args")),
            None => Flow::Abort(format!("internal: `{m}.{f}` on an unbound receiver")),
        }
    }

    fn put_abort(&self, msg: String) -> Flow {
        self.panicked.set(true);
        Flow::Abort(msg)
    }

    fn eval_inplace_on_temporary(
        &mut self,
        m: &str,
        f: &str,
        args: &[IrExpr],
        scope: &Scope,
        call_ty: Option<&almide_lang::types::Ty>,
    ) -> Flow {
        let Some(recv) = args.first() else {
            return Flow::Abort(format!("internal: `{m}.{f}` with no receiver"));
        };
        if let Some((id, path)) = member_path(recv) {
            let mut rest = Vec::with_capacity(args.len().saturating_sub(1));
            for a in &args[1..] {
                rest.push(val!(self.eval_expr(a, scope)));
            }
            let mut oob = None;
            let applied = scope.with_slot(id, |slot| {
                let mut cur = slot;
                for field in &path {
                    let Value::Record { fields, .. } = cur else { return None };
                    let fields = std::rc::Rc::make_mut(fields);
                    cur = &mut fields.iter_mut().find(|(k, _)| k == field)?.1;
                }
                oob = crate::inplace::put_out_of_range(m, f, cur, &rest);
                if oob.is_some() {
                    return Some(Value::Unit);
                }
                crate::inplace::apply(m, f, cur, rest).map(|out| moved_back(m, f, out, cur, call_ty))
            });
            if let Some(msg) = oob {
                return self.put_abort(msg);
            }
            return match applied {
                Some(Some(out)) => Flow::val(out),
                Some(None) => Flow::Abort(format!(
                    "internal: `{m}.{f}` through a record field the binding does not hold"
                )),
                None => Flow::Abort(format!("internal: `{m}.{f}` on an unbound record receiver")),
            };
        }
        let shape = match &recv.kind {
            IrExprKind::Call { .. } => None,
            IrExprKind::Member { .. } => Some("a record field"),
            IrExprKind::IndexAccess { .. } | IrExprKind::TupleIndex { .. } => Some("an index"),
            _ => Some("a non-call expression"),
        };
        if let Some(shape) = shape {
            return Flow::Unsupported(format!(
                "in-place container mutation `{m}.{f}` through {shape} receiver \
                 (the backends write through it; this frame has no single binding \
                 to write back to)"
            ));
        }
        let mut temp = val!(self.eval_expr(recv, scope));
        let mut rest = Vec::with_capacity(args.len().saturating_sub(1));
        for a in &args[1..] {
            rest.push(val!(self.eval_expr(a, scope)));
        }
        if let Some(msg) = crate::inplace::put_out_of_range(m, f, &temp, &rest) {
            return self.put_abort(msg);
        }
        match crate::inplace::apply(m, f, &mut temp, rest) {
            Some(out) => Flow::val(moved_back(m, f, out, &temp, call_ty)),
            None => Flow::Abort(format!("internal: malformed `{m}.{f}` receiver or args")),
        }
    }

    pub(crate) fn budget_prim_rt(&mut self, symbol: &str, args: &[Value]) -> Flow {
        let int0 = || match args.first() {
            Some(Value::Int(n)) => *n,
            _ => 0,
        };
        match symbol {
            "almide_rt_prim_budget_enter" => {
                let units = (int0() / almide_lang::time_units::CM1_NS_PER_CHARGE).max(0);
                self.det_entry.set(units);
                let saved = self.det_fuel.get();
                self.det_saved.set(saved);
                if units < saved {
                    self.det_fuel.set(units);
                }
                self.det_region_depth.set(self.det_region_depth.get() + 1);
                Flow::val(Value::Int(saved))
            }
            "almide_rt_prim_budget_exhausted" => {
                if self.det_entry.get() >= 0 {
                    self.det_verdict.set(i64::from(self.det_fuel.get() < 0));
                    let consumed = self.det_entry.get() - self.det_fuel.get();
                    self.det_spend.set(consumed);
                    self.det_fuel.set(self.det_saved.get() - consumed);
                    self.det_entry.set(-1);
                    self.det_region_depth.set(self.det_region_depth.get().saturating_sub(1));
                }
                Flow::val(Value::Int(self.det_verdict.get()))
            }
            "almide_rt_prim_budget_exit" => {
                self.det_verdict.set(i64::from(self.det_fuel.get() < 0));
                let consumed = self.det_entry.get() - self.det_fuel.get();
                self.det_spend.set(consumed);
                self.det_fuel.set(int0() - consumed);
                self.det_entry.set(-1);
                self.det_region_depth.set(self.det_region_depth.get().saturating_sub(1));
                Flow::val(Value::Int(0))
            }
            "almide_rt_prim_budget_spend" => Flow::val(Value::Int(self.det_spend.get())),
            "almide_rt_prim_timeout_enter" => {
                let saved = self.t_deadline.get();
                let now = if Self::omega_replay() >= 0 { 0 } else { self.wall_now_ns() };
                let dl = now.saturating_add(int0());
                if dl < saved {
                    self.t_deadline.set(dl);
                }
                self.det_region_depth.set(self.det_region_depth.get() + 1);
                Flow::val(Value::Int(saved))
            }
            "almide_rt_prim_timeout_exit" => {
                self.close_deadline(int0());
                Flow::val(Value::Int(0))
            }
            "almide_rt_prim_timeout_hit" => Flow::val(Value::Int(self.t_verdict.get())),
            other => self.race_prim_rt(other, args),
        }
    }

    pub(crate) fn close_deadline(&mut self, saved: i64) {
        if self.t_hit.get() && almide_base::env::flag("ALMIDE_OMEGA_RECORD") {
            self.stderr.push_str(&format!("__ALMD_OMEGA {}\n", self.t_ord.get()));
        }
        self.leave_deadline(saved);
    }

    pub(crate) fn leave_deadline(&mut self, saved: i64) {
        let hit = self.t_hit.get();
        self.t_verdict.set(hit as i64);
        let outer = saved != i64::MAX
            && (saved == self.t_deadline.get() || (Self::omega_replay() < 0 && self.wall_now_ns() >= saved));
        self.t_hit.set(hit && outer);
        self.t_deadline.set(saved);
        self.det_region_depth.set(self.det_region_depth.get().saturating_sub(1));
    }

    pub(crate) fn dispatch_module_resolved(
        &mut self,
        module: Sym,
        func: Sym,
        mut args: Vec<Value>,
    ) -> Flow {
        let sleeps = (module.as_str(), func.as_str()) == ("env", "sleep_ms");
        if self.t_deadline.get() == i64::MAX
            || !self.det_in_user.get()
            || !(sleeps || almide_ir::runtime_use::starts_within_a_deadline(module.as_str(), func.as_str()))
        {
            return self.dispatch_module_itself(module, func, args);
        }
        if self.wall_hit() {
            return Flow::Cut;
        }
        let live = Self::omega_replay() < 0;
        if let (true, true, Some(Value::Int(ms))) = (sleeps, live, args.first_mut()) {
            let left = self.t_deadline.get().saturating_sub(self.wall_now_ns()).max(0);
            *ms = (*ms).min(left / 1_000_000 + 1);
        }
        let flow = self.dispatch_module_itself(module, func, args);
        if live && self.wall_now_ns() >= self.t_deadline.get() {
            self.t_hit.set(true);
            return Flow::Cut;
        }
        flow
    }

    fn dispatch_module_itself(&mut self, module: Sym, func: Sym, args: Vec<Value>) -> Flow {
        if module.as_str() == "process" && func.as_str() == "exit" {
            let code = match args.first() {
                Some(Value::Int(n)) => *n,
                _ => 1,
            };
            return Flow::Exit(code);
        }
        if let Some(result) = self.eval_container_op(module.as_str(), func.as_str(), &args) {
            return result;
        }

        if let Some(flow) = self.prim_floor(module.as_str(), func.as_str(), &args) {
            return flow;
        }
        if let Some(flow) = self.state_stub_floor(module.as_str(), func.as_str(), &args) {
            return flow;
        }
        let floor_first = self.pool_depth > 0;
        if floor_first {
            if let Some(result) = crate::bridge::dispatch(module.as_str(), func.as_str(), &args) {
                self.record_bridge_floor(module, func);
                return result;
            }
        }
        let func = if self.pool_depth == 0 && module.as_str() == "fs" {
            Self::fold_lines_family_twin(func, &args).unwrap_or(func)
        } else {
            func
        };
        let (func, func_def, gate_mut) = match self.resolve_body_for_arity(module, func, args.len()) {
            Ok(found) => found,
            Err(why) => {
                if let Some(flow) = self.eval_bundled_surface(module, func, &args) {
                    return flow;
                }
                if floor_first {
                    return Flow::Unsupported(why);
                }
                return self.no_body_fallback(module, func, args, why);
            }
        };
        if gate_mut && func_def.params.iter().any(|p| p.is_mut) {
            let why = format!(
                "module call `{}.{}` with a `mut` parameter through the \
                 eager dispatch path (no caller lvalue to copy out — #1022)",
                module.as_str(),
                func.as_str()
            );
            return self.abstain_or_bridge(floor_first, module, func, &args, why);
        }
        let root = self.root_scope();
        let flow = self.call_pool_tier(func_def, args.clone(), &root);
        let flow = self.sync_at_pool_boundary(func_def, flow);
        match flow {
            Flow::Unsupported(why) => self.abstain_or_bridge(floor_first, module, func, &args, why),
            other => other,
        }
    }

    fn prim_floor(&mut self, module: &str, func: &str, args: &[Value]) -> Option<Flow> {
        if module != "prim" {
            return None;
        }
        if let Some(flow) = self.heap_prim(func, args) {
            return Some(flow);
        }
        match func {
            "die" => Some(self.prim_die(args)),
            "args_get_list" => {
                let items: Vec<Value> =
                    self.args.iter().map(|s| Value::str(s.clone())).collect();
                Some(Flow::val(Value::list(items)))
            }
            "env_get" => {
                let Some(Value::Str(name)) = args.first() else {
                    return Some(Flow::Abort("internal: prim.env_get expects a String".into()));
                };
                let value = crate::bridge::env_overlay_get(name.as_str())
                    .unwrap_or_else(|| std::env::var(name.as_str()).ok());
                Some(Flow::val(Value::Option(value.map(|v| Box::new(Value::str(v))))))
            }
            _ => self.vfs_prim(func, args),
        }
    }

    fn prim_die(&self, args: &[Value]) -> Flow {
        let Some(addr) = heap_addr(args.first()) else {
            return Flow::Unsupported("prim.die with a non-address".into());
        };
        let Some((bytes, _)) = self.heap.block_bytes(addr) else {
            return Flow::Unsupported("prim.die outside this heap's arena".into());
        };
        let msg = String::from_utf8_lossy(&bytes).into_owned();
        let Some(reason) = msg
            .strip_prefix("Error: ")
            .and_then(|m| m.strip_suffix('\n'))
        else {
            return Flow::Unsupported(
                "prim.die with a message outside the Error:-line contract".into(),
            );
        };
        Flow::Abort(reason.to_string())
    }

    fn call_pool_tier(
        &mut self,
        func: &'a almide_ir::IrFunction,
        args: Vec<Value>,
        root: &Scope,
    ) -> Flow {
        self.call_function(func, args, root)
    }

    fn sync_at_pool_boundary(
        &self,
        func_def: &'a almide_ir::IrFunction,
        flow: Flow,
    ) -> Flow {
        if self.pool_depth > 0 {
            return flow;
        }
        self.sync_block_return(func_def, flow)
    }

    pub(crate) fn sync_block_return(&self, func_def: &'a almide_ir::IrFunction, flow: Flow) -> Flow {
        let Flow::Value(v) = &flow else { return flow };
        match self.sync_value(v, &func_def.ret_ty) {
            Ok(Some(rebuilt)) => Flow::Value(rebuilt),
            Ok(None) => flow,
            Err(why) => Flow::Unsupported(why),
        }
    }

    pub(crate) fn sync_flow_typed(&self, flow: Flow, ty: &Ty) -> Flow {
        let Flow::Value(v) = &flow else { return flow };
        match self.sync_value(v, ty) {
            Ok(Some(rebuilt)) => Flow::Value(rebuilt),
            Ok(None) => flow,
            Err(why) => Flow::Unsupported(why),
        }
    }
}

fn member_path(recv: &IrExpr) -> Option<(almide_ir::VarId, Vec<almide_base::intern::Sym>)> {
    let mut path = Vec::new();
    let mut cur = recv;
    loop {
        match &cur.kind {
            IrExprKind::Member { object, field } => {
                path.push(*field);
                cur = object;
            }
            IrExprKind::Var { id } if !path.is_empty() => {
                path.reverse();
                return Some((*id, path));
            }
            _ => return None,
        }
    }
}

fn moved_back(m: &str, f: &str, out: Value, buf: &Value, call_ty: Option<&almide_lang::types::Ty>) -> Value {
    use almide_lang::types::Ty;
    if !almide_ir::mut_args::stdlib_fn_has_almide_body(m, f) {
        return out;
    }
    match (out, call_ty) {
        (Value::Unit, Some(t)) if !matches!(t, Ty::Unit) => buf.clone(),
        (Value::Unit, _) => Value::Unit,
        (out, Some(Ty::Tuple(_))) => Value::tuple(vec![out, buf.clone()]),
        (out, _) => out,
    }
}
