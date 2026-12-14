fn fill_example_ty(ty: &Ty) -> Ty {
    fn go(ty: &Ty, in_result_err: bool) -> Ty {
        let hole = || if in_result_err { Ty::String } else { Ty::Int };
        match ty {
            Ty::Unknown => hole(),
            Ty::TypeVar(n) if n.as_str().starts_with('?') => hole(),
            Ty::Applied(ctor, args) => {
                let is_result = *ctor == almide_lang::types::TypeConstructorId::Result;
                Ty::Applied(ctor.clone(), args.iter().enumerate().map(|(i, a)|
                    go(a, is_result && i == 1)).collect())
            }
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| go(t, false)).collect()),
            Ty::Fn { is_effect: _, params, ret } => Ty::Fn { is_effect: false, 
                params: params.iter().map(|t| go(t, false)).collect(),
                ret: Box::new(go(ret, false)),
            },
            Ty::Named(n, args) => Ty::Named(*n, args.iter().map(|t| go(t, false)).collect()),
            Ty::Union(ts) => Ty::Union(ts.iter().map(|t| go(t, false)).collect()),
            Ty::Record { fields } =>
                Ty::Record { fields: fields.iter().map(|(n, t)| (*n, go(t, false))).collect() },
            _ => ty.clone(),
        }
    }
    go(ty, false)
}

fn infer_default_exprs(checker: &mut Checker, ty: &mut ast::TypeExpr) {
    match ty {
        ast::TypeExpr::Variant { cases, .. } => {
            for case in cases {
                if let ast::VariantCase::Record { fields, .. } = case {
                    infer_field_defaults(checker, fields);
                }
            }
        }
        ast::TypeExpr::Record { fields } => infer_field_defaults(checker, fields),
        _ => {}
    }
}

fn infer_field_defaults(checker: &mut Checker, fields: &mut [ast::FieldType]) {
    for field in fields {
        let declared = checker.resolve_type_expr(&field.ty);
        if let Some(ref mut default_expr) = field.default {
            let val_ty = checker.infer_expr(default_expr);
            checker.record_int_literal_context(default_expr, &declared);
            checker.constrain(declared, val_ty, format!("default for field {}", field.name));
        }
    }
}

impl Checker {
    fn over_exhaustiveness_budget(&mut self, arms: usize) -> bool {
        let (steps, over) = exhaustiveness::steps_taken();
        if !over {
            return false;
        }
        let max = almide_base::budget::limit(almide_base::budget::BudgetId::ExhaustivenessSteps);
        self.emit(Diagnostic::error(
            format!("match too complex to check for exhaustiveness ({steps}+ steps, max {max})"),
            format!(
                "The {arms} arms of this match make the coverage check branch on every column. Split the match: \
                 match on the first component, then on the rest inside each arm, or add a `_ =>` arm that \
                 handles the remaining cases together. The budget is the compiler's, not the program's: the \
                 source cannot raise it (ADR-0030); `--budget exhaustiveness_steps=N` on the command line can."
            ),
            "match",
        ).with_code("E113"));
        true
    }

    pub(crate) fn check_match_exhaustiveness(&mut self, subject_ty: &Ty, arms: &[ast::MatchArm]) {
        let missing = exhaustiveness::check_exhaustiveness(subject_ty, arms, &self.env);
        if self.over_exhaustiveness_budget(arms.len()) {
            return;
        }
        if !missing.is_empty() {
            let list = missing
                .iter()
                .map(|m| m.pattern.clone())
                .collect::<Vec<_>>()
                .join(", ");
            let resolved = self.env.resolve_named(subject_ty);
            let has_guarded_arms = arms.iter().any(|a| a.guard.is_some());
            let hint_base = if missing.len() == 1 && missing[0].pattern == "_" {
                let ty_name = match &resolved {
                    Ty::Int => "Int",
                    Ty::Float => "Float",
                    Ty::String => "String",
                    _ => "this type",
                };
                format!("match on {} requires a catch-all '_' pattern", ty_name)
            } else {
                let arms_block = missing
                    .iter()
                    .map(|m| format!("  {}", m.arm_template))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!(
                    "add arms for {}:\n{}\nOr use `_ => todo()` to compile incrementally.",
                    list, arms_block
                )
            };
            let hint = if has_guarded_arms {
                format!(
                    "{}\n\
                     Note: guarded arms (`pat if cond =>`) do NOT count \
                     toward exhaustiveness — the guard can fail at \
                     runtime. Add an unguarded arm covering the pattern(s) \
                     above (often `_ => ...`).",
                    hint_base
                )
            } else {
                hint_base
            };
            self.emit(Diagnostic::error(
                format!("non-exhaustive match: missing {}", list),
                hint,
                "match",
            ).with_code("E010"));
        }

        let dead = exhaustiveness::find_unreachable_arms(subject_ty, arms, &self.env);
        if self.over_exhaustiveness_budget(arms.len()) {
            return;
        }
        for idx in dead {
            let arm = &arms[idx];
            let mut diag = Diagnostic::error(
                "unreachable match arm",
                "This arm's pattern is already covered by an earlier arm. \
                 Either delete it, or tighten the earlier arm so this one is reachable.",
                "match",
            ).with_code("E014");
            if let Some(span) = arm.body.span {
                diag.file = self.source_file.clone();
                diag.line = Some(span.line);
                diag.col = Some(span.col);
                if span.end_col > span.col {
                    diag.end_col = Some(span.end_col);
                }
            }
            self.emit(diag);
        }
    }

    pub fn resolve_type_expr(&self, te: &ast::TypeExpr) -> Ty {
        crate::canonicalize::resolve::resolve_type_expr_in(te, Some(&self.env.types), self.current_module_prefix.as_deref())
    }

    pub(crate) fn resolve_field_type(&mut self, ty: &Ty, field: &str) -> Ty {
        let ty = &self.opened(ty);
        let resolved = self.env.resolve_named(ty);
        match &resolved {
            Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown),
            Ty::TypeVar(tv) => self.resolve_field_on_typevar(ty, tv, field),
            _ => {
                if matches!(&resolved, Ty::TypeVar(n) if n.as_str().starts_with('?')) {
                    let result = self.fresh_var();
                    self.deferred_field_accesses.push((
                        ty.clone(),
                        almide_base::intern::sym(field),
                        result.clone(),
                        self.current_span,
                    ));
                    return result;
                }
                Ty::Unknown
            },
        }
    }

    fn resolve_field_on_typevar(
        &mut self,
        ty: &Ty,
        tv: &almide_base::intern::Sym,
        field: &str,
    ) -> Ty {
        if let Some(bound) = self.env.structural_bounds.get(tv).cloned() {
            let result = self.resolve_field_type(&bound, field);
            if !matches!(result, Ty::Unknown) {
                return result;
            }
        }
        if !tv.as_str().starts_with('?') && self.env.generic_protocol_bounds.contains_key(tv) {
            return Ty::Unknown;
        }
        let field_sym = almide_base::intern::sym(field);
        let mut candidates: Vec<(almide_base::intern::Sym, Ty)> = Vec::new();
        for (_name, reg_ty) in &self.env.types {
            match reg_ty {
                Ty::Record { fields } | Ty::OpenRecord { fields } => {
                    if let Some((_, fty)) = fields.iter().find(|(n, _)| *n == field_sym) {
                        candidates.push((*_name, fty.clone()));
                    }
                }
                _ => {}
            }
        }
        candidates.retain(|(name, _)| self.record_visible_for_field_guess(*name));
        candidates.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        candidates.dedup_by(|a, b| {
            self.env.types.get(&a.0) == self.env.types.get(&b.0)
        });
        if let [(type_name, field_ty)] = candidates.as_slice() {
            let (type_name, field_ty) = (*type_name, field_ty.clone());
            let named = Ty::Named(type_name, Default::default());
            self.unify_infer(ty, &named);
            field_ty
        } else if !candidates.is_empty() && candidates.iter().all(|(_, t)| *t == candidates[0].1) {
            let field_ty = candidates[0].1.clone();
            let result = self.fresh_var();
            self.deferred_field_accesses.push((
                ty.clone(),
                almide_base::intern::sym(field),
                result.clone(),
                self.current_span,
            ));
            self.unify_infer(&result, &field_ty);
            field_ty
        } else {
            if tv.as_str().starts_with('?') {
                let result = self.fresh_var();
                self.deferred_field_accesses.push((
                    ty.clone(),
                    almide_base::intern::sym(field),
                    result.clone(),
                    self.current_span,
                ));
                return result;
            }
            Ty::Unknown
        }
    }

    fn record_visible_for_field_guess(&self, name: almide_base::intern::Sym) -> bool {
        if self.foreign_opaque_record(&Ty::Named(name, Default::default())).is_some() {
            return false;
        }
        let key = name.as_str();
        if let Some((owner, _)) = key.rsplit_once('.') {
            return self.module_in_scope_here(owner);
        }
        let Some(shape) = self.env.types.get(&name) else { return true };
        let suffix = format!(".{key}");
        let mut mirrors = self.env.types.iter()
            .filter(|(k, t)| *t == shape && k.as_str().ends_with(&suffix))
            .map(|(k, _)| k.as_str().strip_suffix(&suffix).unwrap_or_default())
            .peekable();
        if mirrors.peek().is_none() {
            return true;
        }
        mirrors.any(|owner| self.module_in_scope_here(owner))
    }

    fn module_in_scope_here(&self, owner: &str) -> bool {
        if owner == "self" || self.current_module_prefix.as_deref() == Some(owner) {
            return true;
        }
        if self.current_module_prefix.is_none()
            && self.env.entry_bundled_module.is_some_and(|m| m.as_str() == owner)
        {
            return true;
        }
        let table = &self.env.import_table;
        let o = almide_base::intern::sym(owner);
        table.stdlib.contains(&o) || table.accessible.contains(&o) || table.aliases.values().any(|c| *c == o)
    }

    fn validate_set_elem_types(&mut self) {
        let mut reported: std::collections::HashSet<String> = std::collections::HashSet::new();
        let elems: Vec<Ty> = self.type_map.values()
            .filter_map(|t| match t {
                Ty::Applied(almide_lang::types::TypeConstructorId::Set, args) if args.len() == 1 => Some(args[0].clone()),
                _ => None,
            })
            .collect();
        for elem in elems {
            let resolved = resolve_ty(&elem, &self.uf);
            if matches!(resolved, Ty::Unknown | Ty::TypeVar(_)) || self.env.is_eq(&resolved) {
                continue;
            }
            let ty_name = Self::type_display_name(&resolved);
            if reported.insert(ty_name.clone()) {
                self.diagnostics.push(err(
                    format!("type '{}' has no equality — cannot be a Set element (it contains a function)", ty_name),
                    "A Set compares its elements, and function values have no equality — nor does a record, \
                     variant, tuple or list that holds one. Keep the functions in a List or as Map values, \
                     keyed by something comparable."
                        .to_string(),
                    "set element".to_string(),
                ).with_code("E016"));
            }
        }
    }
}

include!("post_solve_checks.rs");
include!("uninferable_type_param.rs");
include!("input_sink.rs");

fn resolve_type_map(type_map: &mut crate::types::TypeMap, uf: &UnionFind) {
    for ty in type_map.values_mut() {
        *ty = resolve_ty(ty, uf);
    }
}

fn trailing_let_name(expr: &ast::Expr) -> Option<String> {
    let ast::ExprKind::Block { stmts, expr: tail } = &expr.kind else { return None };
    if tail.is_some() { return None; }
    match stmts.last()? {
        ast::Stmt::Let { name, .. } | ast::Stmt::Var { name, .. } => Some(name.to_string()),
        _ => None,
    }
}

fn sigs_match_structurally(
    stdlib_params: &[(almide_base::intern::Sym, Ty)],
    stdlib_ret: &Ty,
    user_params: &[Ty],
    user_ret: &Ty,
) -> bool {
    if stdlib_params.len() != user_params.len() { return false; }
    for ((_, sty), uty) in stdlib_params.iter().zip(user_params.iter()) {
        if !ty_reimpl_eq(sty, uty) { return false; }
    }
    ty_reimpl_eq(stdlib_ret, user_ret)
}

fn ty_reimpl_eq(stdlib_ty: &Ty, user_ty: &Ty) -> bool {
    match (stdlib_ty, user_ty) {
        (Ty::TypeVar(_), _) => true,
        (Ty::Applied(sid, sargs), Ty::Applied(uid, uargs)) => {
            if sid != uid || sargs.len() != uargs.len() { return false; }
            sargs.iter().zip(uargs.iter()).all(|(s, u)| ty_reimpl_eq(s, u))
        }
        (Ty::Tuple(stys), Ty::Tuple(utys)) => {
            if stys.len() != utys.len() { return false; }
            stys.iter().zip(utys.iter()).all(|(s, u)| ty_reimpl_eq(s, u))
        }
        (Ty::Fn { is_effect: _, params: sp, ret: sr }, Ty::Fn { is_effect: _, params: up, ret: ur }) => {
            if sp.len() != up.len() { return false; }
            sp.iter().zip(up.iter()).all(|(s, u)| ty_reimpl_eq(s, u))
                && ty_reimpl_eq(sr, ur)
        }
        (Ty::Named(sn, sa), Ty::Named(un, ua)) => {
            sn == un
                && sa.len() == ua.len()
                && sa.iter().zip(ua.iter()).all(|(s, u)| ty_reimpl_eq(s, u))
        }
        _ => stdlib_ty == user_ty,
    }
}

struct EmptyCollectionAdvice {
    what: &'static str,
    fix: &'static str,
    try_fix: &'static str,
}

fn empty_collection_advice(kind: EmptyCollectionKind) -> EmptyCollectionAdvice {
    let (what, fix, try_fix) = match kind {
        EmptyCollectionKind::ListLiteral => (
            "empty list `[]`",
            "bind it with an explicit element type, e.g. `let xs: List[Int] = []`, \
             or annotate the literal inline: `list.len([]: List[Int])`",
            "let xs: List[Int] = []",
        ),
        EmptyCollectionKind::MapLiteral => (
            "empty map `[:]`",
            "bind it with explicit key/value types, e.g. `let m: Map[String, Int] = [:]`",
            "let m: Map[String, Int] = [:]",
        ),
        EmptyCollectionKind::SetNew => (
            "`set.new()`",
            "bind it with an explicit element type, e.g. `let s: Set[Int] = set.new()`",
            "let s: Set[Int] = set.new()",
        ),
        EmptyCollectionKind::ListWithCapacity => (
            "`list.with_capacity(n)`",
            "bind it with an explicit element type, e.g. `let xs: List[Int] = list.with_capacity(n)`",
            "let xs: List[Int] = list.with_capacity(n)",
        ),
        EmptyCollectionKind::ForInEmpty => (
            "the empty list iterated by `for`",
            "bind the list to an explicitly-typed variable first, e.g. \
             `let xs: List[Int] = []` then `for _ in xs { ... }`",
            "let xs: List[Int] = []\nfor _ in xs { ... }",
        ),
    };
    EmptyCollectionAdvice { what, fix, try_fix }
}

