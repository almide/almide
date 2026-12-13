// `infer_expr_inner` group 3 — blocks, calls, pipes, closures, loops, the
// Option/Result constructor & postfix-operator arms, and map literals (Block …
// TypeAscription, minus the `return`-bearing arms kept in the dispatcher).
// Plus the smaller extracted inference / call-resolution helpers. Disjoint
// from groups 1 & 2; see `infer_expr_inner`. `include!`d into `infer.rs`, so
// imports come from there.

impl Checker {
    pub(super) fn infer_expr_inner_g3(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        if let Some(ty) = self.infer_expr_g3_scoped(expr) { return Some(ty); }
        if let Some(ty) = self.infer_expr_g3_operand(expr) { return Some(ty); }
        if let Some(ty) = self.infer_expr_g3_postfix(expr) { return Some(ty); }
        None
    }

    /// Blocks, fan, calls, pipes, composition, lambdas and the loop forms — the
    /// expressions that introduce or thread a scope.
    ///
    /// One group of the `infer_expr_inner` arm table, arms verbatim and in
    /// source order. `None` means "not my group" — the dispatcher tries the
    /// groups in that order, so the dispatch an expression sees is unchanged.
    pub(super) fn infer_expr_g3_scoped(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::Block { .. } => self.infer_expr_g3_block(expr),
            // `scoped { … }` has its body's type; what may cross the boundary
            // is judged after solving (check/scoped.rs), on resolved types.
            ExprKind::Scoped { body, .. } => self.infer_expr(body),
            ExprKind::Fan { .. } => self.infer_expr_g3_fan(expr),
            ExprKind::FanBounded { .. } => self.infer_expr_g3_fan_bounded(expr),
            ExprKind::FanRace { .. } => self.infer_expr_g3_fan_race(expr),
            ExprKind::FanRaceMap { .. } => self.infer_expr_g3_fan_race_map(expr),
            ExprKind::FanSettle { .. } => self.infer_expr_g3_fan_settle(expr),
            ExprKind::FanTimeout { .. } => self.infer_expr_g3_fan_timeout(expr),
            ExprKind::Call { .. } => self.infer_expr_g3_call(expr),

            ExprKind::Pipe { left, right, .. } => {
                // `x |> f` is the call `f(x)`: its span is this expression's,
                // not an enclosing call's (#3495 reports at it).
                let prev_call = std::mem::replace(&mut self.call_span_hint, expr.span);
                let ty = self.infer_pipe(left, right);
                self.call_span_hint = prev_call;
                ty
            }

            ExprKind::Compose { left, right, .. } => {
                let left_ty = self.infer_expr(left);
                let right_ty = self.infer_expr(right);
                // If left is Fn[A] -> B and right is Fn[B] -> C, result is Fn[A] -> C
                let resolved_left = resolve_ty(&left_ty, &self.uf);
                let resolved_right = resolve_ty(&right_ty, &self.uf);
                match (&resolved_left, &resolved_right) {
                    (Ty::Fn { params: a_params, is_effect: a_eff, .. }, Ty::Fn { ret: c_ret, is_effect: c_eff, .. }) => {
                        // Single-condition decisions (MC/DC ledger, #566):
                        // the || as if/else, verbatim.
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

    /// Ranges, the `Option`/`Result` constructors, `?`, parenthesised expressions,
    /// `break`, and the typed hole.
    ///
    /// One group of the `infer_expr_inner` arm table, arms verbatim and in
    /// source order. `None` means "not my group" — the dispatcher tries the
    /// groups in that order, so the dispatch an expression sees is unchanged.
    pub(super) fn infer_expr_g3_operand(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        if let Some(ty) = self.infer_expr_g3_range_ctor(expr) { return Some(ty); }
        if let Some(ty) = self.infer_expr_g3_grouping(expr) { return Some(ty); }
        None
    }

    /// Ranges and the `Option` / `Result` constructors.
    ///
    /// One group of `infer_expr_inner`'s arm table, arms verbatim and in source
    /// order. `None` means "not my group" — the router tries the groups in that
    /// order, so the dispatch is unchanged.
    pub(super) fn infer_expr_g3_range_ctor(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::Range { start, end, .. } => { let st = self.infer_expr(start); self.infer_expr(end); Ty::list(st) }

            ExprKind::Some { expr, .. } => { let inner = self.infer_expr(expr); Ty::option(inner) }
            // The slot the argument leaves open is fresh; the enclosing fn's
            // declared Result only fills it when nothing else does (#2599).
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

    /// A fresh var for slot `index` (0 = ok, 1 = err) of an `ok`/`err`
    /// constructor, defaulted to the enclosing fn's declared Result argument
    /// for that slot when the program leaves it unconstrained.
    fn open_result_slot(&mut self, index: usize) -> Ty {
        let slot = self.fresh_var();
        if let Some(Ty::Applied(TypeConstructorId::Result, args)) = &self.env.current_ret
            && let Some(declared) = args.get(index).filter(|_| args.len() == 2)
        {
            self.result_slot_defaults.push((slot.clone(), declared.clone()));
        }
        slot
    }

    /// `?`, parenthesised expressions, `break`, and the typed hole.
    ///
    /// One group of `infer_expr_inner`'s arm table, arms verbatim and in source
    /// order. `None` means "not my group" — the router tries the groups in that
    /// order, so the dispatch is unchanged.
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

            // A parenthesised tail is still the tail: the lowering is
            // transparent to parens, so the tail expectation (and with it the
            // per-branch lift, #3385) passes through.
            ExprKind::Paren { expr, .. } => {
                self.tail_expect = self.expr_expect.clone();
                self.infer_expr(expr)
            }
            ExprKind::Break | ExprKind::Continue => Ty::Unit,
            // Typed holes (#1325): `_` in EXPRESSION position and `todo("msg")`
            // take whatever type the context demands — that is the whole point
            // of the sketch-then-fill workflow — and panic if reached at run
            // time. Do NOT confuse this with `ExprKind::Placeholder`, the
            // call-ARGUMENT `_`, which is E046 (see `reject_arg_placeholders`).
            ExprKind::Hole | ExprKind::Todo { .. } => self.fresh_var(),
            _ => return None,
        })
    }

    /// `await`, the unwrap family, `err(..)`, the map-literal forms, and type
    /// ascription.
    ///
    /// One group of the `infer_expr_inner` arm table, arms verbatim and in
    /// source order. `None` means "not my group" — the dispatcher tries the
    /// groups in that order, so the dispatch an expression sees is unchanged.
    pub(super) fn infer_expr_g3_postfix(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::Unwrap { .. } => self.infer_expr_g3_unwrap(expr),
            ExprKind::UnwrapOr { .. } => self.infer_expr_g3_unwrap_or(expr),
            ExprKind::ToOption { .. } => self.infer_expr_g3_to_option(expr),
            // `Placeholder` already reported itself as E046 at its enclosing
            // Call (`reject_arg_placeholders`) — the parser builds it nowhere
            // else — so this arm stays silent and only supplies the recovery
            // type, exactly like a parse `Error`.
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
                    for entry in entries.iter_mut().skip(1) { self.infer_expr(&mut entry.0); self.infer_expr(&mut entry.1); }
                    self.deferred_map_key_checks.push((kt.clone(), self.current_span));
                    Ty::map_of(kt, vt)
                }
            }
            ExprKind::EmptyMap => {
                let ty = Ty::map_of(self.fresh_var(), self.fresh_var());
                self.register_empty_collection(ty.clone(), super::EmptyCollectionKind::MapLiteral);
                ty
            }

            ExprKind::TypeAscription { expr, ty } => {
                let inferred = self.infer_expr(expr);
                let ascribed = self.resolve_type_expr(ty);
                self.constrain(ascribed.clone(), inferred, "type ascription");
                ascribed
            }
            _ => return None,
        })
    }

    /// `ExprKind::Block` arm of [`Self::infer_expr_inner_g3`]. Verbatim text move.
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

    /// Check a statement list whose `let`s keep their Result when a later
    /// `match { ok/err }` consumes them — each statement under the set of
    /// names consumed after it that still refer to it (#2795: a shadowed
    /// binding does not inherit its successor's consumer).
    fn check_stmts_scoped(&mut self, stmts: &mut Vec<ast::Stmt>, tail: Option<&ast::Expr>) {
        // #3149: `var <pattern> = e` is one `var` per bound name. Expanded here,
        // before anything reads the list, so the checker, lowering and every
        // backend see only the hand-written spelling.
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

    /// `ExprKind::Fan` arm of [`Self::infer_expr_inner_g3`]: effect-fn
    /// gate, mutable-capture diagnostic, and per-expr Result auto-unwrap.
    /// Verbatim text move.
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
        // A `var` reached from an arm is E008, judged after inference by
        // `check_concurrent_var_reach` over every concurrent slot (#2697).
        let tys: Vec<Ty> = exprs.iter_mut().map(|e| {
            let ty = self.infer_expr(e);
            // Auto-unwrap Result: fan unwraps Result<T, E> to T
            let concrete = resolve_ty(&ty, &self.uf);
            let is_effect_call = self.is_effect_call_expr(e);
            self.check_fan_arm_channel(e, &concrete, is_effect_call);
            match &concrete {
                Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
                _ => ty,
            }
        }).collect();
        match tys.len() {
            1 => tys.into_iter().next().unwrap_or(Ty::Unknown),
            _ => Ty::Tuple(tys.iter().map(|t| resolve_ty(t, &self.uf)).collect()),
        }
    }

    /// The record form `fan { name: expr, … }` (#1388): typed exactly as the
    /// plain record literal `{ name: expr, … }` — a field's value is its
    /// expression's value, with NO auto-unwrap. A field whose value is a
    /// `Result` (an effect call's included) must spell its propagation with
    /// `!`: the tuple form would propagate it implicitly and the plain literal
    /// would keep the `Result`, so an unmarked one is refused (E041) rather
    /// than given either reading. A `!` field's Err is the block's first-Err
    /// candidate, as in the tuple form (C-199).
    fn infer_expr_g3_fan_record(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Fan { exprs, names } = &mut expr.kind else { unreachable!() };
        let mut field_tys: Vec<(Sym, Ty)> = Vec::with_capacity(exprs.len());
        for (e, name) in exprs.iter_mut().zip(names.iter()) {
            let ty = self.infer_expr(e);
            if !matches!(e.kind, ExprKind::Unwrap { .. }) {
                self.deferred_implicit_prop_checks.push((ty.clone(), e.span, "of this fan field", true, false));
            }
            field_tys.push((*name, resolve_ty(&ty, &self.uf)));
        }
        let id = self.uf.fresh_record_literal(Ty::Record { fields: field_tys });
        Ty::TypeVar(sym(&format!("?{}", id)))
    }

    /// Budget clock firewall (ADR-0001 S4 / S6-6): the EXPECTED clock comes
    /// from the declared `TIME_CONSUMING_SURFACES` table, never from the call
    /// site — this lookup is the S6-6 face check's reading side, so a new
    /// time-consuming surface that skipped the declaration fails loudly on its
    /// first type-check anywhere in the test suite.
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
                // fan.min's duration clock (first to succeed in real time) is
                // decided (ADR-0028) and lands with #3788; until then the hint
                // says so rather than sending the writer to fan.timeout.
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
                // The example builds the clock this surface declares, so a
                // wall-clock surface is never sent to the compute constructor
                // it refuses (#4742).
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

    /// `ExprKind::FanBounded` arm: `fan.bounded(budget) { body }` (Stage 2 v1).
    /// Effect-fn gate; budget must be a `Compute` (the ADR-0001 clock firewall
    /// — bare Int and wall-clock `Duration` are named type errors); the body is
    /// checked in a PURE context (Rung 0) and must return a plain (non-Result)
    /// value; it may be a whole block. Result[T, String] like fan.map.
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
        Ty::result(body_concrete, Ty::String)
    }

    /// `ExprKind::FanRace` arm: `fan.race(budget?) { arms }` (Stage 3 v1).
    /// Effect-fn gate; the optional budget is a `Compute` (same firewall as
    /// bounded); every arm is a pure expression and all arms unify to one T.
    /// Result[T, String] — Err is the ledger-constant no-winner verdict.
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
            let concrete = resolve_ty(&t, &self.uf);
            // T2-2: an arm may return Result[T, E] — its Err SELF-DISQUALIFIES
            // the arm (symmetric with fan.any), and its Ok type joins the
            // unification. Plain arms are always candidates.
            let candidate = match &concrete {
                Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => {
                    // A literal `ok(v)` arm leaves its error type open; the
                    // race's error channel is String, so close it here (#3782:
                    // an open one reached codegen unresolved).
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
        let t = arm_ty.map(|t| resolve_ty(&t, &self.uf)).unwrap_or(Ty::Unknown);
        Ty::result(t, Ty::String)
    }

    /// `ExprKind::FanRaceMap` arm: `fan.race(xs, f)` / `fan.race(budget, xs, f)`
    /// (T7-1 — the mapper cell). Effect-fn gate + budget clock like the block
    /// form; `xs` unifies to `List[X]`; the mapper is a PURE 1-param lambda
    /// `(X) -> Result[T, E]` (mapper form contract: Result REQUIRED — ok
    /// competes, err self-disqualifies). Result[T, String] like the block form.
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
        // The mapper body is a metered PURE region, exactly like a block arm.
        let saved_effect = self.env.can_call_effect;
        let saved_region = self.env.metered_region;
        self.env.can_call_effect = false;
        self.env.metered_region = Some("fan.min");
        let mapper_ty = self.infer_expr(mapper);
        self.env.can_call_effect = saved_effect;
        self.env.metered_region = saved_region;
        // The mapper's return is pinned to `Result[T, String]` OUTRIGHT (not a
        // free Err var): the Err payload only self-disqualifies — it is never
        // read — and an unconstrained E left `Result[T, Unknown]` in the
        // lowered fold (a ConcretizeTypes refusal). String is the fan world's
        // uniform error channel. A concretely non-Result mapper gets the
        // contract named before the unification error would garble it.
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
        Ty::result(resolve_ty(&winner, &self.uf), Ty::String)
    }

    /// `ExprKind::FanTimeout` arm: `fan.timeout(deadline) { body }` (T5-1,
    /// the ORACLE tier). The deadline is a `Duration` (the S4 matrix's first
    /// wall-clock row — Compute and bare Int are named errors via the same
    /// S6-6 table lookup); the body is PURE like bounded's (v1) and the
    /// verdict is ω-relative: Err iff the wall deadline fires at a charge
    /// site before the body completes. Result[T, String].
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
        Ty::result(body_concrete, Ty::String)
    }

    /// `ExprKind::FanSettle` arm: `fan.settle { arms }` (T2-4). Every arm
    /// settles into its OWN `Result` slot — heterogeneous arm types are
    /// allowed and the value is the TUPLE `(Result[A, String], …)` in arm
    /// order. Arms may be effectful (unlike the metered regions): an arm's
    /// Err is CAPTURED into its slot, never propagated, so arm inference
    /// runs with auto-unwrap OFF.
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
            let c = resolve_ty(&t, &self.uf);
            elems.push(match &c {
                Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => c.clone(),
                _ => Ty::result(c, Ty::String),
            });
        }
        self.env.auto_unwrap = saved_unwrap;
        Ty::Tuple(elems.into())
    }

    /// `ExprKind::Call` arm of [`Self::infer_expr_inner_g3`]. Verbatim text move.
    fn infer_expr_g3_call(&mut self, expr: &mut ast::Expr) -> Ty {
        let span = expr.span;
        let ExprKind::Call { callee, args, named_args, type_args, .. } = &mut expr.kind else { unreachable!() };
        // Publish the outer Call's span so UFCS / whole-expr
        // rewrites (E002 method-UFCS, E013 no-field) can emit
        // a `try_replace` range covering `callee(args)` in
        // full, not just the callee reference. Nested calls
        // save/restore the previous value.
        let prev_call = self.call_span_hint.take();
        self.call_span_hint = span;
        self.reject_arg_placeholders(&**callee, args.as_slice(), span);
        self.arm_call_expect(expr.id);
        let ty = self.infer_call(callee, args, named_args, type_args);
        self.record_purity_args(callee, None, args, named_args);
        self.pending_call_ret = None;
        self.call_span_hint = prev_call;
        // A generic collection constructor whose element type NO argument
        // constrains — `set.new()` / `list.with_capacity(n)` — must have
        // its element pinned by context (annotation / later use). Register
        // it for the post-solve undecidable-empty-collection check (E018).
        if let Some(kind) = empty_collection_ctor_kind(callee) {
            self.register_empty_collection(ty.clone(), kind);
        }
        // #880: `assert_eq` / `assert_ne` compare two PEERS. `check_builtin_output`
        // constrains them symmetrically (it only ever sees the arg TYPES), so
        // `assert_eq(n, u8v)` passed check and emitted `almide_eq!(i64, u8)` —
        // a native E0308. The arg AST is only in scope here, which is where the
        // literal exemption can be decided.
        let is_assert_pair = matches!(&callee.kind, ExprKind::Ident { name, .. } if matches!(name.as_str(), "assert_eq" | "assert_ne"));
        // Single-condition decisions (MC/DC ledger): && as its if/else
        // value form, verbatim short-circuit.
        let assert_pair_with_two = if is_assert_pair { args.len() >= 2 } else { false };
        if assert_pair_with_two {
            let peers: Vec<(Ty, Option<ast::Span>, bool)> = args.iter().take(2).map(|a| (
                self.type_map.get(&a.id).cloned().unwrap_or(Ty::Unknown),
                a.span,
                super::is_literal_numeric_ast(a),
            )).collect();
            self.join_sized_peers(&peers, "assert argument");
            // #2606: the comparison needs an Eq operand type (post-solve E016).
            if let ExprKind::Ident { name, .. } = &callee.kind {
                let in_fn = self.generic_fn_key();
                self.deferred_eq_checks.push(super::EqSite { ty: peers[0].0.clone(), span, what: format!("{}()", name), in_fn, generic_compare: false });
            }
        }
        ty
    }

    /// E046 (#1325): reject `_` in a call ARGUMENT.
    ///
    /// `ExprKind::Placeholder` is produced by exactly one parser site —
    /// `parse_one_call_arg`, a bare `_` in a positional argument slot — and
    /// nothing downstream can give it a value: lowering turns it into `Unit`,
    /// so `add(_, 10)` emitted `add((), 10i64)` and died at BUILD behind
    /// "codegen produced invalid Rust — this is an Almide bug", blaming the
    /// compiler for a user error (the failure mode #1266 closed for tuple
    /// indexing). Rejecting it here makes `almide check` the place it is
    /// caught.
    ///
    /// The diagnostic must not imply partial application, because MEASURED it
    /// is not: `let v = add(_, 10)` typed `v` as add's RETURN type (the emitted
    /// Rust was `let v: i64 = add((), 10i64)`), and in pipe position the `_`
    /// counts as an extra positional argument (`5 |> add(_, 10)` is E004,
    /// "expects 2 argument(s) but got 3"). The steer is a lambda, which is the
    /// construct that actually expresses "supply this one later".
    ///
    /// `_` in EXPRESSION position is `ExprKind::Hole`, a sanctioned typed hole,
    /// and never reaches here.
    fn reject_arg_placeholders(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        call_span: Option<ast::Span>,
    ) {
        if !args.iter().any(|a| matches!(a.kind, ExprKind::Placeholder)) { return; }
        let name = callee_display_name(callee);
        // One snippet for the whole call: with two `_`s, a per-argument snippet
        // that rewrote only "its own" would still carry the other `_` and so
        // would not compile.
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
            // Point at the `_` itself, not at whatever expression `emit`'s
            // `current_span` happens to hold when the call is inferred.
            if let (Some(file), Some(span)) = (self.source_file.clone(), arg.span) {
                diag = diag.at_span(&file, span);
            }
            self.emit(diag);
        }
    }

    /// E046 for `x |> f(_, a)`: the `_` stands where the pipe already puts
    /// `x`. The `try:` is the call with that `_` dropped, lifted from the
    /// source when the call is on one line.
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

    /// Build the `try:` snippet for E046 by lifting the call's own source text
    /// and rewriting EVERY `_` argument to a lambda parameter — so the steer
    /// reads `(x) => add(x, 10)` for the user's actual call, and
    /// `(x1, x2) => mk(x1, x2)` when the call holds two of them (rewriting one
    /// at a time would leave the other `_` in a snippet that cannot compile).
    /// `None` when the source text is unavailable (IDE / playground), the call
    /// spans multiple lines (`Span` is single-line), or any placeholder column
    /// does not actually hold the `_` we expect.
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
            // Single-condition decisions (MC/DC ledger): each || arm is
            // its own return-None guard.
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

    /// `ExprKind::Lambda` arm of [`Self::infer_expr_inner_g3`]. Verbatim text move.
    /// #2588: arm the #1055 effect-slot ergonomics for a lambda whose expected
    /// type is DECLARED rather than a call slot — a fn's return type, or the
    /// return type of an enclosing lambda. `fn server_header(next: Handler)
    /// -> Handler = (req) => … next(req)! …` is a middleware: the lambda it
    /// returns runs as a handler, so its body gets the same effect-fn
    /// ergonomics a lambda passed straight to `http.serve` gets. Only a
    /// lambda IS the expression is armed; the flags are consumed by the very
    /// next lambda inference, so arming anything else would leak them.
    pub(crate) fn expect_lambda(&mut self, expr: &ast::Expr, expected: &Ty) {
        if !matches!(expr.kind, ExprKind::Lambda { .. }) {
            return;
        }
        if let Ty::Fn { is_effect, params, ret } = resolve_ty(expected, &self.uf) {
            self.lambda_slot_effect = is_effect;
            self.lambda_ret_expect = Some(*ret);
            // The declared param types pin the unannotated params (#653's
            // hint) — `(next) => …` against `(Handler) -> Handler` gives `next`
            // the handler's effect type, so `next(req)` is the carrier call.
            self.lambda_arg_hint = Some(params.into_iter().map(Some).collect());
        }
    }

    fn infer_expr_g3_lambda(&mut self, expr: &mut ast::Expr) -> Ty {
        let lambda_id = expr.id;
        let ExprKind::Lambda { params, body, .. } = &mut expr.kind else { unreachable!() };
        self.env.push_scope();
        // Lambda has its own return context — don't leak outer function's current_ret
        let saved_ret = self.env.current_ret.take();
        // A lambda is its own function: the enclosing effect fn's
        // auto-`?` cannot propagate out of a closure body (the closure
        // may escape), so an effect call inside a lambda yields the
        // EXPLICIT Result — auto_unwrap is off, matching the lowering,
        // which never inserts `?` inside Lambda bodies (#489).
        let saved_auto_unwrap = self.env.auto_unwrap;
        self.env.auto_unwrap = false;
        self.env.lambda_depth += 1;
        // ADR-0006 D1 (#1108 Phase 2b): every lambda carries a PROVISIONAL
        // failure channel; a `!` in the body propagates into it (see
        // check_unwrap_propagation_context) and marks the lambda fallible.
        let saved_lambda_ret = self.env.lambda_ret.take();
        let saved_prop_used = self.env.lambda_prop_used;
        let channel_ok = self.fresh_var();
        // #1055: a lambda in an `effect (…) -> …` slot is an effect-fn body —
        // effect calls are permitted (the slot's owner runs the handler under
        // its own effect context) and the lambda ALWAYS types as the carrier
        // `(A) -> Result[B, String]`, so a pure value tail gets the same
        // ok(...) wrap the fallible machinery already emits (Phase 1b).
        let armed_effect = std::mem::take(&mut self.lambda_slot_effect);
        let mut ret_expect = self.lambda_ret_expect.take();
        let mut param_hint = self.lambda_arg_hint.take();
        // #3749: an expectation handed down through data or a branch.
        let slot_effect = self.merge_lambda_expect(lambda_id, armed_effect, &mut ret_expect, &mut param_hint);
        // ADR-0021 D1: the channel's error type ε is decided by the context the
        // lambda flows into, else by the join of its `!` operands
        // (`lambda_channel.rs`). The effect carrier stays `String`.
        let eps = if slot_effect { Ty::String } else { self.fresh_var() };
        self.env.lambda_ret = Some(Ty::result(channel_ok.clone(), eps.clone()));
        self.env.lambda_prop_used = false;
        self.open_lambda_channel(eps);
        let saved_can_call_effect = self.env.can_call_effect;
        if slot_effect {
            self.env.can_call_effect = true;
        }
        let saved_in_slot = std::mem::replace(&mut self.env.in_effect_slot_lambda, slot_effect);
        // Expected-type hint from the enclosing call (#653): when this
        // lambda is an argument whose parameter slot is a `Fn`, the
        // caller pins each UNANNOTATED param to the expected element
        // type (e.g. `T` carrying a protocol bound) so the body resolves
        // method calls on the param via the protocol path instead of
        // collapsing it into a closure type. An explicit annotation on
        // the param always wins; the hint only fills inferred slots.
        let param_tys: Vec<Ty> = params.iter().enumerate().map(|(i, p)| {
            let ty = p.ty.as_ref().map(|te| self.resolve_type_expr(te))
                .or_else(|| param_hint.as_ref().and_then(|h| h.get(i).cloned().flatten()))
                .unwrap_or_else(|| self.fresh_var());
            // #1521: a lambda param annotation is an annotation like any other
            // — an undeclared name here used to flow into unification and
            // surface as a phantom E001 ("expected Zzz but got Int") instead
            // of E029's unknown-type report.
            if p.ty.is_some() {
                self.deferred_unknown_type_checks.push((
                    ty.clone(),
                    self.current_span,
                    format!("lambda parameter '{}'", p.name),
                ));
            }
            let concrete = resolve_ty(&ty, &self.uf);
            // A tuple-pattern parameter (`((k, v)) => …`) binds EVERY name, not
            // just the first. The parser has produced `tuple_names` since the
            // form was introduced, but nothing downstream read it — so the
            // second name was simply undefined and the writer got E003 on a
            // variable they had just written (#1060).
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
                        let e = resolve_ty(et, &self.uf);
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
        // #4928: the lambda's calls are its own too, for a `@pure` callee it is passed to.
        let purity_lambda = self.enter_purity_lambda(lambda_id);
        let ret_ty = self.infer_expr(body);
        self.exit_purity_lambda(purity_lambda);
        self.env.can_call_effect = saved_can_call_effect;
        self.env.in_effect_slot_lambda = saved_in_slot;
        // Single-condition decisions (MC/DC ledger): || as if/else.
        let became_fallible = if self.env.lambda_prop_used { true } else { slot_effect };
        let channel = self.env.lambda_ret.take();
        self.env.lambda_ret = saved_lambda_ret;
        self.env.lambda_prop_used = saved_prop_used;
        self.env.lambda_depth -= 1;
        self.env.auto_unwrap = saved_auto_unwrap;
        self.env.current_ret = saved_ret;
        self.env.pop_scope();
        // Usage-driven fallibility (L2): a lambda whose body used its channel
        // infers as `(A) -> Result[T, String]` — a Result-typed body unifies
        // whole, a VALUE body pins the channel's ok side (the lowering wraps
        // that value tail in ok(...), the Phase 1b machinery).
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
        Ty::Fn { params: param_tys, ret: Box::new(ret_ty), is_effect: false }
    }

    /// `expr!` — unwrap with propagation (Option[T] → T, Result[T,E] → T).
    /// `ExprKind::Unwrap` arm of [`Self::infer_expr_inner_g3`]. Verbatim text move.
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
        if let Some(inner_ty) = resolved.option_inner().or_else(|| resolved.result_ok_ty()) {
            inner_ty
        } else if matches!(&resolved, Ty::Unknown) {
            // Recovery residue in, recovery residue out (#2096). `Unknown` here
            // means a PRIOR error already reported this expression — an E002 on
            // the callee, say — and minting a fresh var instead would hand the
            // post-solve validator an unbound `?N` it cannot distinguish from a
            // genuinely undecidable slot. It then reported E025 on top of the
            // E002, with a hint telling the reader to annotate a binding that
            // only exists because recovery put it there. `validate_unresolved_
            // binding_types` already skips a wholly-`Unknown` site for exactly
            // this reason; propagating the marker is what lets that guard see it.
            Ty::Unknown
        } else if matches!(&resolved, Ty::TypeVar(_)) {
            // A bare inference var is NOT recovery: the operand may still be
            // pinned by context, so the unwrap keeps its own fresh slot and E025
            // stays available for the genuinely undecidable case.
            self.fresh_var()
        } else if self.is_effect_call_expr(inner) {
            // #1049: `!` on a NEVER-ERR effect call is a silent no-op. The
            // never-err/can-err split is the lifted ABI's business (#840/#841);
            // the surface rule stays position-independent — "an effect call
            // takes `!`" must compile for every effect fn, or the writer needs
            // each stdlib fn's internal classification to predict the checker.
            // Silent on purpose: a warning would teach removing the `!`, which
            // breaks the caller the day the fn's classification changes. The
            // pipe spelling (`xs |> f!`, infer_pipe) already unwraps by
            // identity here, so this also closes a direct-vs-pipe asymmetry.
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

    /// True when `expr` is a CALL whose callee resolves to an `effect fn` —
    /// the `!`-is-a-no-op carve-out above. Covers the two shapes
    /// [`Self::lookup_call_sig`] resolves (bare `Ident` and `module.fn`);
    /// anything else keeps the strict rule.
    fn is_effect_call_expr(&self, expr: &ast::Expr) -> bool {
        let ExprKind::Call { callee, .. } = &expr.kind else { return false };
        self.lookup_call_sig(callee).is_some_and(|sig| sig.is_effect)
    }

    /// The pipe spelling of [`Self::is_effect_call_expr`]: `xs |> f!` names the
    /// callee bare (`f`, `m.f`) or as a partial call (`f(a)`).
    fn is_effect_pipe_target(&self, expr: &ast::Expr) -> bool {
        match &expr.kind {
            ExprKind::Call { callee, .. } => self.lookup_call_sig(callee).is_some_and(|sig| sig.is_effect),
            _ => self.lookup_call_sig(expr).is_some_and(|sig| sig.is_effect),
        }
    }

    /// `expr ?? fallback` — unwrap with default (Option[T] → T, Result[T,E]
    /// → T). `ExprKind::UnwrapOr` arm of [`Self::infer_expr_inner_g3`].
    /// Verbatim text move.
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
        // #3522: an effect fn's `Option[T]` call with a `T` fallback wants `!`.
        if let Some(payload) = self.report_qq_missing_bang(inner, fallback, &resolved, &ft) {
            return payload;
        }
        let inner_ty = if let Some(ty) = resolved.option_inner().or_else(|| resolved.result_ok_ty()) {
            ty
        } else if matches!(&resolved, Ty::Unknown | Ty::TypeVar(_)) {
            ft.clone()
        } else {
            self.emit(super::err(
                format!("operator '??' requires Option or Result type but got {}", resolved.display()),
                "Use '??' only on Option[T] or Result[T, E] values",
                "operator ??",
            ).with_code("E034"));
            ft.clone()
        };
        // #1119: unify_infer stays SILENT on a concrete mismatch, so
        // `n ?? "hello"` / `n ?? some(1)` (fallback type ≠ unwrapped T)
        // passed check and died as rustc E0308 behind the codegen wall.
        // constrain routes the same unification through the reporting solver.
        // The payload fixes this value position's width, as a peer fixes an
        // if-arm. Only a literal fallback may adopt it; range-check that
        // literal against the same type the lowering will use.
        self.join_sized_peers(&[
            (inner_ty.clone(), inner.span, false),
            (ft.clone(), fallback.span, super::is_literal_numeric_ast(fallback)),
        ], "?? fallback");
        self.record_int_literal_context(fallback, &inner_ty);
        self.constrain(inner_ty.clone(), ft, "?? fallback");
        inner_ty
    }

    /// `expr?` — to Option (Result[T,E] → Option[T], Option[T] →
    /// Option[T]). `ExprKind::ToOption` arm of [`Self::infer_expr_inner_g3`].
    /// Verbatim text move.
    fn infer_expr_g3_to_option(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::ToOption { expr: inner, .. } = &mut expr.kind else { unreachable!() };
        let t = self.infer_expr(inner);
        let resolved = resolve_ty(&t, &self.uf);
        if let Some(ok_ty) = resolved.result_ok_ty() {
            Ty::option(ok_ty)
        } else if resolved.is_option() {
            // ADR-0005 D3 (#1107): `o?` on a value that is ALREADY an Option
            // is the identity — it converts nothing and silently reads as if
            // it did something. Warn so the no-op is visible; the value flows
            // through unchanged either way.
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
            resolved.clone()
        } else if matches!(&resolved, Ty::Unknown | Ty::TypeVar(_)) {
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

    // ── Extracted inference helpers ──

    /// ADR-0006 D1 (#1108 Phase 2a): the 1-bit fallibility rule for the core
    /// list HOFs, as a pre-inference checker normalization. A CANONICAL
    /// fallible callback — a lambda whose whole body is `<expr>!`, or a named
    /// fn declared `-> T!` — instantiates the fallible twin:
    ///
    /// ```text
    /// list.map(xs, (x) => f(x)!)   ≡   list.__fallible_map(xs, (x) => f(x))
    /// list.map(xs, parse)          ≡   list.__fallible_map(xs, parse)   (parse: -> T!)
    /// ```
    ///
    /// The lambda's `!` is the propagation marker; the twin carries the
    /// first-err short-circuit, so the marker's residue IS the bare Result
    /// call. Rewriting BEFORE inference means the lambda body never trips the
    /// closure-boundary E022 (#489 stays intact for every other `!`-in-lambda),
    /// and everything downstream — types, lowering, both backends, the interp
    /// — sees a plain try_* call. A COMPOUND fallible body (`(x) => g(f(x)!)!`)
    /// keeps its lambda and infers its own channel (ADR-0021: the join of its
    /// `!` operands), so both forms reach the same twin with the same `E`.
    fn normalize_fallible_hof_callback(&mut self, callee: &mut ast::Expr, args: &mut [ast::Expr]) {
        // L9 (2026-08-07): inside a TEST block a lambda's `!` is plain
        // unwrap — no fallibility bit, no first-err dispatch. The test world
        // keeps its pre-#1108 semantics wholesale.
        if self.env.in_test_block {
            return;
        }
        // The core cells (list / map / set / option) live in ONE table that
        // the hints, the dead-carrier guard, the interp and the matrix gate
        // also read — #3163: `list.all` was refused here while the E005 hint
        // said the core list HOFs accepted fallible callbacks.
        //
        // #1144 (C-220's tracked cell, now C-274): the fs streaming walkers
        // take the same rule — but only the two SEQUENTIAL, callback-driven
        // cells. `fold_lines_range` / `fold_lines_chunked` are deliberately
        // excluded: a partitioned walk has no defined FIRST err (which chunk
        // errs first is a thread-schedule observable), so there is no stop
        // point to short-circuit at. The matrix in
        // tests/fs_streaming_family_gate_test.rs cross-checks this table.
        const FALLIBLE_HOF_FS: &[&str] = &["fold_lines", "for_each_line"];
        let ExprKind::Member { object, field } = &mut callee.kind else { return };
        let ExprKind::Ident { name: mod_name, .. } = &object.kind else { return };
        let known = match mod_name.as_str() {
            "fs" => FALLIBLE_HOF_FS.contains(&field.as_str()),
            m => almide_lang::fallible_hofs::is_fallible_hof(m, field.as_str()),
        };
        // A local named like a module (`let map = ..`) is not the module.
        if !known || self.env.lookup_var(mod_name.as_str()).is_some() {
            return;
        }
        let mut fallible = false;
        for a in args.iter_mut() {
            match &mut a.kind {
                // CANONICAL tail form `(x) => f(x)!`: strip the marker — the
                // residue IS the twin's Result-returning callback (proven path).
                //
                // ADR-0021 D4 / #2727: a LOWERING optimization only. Typing does
                // not depend on it — without the strip the lambda's channel is
                // the join of its one `!` operand, the same `E` the residue
                // carries, and every `almide check` verdict over the 4,057-file
                // corpus is identical either way. It stays because the unwrap +
                // re-wrap it avoids is real work on the structural wasm leg,
                // measured 2026-09-27 against the alloc ledger and size
                // ratchet: fallible_hof_large_input 150,073 → 1,850,073
                // allocations (58.3 MB → 85.5 MB), 5 more fixtures' allocation
                // counts and 6 fixtures' module sizes up 1–9%, and its wasm run
                // ~30% slower; output identical, native unchanged.
                ExprKind::Lambda { body, .. }
                    if matches!(body.kind, ExprKind::Unwrap { .. }) =>
                {
                    let ExprKind::Unwrap { expr: inner } = &mut body.kind else { unreachable!() };
                    let mut stripped = (**inner).clone();
                    std::mem::swap(&mut **body, &mut stripped);
                    fallible = true;
                }
                // COMPOUND fallible body (`(x) => g(f(x)!)!` etc., 2b-i): no
                // surgery — the lambda infers as a real fallible closure
                // `(A) -> Result[B, ε]` (its own channel, ADR-0021, + value-tail
                // lift), which is exactly the twin's callback type.
                ExprKind::Lambda { body, .. } => {
                    if super::fallible_user_hof::body_has_own_bang(body) {
                        fallible = true;
                    }
                }
                // A parameter or local that shares a fallible fn's name is not
                // that fn: `list.filter(xs, f)` inside `fn keep(.., f: (Int) ->
                // Bool)` stays the plain form even when some top-level `f` is
                // declared `-> T!` (the bundled stdlib bodies sit in the same
                // checker as the user's program, so a user `fn f(..) -> T!` once
                // retyped `string.filter`'s callback slot).
                ExprKind::Ident { name, .. }
                    if self.fallible_marker_fns.contains(name) && self.env.lookup_var(name.as_str()).is_none() =>
                {
                    fallible = true;
                }
                _ => {}
            }
        }
        if fallible {
            // v0.56.0: the public try_ family is removed; the fallible
            // instantiation routes to the __-prefixed internal carriers.
            *field = almide_base::intern::sym(&format!("__fallible_{}", field.as_str()));
            self.hof_rewritten_calls.insert(object.id);
        }
    }

    /// ADR-0009 D2's argument walk (see `infer_call`): each bare identifier
    /// argument that RESOLVES to an effect fn is an effect use unless the
    /// parameter slot it fills is itself effect-typed. `slot_params` is the
    /// callee's parameter list when known.
    pub(crate) fn check_effect_fn_args(&mut self, args: &[ast::Expr], slot_params: Option<&[Ty]>) {
        for (i, a) in args.iter().enumerate() {
            let effect_slot = slot_params.and_then(|ps| ps.get(i))
                .is_some_and(|pty| matches!(resolve_ty(pty, &self.uf), Ty::Fn { is_effect: true, .. }));
            if effect_slot {
                continue;
            }
            // #4151: a module path names the stdlib (or module) effect fn the
            // same way a bare name does — `list.map(xs, fs.read_text)` from
            // a pure fn is the bare-name case spelled with its module.
            if matches!(a.kind, ExprKind::Member { .. } | ExprKind::Paren { .. }) {
                if let Some(target) = self.effect_fn_value_target(a)
                    && !self.env.can_call_effect
                {
                    self.report_effect_isolation(target.as_str(), None);
                }
                continue;
            }
            let ExprKind::Ident { name, .. } = &a.kind else { continue };
            // SHADOWING FIRST. `infer_expr_g2_ident` resolves an identifier
            // local → top-level `let` → const param → FUNCTION, so a name that
            // any of those bind is NOT a reference to the fn of that name.
            // Skipping this check read the function table directly and reported
            // E006 for a plain local: `let run = take_path_run(line, at)` in
            // tools/almide-gates, with an unrelated `effect fn run` in a
            // SIBLING module, made `string.len(run)` "cannot call effect
            // function 'run' from a pure function". The capability rule must
            // key on what the identifier RESOLVES to, never on its spelling —
            // which is the same mistake, inverted, that this check exists to
            // fix (#1055: a bare `eff` laundering its effect bit).
            // Single-condition decisions (MC/DC ledger): each || arm is
            // its own continue guard, same order.
            // #3274: a local or top-level `let` holding an effect fn value is
            // that fn here, exactly as its name would be.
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

    /// #3274: the effect fn a binding named `name` holds — the local that
    /// `name` resolves to, else the top-level `let` of that name.
    pub(crate) fn effect_alias_of_binding(&self, name: &str) -> Option<Sym> {
        let key = sym(name);
        match self.env.binding_effect_alias(key) {
            Some(alias) => alias,
            None => self.env.top_effect_aliases.get(&key).copied(),
        }
    }

    /// #3274: the effect fn a bare VALUE expression names — `rd`,
    /// `fs.read_text`, or a binding that already holds one (`let g2 = g`).
    /// Resolution follows `infer_expr_g2_ident` (local → top-level `let` →
    /// const param → function), so a local that shadows an effect fn's name
    /// names that local, never the fn.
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

    /// #3274: E006 for a use of `alias`, a binding that holds the effect fn
    /// `target`, from a pure context — the direct call's diagnostic, naming
    /// the binding it went through.
    /// #3274: a call through `name` — `g(x)`, `x |> g` — is a call of the
    /// effect fn `name` holds, if any.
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
        // ADR-0006 D1 (#1108 Phase 2a): the 1-bit fallibility rule for the
        // core list HOFs, applied as a pre-inference normalization.
        self.normalize_fallible_hof_callback(callee, args);
        // ADR-0009 D2 (#1055 / #1135 cluster 1): an EFFECT fn passed as a
        // callback VALUE carries its effect bit to this call site.
        // `check_effect_isolation` fires on a CALL, so a bare reference
        // laundered the capability: `fn pure_caller(xs) = list.map(xs, eff)`
        // — `eff` an effect fn declared `-> Result[T, E]` — passed check from
        // a PURE fn and ran its effects, while `list.map(xs, (x) => eff(x))`
        // was correctly E006. Same program, same effects, opposite verdicts,
        // decided by the callback's SPELLING.
        //
        // An `effect (A) -> B` SLOT launders nothing (#2588): the callee can
        // only invoke that param as an effect call, so the effect bit stays in
        // the value's type and every eventual call is checked where it
        // happens. That is what lets a route table name its effect handlers
        // from a pure context — `http.route("GET /users/{id}", get_user)`.
        //
        // A COMPUTED callee (`inc()(base)`) has no signature to look up
        // before inference; its check runs once its type is known
        // (`check_call_with_type_args`'s value-callee arm).
        if matches!(callee.kind, ExprKind::Ident { .. } | ExprKind::Member { .. }) {
            let slot_params: Option<Vec<Ty>> = self.lookup_call_sig(callee).map(|s| s.params.into_iter().map(|(_, t)| t).collect());
            self.check_effect_fn_args(args, slot_params.as_deref());
        }
        // A cross-module call's omitted defaults, filled here so they are
        // checked in this program (call_defaults.rs).
        self.fill_cross_module_defaults(callee, args, named_args);
        // Save named arg names, then flatten into positional args temporarily.
        let named_names: Vec<almide_base::intern::Sym> = named_args.iter().map(|(n, _)| *n).collect();
        let named_start = args.len();
        args.extend(std::mem::take(named_args).into_iter().map(|(_, e)| e));
        let resolved_type_args: Option<Vec<crate::types::Ty>> = type_args.as_ref().map(|tas|
            tas.iter().map(|te| self.resolve_type_expr(te)).collect());
        // #558: hand the named-arg shape to check_named_call so it validates
        // by NAME (matching lowering), not by the appended positional slot.
        self.named_arg_meta = if named_names.is_empty() { None }
            else { Some((named_start, named_names.clone())) };
        let ret = self.check_call_with_type_args(callee, args, resolved_type_args.as_deref());
        self.named_arg_meta = None;
        // Restore named args
        let named_exprs: Vec<ast::Expr> = args.drain(named_start..).collect();
        *named_args = named_names.into_iter().zip(named_exprs).collect();
        ret
    }

    /// `expr!` propagates the unwrapped error: lowering renders it as `?`
    /// (effect fn body) or `.unwrap()` (test block). In any other context the
    /// generated `?` lands in a function/closure that does not return Result,
    /// which is invalid Rust and a wasm build failure — yet the type checker
    /// previously accepted it (the `Result/Option → T` rule alone). Error
    /// propagation is possible exactly where `auto_unwrap` is live (an effect
    /// fn body, outside any lambda) or inside a `test` block; reject everywhere
    /// else at type-check time so the failure is a clear diagnostic, not a
    /// codegen ICE (#608).
    ///
    /// Where propagation is possible, the error must also fit the fn's error
    /// type (#2635, [`Self::check_bang_error_channel`]).
    fn check_unwrap_propagation_context(&mut self, operand: &Ty, plain_is_effect_call: bool, operand_span: Option<ast::Span>) {
        // Single-condition decisions (MC/DC ledger): each || arm is its
        // own return guard.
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
        // Off-type operands (and a missing channel) still reject. Inside a
        // fn that DOES return a carrier, the generic message below blames the
        // fn's return type, which is not the problem: say which mismatch it is
        // (#2607).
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

    /// E022 for a `!` in a fn that returns a carrier (Result or Option) the
    /// operand cannot propagate into, naming the actual mismatch (#2607):
    ///   - a Result operand in an Option fn: the err has nowhere to go. `?`
    ///     turns the Result into an Option first (`int.parse(s)?!`), or the
    ///     fn returns Result;
    ///   - an operand that is neither Result nor Option on the direct path:
    ///     E034 reports it at the operator, so no E022 is added.
    ///
    /// Returns whether the case is handled; `false` leaves the generic E022.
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
                // Insert the `?` right after the operand, before its `!`.
                match (operand_span, &text) {
                    (Some(s), Some(_)) if s.end_col > s.col => diag.with_suggested_fix(s.line, s.end_col, s.end_col, "?"),
                    _ => diag,
                }
            }
            Ty::Applied(TypeConstructorId::Result | TypeConstructorId::Option, _) | Ty::Unknown | Ty::TypeVar(_) => return false,
            _ if super::types::is_inference_var(&op).is_some() => return false,
            // A concrete operand that cannot fail, on the direct `expr!` path:
            // E034 at the operator names that (`infer_expr_g3_unwrap`), and an
            // E022 beside it would blame the fn's return type, which already
            // is a carrier. The pipe path and an effect call get no E034, so
            // they keep the generic E022.
            _ if operand_span.is_some() && !plain_is_effect_call => return true,
            _ => return false,
        };
        self.emit(diag);
        true
    }

    /// #2704: `!` on a NEVER-ERR effect call (a stdlib `@intrinsic` effect fn
    /// whose declared return is not a `Result`, e.g. `random.int`,
    /// `datetime.now_ms`) is the silent no-op of #1049 in every effect-fn body:
    /// an `effect fn` body (where `auto_unwrap` already accepts it) and an
    /// `effect (…) -> …` slot lambda such as an `http.serve` handler, which
    /// #1055 gives effect-fn body ergonomics. ADR-0002 §D6: a stdlib
    /// never-err effect fn returns a bare value and `!` on it passes as a
    /// no-op, so the writer can follow "an effect call takes `!`" without
    /// knowing which stdlib fns never fail. The `!` propagates nothing, so
    /// it neither marks the lambda fallible nor touches its channel. A plain
    /// closure keeps its own channel rules (ADR-0006: a `!` in a `list.map`
    /// callback selects the fallible form).
    fn never_err_bang_is_noop(&self, operand: &Ty, plain_is_effect_call: bool) -> bool {
        // Single-condition decisions (MC/DC ledger): one guard each.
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

    /// #1067: a PURE fn that DECLARES a `Result`/`Option` return propagates
    /// `!` exactly like an effect fn body — Result propagation is pure control
    /// flow (the derived Codec decoders have always lowered this way; every
    /// peer with hand-written codecs has the same operator: Rust `?`, Zig
    /// `try`). Returns whether the declared return type accepts this operand.
    fn accept_declared_channel_prop(&mut self, operand: &Ty) -> bool {
        let Some(ret) = self.env.current_ret.clone() else { return false };
        let ret = resolve_ty(&ret, &self.uf);
        let op = resolve_ty(operand, &self.uf);
        match (&ret, &op) {
            // A Result operand's error type must BE the fn's error type (the
            // lowered `?` converts nothing) — unify, so a mismatch is a
            // check-time error, never generated-Rust E0308.
            (
                Ty::Applied(TypeConstructorId::Result, ra),
                Ty::Applied(TypeConstructorId::Result, oa),
            ) if both_result_arity_two(ra, oa) => {
                self.unify_infer(&ra[1], &oa[1]);
                true
            }
            // Option operand in a Result fn: none becomes the same manufactured
            // error the effect-fn lowering already emits. Option operand in an
            // Option fn: none propagates as none.
            (
                Ty::Applied(TypeConstructorId::Result, _),
                Ty::Applied(TypeConstructorId::Option, _),
            )
            | (
                Ty::Applied(TypeConstructorId::Option, _),
                Ty::Applied(TypeConstructorId::Option, _),
            ) => true,
            // Error-recovery parity with the unwrap typing rule.
            (
                Ty::Applied(TypeConstructorId::Result, _)
                | Ty::Applied(TypeConstructorId::Option, _),
                Ty::Unknown | Ty::TypeVar(_),
            ) => true,
            _ => false,
        }
    }

    /// ADR-0006 D1 (#1108 Phase 2b): inside a LAMBDA, `!` propagates into the
    /// lambda's OWN provisional channel (`Result[fresh, String]`) — never
    /// across the closure boundary (#489 unchanged). Accepting here marks the
    /// lambda fallible (usage-driven, L2); the lambda then infers as
    /// `(A) -> Result[T, String]`.
    fn accept_lambda_channel_prop(&mut self, operand: &Ty, plain_is_effect_call: bool, operand_span: Option<ast::Span>) -> bool {
        let Some(chan) = self.env.lambda_ret.clone() else { return false };
        let op = resolve_ty(operand, &self.uf);
        let accepted = match (&chan, &op) {
            (
                Ty::Applied(TypeConstructorId::Result, ra),
                Ty::Applied(TypeConstructorId::Result, oa),
            ) if both_result_arity_two(ra, oa) => true,
            // Option operand: none maps to err("none") (L4).
            (
                Ty::Applied(TypeConstructorId::Result, _),
                Ty::Applied(TypeConstructorId::Option, _) | Ty::Unknown | Ty::TypeVar(_),
            ) => true,
            _ => false,
        };
        if accepted {
            self.env.lambda_prop_used = true;
            // ADR-0021: the operand's error joins the channel's ε; it is judged
            // once ε is decided (`lambda_channel.rs`).
            if let Some(err) = super::lambda_channel::classify_lambda_operand(&op, plain_is_effect_call) {
                self.record_lambda_operand(err, operand_span);
            }
        }
        accepted
    }

    fn infer_pipe(&mut self, left: &mut Box<ast::Expr>, right: &mut Box<ast::Expr>) -> Ty {
        // Unwrap the postfix operators (`!`, `?`) on the RHS so the pipe targets
        // the inner call: `xs |> f(a)!` pipes into `f`, then unwraps. `??` is
        // not among them since dialect 16 (#4531): it is an infix level below
        // `|>`, so `xs |> f(a) ?? d` parses as `(xs |> f(a)) ?? d` and reaches
        // the ordinary `??` rule. The ADR-0005 D6 re-association that used to
        // live here is what that grammar does by construction; a stage
        // written `xs |> (f ?? g)` is a Paren and pipes into the fallback fn.
        match &mut right.kind {
            ExprKind::Unwrap { expr: inner, .. } => {
                let erasure_mark = self.lambda_err_erasures.len();
                let inner_ty = self.infer_pipe(left, inner);
                let plain_is_effect_call = self.is_effect_pipe_target(inner);
                self.bang_erasure_mark = Some(erasure_mark);
                self.check_unwrap_propagation_context(&inner_ty, plain_is_effect_call, None);
                self.bang_erasure_mark = None;
                // Annotate the inner expression with its resolved type so the lowering
                // can construct the correct IR type (e.g., Result[List[T], List[E]] for
                // result.collect rather than hardcoding Result[T, String]).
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

    /// A pipe stage spelled like a Fn-typed local (a parameter, a `let`) is a
    /// call THROUGH that local, as the direct call form is
    /// (`check_call_with_type_args`, SHADOWING FIRST) and as lowering emits
    /// it: typed against the same-named top-level fn, `n |> f` was checked
    /// as one function and run as another.
    fn pipe_through_fn_typed_local(&mut self, callee: &mut ast::Expr, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        let local = self.env.lookup_var(name).map(|t| resolve_ty(t, &self.uf))?;
        if !matches!(local, Ty::Fn { .. }) {
            return None;
        }
        let _ = self.infer_expr(callee);
        self.call_fn_typed_local(name, &local, arg_tys)
    }

    /// A pipe stage naming a callee by a bare identifier: through a Fn-typed
    /// local when one is in scope ([`Self::pipe_through_fn_typed_local`]),
    /// otherwise the named fn.
    fn pipe_named_call(&mut self, callee: &mut ast::Expr, callee_id: ast::ExprId, name: &str, arg_tys: &[Ty]) -> Ty {
        self.note_value_callee(callee_id, name);
        self.check_effect_alias_call(name);
        match self.pipe_through_fn_typed_local(callee, name, arg_tys) {
            Some(ret) => ret,
            None => self.check_named_call(name, arg_tys),
        }
    }

    fn infer_pipe_direct(&mut self, left: &mut Box<ast::Expr>, right: &mut Box<ast::Expr>) -> Ty {
        // ADR-0006 D1 (#1108 Phase 2a): the pipe path bypasses `infer_call`,
        // so the fallible-callback normalization runs here too
        // (`xs |> list.map((x) => f(x)!)` — args only; `left` is the subject).
        if let ExprKind::Call { callee, args, .. } = &mut right.kind {
            self.normalize_fallible_hof_callback(callee, args);
        }
        // E046 (#1325): the pipe RHS is inferred HERE, never through
        // `infer_expr_g3_call`, so the call-argument `_` needs its own
        // rejection on this path. Measured: without it `5 |> add3(_, 10)`
        // (arity 3, so the extra piped arg does NOT trip E004) checked clean
        // and died at build as "codegen produced invalid Rust".
        //
        // `None` for the call span deliberately suppresses the source-derived
        // `try:` snippet here: the pipe already occupies argument 1, so
        // `(x) => add3(x, 10)` — what lifting `add3(_, 10)` verbatim would
        // produce — has the wrong arity and would be a plausible-looking wrong
        // fix. The generic shape steer is the honest one on this path.
        // A `_` FIRST is the piped value's own slot, written out as other
        // pipelines spell it (`text |> string.replace(_, "a", "b")`). The pipe
        // fills that slot already, so the fix is to drop the `_` — not the
        // lambda the general E046 steers to — and once reported the `_` is
        // removed, so the call is checked as the user meant it instead of
        // cascading into an E004 arity error that names neither cause nor fix.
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
        // The piped value is argument 0 of the call this pipe checks: E005's
        // caret reads `arg_spans`, which this path never wrote, so a mismatch
        // pointed at whatever call last set them — another argument, or a
        // line of ANOTHER FILE checked earlier (#3401: `src/a.almd:6:11` in a
        // 3-line file was the entry program's `println` argument).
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
        // Resolve TypeVars eagerly via UnionFind — earlier pipes in the chain
        // have already been unified (constrain() calls unify_infer immediately),
        // so the concrete type is available now. Without this, chained UFCS like
        // `xs |> list.map(f) |> list.join(",")` sees a raw TypeVar for the
        // intermediate result, causing module resolution to fail.
        let left_ty = super::types::resolve_ty(&left_ty, &self.uf);
        let right_expect = self.call_expect.remove(&right.id);
        // #1521: the pipe path bypasses `check_call_with_type_args`, so the
        // E052 deprecation warning never fired for `x |> yell` — a caller
        // could migrate every direct call and keep using the deprecated fn
        // through pipes unwarned. Warn on the same callee shapes here.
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
                // #1521: the pipe path inferred its args BARE, without #653's
                // expected-type-directed lambda pinning, so a lambda param in
                // pipe position stayed an unresolved var through its whole
                // body — `xs |> list.map((x) => match x { 1 => …, 1 => … })`
                // skipped the E014 duplicate-arm check the direct call form
                // runs. Reuse the call path's machinery on a sig SHIFTED by
                // one: the piped subject occupies param 0, and the generics
                // it pins (List[A] ⊢ A) are substituted into the remaining
                // params so the lambda pin sees the element type.
                let mut call_sig = self.lookup_call_sig(callee);
                if let Some(sig) = call_sig.as_mut() {
                    // A sig generic whose NAME is shadowed by one of the
                    // enclosing fn's RIGID generics (zip_with[A, B] piping
                    // into list.map's own `A`) defeats the pin machinery:
                    // `lambda_pin_for_arg`'s unbound filter deliberately lets
                    // an in-scope rigid name through (the #653 protocol-bound
                    // case), so the sig's OWN unbound `A` would be written
                    // into the lambda param as the caller's rigid var — `let
                    // (a, b) = p` then sees `A` where a tuple flows. Bail to
                    // the unpinned behavior whenever the names overlap.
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
                // Pipe inserts left as the first argument
                let mut all_arg_tys: Vec<Ty> = vec![left_ty];
                self.pending_call_ret = right_expect;
                all_arg_tys.extend(self.infer_call_arg_tys(callee, args, &call_sig));
                self.record_purity_args(callee, Some(&**left), args, named_args);
                self.pending_call_ret = None;
                self.arg_spans = std::iter::once(left_span).chain(args.iter().map(|a| a.span)).collect();
                // Resolve module calls for pipe (e.g. xs |> list.filter(f))
                let callee_span = callee.span;
                let callee_id = callee.id;
                match &mut callee.kind {
                    ExprKind::Ident { name, .. } => {
                        let name = *name;
                        self.pipe_named_call(callee, callee_id, &name, &all_arg_tys)
                    }
                    ExprKind::Member { object, field, .. } if self.local_shadows_module(object) => {
                        let written: Vec<ast::Expr> = std::iter::once((**left).clone()).chain(args.iter().cloned()).collect();
                        self.check_call_target_member(object, field, &written, &all_arg_tys, callee_span)
                    }
                    ExprKind::Member { object, field, .. } => {
                        let module_key = self.resolve_module_call(object, field);
                        if let Some(key) = module_key {
                            return self.check_named_call(&key, &all_arg_tys);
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
            // Pipe RHS is a bare function name (e.g. `5 |> double`)
            ExprKind::Ident { name, .. } => {
                let name = *name;
                self.arg_spans = vec![left_span];
                self.pipe_named_call(right, right_id, &name, &[left_ty])
            }
            // `xs |> list.len` with a local `list` (#4254): the written call
            // `list.len(xs)`, which goes THROUGH the local (#2345 / #2348).
            ExprKind::Member { object, field, .. } if self.local_shadows_module(object) => {
                let written = vec![(**left).clone()];
                self.check_call_target_member(object, field, &written, &[left_ty], right_span)
            }
            // Pipe RHS is a module-qualified function (e.g. `5 |> int.abs`)
            ExprKind::Member { object, field, .. } => {
                let all_arg_tys = vec![left_ty];
                if let Some(key) = self.resolve_module_call(object, field) {
                    self.arg_spans = vec![left_span];
                    return self.check_named_call(&key, &all_arg_tys);
                }
                let ct = self.infer_expr(right);
                let ret = self.fresh_var();
                self.constrain(ct, Ty::Fn { params: all_arg_tys, ret: Box::new(ret.clone()), is_effect: false }, "pipe call");
                ret
            }
            _ => {
                let rt = self.infer_expr(right);
                let ret = self.fresh_var();
                self.constrain(rt, Ty::Fn { params: vec![left_ty], ret: Box::new(ret.clone()), is_effect: false }, "pipe call");
                ret
            }
        }
    }

}

impl Checker {
    /// #4254: the pipe's callee `m.f` names a LOCAL `m` that also spells a
    /// module. The written call `m.f(x)` goes through the local (#2345 /
    /// #2348) and so does the lowering of `x |> m.f`; the pipe's own module
    /// resolution ran ahead of the local, so `check` typed the module call
    /// while both legs compiled the method call on the local — invalid Rust
    /// natively, E082 on wasm. The pipe now takes the written call's route.
    fn local_shadows_module(&self, object: &ast::Expr) -> bool {
        self.object_shadowed_by_local(object)
            && matches!(&object.kind, ExprKind::Ident { name, .. } if self.env.import_table.resolve(name.as_str()).is_some())
    }
}

/// Source spelling of a call's callee, for diagnostics that quote it back
/// (E046). Covers the two spellings a user writes: a bare name and a
/// module-qualified / UFCS `a.b`. Anything else (a computed callee, an
/// indexed element) has no short name worth quoting — the caller falls back
/// to naming the argument position alone.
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

/// Both Result applications carry exactly (T, E) — the match guards' &&
/// split into single-condition decisions (MC/DC ledger, #566).
fn both_result_arity_two(ra: &[Ty], oa: &[Ty]) -> bool {
    if ra.len() != 2 {
        return false;
    }
    oa.len() == 2
}

impl Checker {
    /// #2097: remember which expression a postfix `!` / `?` wraps, keyed by
    /// the operator's own (operator-only) span.
    pub(crate) fn record_postfix_inner(&mut self, outer: Option<ast::Span>, inner: Option<ast::Span>) {
        if let (Some(o), Some(i)) = (outer, inner) {
            self.postfix_inner_spans.insert((o.line, o.col, o.end_col), i);
        }
    }
}

/// `f(_, a, b)` → `f(a, b)`, `f(_)` → `f()`: the call text with its leading
/// `_` argument removed; `None` when the text is not that shape.
fn drop_leading_hole(call: &str) -> Option<String> {
    let open = call.find('(')?;
    let rest = call[open + 1..].trim_start();
    let after = rest.strip_prefix('_')?;
    let after = after.trim_start();
    let tail = if let Some(t) = after.strip_prefix(',') { t.trim_start() } else if after.starts_with(')') { after } else { return None };
    Some(format!("{}({}", &call[..open], tail))
}
