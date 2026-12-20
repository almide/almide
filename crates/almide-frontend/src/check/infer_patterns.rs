impl Checker {
    pub(crate) fn bind_pattern(&mut self, pattern: &ast::Pattern, ty: &Ty) {
        match pattern {
            ast::Pattern::Wildcard => {}
            ast::Pattern::Ident { name } => { self.env.define_var(name, ty.clone()); }
            ast::Pattern::As { name, inner } => {
                self.env.define_var(name, ty.clone());
                self.bind_pattern(inner, ty);
            }
            ast::Pattern::Constructor { name, args } => self.bind_pattern_constructor(name, args, ty),
            ast::Pattern::RecordPattern { name, fields, .. } => self.bind_pattern_record(name, fields, ty),
            ast::Pattern::Tuple { elements } => self.bind_pattern_tuple(elements, ty),
            ast::Pattern::List { elements, rest } => {
                self.bind_pattern_list(elements, ty);
                if let Some(Some(name)) = rest {
                    self.env.define_var(name, super::types::resolve_ty_keeping_records(ty, &self.uf));
                }
            }
            ast::Pattern::Some { inner } => self.bind_pattern_some(inner, ty),
            ast::Pattern::Ok { inner } => self.bind_pattern_ok(inner, ty),
            ast::Pattern::Err { inner } => self.bind_pattern_err(inner, ty),
            ast::Pattern::None => {
                let resolved = resolve_ty(ty, &self.uf);
                self.reject_ctor_pattern_mismatch(CtorPat::None, &resolved);
            }
            ast::Pattern::Literal { value } => self.deferred_literal_patterns.push(super::LiteralPatternSite {
                literal: (**value).clone(), matched: ty.clone(), span: value.span.or(self.current_span),
            }),
            ast::Pattern::Or { alts } => {
                for alt in alts {
                    if let Some(binder) = first_or_alt_binder(alt) {
                        self.emit(
                            super::err(
                                format!(
                                    "or-pattern alternative binds `{}` — alternatives must be binder-free",
                                    binder
                                ),
                                "The arm body cannot depend on which alternative matched, so a                                  binder inside `a | b` has no single value. Write separate arms                                  when the body needs the payload, or use `_` inside the alternative."
                                    .to_string(),
                                "match pattern".to_string(),
                            )
                            .with_code("E080"),
                        );
                    }
                    self.bind_pattern(alt, ty);
                }
            }
        }
    }

    fn bind_pattern_constructor(&mut self, name: &Sym, args: &[ast::Pattern], ty: &Ty) {
        let resolved = self.env.resolve_named(&self.opened(ty));
        let bare_name = name.as_str().rsplit_once('.').map(|(_, b)| sym(b)).unwrap_or(*name);
        let payload_tys: Vec<Ty> = match &resolved {
            Ty::Variant { cases, .. } => cases.iter()
                .find(|c| c.name == bare_name)
                .map(|c| match &c.payload {
                    VariantPayload::Tuple(tys) => tys.clone(),
                    VariantPayload::Record(_) => {
                        self.emit(super::err(
                            format!("case '{}' has named fields — use a record pattern", name),
                            format!("Match it as `{} {{ .. }}` (or bind fields: `{} {{ field }}`)", name, name),
                            format!("pattern {}(...)", name),
                        ).with_code("E021"));
                        vec![]
                    }
                    _ => vec![],
                })
                .unwrap_or_default(),
            Ty::Named(tname, _) => {
                if let Some(target) = self.env.opaque_alias_targets.get(tname).cloned() {
                    vec![target]
                } else {
                    self.reject_stdlib_shadow_pattern(&format!("{}(..)", name), &resolved);
                    vec![]
                }
            }
            _ => vec![],
        };
        self.reject_foreign_ctor_case(name, bare_name, &resolved);
        self.defer_ctor_pattern(false, *name, format!("{}{}", name, if args.is_empty() { "" } else { "(..)" }), ty);
        for (i, arg) in args.iter().enumerate() {
            self.bind_pattern(arg, payload_tys.get(i).unwrap_or(&Ty::Unknown));
        }
    }

    fn defer_ctor_pattern(&mut self, record: bool, name: Sym, shown: String, ty: &Ty) {
        self.deferred_ctor_patterns.push(super::CtorPatternSite { record, name, shown, matched: ty.clone(), span: self.current_span });
    }

    fn reject_foreign_ctor_case(&mut self, name: &Sym, bare_name: Sym, resolved: &Ty) {
        let Some(cases) = foreign_ctor_case_list(bare_name, resolved) else { return };
        self.emit(
            super::err(
                format!(
                    "pattern `{}(..)` is not a case of `{}`",
                    name, resolved.display()
                ),
                format!("the subject's cases are: {}.", cases.join(" / ")),
                "match pattern".to_string(),
            )
            .with_code("E048"),
        );
    }

    fn reject_stdlib_shadow_pattern(&mut self, pattern: &str, resolved: &Ty) {
        let Ty::Named(n, _) = resolved else { return };
        let Some(note) = self.stdlib_shadow_note(resolved) else { return };
        let owner = almide_lang::stdlib_info::stdlib_owned_type_owner(n.as_str()).unwrap_or("stdlib");
        self.emit(
            super::err(
                format!("pattern `{}` is not a case of `{}`", pattern, resolved.display()),
                format!("`{}` is the `{}` module's type and has no constructor to destructure.{}", n, owner, note),
                "match pattern".to_string(),
            )
            .with_code("E048"),
        );
    }

    fn bind_pattern_record(&mut self, name: &Sym, fields: &[ast::FieldPattern], ty: &Ty) {
        self.reject_foreign_opaque_record(&resolve_ty(ty, &self.uf), "destructure");
        if self.env.lookup_ctor_written(name.as_str(), self.current_module_prefix.as_deref()).is_none() {
            let head = self.record_type_canon(name);
            self.reject_foreign_opaque_record(&Ty::Named(head, Default::default()), "destructure");
        }
        let resolved = self.env.resolve_named(&self.opened(ty));
        let bare_name = name.as_str().rsplit_once('.').map(|(_, b)| sym(b)).unwrap_or(*name);
        self.match_record_pattern_type(name, &resolved, ty);
        let field_tys: Vec<(Sym, Ty)> = match &resolved {
            Ty::Record { fields } | Ty::OpenRecord { fields } => fields.clone(),
            Ty::Variant { cases, .. } => {
                self.reject_foreign_ctor_case(name, bare_name, &resolved);
                cases.iter()
                    .find(|c| c.name == bare_name)
                    .and_then(|c| match &c.payload {
                        VariantPayload::Record(fs) => Some(fs.iter().map(|(n, t)| (*n, t.clone())).collect()),
                        _ => None,
                    })
                    .unwrap_or_default()
            }
            _ => {
                self.reject_stdlib_shadow_pattern(&format!("{} {{ .. }}", name), &resolved);
                self.defer_ctor_pattern(true, *name, format!("{name} {{ .. }}"), ty);
                vec![]
            }
        };
        for f in fields {
            let ft = field_tys.iter().find(|(n, _)| *n == f.name).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown);
            if let Some(ref p) = f.pattern { self.bind_pattern(p, &ft); }
            else { self.env.define_var(&f.name, ft); }
        }
    }

    fn match_record_pattern_type(&mut self, name: &Sym, resolved: &Ty, ty: &Ty) {
        let matched = resolve_ty(ty, &self.uf);
        let Ty::Named(found, _) = &matched else { return };
        if !matches!(resolved, Ty::Record { .. })
            || self.env.lookup_ctor_written(name.as_str(), self.current_module_prefix.as_deref()).is_some()
        {
            return;
        }
        let head = self.record_type_canon(name);
        if self.record_type_canon(found) == head || !matches!(self.env.types.get(&head), Some(Ty::Record { .. })) {
            return;
        }
        let args = self.instantiate_type_generics(head.as_str());
        self.constrain(matched, Ty::Named(head, args.into()), "record pattern");
    }

    fn bind_pattern_tuple(&mut self, elements: &[ast::Pattern], ty: &Ty) {
        let resolved = self.opened(ty);
        if let Ty::Tuple(tys) = &resolved {
            if tys.len() != elements.len() {
                self.emit(crate::check::err(
                    format!("tuple pattern has {} element(s) but the value has {}", elements.len(), tys.len()),
                    "Match the pattern's shape to the tuple's arity",
                    "tuple destructure",
                ).with_code("E001"));
            }
            for (i, e) in elements.iter().enumerate() { self.bind_pattern(e, tys.get(i).unwrap_or(&Ty::Unknown)); }
        } else if super::types::is_inference_var(&resolved).is_some() {
            let elem_vars: Vec<Ty> = elements.iter().map(|_| self.fresh_var()).collect();
            self.constrain(resolved, Ty::Tuple(elem_vars.clone().into()), "tuple destructure");
            for (e, ev) in elements.iter().zip(elem_vars.iter()) { self.bind_pattern(e, ev); }
        } else {
            if !matches!(resolved, Ty::Unknown) {
                self.emit(crate::check::err(
                    format!("tuple pattern requires a tuple value, got {}", resolve_ty(&resolved, &self.uf).display()),
                    "Destructure only tuples: `let (a, b) = pair`",
                    "tuple destructure",
                ).with_code("E001"));
            }
            for e in elements { self.bind_pattern(e, &Ty::Unknown); }
        }
    }

    fn bind_pattern_list(&mut self, elements: &[ast::Pattern], ty: &Ty) {
        let resolved = self.opened(ty);
        let elem_ty = match &resolved {
            Ty::Applied(TypeConstructorId::List, args) if !args.is_empty() => args[0].clone(),
            _ if super::types::is_inference_var(&resolved).is_some() => {
                let elem_v = self.fresh_var();
                self.unify_infer(&resolved, &Ty::list(elem_v.clone()));
                elem_v
            }
            Ty::Unknown => Ty::Unknown,
            _ => {
                if let Ty::Applied(TypeConstructorId::List, args) = self.env.resolve_named(&resolved) {
                    let elem = args.first().cloned().unwrap_or(Ty::Unknown);
                    elements.iter().for_each(|e| self.bind_pattern(e, &elem));
                    return;
                }
                self.emit(crate::check::err(
                    format!("list pattern requires a List value, got {}", resolve_ty(&resolved, &self.uf).display()),
                    "Match only a List with `[..]`, or write a pattern of the value's own type",
                    "list pattern",
                ).with_code("E001"));
                Ty::Unknown
            }
        };
        for e in elements { self.bind_pattern(e, &elem_ty); }
    }

    fn bind_pattern_some(&mut self, inner: &ast::Pattern, ty: &Ty) {
        let resolved = self.opened(ty);
        let it = match &resolved {
            Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => args[0].clone(),
            _ if super::types::is_inference_var(&resolved).is_some() => {
                let inner_v = self.fresh_var();
                self.unify_infer(&resolved, &Ty::option(inner_v.clone()));
                inner_v
            }
            _ => {
                self.reject_ctor_pattern_mismatch(CtorPat::Some, &resolved);
                Ty::Unknown
            }
        };
        self.bind_pattern(inner, &it);
    }

    fn reject_ctor_pattern_mismatch(&mut self, ctor: CtorPat, resolved: &Ty) {
        let resolved = &resolve_ty(resolved, &self.uf);
        if let Some(fix) = ctor.cross_family_fix(resolved) {
            self.emit(cross_family_pattern_diag(ctor, fix, resolved));
            return;
        }
        if self.reject_ctor_pattern_on_user_variant(ctor, resolved) {
            return;
        }
        self.reject_ctor_pattern_on_non_carrier(ctor.spelling(), ctor.wants(), resolved);
    }

    pub(super) fn is_known_non_carrier(&self, resolved: &Ty) -> bool {
        let named = self.env.resolve_named(resolved);
        match &named {
            Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, _) => false,
            Ty::Applied(..)
            | Ty::Record { .. }
            | Ty::OpenRecord { .. }
            | Ty::Tuple(_)
            | Ty::Fn { .. }
            | Ty::Int | Ty::Bool | Ty::Float | Ty::String
            | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float32 | Ty::Float64
            | Ty::Unit | Ty::Bytes | Ty::Buf | Ty::Span | Ty::Mem | Ty::Matrix | Ty::RawPtr => true,
            Ty::TypeVar(_) => super::types::is_inference_var(&named).is_none(),
            Ty::Variant { .. }
            | Ty::Named(..)
            | Ty::Union(_)
            | Ty::Never
            | Ty::ConstParam { .. }
            | Ty::ConstValue { .. }
            | Ty::Unknown => false,
        }
    }

    fn reject_ctor_pattern_on_user_variant(&mut self, ctor: CtorPat, resolved: &Ty) -> bool {
        let named = self.env.resolve_named(resolved);
        let Ty::Variant { cases, .. } = &named else { return false };
        let spellings: Vec<String> = cases.iter().map(|c| c.name.to_string()).collect();
        self.emit(
            super::err(
                format!(
                    "pattern `{}` destructures {}, but the subject is the variant `{}`",
                    ctor.spelling(), ctor.wants(), resolved.display()
                ),
                format!(
                    "match a user variant with its OWN cases: {}. `some`/`none` and \
                     `ok`/`err` destructure only the builtin Option and Result.",
                    spellings.join(" / ")
                ),
                "match pattern".to_string(),
            )
            .with_code("E048"),
        );
        true
    }

    fn reject_ctor_pattern_on_non_carrier(&mut self, ctor: &str, want: &str, resolved: &Ty) {
        if !self.is_known_non_carrier(resolved) {
            return;
        }
        self.emit(super::err(
            format!(
                "pattern `{ctor}` cannot match {} — the subject is not {want}",
                resolved.display()
            ),
            format!(
                "the value is already a plain {}. If it comes from an effect-fn call, \
                 its `!` already unwrapped it — use the value directly, or replace the \
                 `!` with `?? <default>` on that call for a fallback",
                resolved.display()
            ),
            "match pattern".to_string(),
        ));
    }

    fn bind_pattern_ok(&mut self, inner: &ast::Pattern, ty: &Ty) {
        let resolved = self.opened(ty);
        let it = match &resolved {
            Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
            _ if super::types::is_inference_var(&resolved).is_some() => {
                let ok_v = self.fresh_var();
                let err_v = self.fresh_var();
                self.unify_infer(&resolved, &Ty::result(ok_v.clone(), err_v));
                ok_v
            }
            _ => {
                self.reject_ctor_pattern_mismatch(CtorPat::Ok, &resolved);
                Ty::Unknown
            }
        };
        self.bind_pattern(inner, &it);
    }

    fn bind_pattern_err(&mut self, inner: &ast::Pattern, ty: &Ty) {
        let resolved = self.opened(ty);
        let it = match &resolved {
            Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[1].clone(),
            _ if super::types::is_inference_var(&resolved).is_some() => {
                let ok_v = self.fresh_var();
                let err_v = self.fresh_var();
                self.unify_infer(&resolved, &Ty::result(ok_v, err_v.clone()));
                err_v
            }
            _ => {
                self.reject_ctor_pattern_mismatch(CtorPat::Err, &resolved);
                Ty::Unknown
            }
        };
        self.bind_pattern(inner, &it);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CtorPat { Some, None, Ok, Err }

impl CtorPat {
    fn spelling(self) -> &'static str {
        match self {
            CtorPat::Some => "some(..)",
            CtorPat::None => "none",
            CtorPat::Ok => "ok(..)",
            CtorPat::Err => "err(..)",
        }
    }

    fn wants(self) -> &'static str {
        match self {
            CtorPat::Some | CtorPat::None => "an Option",
            CtorPat::Ok | CtorPat::Err => "a Result",
        }
    }

    fn twin(self) -> CtorPat {
        match self {
            CtorPat::Some => CtorPat::Ok,
            CtorPat::Ok => CtorPat::Some,
            CtorPat::None => CtorPat::Err,
            CtorPat::Err => CtorPat::None,
        }
    }

    fn cross_family_fix(self, resolved: &Ty) -> Option<CtorPat> {
        let subject_is_option = match resolved {
            Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => true,
            Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => false,
            _ => return None,
        };
        let pattern_is_option = matches!(self, CtorPat::Some | CtorPat::None);
        (pattern_is_option != subject_is_option).then(|| self.twin())
    }
}

fn foreign_ctor_case_list(bare_name: Sym, resolved: &Ty) -> Option<Vec<String>> {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    match resolved {
        Ty::Variant { cases, .. } if !cases.iter().any(|c| c.name == bare_name) => {
            Some(cases.iter().map(|c| c.name.to_string()).collect())
        }
        Ty::Applied(TCI::Option, args) if args.len() == 1 => {
            Some(vec!["some(..)".to_string(), "none".to_string()])
        }
        Ty::Applied(TCI::Result, args) if args.len() == 2 => {
            Some(vec!["ok(..)".to_string(), "err(..)".to_string()])
        }
        _ => None,
    }
}

fn first_or_alt_binder(pat: &ast::Pattern) -> Option<almide_base::intern::Sym> {
    match pat {
        ast::Pattern::Ident { name } => Some(*name),
        ast::Pattern::As { name, .. } => Some(*name),
        ast::Pattern::Constructor { args, .. } => args.iter().find_map(first_or_alt_binder),
        ast::Pattern::RecordPattern { fields, .. } => fields.iter().find_map(|f| {
            f.pattern.as_ref().map_or(Some(f.name), first_or_alt_binder)
        }),
        ast::Pattern::Tuple { elements } => elements.iter().find_map(first_or_alt_binder),
        ast::Pattern::List { elements, rest } => elements
            .iter()
            .find_map(first_or_alt_binder)
            .or_else(|| rest.as_ref().and_then(|r| *r)),
        ast::Pattern::Some { inner } | ast::Pattern::Ok { inner } | ast::Pattern::Err { inner } => {
            first_or_alt_binder(inner)
        }
        ast::Pattern::Or { alts } => alts.iter().find_map(first_or_alt_binder),
        ast::Pattern::Wildcard | ast::Pattern::None | ast::Pattern::Literal { .. } => None,
    }
}

fn cross_family_pattern_diag(
    ctor: CtorPat,
    fix: CtorPat,
    resolved: &Ty,
) -> crate::diagnostic::Diagnostic {
    let payload_note = if ctor == CtorPat::Err {
        " An Option's failure arm carries no error value, so the binder goes away."
    } else if fix == CtorPat::Err {
        " A Result's failure arm carries the error value: `err(e)`."
    } else {
        ""
    };
    super::err(
        format!(
            "pattern `{}` destructures {}, but the subject is `{}`",
            ctor.spelling(), ctor.wants(), resolved.display()
        ),
        format!(
            "Option and Result are separate types: an Option is matched with \
             `some(..)` / `none`, a Result with `ok(..)` / `err(..)`. Write `{}` \
             here.{}",
            fix.spelling(), payload_note
        ),
        "match pattern".to_string(),
    )
    .with_code("E048")
    .with_try(fix.spelling())
}
