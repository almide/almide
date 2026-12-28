impl<'a> Interpreter<'a> {
    /// Run the program's `main` entry point and return the observable outcome.
    ///
    /// The evaluation runs on a dedicated [`INTERP_STACK_SIZE`]-byte thread so
    /// the [`MAX_DEPTH`] recursion bound is decoupled from the *caller's* thread
    /// stack: a deeply-recursive program reports a clean `StackExhausted` (C-196's
    /// defined abort at the interpreter's own threshold) instead
    /// of a native stack overflow whether it is driven from a 2 MiB cargo-test
    /// worker, the 8 MiB main thread, or any other host stack. Only the
    /// `Send + Sync` `&IrProgram` crosses into the thread and the `Send`
    /// `RunOutcome` crosses back — the `Rc`/`Cell` evaluator state never leaves
    /// it. A `std::thread::scope` borrows the program in place (no `'static`
    /// requirement) and joins before returning, so the borrow is sound.
    ///
    /// The fuel budget is captured *before* spawning (the `Interpreter` itself is
    /// not `Send`); the worker rebuilds a fresh interpreter over the same program
    /// inside the big-stack thread — `Interpreter::new` only indexes the program,
    /// so this is cheap and observationally identical.
    pub fn run_main(self) -> RunOutcome {
        let program: &'a IrProgram = self.program;
        let fuel = self.fuel.get();
        let wall_deadline = self.wall_deadline;
        let stop = self.stop.clone();
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("almide-interp".to_string())
                .stack_size(INTERP_STACK_SIZE)
                .spawn_scoped(scope, move || {
                    let mut interp = Interpreter::new(program).with_fuel(fuel);
                    interp.wall_deadline = wall_deadline;
                    interp.stop = stop;
                    interp.run_main_on_stack()
                })
                .expect("failed to spawn almide-interp worker thread")
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }

    fn run_main_on_stack(mut self) -> RunOutcome {
        let main = match self.fns.get(&almide_base::intern::sym("main")) {
            Some(f) => *f,
            None => {
                return RunOutcome {
                bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                    status: RunStatus::Ok,
                    stdout: self.stdout,
                    stderr: self.stderr,
                };
            }
        };

        if let Err(flow) = self.ensure_globals() {
            return self.outcome_from_flow(flow);
        }
        let root = self.globals.clone();

        match self.call_function(main, Vec::new(), &root) {
            Flow::Value(v) => match unhandled_main_error(&v) {
                Some(msg) => self.outcome_from_flow(Flow::Abort(msg)),
                None => RunOutcome {
                bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                    status: RunStatus::Ok,
                    stdout: self.stdout,
                    stderr: self.stderr,
                },
            },
            other => self.outcome_from_flow(other),
        }
    }

    pub(crate) fn ensure_globals(&mut self) -> Result<(), Flow> {
        if self.globals_ready.get() {
            return Ok(());
        }
        self.globals_ready.set(true);
        use almide_ir::top_let_storage::{
            build_global_tables_spaced, dependency_init_order_spaced, GVar,
        };
        let (_globals_info, alias, _offenders) = build_global_tables_spaced(self.program);
        let mut mutable_decls: std::collections::HashSet<GVar> =
            std::collections::HashSet::new();
        for tl in &self.program.top_lets {
            if tl.mutable {
                mutable_decls.insert((0, tl.var));
            }
        }
        for (i, m) in self.program.modules.iter().enumerate() {
            for tl in &m.top_lets {
                if tl.mutable {
                    mutable_decls.insert((i as u32 + 1, tl.var));
                }
            }
        }
        let mut aliases_of: std::collections::HashMap<GVar, Vec<GVar>> =
            std::collections::HashMap::new();
        for (&site, &decl) in &alias {
            if site.0 != decl.0 && mutable_decls.contains(&decl) {
                return Err(Flow::Unsupported(format!(
                    "cross-space alias of mutable global `{}`",
                    almide_ir::top_let_storage::spaced_var(self.program, decl)
                        .name
                        .as_str()
                )));
            }
            aliases_of.entry(decl).or_default().push(site);
        }
        let order = dependency_init_order_spaced(self.program, &alias);
        let mut by_var: std::collections::HashMap<GVar, &almide_ir::IrExpr> =
            std::collections::HashMap::new();
        for tl in &self.program.top_lets {
            by_var.insert((0, tl.var), &tl.value);
        }
        for (i, m) in self.program.modules.iter().enumerate() {
            for tl in &m.top_lets {
                by_var.insert((i as u32 + 1, tl.var), &tl.value);
            }
        }
        let mut seen: std::collections::HashSet<GVar> = std::collections::HashSet::new();
        let ordered: Vec<(GVar, &almide_ir::IrExpr)> = order
            .iter()
            .filter_map(|g| by_var.get(g).map(|e| (*g, *e)))
            .chain(
                self.program
                    .top_lets
                    .iter()
                    .map(|tl| ((0, tl.var), &tl.value))
                    .chain(self.program.modules.iter().enumerate().flat_map(|(i, m)| {
                        m.top_lets.iter().map(move |tl| ((i as u32 + 1, tl.var), &tl.value))
                    })),
            )
            .filter(|(g, _)| seen.insert(*g))
            .collect();
        for ((space, var), value) in ordered {
            let frame = self.space_scope(space).clone();
            match self.eval_expr(value, &frame) {
                Flow::Value(v) => {
                    if let Some(sites) = aliases_of.get(&(space, var)) {
                        for &(s, sv) in sites {
                            self.space_scope(s).bind(sv, v.clone());
                        }
                    }
                    frame.bind(var, v);
                }
                other => return Err(other),
            }
        }
        Ok(())
    }

    pub(crate) fn space_scope(&self, space: u32) -> &env::Scope {
        if space == 0 {
            &self.globals
        } else {
            &self.module_globals[(space - 1) as usize]
        }
    }

    pub(crate) fn fn_space_of(&self, f: &IrFunction) -> u32 {
        self.fn_space
            .get(&(f as *const IrFunction as usize))
            .copied()
            .unwrap_or(0)
    }

    fn outcome_from_flow(&self, flow: Flow) -> RunOutcome {
        match flow {
            Flow::Value(_) | Flow::Return(_) | Flow::Break | Flow::Continue => RunOutcome {
                bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                status: RunStatus::Ok,
                stdout: self.stdout.clone(),
                stderr: self.stderr.clone(),
            },
            Flow::Abort(msg) => {
                let mut stderr = self.stderr.clone();
                if self.panicked.get() {
                    stderr.push_str(&format!("PANIC: {}", msg));
                } else {
                    stderr.push_str(&format!("Error: {}\n", msg));
                }
                RunOutcome {
                bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                    status: RunStatus::Aborted,
                    stdout: self.stdout.clone(),
                    stderr,
                }
            }
            Flow::Exit(code) => RunOutcome {
                bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                status: match code {
                    0 => RunStatus::Ok,
                    1 => RunStatus::Aborted,
                    n => RunStatus::Exited(n as i32),
                },
                stdout: self.stdout.clone(),
                stderr: self.stderr.clone(),
            },
            Flow::Fuel => RunOutcome {
                bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                status: RunStatus::FuelExhausted,
                stdout: self.stdout.clone(),
                stderr: self.stderr.clone(),
            },
            Flow::Stack => {
                let mut stderr = self.stderr.clone();
                stderr.push_str("Error: stack overflow\n");
                RunOutcome {
                    bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                    status: RunStatus::StackExhausted,
                    stdout: self.stdout.clone(),
                    stderr,
                }
            }
            Flow::Cut => unreachable!("a cut lands in its region's own fn"),
            Flow::Unsupported(what) => RunOutcome {
                bridge_fallbacks: self.bridge_fallbacks.borrow().clone(),
                status: RunStatus::Unsupported(what),
                stdout: self.stdout.clone(),
                stderr: self.stderr.clone(),
            },
        }
    }

    pub(crate) fn step(&self) -> Result<(), Flow> {
        let budget = if self.pool_depth > 0 { &self.pool_fuel } else { &self.fuel };
        let f = budget.get();
        if f == 0 {
            return Err(Flow::Fuel);
        }
        budget.set(f - 1);
        if f & 0xFF == 0 {
            return self.meter_check();
        }
        Ok(())
    }

    #[cold]
    fn meter_check(&self) -> Result<(), Flow> {
        if let Some(deadline) = self.wall_deadline
            && std::time::Instant::now() >= deadline
        {
            return Err(Flow::Unsupported("wall-clock deadline reached".into()));
        }
        if let Some(stop) = &self.stop
            && stop.load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(Flow::Unsupported(STOPPED.into()));
        }
        Ok(())
    }

    pub(crate) fn call_function(
        &mut self,
        func: &'a IrFunction,
        args: Vec<Value>,
        base: &env::Scope,
    ) -> Flow {
        self.call_function_keeping_frame(func, args, base).0
    }

    pub(crate) fn call_function_keeping_frame(
        &mut self,
        func: &'a IrFunction,
        args: Vec<Value>,
        base: &env::Scope,
    ) -> (Flow, env::Scope) {
        let (flow, frame) = self.run_callable(TailCallee::Fn(func), args, base);
        let flow = match flow {
            Flow::Value(crate::value::Value::Result(Err(_)))
                if func.ret_ty.is_option() && !func.is_effect =>
            {
                Flow::Value(crate::value::Value::Option(None))
            }
            Flow::Return(crate::value::Value::Result(Err(_)))
                if func.ret_ty.is_option() && !func.is_effect =>
            {
                Flow::Return(crate::value::Value::Option(None))
            }
            other => other,
        };
        (flow, frame)
    }

    fn run_callable(
        &mut self,
        mut callee: TailCallee<'a>,
        mut args: Vec<Value>,
        base: &env::Scope,
    ) -> (Flow, env::Scope) {
        let d = self.depth.get();
        if d >= MAX_DEPTH {
            return (Flow::Stack, base.child());
        }
        self.depth.set(d + 1);
        let det_was_user = self.det_in_user.get();
        let space_was = self.cur_space.get();
        let pool_was = self.cur_pool.get();
        let bundled_was = self.cur_bundled.get();
        let chan_was = self.chan_str.get();

        let region = match &callee {
            TailCallee::Fn(f) if almide_ir::runtime_use::is_metered_region(f.name.as_str()) => Some(*f),
            _ => None,
        };
        let deadline_was = self.t_deadline.get();
        let mut first_frame: Option<env::Scope> = None;
        let mut pending: Vec<(crate::eval::TryMark, u32)> = Vec::new();

        let result = 'tramp: loop {
            if let Some(cut) = self.charge_hop_entry(&callee) {
                break 'tramp cut;
            }

            let fn_base = self.hop_base_scope(&callee, base);
            self.chan_str.set(callee_channel_is_string(&callee));
            let (frame, fn_body, clo_body) = bind_hop_frame(&callee, &mut args, &fn_base);
            if first_frame.is_none() {
                first_frame = Some(frame.clone());
            }
            let hop_pool = matches!(&callee, TailCallee::Fn(f) if crate::stdlib_pool::is_pool_body(f));
            if hop_pool {
                self.pool_depth += 1;
            }
            let outcome = match (&fn_body, &clo_body) {
                (Some(b), _) => self.eval_body_spine(b, &frame),
                (_, Some(c)) => self.eval_body_spine(&c.body, &frame),
                _ => unreachable!("one body source is always set"),
            };
            if hop_pool {
                self.pool_depth -= 1;
            }
            match outcome {
                SpineOutcome::Done(flow) => break 'tramp flow,
                SpineOutcome::Transfer { next, next_args, try_marker } => {
                    if let Some(ty) = try_marker {
                        match pending.last_mut() {
                            Some((last, n)) if *last == ty => *n += 1,
                            _ => pending.push((ty, 1)),
                        }
                    }
                    callee = next;
                    args = next_args;
                    drop(frame);
                    for (k, x) in std::mem::take(&mut self.tail_pushes) {
                        if let Some(Value::List(xs)) = args.get_mut(k) {
                            Rc::make_mut(xs).push(x);
                        }
                    }
                }
            }
        };

        let result = self.sync_final_hop(&callee, result);
        let result = normalize_option_fn_return(&callee, result);
        let result = match (self.fold_pending_try(result, &pending), region) {
            (Flow::Cut, Some(f)) => self.land_cut(f, deadline_was),
            (other, _) => other,
        };
        self.det_in_user.set(det_was_user);
        self.cur_space.set(space_was);
        self.cur_pool.set(pool_was);
        self.cur_bundled.set(bundled_was);
        self.chan_str.set(chan_was);
        self.depth.set(self.depth.get() - 1);
        (result, first_frame.unwrap_or_else(|| base.child()))
    }

    fn land_cut(&mut self, region: &IrFunction, deadline_was: i64) -> Flow {
        if self.t_hit.get() {
            if enters(region, |s| s == almide_ir::runtime_use::race_prim("enter")) {
                self.leave_race_arm(deadline_was);
            } else if enters(region, almide_ir::runtime_use::sets_a_deadline) {
                self.close_deadline(deadline_was);
            } else {
                let _ = self.budget_prim_rt("almide_rt_prim_budget_exhausted", &[]);
            }
            if self.t_hit.get() {
                return Flow::Cut;
            }
        }
        let unread = Value::Int(0);
        Flow::Value(if region.ret_ty.is_result() { Value::Result(Ok(Box::new(unread))) } else { unread })
    }

    fn hop_base_scope(&self, callee: &TailCallee<'a>, base: &env::Scope) -> env::Scope {
        match callee {
            TailCallee::Fn(f) => {
                let space = self.fn_space_of(f);
                self.cur_space.set(space);
                self.cur_pool.set(crate::stdlib_pool::is_pool_body(f));
                self.cur_bundled.set(self.bundled_space.borrow().get(&(*f as *const IrFunction as usize)).copied());
                self.space_scope(space).clone()
            }
            TailCallee::Clo(_) => base.clone(),
        }
    }

    fn sync_final_hop(&self, callee: &TailCallee<'a>, result: Flow) -> Flow {
        match callee {
            TailCallee::Fn(f)
                if self.pool_depth == 0 && crate::stdlib_pool::is_pool_body(f) =>
            {
                match result {
                    Flow::Value(_) => self.sync_block_return(f, result),
                    Flow::Return(v) => match self.sync_block_return(f, Flow::Value(v)) {
                        Flow::Value(v2) => Flow::Return(v2),
                        other => other,
                    },
                    other => other,
                }
            }
            _ => result,
        }
    }

    fn charge_hop_entry(&self, callee: &TailCallee<'a>) -> Option<Flow> {
        match callee {
            TailCallee::Fn(f) => {
                let det_is_user = self.is_user_fn(f);
                self.det_in_user.set(det_is_user);
                if !det_is_user {
                    return None;
                }
                if !self.det_entry_exempt(f.name) {
                    self.det_fuel.set(self.det_fuel.get().wrapping_sub(1));
                }
            }
            TailCallee::Clo(c) => {
                self.det_in_user.set(c.in_user);
                if c.hop {
                    self.det_charge();
                }
            }
        }
        self.det_cut().then_some(Flow::Cut)
    }

    fn fold_pending_try(&mut self, result: Flow, pending: &[(crate::eval::TryMark, u32)]) -> Flow {
        let mut result = match result {
            Flow::Return(v) | Flow::Value(v) => Flow::Value(v),
            other => other,
        };
        for (ty, n) in pending.iter().rev() {
            for _ in 0..*n {
                match result {
                    Flow::Value(v) => {
                        result = match self.try_unwrap_value_flag(v, *ty) {
                            Flow::Return(v) | Flow::Value(v) => Flow::Value(v),
                            other => other,
                        }
                    }
                    stop => return stop,
                }
            }
        }
        result
    }

    pub(crate) fn apply_closure(&mut self, clo: &Rc<Closure>, args: Vec<Value>) -> Flow {
        let root = self.root_scope();
        let flow = self.run_callable(TailCallee::Clo(Rc::clone(clo)), args, &root).0;
        if self.pool_depth == 0 {
            if let Some(ty) = &clo.ret_ty {
                return self.sync_flow_typed(flow, &ty.clone());
            }
        }
        flow
    }
}

fn bind_hop_frame<'a>(
    callee: &TailCallee<'a>,
    args: &mut Vec<Value>,
    base: &env::Scope,
) -> (env::Scope, Option<&'a IrExpr>, Option<Rc<Closure>>) {
    match callee {
        TailCallee::Fn(f) => {
            let frame = base.child();
            for (param, arg) in f.params.iter().zip(args.drain(..)) {
                if matches!(param.ty, almide_lang::types::Ty::Bytes) {
                    frame.bind_bytes(param.var, arg);
                } else {
                    frame.bind(param.var, arg);
                }
            }
            (frame, Some(&f.body), None)
        }
        TailCallee::Clo(c) => {
            let frame = c.captured.child();
            for (param, arg) in c.params.iter().zip(args.drain(..)) {
                frame.bind(*param, arg);
            }
            (frame, None, Some(Rc::clone(c)))
        }
    }
}

fn callee_channel_is_string(callee: &TailCallee<'_>) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as C;
    let ret = match callee {
        TailCallee::Fn(f) if f.is_effect && !matches!(&f.ret_ty, Ty::Applied(C::Result, _)) => return true,
        TailCallee::Fn(f) => Some(&f.ret_ty),
        TailCallee::Clo(c) => c.ret_ty.as_ref(),
    };
    matches!(ret, Some(Ty::Applied(C::Result, a)) if matches!(a.get(1), Some(Ty::String)))
}

pub(crate) enum TailCallee<'a> {
    Fn(&'a IrFunction),
    Clo(Rc<Closure>),
}

fn normalize_option_fn_return(callee: &TailCallee<'_>, flow: Flow) -> Flow {
    use almide_lang::types::constructor::TypeConstructorId as C;
    let TailCallee::Fn(f) = callee else { return flow };
    if f.is_effect || !matches!(&f.ret_ty, Ty::Applied(C::Option, a) if a.len() == 1) {
        return flow;
    }
    match flow {
        Flow::Return(Value::Result(Err(e)))
            if matches!(&*e, Value::Str(s) if s.as_str() == "none") =>
        {
            Flow::Return(Value::Option(None))
        }
        other => other,
    }
}

pub(crate) enum SpineOutcome<'a> {
    Done(Flow),
    Transfer { next: TailCallee<'a>, next_args: Vec<Value>, try_marker: Option<crate::eval::TryMark> },
}

fn unhandled_main_error(v: &Value) -> Option<String> {
    match v {
        Value::Result(Err(e)) => Some(e.display_bare()),
        Value::Option(None) => Some("called `Option::unwrap()` on a `None` value".to_string()),
        _ => None,
    }
}

/// Convenience: build an interpreter for `program` and run `main`.
pub fn interpret(program: &IrProgram) -> RunOutcome {
    Interpreter::new(program).run_main()
}

fn enters(region: &IrFunction, by: impl Fn(&str) -> bool) -> bool {
    use almide_ir::{IrExprKind, IrStmtKind};
    let IrExprKind::Block { stmts, .. } = &region.body.kind else { return false };
    stmts.iter().any(|s| {
        matches!(&s.kind, IrStmtKind::Bind { value, .. }
            if matches!(&value.kind, IrExprKind::RuntimeCall { symbol, .. } if by(symbol.as_str())))
    })
}
