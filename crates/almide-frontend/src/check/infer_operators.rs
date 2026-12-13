impl Checker {
    fn infer_expr_g2_unary(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Unary { op, operand, .. } = &mut expr.kind else { unreachable!("infer_expr_g2_unary called on the wrong ExprKind") };
                let chain = (op.as_str() == "-")
                    .then(|| super::int_literal_chain(operand))
                    .flatten()
                    .map(|(lit_id, _, inner_negated)| (lit_id, !inner_negated));
                let t = self.infer_expr(operand);
                if let Some((lit_id, negated)) = chain {
                    if let Some(site) = self.deferred_int_overflow_checks.iter_mut().find(|s| s.expr_id == lit_id) {
                        site.negated = negated;
                    }
                }
                let t = self.operand_effect_unwrap(operand, t);
                let resolved = resolve_ty(&t, &self.uf);
                match op.as_str() {
                    "not" => {
                        self.check_unary_not_operand(&resolved);
                        Ty::Bool
                    }
                    _ => {
                        self.check_unary_neg_operand(&resolved);
                        t
                    }
                }
    }

    fn check_unary_not_operand(&mut self, t: &Ty) {
        if matches!(t, Ty::Bool | Ty::Unknown | Ty::TypeVar(_) | Ty::Never) {
            return;
        }
        self.emit(super::err(
            format!("operator 'not' requires Bool but got {}", t.display()),
            "Use `not` on a Bool; compare first (e.g. `not (x == 0)`)",
            "operator not").with_code("E001"));
    }

    fn check_unary_neg_operand(&mut self, t: &Ty) {
        match t {
            Ty::Int | Ty::Float | Ty::Unknown | Ty::TypeVar(_)
            | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::Float32 | Ty::Float64
            | Ty::Matrix | Ty::Named(..)
            | Ty::Never => {}
            Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 => {
                let name = t.display();
                self.emit(super::err(
                    format!("operator '-' cannot negate the unsigned type {}", name),
                    format!(
                        "Negate the signed value before converting — `{}.from_wrapping(-128)` — \
                         or subtract from zero in the unsigned type (`{}.from(0) - x`)",
                        name.to_lowercase(), name.to_lowercase()),
                    "operator -").with_code("E001"));
            }
            _ => {
                self.emit(super::err(
                    format!("operator '-' requires a signed numeric type but got {}", t.display()),
                    "Use numeric types (Int or Float)",
                    "operator -").with_code("E001"));
            }
        }
    }

    fn is_never(&self, t: &Ty) -> bool {
        matches!(resolve_ty(t, &self.uf), Ty::Never)
    }

    fn infer_expr_g2_binary(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Binary { op, left, right, .. } = &mut expr.kind else { unreachable!("infer_expr_g2_binary called on the wrong ExprKind") };
        let lt = self.infer_expr(left);
        let rt = self.infer_expr(right);
        let lt = self.operand_effect_unwrap(left, lt);
        let rt = self.operand_effect_unwrap(right, rt);
        let (lt, rt) = match (self.is_never(&lt), self.is_never(&rt)) {
            (true, true) => {
                return match op.as_str() {
                    "==" | "!=" | "<" | ">" | "<=" | ">=" | "and" | "or" => Ty::Bool,
                    _ => Ty::Never,
                };
            }
            (true, false) => (rt.clone(), rt),
            (false, true) => (lt.clone(), lt),
            (false, false) => (lt, rt),
        };
        self.pin_binop_literal_context(op, left, right, &lt, &rt);
        {
            let lc0 = resolve_ty(&lt, &self.uf);
            let rc0 = resolve_ty(&rt, &self.uf);
            if let Some(t) = self.infer_time_binop(op.as_str(), &lc0, &rc0, &lt, &rt) {
                return t;
            }
        }
        let judged = matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "^" | "<" | ">" | "<=" | ">=");
        let diags_before = self.diagnostics.len();
        let operands = (lt.clone(), rt.clone());
        if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "^") {
            self.join_number_literals(&lt, &rt);
        }
        let ty = match op.as_str() {
            "+" => {
                let lc = resolve_ty(&lt, &self.uf);
                let rc = resolve_ty(&rt, &self.uf);
                self.infer_plus_op(&lc, &rc, (lt, rt), left, right)
            }
            "-" | "*" | "/" | "%" | "^" => self.infer_binop_arith(op, &lt, &rt, left, right),
            "++" => {
                self.emit(super::err(
                    format!("operator '++' has been removed. Use '+' for concatenation"),
                    "Replace ++ with +", "operator ++"));
                lt
            }
            "==" | "!=" | "<" | ">" | "<=" | ">=" => self.infer_binop_compare(op, left, right, &lt, &rt),
            "and" | "or" => self.infer_binop_logical(op, &lt, &rt),
            _ => lt,
        };
        if judged && self.diagnostics.len() == diags_before {
            self.note_operands(op.as_str(), (&**left, operands.0), (&**right, operands.1));
        }
        ty
    }

    fn operand_effect_unwrap(&mut self, operand: &ast::Expr, t: Ty) -> Ty {
        if !self.env.auto_unwrap || !matches!(operand.kind, ExprKind::Call { .. }) {
            return t;
        }
        let resolved = resolve_ty(&t, &self.uf);
        match resolved.result_ok_ty() {
            Some(ok) => {
                self.deferred_implicit_prop_checks.push((t, operand.span, "of this operand", true, false));
                ok
            }
            None => t,
        }
    }

    fn infer_time_binop(&mut self, op: &str, lc: &Ty, rc: &Ty, lt: &Ty, rt: &Ty) -> Option<Ty> {
        let sides = TimeOperands {
            lc,
            rc,
            lt,
            rt,
            l: time_clock_of(lc),
            r: time_clock_of(rc),
        };
        if sides.l.is_none() && sides.r.is_none() {
            return None;
        }
        match op {
            "/" | "%" | "^" => Some(self.time_binop_undefined(op, &sides)),
            "*" => Some(self.time_binop_scale(&sides)),
            "+" | "-" => Some(self.time_binop_additive(op, &sides)),
            "==" | "!=" | "<" | ">" | "<=" | ">=" => Some(self.time_binop_compare(op, &sides)),
            _ => None,
        }
    }

    fn time_binop_undefined(&mut self, op: &str, sides: &TimeOperands) -> Ty {
        let hint = if op == "/" {
            "Division is intentionally omitted (ADR-0001 S7) — divide the Int \
             before constructing, or scale with `*`"
        } else {
            "The time algebra is `T + T`, `T - T` (0-saturating), `T * Int`, \
             and comparisons — nothing else"
        };
        self.emit(super::err(
            format!("operator '{op}' is not defined on time types"),
            hint,
            format!("operator {op}")));
        sides.time_side().clone()
    }

    fn time_binop_scale(&mut self, sides: &TimeOperands) -> Ty {
        match (sides.l, sides.r) {
            (Some(_), Some(_)) => {
                self.emit(super::err(
                    "cannot multiply two time quantities".to_string(),
                    "time × time has no meaning (the result would be time²) — scale \
                     with an Int: `t * 3`",
                    "operator *".to_string()));
                sides.lc.clone()
            }
            (Some(_), None) => {
                self.constrain(sides.rt.clone(), Ty::Int, "time scale factor");
                sides.lc.clone()
            }
            _ => {
                self.constrain(sides.lt.clone(), Ty::Int, "time scale factor");
                sides.rc.clone()
            }
        }
    }

    fn time_binop_additive(&mut self, op: &str, sides: &TimeOperands) -> Ty {
        match (sides.l, sides.r) {
            (Some(a), Some(b)) => {
                if a != b {
                    self.emit_clock_mix(op, if op == "+" { "add" } else { "subtract" });
                }
                sides.lc.clone()
            }
            (Some(a), None) | (None, Some(a)) => {
                self.emit(super::err(
                    format!(
                        "operator '{op}' needs two {a} values, found {} and {}",
                        sides.lc.display(),
                        sides.rc.display()
                    ),
                    format!(
                        "A bare number is never a time — wrap it: {}.ms(n)",
                        time_module_of(a)
                    ),
                    format!("operator {op}")));
                sides.time_side().clone()
            }
            (None, None) => sides.lc.clone(),
        }
    }

    fn time_binop_compare(&mut self, op: &str, sides: &TimeOperands) -> Ty {
        match (sides.l, sides.r) {
            (Some(a), Some(b)) => {
                if a != b {
                    self.emit_clock_mix(op, "compare");
                }
            }
            (Some(a), None) | (None, Some(a)) => {
                self.emit(super::err(
                    format!(
                        "cannot compare {} with {} — both sides must be {a}",
                        sides.lc.display(),
                        sides.rc.display()
                    ),
                    format!(
                        "A bare number is never a time — wrap it: {}.ms(n)",
                        time_module_of(a)
                    ),
                    format!("operator {op}")));
            }
            (None, None) => {}
        }
        Ty::Bool
    }

    fn emit_clock_mix(&mut self, op: &str, verb: &str) {
        self.emit(super::err(
            format!("cannot {verb} Compute and Duration"),
            "The two clocks have no bridge (ADR-0001): a deterministic budget is \
             Compute, a wall-clock deadline is Duration — there is no conversion",
            format!("operator {op}")));
    }

    fn pin_binop_literal_context(&mut self, op: &Sym, left: &ast::Expr, right: &ast::Expr, lt: &Ty, rt: &Ty) {
        if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "^") {
            let lit_id = |e: &ast::Expr| match &e.kind {
                ExprKind::Int { .. } => Some(e.id),
                ExprKind::Unary { op, operand, .. }
                    if op.as_str() == "-"
                        && matches!(&operand.kind, ExprKind::Int { .. }) =>
                {
                    Some(operand.id)
                }
                ExprKind::Paren { expr }
                    if matches!(&expr.kind, ExprKind::Int { .. }) =>
                {
                    Some(expr.id)
                }
                _ => None,
            };
            let is_sized_int = |t: &Ty| matches!(
                t,
                Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
                    | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            );
            let lc0 = resolve_ty(lt, &self.uf);
            let rc0 = resolve_ty(rt, &self.uf);
            let l_lit = lit_id(left);
            let r_lit = lit_id(right);
            if is_sized_int(&lc0) {
                if let Some(id) = r_lit {
                    self.pin_int_literal_context(id, &lc0);
                }
            }
            if is_sized_int(&rc0) {
                if let Some(id) = l_lit {
                    self.pin_int_literal_context(id, &rc0);
                }
            }
        }
    }

    pub(super) fn check_matrix_operands(&mut self, op: &str, lc: &Ty, rc: &Ty) -> Ty {
        let pending = |t: &Ty| matches!(t, Ty::Unknown | Ty::TypeVar(_) | Ty::Never);
        let scale = |t: &Ty| matches!(t, Ty::Int | Ty::Float) || pending(t);
        let both = (*lc == Ty::Matrix || pending(lc)) && (*rc == Ty::Matrix || pending(rc));
        let ok = match op {
            "+" | "-" | "/" => both,
            "*" => both || (*lc == Ty::Matrix && scale(rc)) || (scale(lc) && *rc == Ty::Matrix),
            _ => false,
        };
        if !ok {
            self.emit(super::err(
                format!("operator '{}' is not defined for {} and {}", op, lc.display(), rc.display()),
                "A Matrix takes `+`, `-`, `*` and `/` with another Matrix (elementwise; `*` is the matrix product) \
                 and `*` with an Int or Float scale; for anything else map the elements (`matrix.map(m, (x) => x / 2.0)`)",
                format!("operator {}", op)));
        }
        Ty::Matrix
    }

    fn infer_binop_arith(&mut self, op: &Sym, lt: &Ty, rt: &Ty, left: &ast::Expr, right: &ast::Expr) -> Ty {
        let lc = resolve_ty(lt, &self.uf);
        let rc = resolve_ty(rt, &self.uf);
        if lc == Ty::Matrix || rc == Ty::Matrix {
            self.check_matrix_operands(op.as_str(), &lc, &rc)
        } else {
            let is_numeric = |t: &Ty| matches!(
                t,
                Ty::Int | Ty::Float | Ty::Unknown | Ty::TypeVar(_)
                    | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
                    | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
                    | Ty::Float32 | Ty::Float64
                    | Ty::Matrix
                    | Ty::Named(..)
            );
            let is_sized_scalar = |t: &Ty| matches!(
                t,
                Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
                    | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
                    | Ty::Float32 | Ty::Float64
            );
            if !is_numeric(&lc) || !is_numeric(&rc) {
                let hint = if lc.is_result() || rc.is_result() {
                    "Unwrap the Result operand first: `!` propagates the error (effect fn body), \
                     `?? fallback` supplies a default, or `match` handles ok/err"
                } else {
                    "Use numeric types (Int or Float)"
                };
                self.emit(super::err(
                    format!("operator '{}' requires numeric types but got {} and {}", op, lc.display(), rc.display()),
                    hint, format!("operator {}", op)));
            }
            if let Some(t) = self.check_mixed_canonical_width(op.as_str(), &lc, &rc, left, right) {
                return t;
            }
            if is_sized_scalar(&lc) && is_sized_scalar(&rc) && lc != rc {
                self.emit(super::err(
                    format!(
                        "operator '{}' mixes sized numeric types {} and {} — \
                         explicit conversion required (e.g. `{}.from(x)`)",
                        op, lc.display(), rc.display(),
                        lc.display().to_lowercase()),
                    "Convert one side with `<type>.from(x)` (`int32.from(x)`, `float64.from(x)`) before the op",
                    format!("operator {}", op)));
                lc
            } else if lc.compatible(&rc) && is_sized_scalar(&lc) {
                lc
            } else if let Some(t) = self.literal_beside_open(lt, rt) {
                t
            } else if lc != rc && (lc == Ty::Float || rc == Ty::Float) {
                Ty::Float
            } else if self.is_number_literal(lt) {
                rt.clone()
            } else {
                lt.clone()
            }
        }
    }

    fn infer_binop_compare(&mut self, op: &Sym, left: &ast::Expr, right: &ast::Expr, lt: &Ty, rt: &Ty) -> Ty {
        let left_is_none = matches!(left.kind, ExprKind::None);
        let right_is_none = matches!(right.kind, ExprKind::None);
        if right_is_none && !left_is_none {
            let lc = resolve_ty(lt, &self.uf);
            if !lc.is_option() && !matches!(lc, Ty::Unknown | Ty::TypeVar(_)) {
                self.emit(super::err(
                    format!("cannot compare {} with none — only Option types support none comparison", lc.display()),
                    "Use Option type or check with is_ok()/is_err() for Result", "comparison with none"));
            }
        }
        if left_is_none && !right_is_none {
            let rc = resolve_ty(rt, &self.uf);
            if !rc.is_option() && !matches!(rc, Ty::Unknown | Ty::TypeVar(_)) {
                self.emit(super::err(
                    format!("cannot compare none with {} — only Option types support none comparison", rc.display()),
                    "Use Option type or check with is_ok()/is_err() for Result", "comparison with none"));
            }
        }
        self.unify_infer(lt, rt);
        let diags_before = self.diagnostics.len();
        if matches!(op.as_str(), "==" | "!=") {
            let lc = resolve_ty(lt, &self.uf);
            let rc = resolve_ty(rt, &self.uf);
            let opaque = |t: &Ty| matches!(t, Ty::Unknown | Ty::TypeVar(_) | Ty::Never);
            if lc.is_result() != rc.is_result() && !opaque(&lc) && !opaque(&rc) {
                self.emit(super::err(
                    format!("operator '{}' compares {} with {}", op, lc.display(), rc.display()),
                    "Unwrap the Result operand first (`!` in an effect fn body, `?? fallback`, \
                     or `match` on ok/err) — or compare two Results",
                    format!("operator {}", op)).with_code("E037"));
            } else if !(left_is_none || right_is_none)
                && lc.is_option() != rc.is_option() && !opaque(&lc) && !opaque(&rc) {
                self.emit(super::err(
                    format!("operator '{}' compares {} with {}", op, lc.display(), rc.display()),
                    "Unwrap the Option operand first (`?? fallback`, or `match` on some/none) \
                     — or compare two Options",
                    format!("operator {}", op)).with_code("E037"));
            } else if same_head_applied_mismatch(&lc, &rc) {
                self.emit(super::err(
                    format!("operator '{}' compares {} with {}", op, lc.display(), rc.display()),
                    "== requires both operands to have the same type — convert one side \
                     (or compare the payloads after unwrapping)",
                    format!("operator {}", op)).with_code("E037"));
            } else if scalar_kind_mismatch(&lc, &rc) {
                self.emit(super::err(
                    format!("operator '{}' compares {} with {}", op, lc.display(), rc.display()),
                    "== requires both operands to have the same type — convert one side \
                     (`int.to_string(n)`, `int.parse(s)`)",
                    format!("operator {}", op)).with_code("E037"));
            }
            self.deferred_unresolved_binding_checks.push(super::UnresolvedBindingSite {
                ty: lt.clone(), name: None, span: left.span,
            });
            let in_fn = self.generic_fn_key();
            self.deferred_eq_checks.push(super::EqSite { ty: lt.clone(), span: left.span, what: format!("operator '{}'", op), in_fn, generic_compare: false });
        }
        if !(left_is_none || right_is_none) && self.diagnostics.len() == diags_before {
            self.deferred_eq_pair_checks.push(super::eq_operands::EqPairSite {
                op: *op,
                left: (lt.clone(), super::eq_operands::LitShape::of(left)),
                right: (rt.clone(), super::eq_operands::LitShape::of(right)),
                span: left.span,
            });
        }
        if matches!(op.as_str(), "<" | ">" | "<=" | ">=") {
            let lc = resolve_ty(lt, &self.uf);
            if !self.is_orderable_operand(&lc) {
                self.emit(super::err(
                    format!("operator '{}' is not defined for {} — ordering applies to Int, Float, String, and Bool", op, lc.display()),
                    "Compare scalar fields explicitly, or use list.sort / list.min / list.max for ordered collections",
                    format!("operator {}", op)).with_code("E030"));
            }
        }
        Ty::Bool
    }

    fn is_orderable_operand(&self, lc: &Ty) -> bool {
        matches!(lc,
            Ty::Int | Ty::Float | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float32 | Ty::Float64 | Ty::String | Ty::Bool
            | Ty::Unknown | Ty::TypeVar(_) | Ty::Never)
            || matches!(lc, Ty::Named(n, _) if crate::canonicalize::protocols::type_requires(
                &self.env, n.as_str(), crate::canonicalize::protocols::ORDER_REQUIREMENT))
    }

    fn infer_binop_logical(&mut self, op: &Sym, lt: &Ty, rt: &Ty) -> Ty {
        let lc = resolve_ty(lt, &self.uf);
        let rc = resolve_ty(rt, &self.uf);
        let is_bool = |t: &Ty| matches!(t, Ty::Bool | Ty::Unknown | Ty::TypeVar(_));
        if !is_bool(&lc) {
            self.emit(super::err(
                format!("operator '{}' requires Bool but got {}", op, lc.display()),
                "Use Bool values with logical operators", format!("operator {}", op)));
        }
        if !is_bool(&rc) {
            self.emit(super::err(
                format!("operator '{}' requires Bool but got {}", op, rc.display()),
                "Use Bool values with logical operators", format!("operator {}", op)));
        }
        Ty::Bool
    }
}
