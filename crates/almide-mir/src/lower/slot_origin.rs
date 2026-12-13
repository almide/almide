impl LowerCtx {
    pub(crate) fn lower_straight_rebind(&mut self, var: VarId, value: &IrExpr) -> Result<(), LowerError> {
        let before = self.value_of.get(&var).copied();
        self.lower_bind(var, &value.ty, value)?;
        let (Some(old), Some(new)) = (before, self.value_of.get(&var).copied()) else { return Ok(()) };
        if old != new && matches!(value.ty, Ty::Int | Ty::Float) {
            let origin = self.slot_origins.get(&old).copied().unwrap_or(old);
            self.slot_origins.insert(new, origin);
        }
        Ok(())
    }
}
