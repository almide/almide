use almide_lang::ast;
use almide_lang::ast::ExprKind;
use almide_base::diagnostic::Applicability;
use almide_base::intern::{Sym, sym};
use crate::types::{Ty, TypeConstructorId, VariantPayload};
use super::types::{resolve_ty, FixHint, IfArm};
use super::Checker;

struct MemberRewrite {
    field: &'static str,
    fn_name: &'static str,
    args_tpl: &'static str,
    display_suffix: &'static str,
    applicability: Applicability,
}

const LIST_MEMBER_REWRITES: &[MemberRewrite] = &[
    MemberRewrite { field: "head",   fn_name: "list.first", args_tpl: "({0})",    display_suffix: "  // returns Option[T]", applicability: Applicability::MaybeIncorrect },
    MemberRewrite { field: "tail",   fn_name: "list.drop",  args_tpl: "({0}, 1)", display_suffix: "", applicability: Applicability::MachineApplicable },
    MemberRewrite { field: "length", fn_name: "list.len",   args_tpl: "({0})",    display_suffix: "", applicability: Applicability::MachineApplicable },
    MemberRewrite { field: "len",    fn_name: "list.len",   args_tpl: "({0})",    display_suffix: "", applicability: Applicability::MachineApplicable },
    MemberRewrite { field: "first",  fn_name: "list.first", args_tpl: "({0})",    display_suffix: "", applicability: Applicability::MaybeIncorrect },
    MemberRewrite { field: "last",   fn_name: "list.last",  args_tpl: "({0})",    display_suffix: "", applicability: Applicability::MaybeIncorrect },
    MemberRewrite { field: "size",   fn_name: "list.len",   args_tpl: "({0})",    display_suffix: "", applicability: Applicability::MachineApplicable },
];

const STRING_MEMBER_REWRITES: &[MemberRewrite] = &[
    MemberRewrite { field: "length", fn_name: "string.len",      args_tpl: "({0})", display_suffix: "", applicability: Applicability::MachineApplicable },
    MemberRewrite { field: "len",    fn_name: "string.len",      args_tpl: "({0})", display_suffix: "", applicability: Applicability::MachineApplicable },
    MemberRewrite { field: "size",   fn_name: "string.len",      args_tpl: "({0})", display_suffix: "", applicability: Applicability::MachineApplicable },
    MemberRewrite { field: "chars",  fn_name: "string.to_list",  args_tpl: "({0})", display_suffix: "", applicability: Applicability::MachineApplicable },
];

impl Checker {
    pub(crate) fn infer_expr(&mut self, expr: &mut ast::Expr) -> Ty {
        if let Some(span) = expr.span {
            self.current_span = Some(span);
        }
        if let Some(word) = expr.bare_ctor_word()
            && self.env.lookup_var(word).is_some()
        {
            expr.kind = ExprKind::Ident { name: almide_base::intern::sym(word) };
        }
        if let ExprKind::Int { raw, .. } = &expr.kind {
            self.deferred_int_overflow_checks.push(super::IntOverflowSite {
                expr_id: expr.id, raw: raw.clone(), negated: false, context_ty: None, span: expr.span,
            });
        }
        if let ExprKind::Float { value, .. } = &expr.kind {
            if value.is_finite() && (*value as f32).is_infinite() {
                self.deferred_float_overflow_checks.push(super::FloatOverflowSite {
                    expr_id: expr.id, value: *value, context_ty: None, span: expr.span,
                });
            }
        }
        let expect = self.tail_expect.take();
        let outer_expect = std::mem::replace(&mut self.expr_expect, expect);
        let frame = self.enter_isolation_frame(expr);
        let ity = self.infer_expr_inner(expr);
        let ity = self.keep_bytes_in_literal(expr, ity);
        let ity = self.within_type_budget(ity, expr.span);
        self.report_type_budget_hit(expr.span);
        self.leave_isolation_frame(expr, &ity, frame);
        self.expr_expect = outer_expect;
        self.type_map.insert(expr.id, ity.clone());
        if matches!(expr.kind, ExprKind::Call { .. }) {
            self.deferred_unresolved_binding_checks.push(super::UnresolvedBindingSite {
                ty: ity.clone(),
                name: None,
                span: expr.span,
            });
        }
        ity
    }

    fn infer_expr_inner(&mut self, expr: &mut ast::Expr) -> Ty {
        if matches!(&expr.kind, ExprKind::Call { .. }) && self.normalize_ctor_paren_call(expr) {
            return self.infer_expr_inner(expr);
        }
        if let Some(t) = self.infer_expr_inner_g2(expr) { return t; }
        if let Some(t) = self.infer_expr_inner_g3(expr) { return t; }
        match &expr.kind {
            ExprKind::TypeName { .. } => self.infer_expr_type_name(expr),
            ExprKind::Record { .. } => self.infer_expr_record(expr),
            ExprKind::Member { .. } => self.infer_expr_member(expr),
            ExprKind::TupleIndex { .. } => self.infer_expr_tuple_index(expr),
            ExprKind::OptionalChain { .. } => self.infer_expr_optional_chain(expr),
            _ => unreachable!("infer_expr_inner: ExprKind variant not in {{group1,group2,group3}}"),
        }
    }

    pub(super) fn selective_top_let_ty(&mut self, name: &str) -> Option<Ty> {
        let (module, key) = self.env.selective_top_let(&sym(name))?;
        let ty = self.env.top_lets.get(&key).cloned()?;
        self.env.import_table.used.insert(module);
        Some(ty)
    }

    fn infer_expr_type_name(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::TypeName { name, .. } = &mut expr.kind else { unreachable!("infer_expr_type_name called on the wrong ExprKind") };
                if let Some(Ty::ConstParam { ty, .. }) = self.env.types.get(&sym(name)).cloned() {
                    return *ty;
                }
                if let Some((type_name, case)) = self.env.lookup_ctor_in(&sym(name), self.current_module_prefix.as_deref()) {
                    self.report_ambiguous_ctor(name);
                    match &case.payload {
                        VariantPayload::Tuple(tys) if !tys.is_empty() =>
                            self.ctor_fn_value_ty(&case, type_name.as_str(), type_name),
                        _ => {
                            let generic_args = self.instantiate_type_generics(type_name.as_str());
                            Ty::Named(type_name, generic_args.into())
                        }
                    }
                }
                else if self.selective_top_let_ty(name).is_some() || self.env.top_lets.contains_key(&sym(name)) {
                    expr.kind = ExprKind::Ident { name: *name };
                    self.infer_expr_g2_ident(expr)
                }
                else if self.env.types.contains_key(&sym(name)) { Ty::Named(sym(name), Default::default()) }
                else {
                    let name = name.as_str().to_string();
                    self.report_undefined_variable(&name)
                }
    }

    fn infer_expr_record(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Record { name, fields, .. } = &mut expr.kind else { unreachable!("infer_expr_record called on the wrong ExprKind") };
                if let Some(n) = name {
                    self.fill_cross_module_field_defaults(n, fields);
                    self.expect_named_record_fields(*n, fields);
                }
                for f in fields.iter_mut() { self.infer_expr(&mut f.value); }
                if let Some(n) = name {
                    let n = *n;
                    let built = self.record_type_canon(&n);
                    self.reject_foreign_opaque_record(&Ty::Named(built, Default::default()), "build a literal of");
                    self.infer_expr_record_named(&n, fields)
                } else {
                    let field_tys: Vec<(Sym, Ty)> = fields.iter().map(|f| {
                        let ty = self.type_map.get(&f.value.id).map(|it| super::types::resolve_ty_keeping_literals(it, &self.uf)).unwrap_or(Ty::Unknown);
                        (sym(&f.name), self.kept_as_bytes(ty))
                    }).collect();
                    let id = self.uf.fresh_record_literal(Ty::Record { fields: field_tys });
                    Ty::TypeVar(sym(&format!("?{}", id)))
                }
    }

    fn infer_expr_record_named(&mut self, n: &Sym, fields: &Vec<ast::FieldInit>) -> Ty {
                    let ctor_sym = n.rsplit_once('.').map(|(_, b)| sym(b)).unwrap_or_else(|| sym(n));
                    let ctor_lookup = self.env.lookup_ctor_written(n.as_str(), self.current_module_prefix.as_deref());
                    if ctor_lookup.is_none() {
                        if let Some(early) = self.check_record_enum_misuse(n) {
                            return early;
                        }
                    } else if !n.contains('.') {
                        self.report_ambiguous_ctor(n);
                    }
                    let (result_ty, decl_fields, closed, defaults): (Ty, Vec<(Sym, Ty)>, bool, std::collections::HashSet<Sym>) =
                        match ctor_lookup {
                            Some((type_name, case)) => match self.infer_expr_record_variant_ctor(n, ctor_sym, type_name, &case) {
                                Ok(v) => v,
                                Err(early) => return early,
                            },
                            None => match self.infer_expr_record_bare_type(n) {
                                Ok(v) => v,
                                Err(early) => return early,
                            },
                        };
                    self.constrain_record_fields(n, fields, &decl_fields, closed, &defaults);
                    result_ty
    }

    fn check_record_enum_misuse(&mut self, n: &Sym) -> Option<Ty> {
        let key = crate::canonicalize::resolve::canonical_user_type_sym(
            n.as_str(), &self.env.types, self.current_module_prefix.as_deref(),
        ).unwrap_or(*n);
        if let Some(Ty::Variant { cases, .. }) = self.env.types.get(&key) {
            let record_cases: Vec<&str> = cases.iter()
                .filter(|c| matches!(c.payload, VariantPayload::Record(_)))
                .map(|c| c.name.as_str())
                .collect();
            let hint = if record_cases.is_empty() {
                format!("`{}` is an enum type; none of its cases take named fields. Construct a case directly, e.g. `{}::SomeCase(...)`.", n, n)
            } else {
                format!("`{}` is an enum type, not a record. Construct a case instead: {}.",
                    n,
                    record_cases.iter().map(|c| format!("`{} {{ ... }}`", c)).collect::<Vec<_>>().join(" or "))
            };
            self.emit(super::err(
                format!("cannot construct enum type '{}' with record syntax", n),
                hint,
                format!("record literal {}", n),
            ).with_code("E017"));
            return Some(Ty::Unknown);
        }
        None
    }

    fn constrain_record_fields(&mut self, n: &Sym, fields: &Vec<ast::FieldInit>, decl_fields: &[(Sym, Ty)], closed: bool, defaults: &std::collections::HashSet<Sym>) {
        if closed || !decl_fields.is_empty() {
            let given = fields.clone();
            self.validate_record_fields(n.as_str(), &given, decl_fields, closed, defaults);
        }
        for f in fields.iter() {
            if let Some((_, ety)) = decl_fields.iter().find(|(fname, _)| fname.as_str() == f.name.as_str()) {
                self.record_int_literal_context(&f.value, ety);
                if let Some(vty) = self.type_map.get(&f.value.id).cloned() {
                    self.constrain(ety.clone(), vty, format!("field {}", f.name));
                }
            }
        }
    }

    fn infer_expr_record_variant_ctor(&mut self, n: &Sym, ctor_sym: Sym, type_name: Sym, case: &crate::types::VariantCase) -> Result<(Ty, Vec<(Sym, Ty)>, bool, std::collections::HashSet<Sym>), Ty> {
        if !matches!(case.payload, crate::types::VariantPayload::Record(_)) {
            self.emit(super::err(
                format!("case '{}' does not take named fields", n),
                format!("'{}' is a tuple or unit case — construct it positionally: `{}(...)`", n, n),
                format!("record literal {}", n),
            ).with_code("E021"));
            return Err(Ty::Unknown);
        }
        let (generic_args, subst) = self.instantiate_ctor_case(type_name.as_str());
        let decl = match &case.payload {
            crate::types::VariantPayload::Record(fs) =>
                fs.iter().map(|(fname, fty)| (*fname, super::calls::subst_ty(fty, &subst))).collect(),
            _ => Vec::new(),
        };
        let result_named = self.record_case_type_name(n, type_name);
        let case_defaults = self.env.ctor_field_defaults.get(&ctor_sym).cloned().unwrap_or_default();
        Ok((Ty::Named(result_named, generic_args.into()), decl, true, case_defaults))
    }

    pub(super) fn record_case_type_name(&self, n: &Sym, type_name: Sym) -> Sym {
        match n.as_str().rsplit_once('.') {
            Some((m, _)) => {
                let rm = self.env.import_table.resolve(m).map(|s| s.to_string()).unwrap_or_else(|| m.to_string());
                self.env.module_type_key(&rm, type_name.as_str()).map_or(type_name, |k| sym(&k))
            }
            None => type_name,
        }
    }

    pub(super) fn record_type_canon(&self, n: &Sym) -> Sym {
        let canon = match n.rsplit_once('.') {
            Some((m, base)) => {
                let rm = self.env.import_table.resolve(m).map(|s| s.to_string()).unwrap_or_else(|| m.to_string());
                self.env.module_type_key(&rm, base).map_or(*n, |k| sym(&k))
            }
            None => crate::canonicalize::resolve::canonical_user_type_sym(
                n, &self.env.types, self.current_module_prefix.as_deref(),
            ).unwrap_or(*n),
        };
        crate::canonicalize::resolve::follow_record_alias(canon, &self.env.types)
    }

    fn infer_expr_record_bare_type(&mut self, n: &Sym) -> Result<(Ty, Vec<(Sym, Ty)>, bool, std::collections::HashSet<Sym>), Ty> {
        let canon = self.record_type_canon(n);
        if !self.env.types.contains_key(&canon) && !self.env.types.contains_key(&sym(n)) {
            self.emit(super::err(
                format!("unknown type '{}'", n),
                format!("no `type {}` is declared (or imported) in this program — declare it, or check the spelling", n),
                format!("record literal {}", n),
            ).with_code("E029"));
            return Err(Ty::Unknown);
        }
        let generics_key = if self.env.types.contains_key(&canon) { canon } else { *n };
        let generic_args = self.instantiate_type_generics(generics_key.as_str());
        let named = Ty::Named(canon, generic_args.into());
        let (decl, closed) = match self.env.resolve_named(&named) {
            Ty::Record { fields } => (fields, true),
            Ty::OpenRecord { fields } => (fields, false),
            _ => (Vec::new(), false),
        };
        let defaults = self.env.record_field_defaults.get(&canon)
            .or_else(|| self.env.record_field_defaults.get(&sym(n)))
            .cloned().unwrap_or_default();
        Ok((named, decl, closed, defaults))
    }

}

include!("infer_members.rs");

include!("infer_control_ops.rs");
include!("infer_calls_closures.rs");
include!("infer_statements.rs");
include!("infer_implicit_tail.rs");
include!("infer_ident_collection.rs");
include!("infer_loops_records.rs");

impl Checker {
    pub(crate) fn reject_dead_try_spelling(
        &mut self,
        mod_name: &almide_base::intern::Sym,
        field: &almide_base::intern::Sym,
        object_id: almide_lang::ast::ExprId,
        object_span: Option<almide_lang::ast::Span>,
        call_args: Option<&[ast::Expr]>,
    ) {
        let module = mod_name.as_str();
        if self.hof_rewritten_calls.contains(&object_id) {
            return;
        }
        let name = field.as_str();
        let Some(DeadSpelling { core, internal, had_try_twin, rewrite }) = dead_spelling(module, name) else {
            return;
        };
        let (msg, hint) = if internal {
            (
                format!(
                    "{module}.{name} is an internal carrier, not a spelling — source may not name it (ADR-0006)"
                ),
                if had_try_twin {
                    format!(
                        "{rewrite}\n        \
                         `__fallible_{core}` is what the checker instantiates FOR you when the callback \
                         propagates; writing it by hand is the second spelling `try_{core}`'s \
                         removal was meant to end."
                    )
                } else {
                    format!(
                        "{rewrite}\n        \
                         `__fallible_{core}` is the desugar TARGET the checker instantiates FOR you \
                         when the callback propagates — one blessed spelling per combinator, never two."
                    )
                },
            )
        } else {
            (
                format!(
                    "{module}.{name} was removed — the core HOF is fallibility-polymorphic (ADR-0006)"
                ),
                format!(
                    "{rewrite}\n        \
                     The callback's `!` instantiates the fallible form (first-err short-circuit); \
                     the try_ family's one name per combinator is the core name."
                ),
            )
        };
        let mut d = crate::diagnostic::Diagnostic::error(msg, hint, format!("call to {module}.{name}"))
            .with_code("E043");
        d.file = self.source_file.clone();
        if let Some(sp) = object_span {
            d.line = Some(sp.line);
            d.col = Some(sp.col);
        }
        if !internal {
            if let Some((sp, snippet)) = self.dead_try_machine_rewrite(module, name, core, call_args) {
                d = d.with_machine_fix(sp.line, sp.col, sp.end_col, snippet);
            }
        }
        self.diagnostics.push(d);
    }

    fn dead_try_machine_rewrite(
        &self,
        module: &str,
        name: &str,
        core: &str,
        call_args: Option<&[ast::Expr]>,
    ) -> Option<(almide_lang::ast::Span, String)> {
        let args = call_args?;
        let call_span = self.call_span_hint?;
        let is_fold = matches!((module, core), ("list", "fold") | ("fs", "fold_lines"));
        let expected = if is_fold { 3 } else { 2 };
        if args.len() != expected {
            return None;
        }
        let cb = args.last()?;
        if !matches!(cb.kind, ExprKind::Ident { .. } | ExprKind::Member { .. }) {
            return None;
        }
        if args.iter().any(|a| a.span.map(|sp| sp.line) != Some(call_span.line)) {
            return None;
        }
        let cb_src = cb.span.and_then(|sp| self.source_slice(sp))?;
        let call_src = self.source_slice(call_span)?;
        let head = format!("{module}.{name}(");
        let tail = format!("{cb_src})");
        if !call_src.starts_with(&head) || !call_src.ends_with(&tail) {
            return None;
        }
        let mid = &call_src[head.len()..call_src.len() - tail.len()];
        let pick = |[first, second]: [&str; 2]| if first == cb_src { second } else { first }.to_string();
        let snippet = if is_fold {
            let a = pick(["a", "acc"]);
            let x = pick(["x", "e"]);
            format!("{module}.{core}({mid}({a}, {x}) => {cb_src}({a}, {x})!)")
        } else {
            let x = pick(["x", "e"]);
            format!("{module}.{core}({mid}({x}) => {cb_src}({x})!)")
        };
        Some((call_span, snippet))
    }
}

struct DeadSpelling<'a> {
    core: &'a str,
    internal: bool,
    had_try_twin: bool,
    rewrite: String,
}

fn dead_spelling<'a>(module: &str, name: &'a str) -> Option<DeadSpelling<'a>> {
    let (core, internal) = match name.strip_prefix("__fallible_") {
        Some(core) => (core, true),
        None => (name.strip_prefix("try_")?, false),
    };
    let had_try_twin = module == "list"
        && matches!(core, "map" | "filter" | "flat_map" | "filter_map" | "fold" | "find" | "each");
    let known = match (module, internal) {
        ("fs", _) => matches!(core, "fold_lines" | "for_each_line"),
        (_, false) => had_try_twin,
        (m, true) => almide_lang::fallible_hofs::is_fallible_hof(m, core),
    };
    if !known {
        return None;
    }
    let rewrite = match (module, core) {
        ("list", "fold" | "scan") => format!("list.{core}(xs, z, (a, x) => f(a, x)!)!"),
        ("list", _) => format!("list.{}(xs, (x) => f(x)!)!", core),
        ("map", "fold") => "map.fold(m, z, (a, (k, v)) => f(a, k, v)!)!".to_string(),
        ("fs", "fold_lines") => "fs.fold_lines(path, z, (a, l) => f(a, l)!)!".to_string(),
        ("fs", _) => "fs.for_each_line(path, (l) => f(l)!)!".to_string(),
        (m, _) => format!("{m}.{core}(.., (x) => f(x)!)!"),
    };
    Some(DeadSpelling { core, internal, had_try_twin, rewrite })
}

impl Checker {
    /// A `Buf` or a `Span` put into a list, a tuple, a record or an option
    /// is reported where it is put (`buf_owner`, E132), with the copy or the
    /// freeze that keeps the program's meaning. The literal itself is typed
    /// as holding `Bytes`, the type that rewrite gives it, so the one mistake
    /// is not reported again at every place the value flows to (#5509).
    pub(super) fn kept_as_bytes(&self, ty: Ty) -> Ty {
        if self.in_byte_owner_module() {
            return ty;
        }
        match super::resolve_ty(&ty, &self.uf) {
            Ty::Buf | Ty::Span => Ty::Bytes,
            _ => ty,
        }
    }

    fn keep_bytes_in_literal(&self, expr: &ast::Expr, ity: Ty) -> Ty {
        if self.in_byte_owner_module() {
            return ity;
        }
        let elem_buf = |e: &ast::Expr| self.type_map.get(&e.id).is_some_and(|t| matches!(super::resolve_ty(t, &self.uf), Ty::Buf | Ty::Span));
        let holds = match &expr.kind {
            ExprKind::List { elements } | ExprKind::Tuple { elements } => elements.iter().any(elem_buf),
            ExprKind::Some { expr: x } | ExprKind::Ok { expr: x } | ExprKind::Err { expr: x } => elem_buf(x),
            _ => false,
        };
        if !holds {
            return ity;
        }
        match super::resolve_ty(&ity, &self.uf) {
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| self.kept_as_bytes(t.clone())).collect::<Vec<_>>().into()),
            Ty::Applied(id, args) => Ty::Applied(id, args.iter().map(|t| self.kept_as_bytes(t.clone())).collect::<Vec<_>>().into()),
            other => other,
        }
    }
}
