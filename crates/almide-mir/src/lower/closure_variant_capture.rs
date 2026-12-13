impl LowerCtx {
    pub(crate) fn variant_capture_name(&self, ty: &Ty) -> Option<String> {
        if !matches!(ty, Ty::Named(_, args) if args.is_empty()) {
            return None;
        }
        self.custom_variant_type_name(ty)
    }
}
