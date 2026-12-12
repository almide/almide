use crate::types::{Ty, TypeConstructorId};
use super::types::resolve_ty;
use super::Checker;

pub(crate) fn builtin_module_for_type(ty: &Ty) -> Option<&'static str> {
    ty.stdlib_module()
}

pub(crate) fn types_mismatch(expected: &Ty, actual: &Ty) -> bool {
    *expected != Ty::Unknown && *actual != Ty::Unknown
        && !expected.compatible(actual)
}

/// The output and abort builtins — the names a bare call resolves to BEFORE any
/// user declaration (`check_builtin_call` runs first), with what each does.
///
/// The ONE table of these names (#4253). ADR-0022's `@pure` check reads it
/// (the writes and aborts a plain `fn` may make and a `@pure` fn may not), and
/// declaration registration refuses a top-level `fn` / `let` spelled with one
/// of them: the builtin would answer every call to it, so the declaration
/// could only ever be dead code — a redacting `fn println` that never runs.
pub const OUTPUT_ABORT_BUILTINS: &[(&str, &str)] = &[
    ("println", "writes to stdout"),
    ("eprintln", "writes to stderr"),
    ("panic", "aborts the program"),
    ("assert", "aborts the program when it fails"),
    ("assert_eq", "aborts the program when it fails"),
    ("assert_ne", "aborts the program when it fails"),
];

/// Is `name` one of [`OUTPUT_ABORT_BUILTINS`]?
pub fn is_output_abort_builtin(name: &str) -> bool {
    OUTPUT_ABORT_BUILTINS.iter().any(|(b, _)| *b == name)
}

impl Checker {
    pub(super) fn check_builtin_call(&mut self, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        if let Some(ty) = self.check_builtin_output(name, arg_tys) { return Some(ty); }
        if let Some(ty) = self.check_builtin_ctor(name, arg_tys) { return Some(ty); }
        None
    }

    pub(super) fn check_builtin_output(&mut self, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        self.check_builtin_arity(name, arg_tys.len());
        match name {
            "println" | "eprintln" => {
                if let Some(first) = arg_tys.first() {
                    self.constrain(Ty::String, first.clone(), format!("call to {}()", name));
                }
                Some(Ty::Unit)
            }
            "panic" => {
                if let Some(first) = arg_tys.first() {
                    self.constrain(Ty::String, first.clone(), "call to panic()".to_string());
                }
                Some(Ty::Never)
            }
            "assert" => {
                if let Some(cond) = arg_tys.first() {
                    self.constrain(Ty::Bool, cond.clone(), "call to assert()".to_string());
                }
                if let Some(msg) = arg_tys.get(1) {
                    self.constrain(Ty::String, msg.clone(), "call to assert()".to_string());
                }
                Some(Ty::Unit)
            }
            "assert_eq" | "assert_ne" => {
                if arg_tys.len() >= 2 {
                    self.constrain(arg_tys[0].clone(), arg_tys[1].clone(), format!("call to {}()", name));
                }
                Some(Ty::Unit)
            }
            _ => return None,
        }
    }

    pub(super) fn strip_builtin_effect_args(&mut self, name: &str, args: &[almide_lang::ast::Expr], arg_tys: &mut [Ty]) {
        if !(self.implicit_prop_reportable() || self.env.in_test_block) {
            return;
        }
        let peer_pair = match name {
            "println" | "eprintln" | "panic" | "assert" => false,
            "assert_eq" | "assert_ne" => true,
            _ => return,
        };
        let resolved: Vec<Ty> = arg_tys.iter().map(|t| resolve_ty(t, &self.uf)).collect();
        for (i, (arg, ty)) in args.iter().zip(arg_tys.iter_mut()).enumerate() {
            if !matches!(arg.kind, almide_lang::ast::ExprKind::Call { .. }) {
                continue;
            }
            let Some(ok) = resolved[i].result_ok_ty() else { continue };
            if peer_pair {
                if i > 1 {
                    continue;
                }
                let peer = &resolved[1 - i];
                if peer.is_result() || matches!(peer, Ty::TypeVar(_) | Ty::Unknown) {
                    continue;
                }
            }
            let mechanical = self.env.lambda_depth == 0;
            self.deferred_implicit_prop_checks.push((ty.clone(), arg.span, "of this builtin argument", mechanical, false));
            *ty = ok;
        }
    }

    fn check_builtin_arity(&mut self, name: &str, got: usize) {
        let (allowed, spelled, hint): (&[usize], &str, &str) = match name {
            "println" | "eprintln" | "panic" => (&[1], "1", "Pass one String; build it with `${…}` interpolation or `+`"),
            "assert" => (&[1, 2], "1 or 2", "`assert(cond)` or `assert(cond, message)`"),
            "assert_eq" | "assert_ne" => (&[2], "2", "Compare two values; a failure already reports both sides and the line. For a custom message use `assert(a == b, message)`"),
            _ => return,
        };
        if allowed.contains(&got) {
            return;
        }
        self.emit(
            super::err(
                format!("{name}() expects {spelled} argument(s) but got {got}"),
                hint,
                format!("call to {name}()"),
            )
            .with_code("E004"),
        );
    }

    pub(super) fn check_builtin_ctor(&mut self, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        if let Some(ty) = self.check_builtin_result_ctor(name, arg_tys) { return Some(ty); }
        if let Some(ty) = self.check_builtin_option_ctor(name, arg_tys) { return Some(ty); }
        None
    }

    pub(super) fn check_builtin_result_ctor(&mut self, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        match name {
            "ok" => {
                let ok_ty = arg_tys.first().cloned().unwrap_or(Ty::Unit);
                let err_ty = match &self.env.current_ret {
                    Some(Ty::Applied(TypeConstructorId::Result, args)) if args.len() == 2 => args[1].clone(),
                    _ => Ty::String,
                };
                Some(Ty::result(ok_ty, err_ty))
            }
            "err" => {
                let err_ty = arg_tys.first().cloned().unwrap_or(Ty::String);
                let ok_ty = match &self.env.current_ret {
                    Some(Ty::Applied(TypeConstructorId::Result, args)) if args.len() == 2 => args[0].clone(),
                    _ => Ty::Unit,
                };
                Some(Ty::result(ok_ty, err_ty))
            }
            _ => return None,
        }
    }

    pub(super) fn check_builtin_option_ctor(&mut self, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        match name {
            "some" => Some(Ty::option(arg_tys.first().cloned().unwrap_or_else(|| self.fresh_var()))),
            "unwrap_or" if arg_tys.len() >= 2 => {
                let concrete = resolve_ty(&arg_tys[0], &self.uf);
                Some(match &concrete {
                    Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => args[0].clone(),
                    Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
                    _ => arg_tys[1].clone(),
                })
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_module_list() { assert_eq!(builtin_module_for_type(&Ty::list(Ty::Int)), Some("list")); }
    #[test]
    fn builtin_module_string() { assert_eq!(builtin_module_for_type(&Ty::String), Some("string")); }
    #[test]
    fn builtin_module_int() { assert_eq!(builtin_module_for_type(&Ty::Int), Some("int")); }
    #[test]
    fn builtin_module_float() { assert_eq!(builtin_module_for_type(&Ty::Float), Some("float")); }
    #[test]
    fn builtin_module_map() { assert_eq!(builtin_module_for_type(&Ty::map_of(Ty::String, Ty::Int)), Some("map")); }
    #[test]
    fn builtin_module_result() { assert_eq!(builtin_module_for_type(&Ty::result(Ty::Int, Ty::String)), Some("result")); }
    #[test]
    fn builtin_module_option() { assert_eq!(builtin_module_for_type(&Ty::option(Ty::Int)), Some("option")); }
    #[test]
    fn builtin_module_none() { assert_eq!(builtin_module_for_type(&Ty::Bool), None); }

    #[test]
    fn the_builtin_table_is_the_set_the_call_check_answers() {
        let mut c = Checker::from_env(crate::types::TypeEnv::new());
        for (name, _) in OUTPUT_ABORT_BUILTINS {
            assert!(c.check_builtin_output(name, &[]).is_some(), "{name} is in the table but not answered");
        }
        for other in ["print", "to_string", "len", "debug", "assert_some"] {
            assert!(c.check_builtin_output(other, &[]).is_none(), "{other} is answered but not in the table");
        }
    }

    #[test]
    fn mismatch_same_type() { assert!(!types_mismatch(&Ty::Int, &Ty::Int)); }
    #[test]
    fn mismatch_different_types() { assert!(types_mismatch(&Ty::Int, &Ty::String)); }
    #[test]
    fn mismatch_unknown_permissive() {
        assert!(!types_mismatch(&Ty::Unknown, &Ty::Int));
        assert!(!types_mismatch(&Ty::Int, &Ty::Unknown));
    }
}
