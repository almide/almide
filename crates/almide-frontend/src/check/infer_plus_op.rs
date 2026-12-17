impl Checker {
    fn infer_plus_op(&mut self, lc: &Ty, rc: &Ty, (lt, rt): (Ty, Ty), left: &ast::Expr, right: &ast::Expr) -> Ty {
        if let Some(t) = self.infer_plus_op_concat(lc, rc, (&lt, &rt)) {
            return t;
        }
        if *lc == Ty::Bytes && *rc == Ty::Bytes {
            return Ty::Bytes;
        }
        // `+` copies both operands into new Bytes and keeps neither, so a
        // `Buf` or a `Span` is lent to it as it is (#5509).
        let bytes_like = |t: &Ty| matches!(t, Ty::Bytes | Ty::Buf | Ty::Span);
        if bytes_like(lc) && bytes_like(rc) {
            return Ty::Bytes;
        }
        if *lc == Ty::Matrix || *rc == Ty::Matrix {
            return self.check_matrix_operands("+", lc, rc);
        }
        self.infer_plus_op_numeric_check(lc, rc);
        if let Some(t) = self.infer_plus_op_sized(lc, rc, left, right) {
            return t;
        }
        if let Some(t) = self.literal_beside_open(&lt, &rt) {
            return t;
        }
        if lc != rc && (*lc == Ty::Float || *rc == Ty::Float) {
            return Ty::Float;
        }
        if self.is_number_literal(&lt) { rt } else { lt }
    }

    fn infer_plus_op_concat(&mut self, lc: &Ty, rc: &Ty, (lt, rt): (&Ty, &Ty)) -> Option<Ty> {
        let is_concat_ty = |t: &Ty| matches!(t, Ty::String | Ty::Applied(TypeConstructorId::List, _));
        let is_unknown_ty = |t: &Ty| matches!(t, Ty::Unknown | Ty::TypeVar(_));
        if is_unknown_ty(lc) && is_concat_ty(rc) {
            let opened = self.opened(rt);
            self.unify_infer(lt, &opened);
            let resolved_lt = resolve_ty(lt, &self.uf);
            if let (Ty::Applied(TypeConstructorId::List, la), Ty::Applied(TypeConstructorId::List, ra)) = (&resolved_lt, rc) {
                if let (Some(le), Some(re)) = (la.first(), ra.first()) {
                    self.unify_infer(le, re);
                }
            }
            return Some(super::types::resolve_ty_keeping_records(lt, &self.uf));
        }
        if (is_concat_ty(lc) && (is_concat_ty(rc) || is_unknown_ty(rc)))
            || (is_concat_ty(rc) && is_unknown_ty(lc)) {
            let (written_l, written_r) = (
                super::types::resolve_ty_keeping_literals(lt, &self.uf),
                super::types::resolve_ty_keeping_literals(rt, &self.uf),
            );
            if let (Ty::Applied(TypeConstructorId::List, la), Ty::Applied(TypeConstructorId::List, ra)) = (&written_l, &written_r) {
                if let (Some(le), Some(re)) = (la.first(), ra.first()) {
                    self.constrain(le.clone(), re.clone(), "list concatenation element");
                }
            }
            return Some(super::types::resolve_ty_keeping_literals(lt, &self.uf));
        }
        None
    }

    fn infer_plus_op_numeric_check(&mut self, lc: &Ty, rc: &Ty) {
        let is_numeric = |t: &Ty| matches!(
            t,
            Ty::Int | Ty::Float | Ty::Unknown | Ty::TypeVar(_)
                | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
                | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
                | Ty::Float32 | Ty::Float64
                | Ty::Matrix | Ty::Named(..)
        );
        if !is_numeric(lc) || !is_numeric(rc) {
            let hint = if lc.is_result() || rc.is_result() {
                "Unwrap the Result operand first: `!` propagates the error (effect fn body), \
                 `?? fallback` supplies a default, or `match` handles ok/err"
            } else {
                "Use + with numeric types, String, List, or Bytes"
            };
            self.emit(super::err(
                format!("operator '+' requires numeric, String, or List types but got {} and {}", lc.display(), rc.display()),
                hint, format!("operator +")));
        }
    }

    fn infer_plus_op_sized(&mut self, lc: &Ty, rc: &Ty, left: &ast::Expr, right: &ast::Expr) -> Option<Ty> {
        let is_sized_scalar = |t: &Ty| matches!(
            t,
            Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
                | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
                | Ty::Float32 | Ty::Float64
        );
        if let Some(t) = self.check_mixed_canonical_width("+", lc, rc, left, right) {
            return Some(t);
        }
        if is_sized_scalar(lc) && is_sized_scalar(rc) && lc != rc {
            self.emit(super::err(
                format!(
                    "operator '+' mixes sized numeric types {} and {} — \
                     explicit conversion required (e.g. `{}.from(x)`)",
                    lc.display(), rc.display(),
                    lc.display().to_lowercase()),
                "Convert one side with `<type>.from(x)` (`int32.from(x)`, `float64.from(x)`) before the op",
                format!("operator +")));
            return Some(lc.clone());
        }
        if lc.compatible(rc) && is_sized_scalar(lc) {
            return Some(lc.clone());
        }
        None
    }
}
