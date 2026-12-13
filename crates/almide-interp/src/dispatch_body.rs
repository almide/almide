impl<'a> Interpreter<'a> {
    pub(crate) fn eval_named_stdlib_impl(
        &mut self,
        func: &'a almide_ir::IrFunction,
        m: Sym,
        f: Sym,
        evaled: Vec<Value>,
    ) -> Flow {
        if let Some(result) = self.eval_container_op(m.as_str(), f.as_str(), &evaled) {
            return result;
        }
        let floor_first = self.pool_depth > 0;
        if floor_first
            && let Some(result) = crate::bridge::dispatch(m.as_str(), f.as_str(), &evaled)
        {
            self.record_bridge_floor(m, f);
            return result;
        }
        let root = self.root_scope();
        let flow = self.call_pool_tier(func, evaled.clone(), &root);
        let flow = self.sync_at_pool_boundary(func, flow);
        match flow {
            Flow::Unsupported(why) => self.abstain_or_bridge(floor_first, m, f, &evaled, why),
            other => other,
        }
    }

    fn resolve_body_for_arity(
        &self,
        module: Sym,
        func: Sym,
        arity: usize,
    ) -> Result<(Sym, &'a almide_ir::IrFunction, bool), String> {
        let Some((func_def, gate_mut)) = self.resolve_lowered_body(module, func) else {
            return Err(format!("{}.{}: no lowered body", module, func));
        };
        if func_def.params.len() == arity {
            return Ok((func, func_def, gate_mut));
        }
        let twin = almide_base::intern::sym(&format!("{}{}", func.as_str(), arity));
        match self.resolve_lowered_body(module, twin) {
            Some((d, g)) if d.params.len() == arity => Ok((twin, d, g)),
            _ => Err(format!(
                "{}.{} called with {} argument(s); its lowered body takes {}",
                module,
                func,
                arity,
                func_def.params.len()
            )),
        }
    }

    fn abstain_or_bridge(&mut self, floor_first: bool, module: Sym, func: Sym, args: &[Value], why: String) -> Flow {
        if floor_first {
            Flow::Unsupported(why)
        } else {
            self.bridge_fallback(module, func, args, why)
        }
    }

    pub(crate) fn record_bridge_floor(&mut self, module: Sym, func: Sym) {
        if module.as_str() == "prim" {
            return;
        }
        let name = format!("{}.{}", module, func);
        let mut seen = self.bridge_fallbacks.borrow_mut();
        if !seen.iter().any(|(n, _)| *n == name) {
            seen.push((name, "floor: consumed inside a self-hosted body".to_string()));
        }
    }

    fn bridge_fallback(&mut self, module: Sym, func: Sym, args: &[Value], why: String) -> Flow {
        self.try_bridge(module, func, args, why).unwrap_or_else(Flow::Unsupported)
    }

    fn try_bridge(&mut self, module: Sym, func: Sym, args: &[Value], why: String) -> Result<Flow, String> {
        match crate::bridge::dispatch(module.as_str(), func.as_str(), args) {
            Some(result) => {
                if module.as_str() != "prim" {
                    self.bridge_fallbacks.borrow_mut().push((format!("{}.{}", module, func), why));
                }
                Ok(result)
            }
            None => Err(why),
        }
    }

    fn no_body_fallback(&mut self, module: Sym, func: Sym, args: Vec<Value>, why: String) -> Flow {
        let why = match self.try_bridge(module, func, &args, why) {
            Ok(answered) => return answered,
            Err(why) => why,
        };
        let Some(def) = self.bundled_fn(module, func) else {
            return Flow::Unsupported(why);
        };
        if def.params.len() != args.len() {
            return Flow::Unsupported(why);
        }
        if def.params.iter().any(|p| p.is_mut) {
            self.bundled_mut_gated = Some((module, def, args));
            return Flow::Unsupported(why);
        }
        let root = self.root_scope();
        let flow = self.call_function(def, args, &root);
        self.sync_at_pool_boundary(def, flow)
    }

    pub(crate) fn bundled_fn(&self, module: Sym, func: Sym) -> Option<&'a almide_ir::IrFunction> {
        let def = crate::stdlib_pool::bundled_body(module, func)?;
        self.bundled_space.borrow_mut().insert(def as *const almide_ir::IrFunction as usize, module);
        Some(def)
    }

    fn resolve_lowered_body(&self, module: Sym, func: Sym) -> Option<(&'a almide_ir::IrFunction, bool)> {
        fn bodied(d: &&almide_ir::IrFunction) -> bool {
            !matches!(d.body.kind, almide_ir::IrExprKind::Hole)
        }
        if let Some(d) = self.module_fns.get(&(module, func)).copied().filter(bodied) {
            return Some((d, true));
        }
        let foreign = |d: &&almide_ir::IrFunction| {
            match self.fn_space.get(&(*d as *const almide_ir::IrFunction as usize)) {
                Some(0) => true,
                Some(&space) => self.program.modules.get(space as usize - 1).is_some_and(|m| m.name != module),
                None => false,
            }
        };
        if let Some(d) = self.fns.get(&func).copied().filter(bodied).filter(|d| !foreign(d)) {
            return Some((d, true));
        }
        let impl_name = crate::stdlib_pool::impl_fn(module, func)?;
        crate::stdlib_pool::body(impl_name)
            .or_else(|| self.fns.get(&impl_name).copied().filter(|d| !foreign(d)))
            .filter(bodied)
            .map(|d| (d, false))
    }
}
