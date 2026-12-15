impl LowerCtx {
    fn runtime_eq_call_name(ty: &Ty) -> Option<String> {
        let Ty::Named(n, args) = ty else { return None };
        if !crate::lower::owned_tco_slots() || !args.is_empty() {
            return None;
        }
        crate::native_runtime_types::RuntimeType::of(n.as_str())?;
        almide_lang::stdlib_info::runtime_backed_eq_surface(n.as_str())
    }
}
