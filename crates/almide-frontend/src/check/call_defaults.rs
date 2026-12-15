use std::collections::HashMap;

use almide_base::intern::{Sym, sym};
use almide_lang::ast::{self, ExprKind};

use super::Checker;

impl Checker {
    pub(crate) fn fill_cross_module_defaults(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        named_args: &mut Vec<(Sym, ast::Expr)>,
    ) {
        let ExprKind::Member { object, field, .. } = &callee.kind else { return };
        let ExprKind::Ident { name: alias, .. } = &object.kind else { return };
        if self.env.lookup_var(alias).is_some() {
            return;
        }
        let Some(module) = self.env.import_table.resolve(alias.as_str()) else { return };
        if almide_lang::stdlib_info::is_bundled_module(module.as_str()) {
            return;
        }
        let key = sym(&format!("{}.{}", module, field));
        let Some(defaults) = self.env.fn_defaults.get(&key).cloned() else { return };
        let Some(sig) = self.env.functions.get(&key).cloned() else { return };
        let params: Vec<Sym> = sig.params.iter().map(|(n, _)| sym(&n.to_string())).collect();
        if args.len() > params.len() {
            return;
        }
        let mut given: HashMap<Sym, ast::Expr> = args.iter().zip(&params).map(|(a, p)| (*p, a.clone())).collect();
        given.extend(named_args.iter().map(|(n, e)| (*n, e.clone())));
        for (j, param) in params.iter().enumerate().skip(args.len()) {
            if named_args.iter().any(|(n, _)| n == param) {
                continue;
            }
            let Some(Some(default)) = defaults.get(j) else { continue };
            let mut filled = default.clone();
            crate::lower::qualify_callee_module_idents(&mut filled, module, &self.env);
            crate::lower::substitute_call_params(&mut filled, &given);
            self.renumber_synthesized(&mut filled);
            given.insert(*param, filled.clone());
            named_args.push((*param, filled));
        }
        named_args.sort_by_key(|(n, _)| params.iter().position(|p| p == n).unwrap_or(usize::MAX));
    }

    pub(crate) fn fill_cross_module_field_defaults(&mut self, n: &Sym, fields: &mut Vec<ast::FieldInit>) {
        let Some(key) = self.record_literal_defaults_key(n) else { return };
        let Some((module, defaults)) = self.env.field_default_exprs.get(&key).cloned() else { return };
        if self.current_module_prefix.as_deref() == Some(module.as_str()) {
            return;
        }
        for (field, default) in defaults {
            if fields.iter().any(|f| f.name == field) {
                continue;
            }
            let mut filled = default;
            crate::lower::qualify_callee_module_idents(&mut filled, module, &self.env);
            self.renumber_synthesized(&mut filled);
            fields.push(ast::FieldInit { name: field, value: filled });
        }
    }

    fn record_literal_defaults_key(&self, n: &Sym) -> Option<Sym> {
        let ctor_sym = n.rsplit_once('.').map(|(_, b)| sym(b)).unwrap_or(*n);
        if let Some((type_name, _)) = self.env.lookup_ctor_written(n.as_str(), self.current_module_prefix.as_deref()) {
            let ty = self.record_case_type_name(n, type_name);
            return Some(sym(&format!("{}.{}", ty, ctor_sym)));
        }
        Some(self.record_type_canon(n))
    }

    fn renumber_synthesized(&mut self, expr: &mut ast::Expr) {
        let mut next = self.next_synth_expr_id;
        ast::visit_expr_mut(expr, &mut |e| {
            e.id = ast::ExprId(next);
            next += 1;
        });
        self.next_synth_expr_id = next;
    }
}
