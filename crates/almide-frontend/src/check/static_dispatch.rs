use almide_lang::ast;
use almide_lang::ast::ExprKind;
use almide_base::intern::{sym, Sym};
use crate::types::{Ty, TypeConstructorId};
use super::types::resolve_ty;
use super::Checker;

fn unwrap_fn_return(fn_ty: &Ty) -> Option<Ty> {
    if let Ty::Fn { ret, .. } = fn_ty {
        Some(match ret.as_ref() {
            Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
            other => other.clone(),
        })
    } else {
        None
    }
}

fn unwrap_list_fn_result_ty(list_ty: &Ty) -> Ty {
    match list_ty {
        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
            match &args[0] {
                Ty::Fn { ret, .. } => match ret.as_ref() {
                    r @ Ty::Applied(TypeConstructorId::Result, _) => r.clone(),
                    other => Ty::result(other.clone(), Ty::String),
                },
                _ => Ty::Unknown,
            }
        }
        _ => Ty::Unknown,
    }
}

fn unwrap_list_fn_return(list_ty: &Ty) -> Ty {
    match list_ty {
        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
            unwrap_fn_return(&args[0]).unwrap_or(Ty::Unknown)
        }
        _ => Ty::Unknown,
    }
}

impl Checker {
    pub(super) fn resolve_static_member(&mut self, object: &ast::Expr, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        if let Some(ty) = self.resolve_dot_chain_submodule(object, field, arg_tys) {
            return Some(ty);
        }
        if let Some(ty) = self.resolve_cross_module_convention(object, field, arg_tys) {
            return Some(ty);
        }
        if let ExprKind::Ident { name, .. } = &object.kind {
            if let Some(ty) = self.resolve_module_call_member(name.as_str(), field, arg_tys) {
                return Some(ty);
            }
        }
        if let ExprKind::TypeName { name: type_name, .. } = &object.kind {
            if let Some(ty) = self.check_typevar_static_requirement(*type_name, field, arg_tys) {
                return Some(ty);
            }
        }
        if let ExprKind::TypeName { name: type_name, .. } = &object.kind {
            let key = format!("{}.{}", type_name, field);
            if self.env.functions.contains_key(&sym(&key)) {
                return Some(self.check_named_call(&key, arg_tys));
            }
        }
        None
    }

    fn check_typevar_static_requirement(&mut self, tv: Sym, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        let protos = self.env.generic_protocol_bounds.get(&tv).cloned()?;
        let self_ty = Ty::TypeVar(tv);
        let sig = protos.iter()
            .filter_map(|p| self.env.protocols.get(p))
            .find_map(|p| p.methods.iter().find(|m| m.name.as_str() == field).cloned())?;
        if sig.params.len() != arg_tys.len() {
            self.emit(super::err(
                format!("{}.{}() expects {} argument(s) but got {}", tv, field, sig.params.len(), arg_tys.len()),
                "Check the number of arguments", format!("call to {}.{}()", tv, field)).with_code("E004"));
        }
        for ((pname, pty), aty) in sig.params.iter().zip(arg_tys.iter()) {
            let expected = self.substitute_self_in_ty(pty, &self_ty);
            self.constrain(expected, aty.clone(), format!("argument '{}' of {}.{}", pname, tv, field));
        }
        Some(self.substitute_self_in_ty(&sig.ret, &self_ty))
    }

    fn resolve_dot_chain_submodule(&mut self, object: &ast::Expr, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        let dotted = self.resolve_dotted_module(&object.kind)?;
        let key = format!("{}.{}", dotted, field);
        if !self.env.functions.contains_key(&sym(&key)) {
            return None;
        }
        let last_seg = dotted.rsplit('.').next().unwrap_or(&dotted);
        self.emit(super::err(
            "dot-chain submodule access is no longer supported".to_string(),
            format!("Add `import {}` and call `{}.{}()` instead", dotted, last_seg, field),
            format!("call to {}.{}", dotted, field),
        ));
        Some(self.check_named_call(&key, arg_tys))
    }

    fn resolve_cross_module_convention(&mut self, object: &ast::Expr, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        let ExprKind::Member { object: inner, field: type_name } = &object.kind else { return None };
        let ExprKind::Ident { name: module, .. } = &inner.kind else { return None };
        self.env.import_table.resolve(module)?;
        let key = format!("{}.{}", type_name, field);
        if !self.env.functions.contains_key(&sym(&key)) {
            return None;
        }
        self.env.import_table.mark_used(module);
        Some(self.check_named_call(&key, arg_tys))
    }

    fn resolve_module_call_member(&mut self, module: &str, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        if module == "fan" {
            return self.resolve_fan_call(field, arg_tys);
        }
        if module == "compute" || module == "duration" {
            if field == "compare" {
                return Some(self.resolve_time_compare(module, arg_tys));
            }
            return Some(self.resolve_time_ctor(module, field, arg_tys));
        }
        if field == "encode" && arg_tys.len() == 1
            && self.env.import_table.resolves_to_stdlib(module, "json")
        {
            let arg_concrete = resolve_ty(&arg_tys[0], &self.uf);
            if self.has_codec_encode(&arg_concrete) {
                self.env.import_table.mark_used(module);
                return Some(Ty::String);
            }
            if self.reject_secret_encode(&arg_concrete) {
                self.env.import_table.mark_used(module);
                return Some(Ty::String);
            }
        }
        self.resolve_module_member(module, field, arg_tys)
    }

    fn resolve_time_ctor(&mut self, module: &str, field: &str, arg_tys: &[Ty]) -> Ty {
        let ty_name = almide_lang::time_units::clock_type_of_module(module)
            .expect("resolve_time_ctor called for a non-clock module");
        if almide_lang::time_units::unit_factor(field).is_none() {
            self.emit(super::err(
                format!("unknown unit '{}.{}'", module, field),
                almide_lang::time_units::unit_set_hint(module),
                format!("call to {}.{}()", module, field)));
            return Ty::Named(sym(ty_name), Default::default());
        }
        if arg_tys.len() != 1 {
            self.emit(super::err(
                format!("{}.{}() expects 1 argument but got {}", module, field, arg_tys.len()),
                format!("Usage: {}.{}(100)", module, field),
                format!("call to {}.{}()", module, field)));
            return Ty::Named(sym(ty_name), Default::default());
        }
        self.constrain(arg_tys[0].clone(), Ty::Int, "time constructor argument");
        Ty::Named(sym(ty_name), Default::default())
    }

    fn resolve_time_compare(&mut self, module: &str, arg_tys: &[Ty]) -> Ty {
        let ty_name = almide_lang::time_units::clock_type_of_module(module)
            .expect("resolve_time_compare called for a non-clock module");
        if arg_tys.len() != 2 {
            self.emit(super::err(
                format!("{}.compare() expects 2 arguments but got {}", module, arg_tys.len()),
                format!("Usage: {}.compare(a, b)", module),
                format!("call to {}.compare()", module)));
            return Ty::Int;
        }
        for a in arg_tys {
            self.constrain(Ty::Named(sym(ty_name), Default::default()), a.clone(), "clock compare argument");
        }
        Ty::Int
    }

    fn resolve_fan_call(&mut self, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        if !self.env.can_call_effect {
            self.emit(super::err(
                format!("fan.{}() can only be used inside an effect fn", field),
                "Mark the enclosing function as `effect fn`",
                format!("call to fan.{}()", field)));
        }
        if let Some(ty) = self.resolve_fan_mapping(field, arg_tys) { return Some(ty); }
        if let Some(ty) = self.resolve_fan_collecting(field, arg_tys) { return Some(ty); }
        self.emit(super::err(
            format!("unknown function 'fan.{}'", field),
            "Available: the mappers fan.map(xs, f) / fan.settle(xs, f) / fan.min(clock, xs, f), and the block heads fan.settle / fan.min(clock) / fan.bounded / fan.timeout",
            format!("call to fan.{}()", field)));
        Some(Ty::Unknown)
    }

    fn resolve_fan_mapping(&mut self, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        match field {
            "map" => {
                if arg_tys.len() != 2 {
                    self.emit(super::err(
                        format!("fan.map() expects 2 arguments but got {}", arg_tys.len()),
                        "Usage: fan.map(list, fn(item) => result)",
                        "call to fan.map()".to_string()));
                    return Some(Ty::Unknown);
                }
                let list_ty = self.opened(&arg_tys[0]);
                let elem_ty = match &list_ty {
                    Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => args[0].clone(),
                    _ => Ty::Unknown,
                };
                if let Ty::Fn { ret, .. } = resolve_ty(&arg_tys[1], &self.uf) {
                    let cb_ret = resolve_ty(&ret, &self.uf);
                    let concrete_non_result = !cb_ret.is_result()
                        && !matches!(cb_ret, Ty::Unknown | Ty::TypeVar(_));
                    if concrete_non_result {
                        self.emit(super::err(
                            format!(
                                "fan.map callback must return Result but returns {}",
                                cb_ret.display()
                            ),
                            "Wrap the value: `(x) => ok(x * 10)` — fan.map mappers are \
                             effectful by contract (race/any/settle thunks auto-wrap, \
                             map mappers do not)",
                            "fan.map callback".to_string()));
                        return Some(Ty::Unknown);
                    }
                }
                let result_elem = self.fresh_var();
                self.constrain(arg_tys[1].clone(),
                    almide_lang::types::fan::map_callback(elem_ty, result_elem.clone()),
                    "fan.map callback");
                Some(almide_lang::types::fan::map_result(super::types::resolve_ty_keeping_records(&result_elem, &self.uf)))
            }
            "race" => {
                let (message, hint) = almide_lang::parser::renamed_fan_head_text("race");
                self.emit(super::err(message, hint, "call to fan.race()".to_string()).with_code("E027"));
                Some(Ty::Unknown)
            }
            _ => return None,
        }
    }

    fn resolve_fan_collecting(&mut self, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        match field {
            "__any_block" => {
                let list_ty = self.opened(&arg_tys[0]);
                Some(Ty::result(unwrap_list_fn_return(&list_ty), Ty::String))
            }
            "__settle_block" => {
                let list_ty = self.opened(&arg_tys[0]);
                Some(Ty::list(unwrap_list_fn_result_ty(&list_ty)))
            }
            "any" | "first_ok" => {
                let (message, hint) = almide_lang::parser::renamed_fan_head_text("any");
                self.emit(super::err(message, hint, format!("call to fan.{field}()")).with_code("E027"));
                Some(Ty::Unknown)
            }
            "settle" => {
                if arg_tys.len() == 1 {
                    self.emit(super::err(
                        "fan.settle changed signature: the thunk-list form was removed; settle is now a block head",
                        "New form: `fan.settle { a(), b() }` — collects every result in \
                         source order. A dynamic list settles via `fan.settle(xs, f)` \
                         (every element's Result, Errs captured).",
                        "call to fan.settle()".to_string()).with_code("E027"));
                    return Some(Ty::Unknown);
                }
                if arg_tys.len() == 2 {
                    let list_ty = self.opened(&arg_tys[0]);
                    let elem_ty = match &list_ty {
                        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => args[0].clone(),
                        _ => Ty::Unknown,
                    };
                    let result_elem = self.fresh_var();
                    let callback_ret = Ty::result(result_elem.clone(), Ty::String);
                    self.constrain(arg_tys[1].clone(),
                        Ty::Fn { is_effect: true, params: vec![elem_ty], ret: Box::new(callback_ret.clone()) },
                        "fan.settle callback");
                    return Some(Ty::list(Ty::result(
                        super::types::resolve_ty_keeping_records(&result_elem, &self.uf),
                        Ty::String,
                    )));
                }
                self.emit(super::err(
                    format!("fan.settle() expects a block but got {} arguments", arg_tys.len()),
                    "Usage: fan.settle { a(), b() }",
                    "call to fan.settle()".to_string()));
                Some(Ty::Unknown)
            }
            "timeout" => {
                self.emit(super::err(
                    "fan.timeout changed signature: it is now a block head with a Duration deadline",
                    "New form: `fan.timeout(duration.ms(5000)) { work(x) }` — the deadline \
                     is checked cooperatively at charge sites (never mid-operation), and \
                     the verdict is host-relative (record/replay reproduces it)",
                    "call to fan.timeout()".to_string()).with_code("E027"));
                Some(Ty::Unknown)
            }
            _ => return None,
        }
    }

    fn resolve_module_member(&mut self, module: &str, field: &str, arg_tys: &[Ty]) -> Option<Ty> {
        let m = self.env.import_table.resolve(module).map(|s| {
            self.env.import_table.mark_used(module);
            s.to_string()
        })?;
        if let Some((type_name, case)) = self.env.lookup_ctor_owned(&sym(field), &m) {
            if let Some(qualified) = self.env.module_type_key(&m, type_name.as_str()) {
                return Some(self.check_positional_ctor_call(field, &case, arg_tys, &qualified, sym(&qualified)));
            }
        }
        let key = format!("{}.{}", m, field);
        self.check_fn_visibility(&m, field, &key);
        let type_args = self.member_call_type_args.take();
        Some(self.check_named_call_with_type_args(&key, arg_tys, type_args.as_deref()))
    }

    pub(super) fn resolve_dotted_module(&self, kind: &ExprKind) -> Option<String> {
        match kind {
            ExprKind::Member { object, field, .. } => {
                if let ExprKind::Ident { name: root, .. } = &object.kind {
                    let resolved_root = self.env.import_table.resolve(root)
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| root.to_string());
                    let candidate = format!("{}.{}", resolved_root, field);
                    if self.env.import_table.accessible.contains(&sym(&candidate)) {
                        return Some(candidate);
                    }
                    let prefix = format!("{}.", candidate);
                    if self.env.import_table.accessible.iter().any(|m| m.as_str().starts_with(&prefix)) {
                        return Some(candidate);
                    }
                }
                if let Some(parent) = self.resolve_dotted_module(&object.kind) {
                    let candidate = format!("{}.{}", parent, field);
                    if self.env.import_table.accessible.contains(&sym(&candidate)) {
                        return Some(candidate);
                    }
                    let prefix = format!("{}.", candidate);
                    if self.env.import_table.accessible.iter().any(|m| m.as_str().starts_with(&prefix)) {
                        return Some(candidate);
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub(crate) fn reject_secret_encode(&mut self, ty: &Ty) -> bool {
        let Ty::Named(name, _) = ty else { return false };
        let Some(shape) = self.env.types.get(name).cloned() else { return false };
        if !crate::secret_type::holds_secret(&self.env, &shape) {
            return false;
        }
        let bare = name.as_str().rsplit('.').next().unwrap_or(name.as_str()).to_string();
        self.emit(super::err(
            format!("type '{}' holds a Secret, so the Codec derive does not derive '{}.encode'", bare, bare),
            "A Secret is decoded, never written out. Build the Value by hand and reveal the field you mean to send: `value.object([(\"user\", value.string(x.user)), (\"password\", value.string(secret.reveal(x.password)))])`".to_string(),
            format!("{}.encode", bare),
        ).with_code("E023"));
        true
    }

    fn has_codec_encode(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named(name, _) => crate::canonicalize::registration::convention_fn_key(&self.env, &name.to_string(), "encode").is_some(),
            Ty::Record { .. } | Ty::Variant { .. } => {
                self.env.types.iter().any(|(name, t)| t == ty && self.env.functions.contains_key(&sym(&format!("{}.encode", name))))
            }
            _ => false,
        }
    }

}
