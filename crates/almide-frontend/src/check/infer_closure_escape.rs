impl Checker {
    pub(crate) fn check_closure_escape(&mut self, name: &str, shape: String) {
        let name = sym(name);
        if !self.env.mutable_vars.contains(&name) || self.env.can_call_effect {
            return;
        }
        use crate::type_env::MutableDecl;
        let refused = match self.env.mutable_decl.get(&name).copied() {
            Some(MutableDecl::Local { lambda_depth }) => self.env.lambda_depth > lambda_depth,
            Some(MutableDecl::TopLevel) | Some(MutableDecl::Param) => false,
            None => self.env.lambda_depth > 0,
        };
        if refused {
            self.emit(super::err(
                format!("mutable variable '{}' is mutated inside a closure in a pure function — use effect fn instead", name),
                "Move the mutation out of the closure, or mark the enclosing function as `effect fn`",
                shape).with_code("E011"));
        }
    }
}
