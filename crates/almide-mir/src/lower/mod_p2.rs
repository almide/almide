thread_local! {
    pub(crate) static NEVER_ERR_LIFTED_FNS: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());

    pub(crate) static AUTO_WRAP_ABI_FNS: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());

    pub(crate) static EAGER_ABORT_GLOBALS: std::cell::RefCell<std::collections::HashSet<almide_ir::VarId>> =
        std::cell::RefCell::new(std::collections::HashSet::new());

    pub(crate) static MUT_PARAM_FNS: std::cell::RefCell<std::collections::HashMap<String, Vec<bool>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());

    pub(crate) static DECLARED_OPTION_EFFECT_FNS: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    pub(crate) static DECLARED_OPTION_FNS: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());

    pub(crate) static MUTABLE_GLOBAL_VARS: std::cell::RefCell<std::collections::HashMap<u32, (u32, Ty)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(crate) fn is_mutable_global(var: almide_ir::VarId) -> bool {
    MUTABLE_GLOBAL_VARS.with(|s| s.borrow().contains_key(&var.0))
}

pub(crate) const LIST_CONCAT: &str = "__list_concat";
pub(crate) const LIST_CONCAT_RC: &str = "__list_concat_rc";

pub(crate) fn mutable_global_slot_count() -> u32 {
    MUTABLE_GLOBAL_VARS.with(|s| s.borrow().values().map(|(i, _)| i + 1).max().unwrap_or(0))
}

pub(crate) fn mutable_global_slot_types() -> std::collections::BTreeMap<u32, Ty> {
    MUTABLE_GLOBAL_VARS.with(|s| s.borrow().values().map(|(i, t)| (*i, t.clone())).collect())
}

pub(crate) fn mutable_globals_hold_no_closure() -> bool {
    fn plain(t: &Ty) -> bool {
        match t {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::UserDefined(_), _) => false,
            Ty::Applied(_, args) | Ty::Tuple(args) => args.iter().all(plain),
            Ty::Record { fields } => fields.iter().all(|(_, f)| plain(f)),
            Ty::Fn { .. } | Ty::Named(..) | Ty::OpenRecord { .. } | Ty::Variant { .. } | Ty::Union(_)
            | Ty::TypeVar(_) | Ty::Unknown => false,
            _ => true,
        }
    }
    MUTABLE_GLOBAL_VARS.with(|s| s.borrow().values().all(|(_, t)| plain(t)))
}

pub(crate) fn mutable_global_info(var: almide_ir::VarId) -> Option<(u32, Ty)> {
    MUTABLE_GLOBAL_VARS.with(|s| s.borrow().get(&var.0).cloned())
}

pub(crate) fn lambda_body_propagates(body: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Find {
        found: bool,
    }
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.found || matches!(e.kind, IrExprKind::Lambda { .. }) {
                return;
            }
            if matches!(e.kind, IrExprKind::Unwrap { .. }) {
                self.found = true;
                return;
            }
            walk_expr(self, e);
        }
    }
    let mut f = Find { found: false };
    f.visit_expr(body);
    f.found
}

pub(crate) fn lambda_call_inlines(body: &IrExpr) -> bool {
    !lambda_body_propagates(body)
}

fn consumed_propagating_fan_map_callback(e: &IrExpr) -> Option<&IrExpr> {
    let (IrExprKind::Try { expr: inner } | IrExprKind::Unwrap { expr: inner }) = &e.kind else {
        return None;
    };
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &inner.kind
    else {
        return None;
    };
    if module.as_str() != "fan" || func.as_str() != "map" {
        return None;
    }
    let callback = args.get(1)?;
    let IrExprKind::Lambda { body, .. } = &callback.kind else { return None };
    lambda_body_propagates(body).then_some(callback)
}

pub(crate) fn wall_parts_read_past_a_write(body: &IrExpr, params: &[almide_ir::IrParam]) -> Result<(), LowerError> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    fn root(e: &IrExpr) -> Option<VarId> {
        match &e.kind {
            IrExprKind::Var { id } => Some(*id),
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } | IrExprKind::IndexAccess { object, .. } => {
                root(object)
            }
            _ => None,
        }
    }
    struct Reads<'a>(&'a std::collections::HashSet<VarId>, bool);
    impl IrVisitor for Reads<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.1 |= matches!(&e.kind, IrExprKind::Var { id } if self.0.contains(id)) && is_heap_ty(&e.ty);
            walk_expr(self, e);
        }
    }
    struct Find<'a> {
        params: &'a [almide_ir::IrParam],
        hit: Option<Option<almide_ir::Span>>,
    }
    impl IrVisitor for Find<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            let matched = match &e.kind {
                IrExprKind::Match { subject, arms } if !matches!(subject.kind, IrExprKind::Var { .. }) => {
                    root(subject).map(|v| (v, arms))
                }
                _ => None,
            };
            if let Some((v, arms)) = matched.filter(|(v, _)| !self.params.iter().any(|p| p.var == *v)) {
                for arm in arms {
                    let mut written = std::collections::HashSet::new();
                    almide_ir::collect_assigned_vars(&arm.body, &mut written);
                    if !written.contains(&v.0) {
                        continue;
                    }
                    let mut bound = std::collections::HashSet::new();
                    almide_ir::free_vars::collect_pattern_bindings(&arm.pattern, &mut bound);
                    let mut reads = Reads(&bound, false);
                    reads.visit_expr(&arm.body);
                    if reads.1 {
                        self.hit = Some(e.span);
                    }
                }
            }
            walk_expr(self, e);
        }
    }
    let mut f = Find { params, hit: None };
    f.visit_expr(body);
    match f.hit {
        None => Ok(()),
        Some(span) => Err(LowerError::at(
            span,
            "a match arm that writes the variable it matched and reads a part its pattern took is not lowered by \
             the incumbent leg (the native and structural legs serve it)",
        )),
    }
}

pub(crate) fn wall_fan_map_propagating_callbacks(body: &IrExpr) -> Result<(), LowerError> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Find {
        hit: Option<Option<almide_ir::Span>>,
    }
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.hit.is_some() {
                return;
            }
            if let Some(callback) = consumed_propagating_fan_map_callback(e) {
                self.hit = Some(callback.span);
                return;
            }
            walk_expr(self, e);
        }
    }
    let mut f = Find { hit: None };
    f.visit_expr(body);
    match f.hit {
        None => Ok(()),
        Some(span) => Err(LowerError::at(
            span,
            "fan.map consumed by `!` with a propagating (!) callback body is not lowered by \
             the incumbent leg (the structural leg serves it)",
        )),
    }
}

pub(crate) fn is_unstripped_declared_option_call(e: &IrExpr) -> bool {
    is_result_ty(&e.ty)
        && matches!(&e.kind, IrExprKind::Call { target: CallTarget::Named { name }, .. }
            if DECLARED_OPTION_EFFECT_FNS.with(|s| s.borrow().contains(name.as_str())))
}


/// Derive the effect-fn ABI facts of `program` ([`almide_ir::effect_abi`]),
/// settle every call site of a never-err lifted fn against its raw return, and
/// install the facts for the lowering of the program's functions (#3058). The
/// shared desugar chain runs this on every product path and in the corpus
/// classifier, just before the continuation lift (which lowers fns).
pub fn settle_effect_abi(program: &mut almide_ir::IrProgram) {
    let facts = almide_ir::effect_abi::effect_abi_facts(program);
    almide_ir::effect_abi::settle_never_err_calls(program, &facts);
    install(facts);
    install_mutable_globals(program);
}

#[cfg(test)]
pub(crate) struct AbiFactsScope(
    almide_ir::effect_abi::EffectAbiFacts,
    std::collections::HashMap<u32, (u32, Ty)>,
);

#[cfg(test)]
impl AbiFactsScope {
    pub(crate) fn save() -> Self {
        let facts = almide_ir::effect_abi::EffectAbiFacts {
            never_err_lifted: NEVER_ERR_LIFTED_FNS.with(|s| s.borrow().clone()),
            auto_wrap: AUTO_WRAP_ABI_FNS.with(|s| s.borrow().clone()),
            declared_option: DECLARED_OPTION_FNS.with(|s| s.borrow().clone()),
            declared_option_effect: DECLARED_OPTION_EFFECT_FNS.with(|s| s.borrow().clone()),
            mut_params: MUT_PARAM_FNS.with(|s| s.borrow().clone()),
        };
        AbiFactsScope(facts, MUTABLE_GLOBAL_VARS.with(|s| s.borrow().clone()))
    }
}

#[cfg(test)]
impl Drop for AbiFactsScope {
    fn drop(&mut self) {
        install(std::mem::take(&mut self.0));
        let slots = std::mem::take(&mut self.1);
        MUTABLE_GLOBAL_VARS.with(|s| *s.borrow_mut() = slots);
    }
}

pub(crate) fn is_never_err_lifted(name: &str) -> bool {
    NEVER_ERR_LIFTED_FNS.with(|s| s.borrow().contains(name))
}

/// Re-install the facts of `program` (after a pass added fns).
pub fn install_effect_abi_facts(program: &almide_ir::IrProgram) {
    install(almide_ir::effect_abi::effect_abi_facts(program));
    install_mutable_globals(program);
}

fn install_mutable_globals(program: &almide_ir::IrProgram) {
    let mut entry: Vec<_> = program.top_lets.iter().filter(|tl| tl.mutable).collect();
    entry.sort_by_key(|tl| tl.var.0);
    let mut slots: std::collections::HashMap<u32, (u32, Ty)> =
        entry.iter().enumerate().map(|(i, tl)| (tl.var.0, (i as u32, tl.ty.clone()))).collect();
    let mut next = entry.len() as u32;
    let mut by_name: std::collections::HashMap<(String, String), Option<(u32, Ty)>> =
        std::collections::HashMap::new();
    for m in &program.modules {
        let origin = crate::lower::crossmod_toplets::origin_key(m);
        let mut vars: Vec<_> = m.top_lets.iter().filter(|tl| tl.mutable).collect();
        vars.sort_by_key(|tl| tl.var.0);
        for tl in vars {
            let Some(info) = m.var_table.entries.get(tl.var.0 as usize) else { continue };
            let key = (origin.clone(), info.name.as_str().to_string());
            by_name.entry(key).and_modify(|e| *e = None).or_insert(Some((next, tl.ty.clone())));
            next += 1;
        }
    }
    for (i, info) in program.var_table.entries.iter().enumerate() {
        let Some(origin) = info.module_origin.as_deref() else { continue };
        if let Some(Some(slot)) = by_name.get(&(origin.to_string(), info.name.as_str().to_string())) {
            slots.entry(i as u32).or_insert_with(|| slot.clone());
        }
    }
    MUTABLE_GLOBAL_VARS.with(|s| *s.borrow_mut() = slots);
}

fn install(facts: almide_ir::effect_abi::EffectAbiFacts) {
    NEVER_ERR_LIFTED_FNS.with(|s| *s.borrow_mut() = facts.never_err_lifted);
    AUTO_WRAP_ABI_FNS.with(|s| *s.borrow_mut() = facts.auto_wrap);
    DECLARED_OPTION_FNS.with(|s| *s.borrow_mut() = facts.declared_option);
    DECLARED_OPTION_EFFECT_FNS.with(|s| *s.borrow_mut() = facts.declared_option_effect);
    MUT_PARAM_FNS.with(|s| *s.borrow_mut() = facts.mut_params);
}
