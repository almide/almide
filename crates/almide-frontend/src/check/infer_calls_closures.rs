impl Checker {
    pub(super) fn infer_expr_inner_g3(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        if let Some(ty) = self.infer_expr_g3_scoped(expr) { return Some(ty); }
        if let Some(ty) = self.infer_expr_g3_operand(expr) { return Some(ty); }
        if let Some(ty) = self.infer_expr_g3_postfix(expr) { return Some(ty); }
        None
    }

    pub(super) fn infer_expr_g3_scoped(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::Block { .. } => self.infer_expr_g3_block(expr),
            ExprKind::Scoped { body, .. } => self.infer_expr(body),
            ExprKind::Fan { .. } => self.infer_expr_g3_fan(expr),
            ExprKind::FanBounded { .. } => self.infer_expr_g3_fan_bounded(expr),
            ExprKind::FanRace { .. } => self.infer_expr_g3_fan_race(expr),
            ExprKind::FanRaceMap { .. } => self.infer_expr_g3_fan_race_map(expr),
            ExprKind::FanSettle { .. } => self.infer_expr_g3_fan_settle(expr),
            ExprKind::FanTimeout { .. } => self.infer_expr_g3_fan_timeout(expr),
            ExprKind::Call { .. } => self.infer_expr_g3_call(expr),

            ExprKind::Pipe { left, right, .. } => {
                let prev_call = std::mem::replace(&mut self.call_span_hint, expr.span);
                let ty = self.infer_pipe(left, right);
                self.call_span_hint = prev_call;
                ty
            }

            ExprKind::Compose { left, right, .. } => {
                let left_ty = self.infer_expr(left);
                let right_ty = self.infer_expr(right);
                let resolved_left = resolve_ty(&left_ty, &self.uf);
                let resolved_right = resolve_ty(&right_ty, &self.uf);
                match (&resolved_left, &resolved_right) {
                    (Ty::Fn { params: a_params, is_effect: a_eff, .. }, Ty::Fn { ret: c_ret, is_effect: c_eff, .. }) => {
                        let is_effect = if *a_eff { true } else { *c_eff };
                        Ty::Fn { params: a_params.clone(), ret: c_ret.clone(), is_effect }
                    }
                    _ => Ty::Unknown,
                }
            }

            ExprKind::Lambda { .. } => self.infer_expr_g3_lambda(expr),

            ExprKind::ForIn { var, var_tuple, iterable, body, .. } => {
                self.infer_for_in(var, var_tuple, iterable, body)
            }

            ExprKind::While { cond, body, .. } => {
                let cond_ty = self.infer_expr(cond);
                self.constrain_condition(cond, cond_ty, "while");
                self.env.push_scope();
                self.check_stmts_scoped(body, None);
                self.env.pop_scope();
                Ty::Unit
            }

            _ => return None,
        })
    }

    pub(super) fn infer_expr_g3_operand(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        if let Some(ty) = self.infer_expr_g3_range_ctor(expr) { return Some(ty); }
        if let Some(ty) = self.infer_expr_g3_grouping(expr) { return Some(ty); }
        None
    }

    pub(super) fn infer_expr_g3_range_ctor(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::Range { start, end, .. } => {
                let st = self.infer_expr(start);
                let et = self.infer_expr(end);
                self.note_operands("..", (&**start, st.clone()), (&**end, et));
                Ty::list(st)
            }

            ExprKind::Some { expr, .. } => { let inner = self.infer_expr(expr); Ty::option(inner) }
            ExprKind::Ok { expr, .. } => {
                let ok_ty = self.infer_expr(expr);
                let err_ty = self.open_result_slot(1);
                Ty::result(ok_ty, err_ty)
            }
            ExprKind::Err { expr, .. } => {
                let err_ty = self.infer_expr(expr);
                let ok_ty = self.open_result_slot(0);
                Ty::result(ok_ty, err_ty)
            }
            _ => return None,
        })
    }

    fn open_result_slot(&mut self, index: usize) -> Ty {
        let slot = self.fresh_var();
        if let Some(Ty::Applied(TypeConstructorId::Result, args)) = &self.env.current_ret
            && let Some(declared) = args.get(index).filter(|_| args.len() == 2)
        {
            self.result_slot_defaults.push((slot.clone(), declared.clone()));
        }
        slot
    }

    pub(super) fn infer_expr_g3_grouping(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        let outer_span = expr.span;
        Some(match &mut expr.kind {
            ExprKind::Try { expr: operand, .. } => {
                self.record_postfix_inner(outer_span, operand.span);
                let ty = self.infer_expr(operand);
                match &ty {
                    Ty::Applied(TypeConstructorId::Result, args) if args.len() >= 1 => args[0].clone(),
                    _ => ty,
                }
            }

            ExprKind::Paren { expr, .. } => {
                self.tail_expect = self.expr_expect.clone();
                self.infer_expr(expr)
            }
            ExprKind::Break | ExprKind::Continue => Ty::Unit,
            ExprKind::Hole | ExprKind::Todo { .. } => {
                let ty = self.fresh_var();
                self.record_hole(&expr.kind, &ty, outer_span);
                ty
            }
            _ => return None,
        })
    }

    pub(super) fn infer_expr_g3_postfix(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::Unwrap { .. } => self.infer_expr_g3_unwrap(expr),
            ExprKind::UnwrapOr { .. } => self.infer_expr_g3_unwrap_or(expr),
            ExprKind::ToOption { .. } => self.infer_expr_g3_to_option(expr),
            ExprKind::Error | ExprKind::Placeholder => Ty::Unknown,

            ExprKind::MapLiteral { entries, .. } => {
                if entries.is_empty() {
                    let ty = Ty::map_of(self.fresh_var(), self.fresh_var());
                    self.register_empty_collection(ty.clone(), super::EmptyCollectionKind::MapLiteral);
                    ty
                }
                else {
                    let kt = self.infer_expr(&mut entries[0].0);
                    let vt = self.infer_expr(&mut entries[0].1);
                    let mut keys = vec![(kt.clone(), entries[0].0.span, super::is_literal_numeric_ast(&entries[0].0))];
                    let mut values = vec![(vt.clone(), entries[0].1.span, super::is_literal_numeric_ast(&entries[0].1))];
                    for (key, value) in entries.iter_mut().skip(1) {
                        let found = self.infer_expr(key);
                        keys.push((found.clone(), key.span, super::is_literal_numeric_ast(key)));
                        self.constrain(kt.clone(), found, "map key");
                        let found = self.infer_expr(value);
                        values.push((found.clone(), value.span, super::is_literal_numeric_ast(value)));
                        self.constrain(vt.clone(), found, "map value");
                    }
                    let kt = self.join_sized_peers(&keys, "map key").unwrap_or(kt);
                    let vt = self.join_sized_peers(&values, "map value").unwrap_or(vt);
                    for (key, value) in entries.iter() {
                        if super::is_narrow_sized(&kt) { self.record_int_literal_context(key, &kt); }
                        if super::is_narrow_sized(&vt) { self.record_int_literal_context(value, &vt); }
                    }
                    let in_fn = self.generic_fn_key();
                    self.deferred_map_key_checks.push((kt.clone(), self.current_span, in_fn));
                    Ty::map_of(kt, vt)
                }
            }
            ExprKind::EmptyMap => {
                let ty = Ty::map_of(self.fresh_var(), self.fresh_var());
                self.register_empty_collection(ty.clone(), super::EmptyCollectionKind::MapLiteral);
                ty
            }

            ExprKind::TypeAscription { expr, ty } => {
                let ascribed = self.resolve_type_expr(ty);
                self.expect_expr(expr, &ascribed);
                let inferred = self.infer_expr(expr);
                self.constrain(ascribed.clone(), inferred, "type ascription");
                ascribed
            }
            _ => return None,
        })
    }

    fn infer_expr_g3_block(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Block { stmts, expr, .. } = &mut expr.kind else { unreachable!() };
        self.env.push_scope();
        self.check_stmts_scoped(stmts, expr.as_deref());
        let expect = self.expr_expect.clone();
        let ty = if let Some(e) = expr {
            self.tail_expect = expect;
            self.infer_expr(e)
        } else { Ty::Unit };
        self.env.pop_scope();
        ty
    }

    fn check_stmts_scoped(&mut self, stmts: &mut Vec<ast::Stmt>, tail: Option<&ast::Expr>) {
        let mut next = self.next_synth_expr_id;
        almide_lang::var_destructure::expand_var_destructures(stmts, &mut || {
            next += 1;
            ast::ExprId(next - 1)
        });
        self.next_synth_expr_id = next;
        let (per_stmt, _) = collect_block_result_match_vars(stmts, tail);
        let saved_skip = std::mem::take(&mut self.env.skip_auto_unwrap_for);
        for (stmt, skip) in stmts.iter_mut().zip(per_stmt) {
            self.env.skip_auto_unwrap_for = skip;
            self.check_stmt(stmt);
        }
        self.env.skip_auto_unwrap_for = saved_skip;
    }

    fn infer_expr_g3_fan(&mut self, expr: &mut ast::Expr) -> Ty {
        if !self.env.can_call_effect {
            self.emit(super::err(
                "fan block can only be used inside an effect fn".to_string(),
                "Mark the enclosing function as `effect fn`",
                "fan block".to_string()).with_code("E007"));
        }
        if matches!(&expr.kind, ExprKind::Fan { names, .. } if !names.is_empty()) {
            return self.infer_expr_g3_fan_record(expr);
        }
        let ExprKind::Fan { exprs, .. } = &mut expr.kind else { unreachable!() };
        let tys: Vec<Ty> = exprs.iter_mut().map(|e| {
            let ty = self.infer_expr(e);
            let concrete = resolve_ty(&ty, &self.uf);
            let is_effect_call = self.is_effect_call_expr(e);
            self.check_fan_arm_channel(e, &concrete, is_effect_call);
            match &self.opened(&ty) {
                Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
                _ => ty,
            }
        }).collect();
        match tys.len() {
            1 => tys.into_iter().next().unwrap_or(Ty::Unknown),
            _ => Ty::Tuple(tys.iter().map(|t| super::types::resolve_ty_keeping_records(t, &self.uf)).collect()),
        }
    }

    fn infer_expr_g3_fan_record(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Fan { exprs, names } = &mut expr.kind else { unreachable!() };
        let mut field_tys: Vec<(Sym, Ty)> = Vec::with_capacity(exprs.len());
        for (e, name) in exprs.iter_mut().zip(names.iter()) {
            let ty = self.infer_expr(e);
            if !matches!(e.kind, ExprKind::Unwrap { .. }) {
                self.deferred_implicit_prop_checks.push((ty.clone(), e.span, "of this fan field", true, false));
            }
            field_tys.push((*name, super::types::resolve_ty_keeping_records(&ty, &self.uf)));
        }
        let id = self.uf.fresh_record_literal(Ty::Record { fields: field_tys });
        Ty::TypeVar(sym(&format!("?{}", id)))
    }

    fn check_budget_clock(&mut self, surface: &'static str, budget_concrete: &Ty) {
        let clock = almide_lang::time_units::surface_clock(surface).unwrap_or_else(|| {
            panic!(
                "{surface} consumes a time quantity but is not declared in \
                 TIME_CONSUMING_SURFACES (ADR-0001 S6-6)"
            )
        });
        match budget_concrete {
            Ty::Named(n, _) if n.as_str() == clock => {}
            Ty::Named(n, _) if n.as_str() == "Duration" && clock == "Compute" => {
                let hint = if surface == "fan.min" {
                    format!(
                        "{surface} measures deterministic computation today; the duration clock \
                         (`fan.min(duration.ms(n))`, the first branch to succeed in real time, \
                         I/O allowed) is decided and tracked in #3788. Build the budget with \
                         compute.ms(...)"
                    )
                } else {
                    format!(
                        "{surface} budgets deterministic computation, not wall-clock time. \
                         Build the budget with compute.ms(...); for a wall-clock limit use \
                         fan.timeout (oracle tier)"
                    )
                };
                self.emit(super::err(
                    format!("expected {clock}, found Duration"),
                    hint,
                    format!("{surface} budget")));
            }
            Ty::Named(n, _) if n.as_str() == "Compute" && clock == "Duration" => {
                self.emit(super::err(
                    format!("expected {clock}, found Compute"),
                    format!(
                        "{surface} takes a WALL-CLOCK deadline. Build it with \
                         duration.ms(...); for a deterministic compute budget use \
                         fan.bounded"
                    ),
                    format!("{surface} budget")));
            }
            other => {
                let ctor = almide_lang::time_units::TIME_MODULES
                    .iter()
                    .find(|(_, t)| *t == clock)
                    .map_or("compute", |(m, _)| *m);
                self.emit(super::err(
                    format!("expected {clock}, found {}", other.display()),
                    format!(
                        "Budgets carry a unit and a clock: {surface}({ctor}.ms(100)) {{ ... }}"
                    ),
                    format!("{surface} budget")));
            }
        }
    }

    fn infer_expr_g3_fan_bounded(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::FanBounded { budget, body } = &mut expr.kind else { unreachable!() };
        if !self.env.can_call_effect {
            self.emit(super::err(
                "fan.bounded can only be used inside an effect fn".to_string(),
                "Mark the enclosing function as `effect fn`",
                "fan.bounded".to_string()).with_code("E007"));
        }
        let budget_ty = self.infer_expr(budget);
        let budget_concrete = resolve_ty(&budget_ty, &self.uf);
        self.check_budget_clock("fan.bounded", &budget_concrete);
        let saved_effect = self.env.can_call_effect;
        let saved_region = self.env.metered_region;
        self.env.can_call_effect = false;
        self.env.metered_region = Some("fan.bounded");
        let body_ty = self.infer_expr(body);
        self.env.can_call_effect = saved_effect;
        self.env.metered_region = saved_region;
        let body_concrete = resolve_ty(&body_ty, &self.uf);
        if body_concrete.is_result() {
            self.emit(super::err(
                "fan.bounded body must return a plain value in v1".to_string(),
                "Return the value directly; the budget adds its own Err channel".to_string(),
                "fan.bounded body".to_string()));
        }
        Ty::result(super::types::resolve_ty_keeping_records(&body_ty, &self.uf), Ty::String)
    }

    fn infer_expr_g3_fan_race(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::FanRace { budget, arms } = &mut expr.kind else { unreachable!() };
        if !self.env.can_call_effect {
            self.emit(super::err(
                "fan.min can only be used inside an effect fn".to_string(),
                "Mark the enclosing function as `effect fn`",
                "fan.min".to_string()).with_code("E007"));
        }
        if let Some(b) = budget {
            let budget_ty = self.infer_expr(b);
            let budget_concrete = resolve_ty(&budget_ty, &self.uf);
            self.check_budget_clock("fan.min", &budget_concrete);
        }
        let saved_effect = self.env.can_call_effect;
        let saved_region = self.env.metered_region;
        self.env.can_call_effect = false;
        self.env.metered_region = Some("fan.min");
        let mut arm_ty: Option<Ty> = None;
        for arm in arms.iter_mut() {
            let t = self.infer_expr(arm);
            let concrete = self.opened(&t);
            let candidate = match &concrete {
                Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => {
                    self.constrain(a[1].clone(), Ty::String, "fan.race arm error type");
                    a[0].clone()
                }
                _ => t,
            };
            match &arm_ty {
                None => arm_ty = Some(candidate),
                Some(t0) => self.constrain(candidate, t0.clone(), "fan.min arm type"),
            }
        }
        self.env.can_call_effect = saved_effect;
        self.env.metered_region = saved_region;
        let t = arm_ty.map(|t| super::types::resolve_ty_keeping_records(&t, &self.uf)).unwrap_or(Ty::Unknown);
        Ty::result(t, Ty::String)
    }

    fn infer_expr_g3_fan_race_map(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::FanRaceMap { budget, list, mapper } = &mut expr.kind else { unreachable!() };
        if !self.env.can_call_effect {
            self.emit(super::err(
                "fan.min can only be used inside an effect fn".to_string(),
                "Mark the enclosing function as `effect fn`",
                "fan.min".to_string()).with_code("E007"));
        }
        if let Some(b) = budget {
            let budget_ty = self.infer_expr(b);
            let budget_concrete = resolve_ty(&budget_ty, &self.uf);
            self.check_budget_clock("fan.min", &budget_concrete);
        }
        let list_ty = self.infer_expr(list);
        let elem = self.fresh_var();
        self.constrain(
            list_ty,
            Ty::Applied(TypeConstructorId::List, vec![elem.clone()].into()),
            "fan.min mapper list",
        );
        let saved_effect = self.env.can_call_effect;
        let saved_region = self.env.metered_region;
        self.env.can_call_effect = false;
        self.env.metered_region = Some("fan.min");
        let mapper_ty = self.infer_expr(mapper);
        self.env.can_call_effect = saved_effect;
        self.env.metered_region = saved_region;
        let mapper_concrete = resolve_ty(&mapper_ty, &self.uf);
        if let Ty::Fn { ret, .. } = &mapper_concrete {
            let r = resolve_ty(ret, &self.uf);
            if !matches!(r, Ty::Applied(TypeConstructorId::Result, _) | Ty::TypeVar(_) | Ty::Unknown) {
                self.emit(super::err(
                    format!("fan.min mapper must return a Result, got {}", r.display()),
                    "Return ok(value) to compete and err(reason) to disqualify the element — the mapper-form contract (like fan.map)",
                    "fan.min mapper".to_string()));
            }
        }
        let winner = self.fresh_var();
        self.constrain(
            mapper_ty,
            Ty::Fn {
                params: vec![elem],
                ret: Box::new(Ty::result(winner.clone(), Ty::String)),
                is_effect: false,
            },
            "fan.min mapper",
        );
        Ty::result(super::types::resolve_ty_keeping_records(&winner, &self.uf), Ty::String)
    }

    fn infer_expr_g3_fan_timeout(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::FanTimeout { deadline, body } = &mut expr.kind else { unreachable!() };
        if !self.env.can_call_effect {
            self.emit(super::err(
                "fan.timeout can only be used inside an effect fn".to_string(),
                "Mark the enclosing function as `effect fn`",
                "fan.timeout".to_string()).with_code("E007"));
        }
        let deadline_ty = self.infer_expr(deadline);
        let deadline_concrete = resolve_ty(&deadline_ty, &self.uf);
        self.check_budget_clock("fan.timeout", &deadline_concrete);
        let saved_effect = self.env.can_call_effect;
        let saved_region = self.env.metered_region;
        self.env.can_call_effect = false;
        self.env.metered_region = Some("fan.timeout");
        let body_ty = self.infer_expr(body);
        self.env.can_call_effect = saved_effect;
        self.env.metered_region = saved_region;
        let body_concrete = resolve_ty(&body_ty, &self.uf);
        if body_concrete.is_result() {
            self.emit(super::err(
                "fan.timeout body must return a plain value in v1".to_string(),
                "Return the value directly; the deadline adds its own Err channel".to_string(),
                "fan.timeout body".to_string()));
        }
        Ty::result(super::types::resolve_ty_keeping_records(&body_ty, &self.uf), Ty::String)
    }

    fn infer_expr_g3_fan_settle(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::FanSettle { arms } = &mut expr.kind else { unreachable!() };
        if !self.env.can_call_effect {
            self.emit(super::err(
                "fan.settle can only be used inside an effect fn".to_string(),
                "Mark the enclosing function as `effect fn`",
                "fan.settle".to_string()).with_code("E007"));
        }
        let saved_unwrap = self.env.auto_unwrap;
        self.env.auto_unwrap = false;
        let mut elems = Vec::with_capacity(arms.len());
        for arm in arms.iter_mut() {
            let t = match self.infer_settle_arm_scope(arm) {
                Some(slot) => slot,
                None => self.infer_expr(arm),
            };
            let c = super::types::resolve_ty_keeping_records(&t, &self.uf);
            elems.push(match &c {
                Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => c.clone(),
                _ => Ty::result(c, Ty::String),
            });
        }
        self.env.auto_unwrap = saved_unwrap;
        Ty::Tuple(elems.into())
    }

    fn infer_expr_g3_call(&mut self, expr: &mut ast::Expr) -> Ty {
        let span = expr.span;
        let ExprKind::Call { callee, args, named_args, type_args, .. } = &mut expr.kind else { unreachable!() };
        let prev_call = self.call_span_hint.take();
        self.call_span_hint = span;
        self.reject_arg_placeholders(&**callee, args.as_slice(), span);
        self.arm_call_expect(expr.id);
        let ty = self.infer_call(callee, args, named_args, type_args);
        self.record_purity_args(callee, None, args, named_args);
        self.pending_call_ret = None;
        self.call_span_hint = prev_call;
        if let Some(kind) = empty_collection_ctor_kind(callee) {
            self.register_empty_collection(ty.clone(), kind);
        }
        let is_assert_pair = matches!(&callee.kind, ExprKind::Ident { name, .. } if matches!(name.as_str(), "assert_eq" | "assert_ne"));
        let assert_pair_with_two = if is_assert_pair { args.len() >= 2 } else { false };
        if assert_pair_with_two {
            let peers: Vec<(Ty, Option<ast::Span>, bool)> = args.iter().take(2).map(|a| (
                self.type_map.get(&a.id).cloned().unwrap_or(Ty::Unknown),
                a.span,
                super::is_literal_numeric_ast(a),
            )).collect();
            self.join_sized_peers(&peers, "assert argument");
            if let ExprKind::Ident { name, .. } = &callee.kind {
                let in_fn = self.generic_fn_key();
                self.deferred_eq_checks.push(super::EqSite { ty: peers[0].0.clone(), span, what: format!("{}()", name), in_fn, generic_compare: false });
            }
        }
        ty
    }

    fn reject_arg_placeholders(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        call_span: Option<ast::Span>,
    ) {
        if !args.iter().any(|a| matches!(a.kind, ExprKind::Placeholder)) { return; }
        let name = callee_display_name(callee);
        let snippet = self.placeholder_lambda_snippet(call_span, args)
            .unwrap_or_else(|| match &name {
                Some(n) => format!("(x) => {}(x, /* the other arguments */)", n),
                None => "(x) => f(x, 10)".to_string(),
            });
        for (idx, arg) in args.iter().enumerate() {
            if !matches!(arg.kind, ExprKind::Placeholder) { continue; }
            let position = match &name {
                Some(n) => format!("argument {} of {}()", idx + 1, n),
                None => format!("argument {}", idx + 1),
            };
            let mut diag = super::err(
                format!("placeholder `_` is not valid in a call argument ({position})"),
                "`_` here is a hole with no value — it does NOT partially apply the call. \
                 Name the missing value with a lambda instead.",
                "call argument",
            )
            .with_code("E046")
            .with_try(snippet.clone());
            if let (Some(file), Some(span)) = (self.source_file.clone(), arg.span) {
                diag = diag.at_span(&file, span);
            }
            self.emit(diag);
        }
    }

    fn reject_piped_slot_placeholder(&mut self, callee: &ast::Expr, hole: &ast::Expr, call_span: Option<ast::Span>) {
        let name = callee_display_name(callee);
        let what = match &name {
            Some(n) => format!("argument 1 of {}()", n),
            None => "argument 1".to_string(),
        };
        let mut diag = super::err(
            format!("placeholder `_` is not valid in a call argument ({what}): `|>` already passes the value as the first argument"),
            "Drop the `_`: `x |> f(a, b)` is `f(x, a, b)`. There is no pipe placeholder — the left side always \
             goes first; for any other position, write a lambda: `x |> (v) => f(a, v)`.",
            "call argument",
        )
        .with_code("E046");
        if let Some(fixed) = call_span.and_then(|sp| self.source_slice(sp)).and_then(|t| drop_leading_hole(&t)) {
            diag = diag.with_try(fixed);
        }
        if let (Some(file), Some(span)) = (self.source_file.clone(), hole.span) {
            diag = diag.at_span(&file, span);
        }
        self.emit(diag);
    }

    fn placeholder_lambda_snippet(
        &self,
        call_span: Option<ast::Span>,
        args: &[ast::Expr],
    ) -> Option<String> {
        let call = call_span?;
        if call.end_col <= call.col { return None; }
        let mut offsets: Vec<usize> = Vec::new();
        for arg in args {
            if !matches!(arg.kind, ExprKind::Placeholder) { continue; }
            let ph = arg.span?;
            if ph.line != call.line {
                return None;
            }
            if ph.col < call.col {
                return None;
            }
            if ph.col >= call.end_col {
                return None;
            }
            offsets.push(ph.col - call.col);
        }
        if offsets.is_empty() { return None; }
        offsets.sort_unstable();
        let names: Vec<String> = if offsets.len() == 1 {
            vec!["x".to_string()]
        } else {
            (1..=offsets.len()).map(|i| format!("x{i}")).collect()
        };
        let text = self.source_slice(call)?;
        let mut out = String::new();
        let mut next = 0usize;
        for (i, c) in text.chars().enumerate() {
            let at_placeholder = if next < offsets.len() { i == offsets[next] } else { false };
            if at_placeholder {
                if c != '_' { return None; }
                out.push_str(&names[next]);
                next += 1;
            } else {
                out.push(c);
            }
        }
        if next != offsets.len() { return None; }
        Some(format!("({}) => {}", names.join(", "), out))
    }

    pub(crate) fn expect_lambda(&mut self, expr: &ast::Expr, expected: &Ty) {
        if !matches!(expr.kind, ExprKind::Lambda { .. }) {
            return;
        }
        if let Ty::Fn { is_effect, params, ret } = super::types::resolve_ty_keeping_literals(expected, &self.uf) {
            self.lambda_slot_effect = is_effect;
            self.lambda_ret_expect = Some(*ret);
            self.lambda_arg_hint = Some(params.into_iter().map(Some).collect());
        }
    }

    fn infer_expr_g3_lambda(&mut self, expr: &mut ast::Expr) -> Ty {
        let lambda_id = expr.id;
        let ExprKind::Lambda { params, body, .. } = &mut expr.kind else { unreachable!() };
        self.env.push_scope();
        let saved_ret = self.env.current_ret.take();
        let saved_auto_unwrap = self.env.auto_unwrap;
        self.env.auto_unwrap = false;
        self.env.lambda_depth += 1;
        let saved_lambda_ret = self.env.lambda_ret.take();
        let saved_prop_used = self.env.lambda_prop_used;
        let channel_ok = self.fresh_var();
        let armed_effect = std::mem::take(&mut self.lambda_slot_effect);
        let mut ret_expect = self.lambda_ret_expect.take();
        let mut param_hint = self.lambda_arg_hint.take();
        let slot_effect = self.merge_lambda_expect(lambda_id, armed_effect, &mut ret_expect, &mut param_hint);
        let eps = if slot_effect { Ty::String } else { self.fresh_var() };
        self.env.lambda_ret = Some(Ty::result(channel_ok.clone(), eps.clone()));
        self.env.lambda_prop_used = false;
        self.open_lambda_channel(eps);
        let saved_can_call_effect = self.env.can_call_effect;
        if slot_effect {
            self.env.can_call_effect = true;
        }
        let saved_in_slot = std::mem::replace(&mut self.env.in_effect_slot_lambda, slot_effect);
        let param_tys: Vec<Ty> = params.iter().enumerate().map(|(i, p)| {
            let ty = p.ty.as_ref().map(|te| self.resolve_type_expr(te))
                .or_else(|| param_hint.as_ref().and_then(|h| h.get(i).cloned().flatten()))
                .unwrap_or_else(|| self.fresh_var());
            if p.ty.is_some() {
                self.deferred_unknown_type_checks.push((
                    ty.clone(),
                    self.current_span,
                    format!("lambda parameter '{}'", p.name),
                ));
            }
            let concrete = super::types::resolve_ty_keeping_literals(&ty, &self.uf);
            match &p.tuple_names {
                Some(names) if names.len() > 1 => {
                    let elems: Vec<Ty> = match &concrete {
                        Ty::Tuple(es) if es.len() == names.len() => es.clone().into_vec(),
                        _ => {
                            let fresh: Vec<Ty> = names.iter().map(|_| self.fresh_var()).collect();
                            self.constrain(ty.clone(), Ty::Tuple(fresh.clone().into()), "tuple lambda parameter");
                            fresh
                        }
                    };
                    for (n, et) in names.iter().zip(elems.iter()) {
                        let e = super::types::resolve_ty_keeping_literals(et, &self.uf);
                        self.env.define_var(n, e);
                    }
                }
                _ => self.env.define_var(&p.name, concrete),
            }
            ty
        }).collect();
        if let Some(r) = &ret_expect {
            self.expect_lambda(body, r);
            self.expect_expr(body, r);
        }
        let purity_lambda = self.enter_purity_lambda(lambda_id);
        let ret_ty = self.infer_expr(body);
        self.exit_purity_lambda(purity_lambda);
        self.env.can_call_effect = saved_can_call_effect;
        self.env.in_effect_slot_lambda = saved_in_slot;
        let became_fallible = if self.env.lambda_prop_used { true } else { slot_effect };
        let channel = self.env.lambda_ret.take();
        self.env.lambda_ret = saved_lambda_ret;
        self.env.lambda_prop_used = saved_prop_used;
        self.env.lambda_depth -= 1;
        self.env.auto_unwrap = saved_auto_unwrap;
        self.env.current_ret = saved_ret;
        self.env.pop_scope();
        if became_fallible {
            let chan_ty = channel.unwrap_or_else(|| Ty::result(channel_ok.clone(), Ty::String));
            let body_resolved = resolve_ty(&ret_ty, &self.uf);
            if body_resolved.is_result() {
                self.constrain(chan_ty.clone(), ret_ty, "fallible lambda body");
            } else if body_resolved != Ty::Never {
                self.constrain(channel_ok.clone(), ret_ty, "fallible lambda body");
            }
            self.check_lambda_elses(&chan_ty, Some(&channel_ok));
            self.close_lambda_channel(true);
            return Ty::Fn { params: param_tys, ret: Box::new(chan_ty), is_effect: false };
        }
        self.check_lambda_elses(&ret_ty, None);
        self.close_lambda_channel(false);
        let ret_ty = if resolve_ty(&ret_ty, &self.uf) == Ty::Never {
            let set_by_use = self.fresh_var();
            self.result_slot_defaults.push((set_by_use.clone(), Ty::Never));
            set_by_use
        } else {
            ret_ty
        };
        Ty::Fn { params: param_tys, ret: Box::new(ret_ty), is_effect: false }
    }

    fn infer_expr_g3_unwrap(&mut self, expr: &mut ast::Expr) -> Ty {
        let outer_span = expr.span;
        let ExprKind::Unwrap { expr: inner, .. } = &mut expr.kind else { unreachable!() };
        self.record_postfix_inner(outer_span, inner.span);
        let erasure_mark = self.lambda_err_erasures.len();
        let t = self.infer_expr(inner);
        let resolved = resolve_ty(&t, &self.uf);
        let plain_is_effect_call = self.is_effect_call_expr(inner);
        self.bang_erasure_mark = Some(erasure_mark);
        self.check_unwrap_propagation_context(&resolved, plain_is_effect_call, inner.span);
        self.bang_erasure_mark = None;
        let opened = self.opened(&t);
        if let Some(inner_ty) = opened.option_inner().or_else(|| opened.result_ok_ty()) {
            inner_ty
        } else if matches!(&resolved, Ty::Unknown) {
            Ty::Unknown
        } else if super::types::is_undecided(&resolved) {
            self.fresh_var()
        } else if self.is_effect_call_expr(inner) {
            t
        } else {
            self.emit(super::err(
                format!("operator '!' requires Option or Result type but got {}", resolved.display()),
                "Use '!' only on Option[T] or Result[T, E] values",
                "operator !",
            ).with_code("E034"));
            Ty::Unknown
        }
    }

    fn is_effect_call_expr(&self, expr: &ast::Expr) -> bool {
        let ExprKind::Call { callee, .. } = &expr.kind else { return false };
        self.lookup_call_sig(callee).is_some_and(|sig| sig.is_effect)
    }

    fn is_effect_pipe_target(&self, expr: &ast::Expr) -> bool {
        match &expr.kind {
            ExprKind::Call { callee, .. } => self.lookup_call_sig(callee).is_some_and(|sig| sig.is_effect),
            _ => self.lookup_call_sig(expr).is_some_and(|sig| sig.is_effect),
        }
    }

    fn infer_expr_g3_unwrap_or(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::UnwrapOr { expr: inner, fallback, .. } = &mut expr.kind else { unreachable!() };
        let t = self.infer_expr(inner);
        let payload = resolve_ty(&t, &self.uf).option_inner().or_else(|| resolve_ty(&t, &self.uf).result_ok_ty());
        if let Some(payload) = &payload {
            self.expect_expr(fallback, payload);
        }
        if let Some(slot) = self.qq_fallback_expect.remove(&fallback.id)
            && !payload.as_ref().is_some_and(|p| self.holds_pure_fn(&resolve_ty(p, &self.uf)))
        {
            self.expect_expr(fallback, &slot);
        }
        let ft = self.infer_expr(fallback);
        let resolved = resolve_ty(&t, &self.uf);
        if let Some(payload) = self.report_qq_missing_bang(inner, fallback, &resolved, &ft) {
            return payload;
        }
        let written = super::types::resolve_ty_keeping_literals(&t, &self.uf);
        let inner_ty = if let Some(ty) = written.option_inner().or_else(|| written.result_ok_ty()) {
            ty
        } else if super::types::is_undecided(&resolved) {
            ft.clone()
        } else {
            self.emit(super::err(
                format!("operator '??' requires Option or Result type but got {}", resolved.display()),
                "Use '??' only on Option[T] or Result[T, E] values",
                "operator ??",
            ).with_code("E034"));
            ft.clone()
        };
        self.join_sized_peers(&[
            (inner_ty.clone(), inner.span, false),
            (ft.clone(), fallback.span, super::is_literal_numeric_ast(fallback)),
        ], "?? fallback");
        self.record_int_literal_context(fallback, &inner_ty);
        self.constrain(inner_ty.clone(), ft, "?? fallback");
        inner_ty
    }

    fn infer_expr_g3_to_option(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::ToOption { expr: inner, .. } = &mut expr.kind else { unreachable!() };
        let t = self.infer_expr(inner);
        let resolved = resolve_ty(&t, &self.uf);
        if let Some(ok_ty) = self.opened(&t).result_ok_ty() {
            Ty::option(ok_ty)
        } else if resolved.is_option() {
            self.emit(
                almide_base::diagnostic::Diagnostic::warning(
                    format!("'?' on {} is a no-op — the value is already an Option", resolved.display()),
                    "'?' converts Result to Option (err → none). This operand is an \
                     Option already, so drop the operator; if you meant to unwrap, \
                     use `?? fallback`, `match`, or `!` (effect fn).",
                    "operator ?",
                )
                .with_code("E056"),
            );
            self.opened(&t)
        } else if super::types::is_undecided(&resolved) {
            Ty::option(self.fresh_var())
        } else {
            self.emit(super::err(
                format!("operator '?' requires Option or Result type but got {}", resolved.display()),
                "Use '?' only on Option[T] or Result[T, E] values",
                "operator ?",
            ).with_code("E034"));
            Ty::Unknown
        }
    }

    fn normalize_fallible_hof_callback(&mut self, callee: &mut ast::Expr, args: &[ast::Expr], receiver: Option<&Ty>, before: usize) {
        if self.env.in_test_block {
            return;
        }
        const FALLIBLE_HOF_FS: &[&str] = &["fold_lines", "for_each_line"];
        let ExprKind::Member { object, field } = &mut callee.kind else { return };
        let module = match (receiver, &object.kind) {
            (Some(ty), _) => super::builtin_calls::builtin_module_for_type(&resolve_ty(ty, &self.uf)),
            (None, ExprKind::Ident { name }) if self.env.lookup_var(name.as_str()).is_none() => Some(name.as_str()),
            _ => None,
        };
        let known = match module {
            Some("fs") => FALLIBLE_HOF_FS.contains(&field.as_str()),
            Some(m) => almide_lang::fallible_hofs::is_fallible_hof(m, field.as_str()),
            None => false,
        };
        let Some(module) = module.filter(|_| known) else { return };
        if self.passes_failing_callback(args, module, field.as_str(), before) {
            *field = almide_base::intern::sym(&format!("__fallible_{}", field.as_str()));
            self.hof_rewritten_calls.insert(object.id);
        }
    }

    pub(super) fn passes_failing_callback(&self, args: &[ast::Expr], module: &str, hof: &str, before: usize) -> bool {
        let slot = crate::bundled_sigs::callback_position(module, hof).and_then(|at| at.checked_sub(before));
        slot.and_then(|at| args.get(at)).is_some_and(|a| match &super::fallible_user_hof::unparenthesized(a).kind {
            ExprKind::Lambda { body, .. } => super::fallible_user_hof::body_has_own_bang(body),
            ExprKind::Ident { name, .. } => {
                self.fallible_marker_fns.contains(name) && self.env.lookup_var(name.as_str()).is_none()
            }
            _ => false,
        })
    }

    pub(crate) fn check_effect_fn_args(&mut self, args: &[ast::Expr], slot_params: Option<&[Ty]>) {
        for (i, a) in args.iter().enumerate() {
            let effect_slot = slot_params.and_then(|ps| ps.get(i))
                .is_some_and(|pty| matches!(resolve_ty(pty, &self.uf), Ty::Fn { is_effect: true, .. }));
            if effect_slot {
                continue;
            }
            if matches!(a.kind, ExprKind::Member { .. } | ExprKind::Paren { .. }) {
                if let Some(target) = self.effect_fn_value_target(a)
                    && !self.env.can_call_effect
                {
                    self.report_effect_isolation(target.as_str(), None);
                }
                continue;
            }
            let ExprKind::Ident { name, .. } = &a.kind else { continue };
            if self.env.lookup_var(name).is_some() || self.env.top_lets.contains_key(&sym(name)) {
                if let Some(target) = self.effect_alias_of_binding(name) {
                    self.check_effect_alias_isolation(name, target);
                }
                continue;
            }
            if matches!(self.env.types.get(&sym(name)), Some(Ty::ConstParam { .. })) {
                continue;
            }
            let Some(sig) = self.env.functions.get(&sym(name)).cloned() else { continue };
            if sig.is_effect {
                self.check_effect_isolation(name, &sig);
            }
        }
    }

    pub(crate) fn effect_alias_of_binding(&self, name: &str) -> Option<Sym> {
        let key = sym(name);
        match self.env.binding_effect_alias(key) {
            Some(alias) => alias,
            None => self.env.top_effect_aliases.get(&key).copied(),
        }
    }

    pub(crate) fn effect_fn_value_target(&self, expr: &ast::Expr) -> Option<Sym> {
        match &expr.kind {
            ExprKind::Paren { expr } => self.effect_fn_value_target(expr),
            ExprKind::Ident { name } => {
                if self.env.lookup_var(name).is_some() || self.env.top_lets.contains_key(name) {
                    return self.effect_alias_of_binding(name);
                }
                if matches!(self.env.types.get(name), Some(Ty::ConstParam { .. })) {
                    return None;
                }
                self.env.functions.get(name).filter(|s| s.is_effect).map(|_| *name)
            }
            ExprKind::Member { object, field } => {
                let ExprKind::Ident { name: module } = &object.kind else { return None };
                if self.env.lookup_var(module).is_some() || self.env.top_lets.contains_key(module) {
                    return None;
                }
                self.lookup_call_sig(expr).filter(|s| s.is_effect)
                    .map(|_| sym(&format!("{}.{}", module, field)))
            }
            _ => None,
        }
    }

    pub(crate) fn check_effect_alias_call(&mut self, name: &str) {
        if let Some(target) = self.effect_alias_of_binding(name) {
            self.check_effect_alias_isolation(name, target);
        }
    }

    pub(crate) fn check_effect_alias_isolation(&mut self, alias: &str, target: Sym) {
        if !self.env.can_call_effect {
            self.report_effect_isolation(target.as_str(), Some(alias));
        }
    }

    fn infer_call(
        &mut self,
        callee: &mut Box<ast::Expr>,
        args: &mut Vec<ast::Expr>,
        named_args: &mut Vec<(almide_base::intern::Sym, ast::Expr)>,
        type_args: &Option<Vec<ast::TypeExpr>>,
    ) -> Ty {
        let receiver = self.method_receiver(callee, args.iter().chain(named_args.iter().map(|(_, a)| a)));
        self.normalize_fallible_hof_callback(callee, args, receiver.as_ref(), usize::from(receiver.is_some()));
        if matches!(callee.kind, ExprKind::Ident { .. } | ExprKind::Member { .. }) {
            let slot_params: Option<Vec<Ty>> = self.lookup_call_sig(callee).map(|s| s.params.into_iter().map(|(_, t)| t).collect());
            self.check_effect_fn_args(args, slot_params.as_deref());
        }
        self.fill_cross_module_defaults(callee, args, named_args);
        let named_names: Vec<almide_base::intern::Sym> = named_args.iter().map(|(n, _)| *n).collect();
        let named_start = args.len();
        args.extend(std::mem::take(named_args).into_iter().map(|(_, e)| e));
        let resolved_type_args: Option<Vec<crate::types::Ty>> = type_args.as_ref().map(|tas|
            tas.iter().map(|te| self.resolve_type_expr(te)).collect());
        self.named_arg_meta = if named_names.is_empty() { None }
            else { Some((named_start, named_names.clone())) };
        let ret = self.check_call_with_type_args(callee, args, resolved_type_args.as_deref(), receiver);
        self.named_arg_meta = None;
        let named_exprs: Vec<ast::Expr> = args.drain(named_start..).collect();
        *named_args = named_names.into_iter().zip(named_exprs).collect();
        ret
    }

    fn check_unwrap_propagation_context(&mut self, operand: &Ty, plain_is_effect_call: bool, operand_span: Option<ast::Span>) {
        if self.env.in_test_block {
            return;
        }
        if self.env.lambda_depth == 0 {
            self.note_fn_bang_channel_source(operand);
        }
        if self.env.auto_unwrap {
            self.check_bang_error_channel(operand, plain_is_effect_call);
            return;
        }
        if self.never_err_bang_is_noop(operand, plain_is_effect_call) {
            return;
        }
        let accepted = if self.env.lambda_depth == 0 {
            self.accept_declared_channel_prop(operand)
        } else {
            self.accept_lambda_channel_prop(operand, plain_is_effect_call, operand_span)
        };
        if accepted {
            if self.env.lambda_depth == 0 {
                self.check_bang_error_channel(operand, plain_is_effect_call);
            }
            return;
        }
        if self.env.lambda_depth == 0 && self.report_bang_carrier_mismatch(operand, operand_span, plain_is_effect_call) {
            return;
        }
        let hint = if self.env.lambda_depth > 0 {
            "`!` cannot propagate an error out of a lambda; use `??` for a fallback value or move the call out of the closure"
        } else {
            "Declare the fn's return type as Result (a Result operand propagates its err) or Option, mark it `effect fn`, or use `??` to provide a fallback value"
        };
        self.emit(super::err(
            "operator '!' propagates errors and is only valid inside an `effect fn` body, a `test` block, or a fn returning Result/Option".to_string(),
            hint,
            "operator !",
        ).with_code("E022"));
    }

    fn report_bang_carrier_mismatch(&mut self, operand: &Ty, operand_span: Option<ast::Span>, plain_is_effect_call: bool) -> bool {
        let Some(ret) = self.env.current_ret.clone() else { return false };
        let ret = resolve_ty(&ret, &self.uf);
        let op = resolve_ty(operand, &self.uf);
        let ret_is_option = matches!(ret, Ty::Applied(TypeConstructorId::Option, _));
        if !ret_is_option && !matches!(ret, Ty::Applied(TypeConstructorId::Result, _)) {
            return false;
        }
        let fn_name = self.current_fn.as_ref().map_or_else(|| "this fn".to_string(), |(n, _)| format!("`{}`", n));
        let text = operand_span.and_then(|s| self.source_slice(s)).filter(|t| !t.is_empty() && !t.contains('\n'));
        let named = text.as_deref().map_or_else(|| "the operand".to_string(), |t| format!("`{}`", t));
        let diag = match &op {
            Ty::Applied(TypeConstructorId::Result, _) if ret_is_option => {
                let convert = text.as_deref().map_or_else(|| "`expr?!`".to_string(), |t| format!("`{}?!`", t));
                let diag = super::err(
                    format!("operator '!' cannot propagate a Result's error out of a fn returning Option: {} is a {} but {} returns {}", named, op.display(), fn_name, ret.display()),
                    format!("Convert it to an Option first with `?` — {} propagates `none` and drops the error — or declare {} to return a Result so the error propagates", convert, fn_name),
                    "operator !",
                ).with_code("E022");
                match (operand_span, &text) {
                    (Some(s), Some(_)) if s.end_col > s.col => diag.with_suggested_fix(s.line, s.end_col, s.end_col, "?"),
                    _ => diag,
                }
            }
            Ty::Applied(TypeConstructorId::Result | TypeConstructorId::Option, _) | Ty::Unknown | Ty::TypeVar(_) => return false,
            _ if super::types::is_inference_var(&op).is_some() => return false,
            _ if operand_span.is_some() && !plain_is_effect_call => return true,
            _ => return false,
        };
        self.emit(diag);
        true
    }

    fn never_err_bang_is_noop(&self, operand: &Ty, plain_is_effect_call: bool) -> bool {
        if !plain_is_effect_call {
            return false;
        }
        if !self.env.in_effect_slot_lambda {
            return false;
        }
        let op = resolve_ty(operand, &self.uf);
        !matches!(
            op,
            Ty::Applied(TypeConstructorId::Result | TypeConstructorId::Option, _) | Ty::Unknown | Ty::TypeVar(_)
        )
    }

    fn accept_declared_channel_prop(&mut self, operand: &Ty) -> bool {
        let Some(ret) = self.env.current_ret.clone() else { return false };
        let ret = resolve_ty(&ret, &self.uf);
        let op = resolve_ty(operand, &self.uf);
        match (&ret, &op) {
            (
                Ty::Applied(TypeConstructorId::Result, ra),
                Ty::Applied(TypeConstructorId::Result, oa),
            ) if both_result_arity_two(ra, oa) => {
                self.unify_infer(&ra[1], &oa[1]);
                true
            }
            (
                Ty::Applied(TypeConstructorId::Result, _),
                Ty::Applied(TypeConstructorId::Option, _),
            )
            | (
                Ty::Applied(TypeConstructorId::Option, _),
                Ty::Applied(TypeConstructorId::Option, _),
            ) => true,
            (
                Ty::Applied(TypeConstructorId::Result, _)
                | Ty::Applied(TypeConstructorId::Option, _),
                Ty::Unknown | Ty::TypeVar(_),
            ) => true,
            _ => false,
        }
    }

    fn accept_lambda_channel_prop(&mut self, operand: &Ty, plain_is_effect_call: bool, operand_span: Option<ast::Span>) -> bool {
        let Some(chan) = self.env.lambda_ret.clone() else { return false };
        let op = resolve_ty(operand, &self.uf);
        let accepted = match (&chan, &op) {
            (
                Ty::Applied(TypeConstructorId::Result, ra),
                Ty::Applied(TypeConstructorId::Result, oa),
            ) if both_result_arity_two(ra, oa) => true,
            (
                Ty::Applied(TypeConstructorId::Result, _),
                Ty::Applied(TypeConstructorId::Option, _) | Ty::Unknown | Ty::TypeVar(_),
            ) => true,
            _ => false,
        };
        if accepted {
            self.env.lambda_prop_used = true;
            if let Some(err) = super::lambda_channel::classify_lambda_operand(&op, plain_is_effect_call) {
                self.record_lambda_operand(err, operand_span);
            }
        }
        accepted
    }

    fn infer_pipe(&mut self, left: &mut Box<ast::Expr>, right: &mut Box<ast::Expr>) -> Ty {
        match &mut right.kind {
            ExprKind::Unwrap { expr: inner, .. } => {
                let erasure_mark = self.lambda_err_erasures.len();
                let inner_ty = self.infer_pipe(left, inner);
                let plain_is_effect_call = self.is_effect_pipe_target(inner);
                self.bang_erasure_mark = Some(erasure_mark);
                self.check_unwrap_propagation_context(&inner_ty, plain_is_effect_call, None);
                self.bang_erasure_mark = None;
                self.type_map.insert(inner.id, inner_ty.clone());
                match &inner_ty {
                    Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
                    Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => args[0].clone(),
                    _ => inner_ty,
                }
            }
            ExprKind::Try { expr: inner, .. } => {
                let inner_ty = self.infer_pipe(left, inner);
                match &inner_ty {
                    Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 =>
                        Ty::Applied(TypeConstructorId::Option, vec![args[0].clone()].into()),
                    _ => Ty::Applied(TypeConstructorId::Option, vec![inner_ty].into()),
                }
            }
            _ => self.infer_pipe_direct(left, right),
        }
    }

    fn pipe_through_fn_typed_local(&mut self, callee: &mut ast::Expr, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        let local = self.env.lookup_var(name).map(|t| resolve_ty(t, &self.uf))?;
        if !matches!(local, Ty::Fn { .. }) {
            return None;
        }
        let _ = self.infer_expr(callee);
        self.call_fn_typed_local(name, &local, arg_tys)
    }

    fn pipe_named_call(&mut self, callee: &mut ast::Expr, callee_id: ast::ExprId, name: &str, arg_tys: &[Ty]) -> Ty {
        self.note_value_callee(callee_id, name);
        self.check_effect_alias_call(name);
        match self.pipe_through_fn_typed_local(callee, name, arg_tys) {
            Some(ret) => ret,
            None => self.check_named_call(name, arg_tys),
        }
    }

    fn infer_pipe_direct(&mut self, left: &mut Box<ast::Expr>, right: &mut Box<ast::Expr>) -> Ty {
        if let ExprKind::Call { callee, args, .. } = &mut right.kind {
            self.normalize_fallible_hof_callback(callee, args, None, 1);
        }
        if let ExprKind::Call { callee, args, .. } = &mut right.kind
            && matches!(args.first().map(|a| &a.kind), Some(ExprKind::Placeholder))
        {
            self.reject_piped_slot_placeholder(callee, &args[0], right.span);
            args.remove(0);
        }
        if let ExprKind::Call { callee, args, .. } = &right.kind {
            self.reject_arg_placeholders(&**callee, args.as_slice(), None);
        }
        let left_ty = self.infer_expr(left);
        let left_span = left.span;
        let right_span = right.span;
        match &right.kind {
            ExprKind::Call { callee, args, .. } if args.is_empty() => {
                self.reject_exit_literal(callee, left);
            }
            ExprKind::Ident { .. } | ExprKind::Member { .. } => {
                self.reject_exit_literal(right, left);
            }
            _ => {}
        }
        let left_ty = super::types::resolve_ty_keeping_literals(&left_ty, &self.uf);
        let right_expect = self.call_expect.remove(&right.id);
        match &right.kind {
            ExprKind::Call { callee, .. } => self.warn_if_deprecated(callee),
            ExprKind::Ident { .. } | ExprKind::Member { .. } => self.warn_if_deprecated(right),
            _ => {}
        }
        match &right.kind {
            ExprKind::Call { callee, .. } => self.reject_unopted_memory_unsafe_callee(callee),
            ExprKind::Ident { .. } | ExprKind::Member { .. } => self.reject_unopted_memory_unsafe_callee(right),
            _ => {}
        }
        let right_id = right.id;
        match &mut right.kind {
            ExprKind::Call { callee, args, named_args, .. } => {
                let mut call_sig = self.lookup_call_sig(callee);
                if let Some(sig) = call_sig.as_mut() {
                    let shadowed = sig.generics.iter().any(|g|
                        matches!(self.env.types.get(g), Some(Ty::TypeVar(n)) if n == g));
                    if shadowed {
                        call_sig = None;
                    } else if let Some((_, p0)) = sig.params.first() {
                        let mut b: std::collections::HashMap<almide_base::intern::Sym, Ty> = std::collections::HashMap::new();
                        crate::types::unify(p0, &left_ty, &mut b);
                        for (_n, pty) in sig.params.iter_mut() {
                            *pty = crate::types::substitute(pty, &b);
                        }
                        sig.generics.retain(|g| !b.contains_key(g));
                    }
                    if let Some(sig) = call_sig.as_mut() {
                        if !sig.params.is_empty() { sig.params.remove(0); }
                    }
                }
                let mut all_arg_tys: Vec<Ty> = vec![left_ty];
                self.pending_call_ret = right_expect;
                all_arg_tys.extend(self.infer_call_arg_tys(callee, args, &call_sig, std::collections::HashMap::new()));
                self.record_purity_args(callee, Some(&**left), args, named_args);
                self.pending_call_ret = None;
                self.arg_spans = std::iter::once(left_span).chain(args.iter().map(|a| a.span)).collect();
                let callee_span = callee.span;
                let callee_id = callee.id;
                match &mut callee.kind {
                    ExprKind::Ident { name, .. } => {
                        let name = *name;
                        let ty = self.pipe_named_call(callee, callee_id, &name, &all_arg_tys);
                        self.validate_piped_mut_args(&name, left, args);
                        ty
                    }
                    ExprKind::Member { object, field, .. } if self.local_shadows_module(object) => {
                        let written: Vec<ast::Expr> = std::iter::once((**left).clone()).chain(args.iter().cloned()).collect();
                        self.check_call_target_member(object, field, &written, &all_arg_tys, callee_span)
                    }
                    ExprKind::Member { object, field, .. } => {
                        let module_key = self.resolve_module_call(object, field);
                        if let Some(key) = module_key {
                            let ty = self.check_named_call(&key, &all_arg_tys);
                            self.validate_piped_mut_args(&key, left, args);
                            return ty;
                        }
                        let ct = self.infer_expr(callee);
                        let ret = self.fresh_var();
                        self.constrain(ct, Ty::Fn { params: all_arg_tys, ret: Box::new(ret.clone()), is_effect: false }, "pipe call");
                        ret
                    }
                    _ => {
                        let ct = self.infer_expr(callee);
                        let ret = self.fresh_var();
                        self.constrain(ct, Ty::Fn { params: all_arg_tys, ret: Box::new(ret.clone()), is_effect: false }, "pipe call");
                        ret
                    }
                }
            }
            ExprKind::Ident { name, .. } => {
                let name = *name;
                self.arg_spans = vec![left_span];
                let ty = self.pipe_named_call(right, right_id, &name, &[left_ty]);
                self.validate_piped_mut_args(&name, left, &[]);
                ty
            }
            ExprKind::Member { object, field, .. } if self.local_shadows_module(object) => {
                let written = vec![(**left).clone()];
                self.check_call_target_member(object, field, &written, &[left_ty], right_span)
            }
            ExprKind::Member { object, field, .. } => {
                let all_arg_tys = vec![left_ty];
                if let Some(key) = self.resolve_module_call(object, field) {
                    self.arg_spans = vec![left_span];
                    let ty = self.check_named_call(&key, &all_arg_tys);
                    self.validate_piped_mut_args(&key, left, &[]);
                    return ty;
                }
                let ct = self.infer_expr(right);
                let ret = self.fresh_var();
                self.constrain(ct, Ty::Fn { params: all_arg_tys, ret: Box::new(ret.clone()), is_effect: false }, "pipe call");
                ret
            }
            _ => {
                if super::calls::is_lambda_arg(right) {
                    self.lambda_arg_hint = Some(vec![Some(left_ty.clone())]);
                }
                let rt = self.infer_expr(right);
                let ret = self.fresh_var();
                self.constrain(rt, Ty::Fn { params: vec![left_ty], ret: Box::new(ret.clone()), is_effect: false }, "pipe call");
                ret
            }
        }
    }

}

impl Checker {
    fn local_shadows_module(&self, object: &ast::Expr) -> bool {
        self.object_shadowed_by_local(object)
            && matches!(&object.kind, ExprKind::Ident { name, .. } if self.env.import_table.resolve(name.as_str()).is_some())
    }
}

fn callee_display_name(callee: &ast::Expr) -> Option<String> {
    match &callee.kind {
        ExprKind::Ident { name } | ExprKind::TypeName { name } => Some(name.to_string()),
        ExprKind::Member { object, field } => match &object.kind {
            ExprKind::Ident { name } | ExprKind::TypeName { name } => {
                Some(format!("{}.{}", name, field))
            }
            _ => None,
        },
        _ => None,
    }
}

fn both_result_arity_two(ra: &[Ty], oa: &[Ty]) -> bool {
    if ra.len() != 2 {
        return false;
    }
    oa.len() == 2
}

impl Checker {
    pub(crate) fn record_postfix_inner(&mut self, outer: Option<ast::Span>, inner: Option<ast::Span>) {
        if let (Some(o), Some(i)) = (outer, inner) {
            self.postfix_inner_spans.insert((o.line, o.col, o.end_col), i);
        }
    }
}

fn drop_leading_hole(call: &str) -> Option<String> {
    let open = call.find('(')?;
    let rest = call[open + 1..].trim_start();
    let after = rest.strip_prefix('_')?;
    let after = after.trim_start();
    let tail = if let Some(t) = after.strip_prefix(',') { t.trim_start() } else if after.starts_with(')') { after } else { return None };
    Some(format!("{}({}", &call[..open], tail))
}
