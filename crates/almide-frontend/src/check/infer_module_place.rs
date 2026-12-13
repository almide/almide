impl Checker {
    fn module_place(&mut self, target: &Sym, first: Option<&Sym>) -> Option<Sym> {
        if self.env.lookup_var(target.as_str()).is_some() || self.env.top_lets.contains_key(target) {
            return None;
        }
        let module = self.env.import_table.resolve(target.as_str())?;
        let key = sym(&format!("{}.{}", module, first?));
        self.env.top_lets.contains_key(&key).then(|| {
            self.env.import_table.mark_used(target.as_str());
            key
        })
    }

    fn check_module_place_mutable(&mut self, module: &Sym, name: &Sym, key: Sym, shape: String) {
        if self.env.mutable_top_lets.contains(&key) {
            return;
        }
        self.emit(super::err(
            format!("cannot mutate immutable binding '{}.{}'", module, name),
            format!("'{}' is a `let` of module '{}'; declare it `var {} = ...` there to write it", name, module, name),
            shape,
        ).with_code("E009").with_try(format!("var {} = ...", name)));
    }
}
