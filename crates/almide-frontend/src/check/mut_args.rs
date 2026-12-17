use std::collections::HashSet;

use almide_base::intern::sym;
use almide_lang::ast;

use super::{Checker, err};
use crate::types::FnSig;

type Place<'a> = (Vec<String>, &'a ast::Expr);

impl Checker {
    pub(super) fn mut_arg_positions(&self, sig: &FnSig) -> Vec<usize> {
        let Some((named_start, names)) = &self.named_arg_meta else {
            return sig.mut_params.clone();
        };
        sig.mut_params
            .iter()
            .filter_map(|&param| {
                if param < *named_start {
                    return Some(param);
                }
                let (declared, _) = sig.params.get(param)?;
                names.iter().position(|written| written == declared).map(|k| named_start + k)
            })
            .collect()
    }

    pub(super) fn validate_piped_mut_args(&mut self, fn_name: &str, piped: &ast::Expr, args: &[ast::Expr]) {
        let written: Vec<&ast::Expr> = std::iter::once(piped).chain(args).collect();
        self.validate_mut_args(fn_name, &written);
    }

    pub(crate) fn validate_mut_args(&mut self, fn_name: &str, arg_exprs: &[&ast::Expr]) {
        let mut_params = std::mem::take(&mut self.last_mut_params);
        let own_params = std::mem::take(&mut self.last_own_params);
        self.note_arg_modes(arg_exprs, &mut_params, &own_params);
        let mut places: Vec<(Vec<String>, &ast::Expr)> = Vec::new();
        for &idx in &mut_params {
            if idx >= arg_exprs.len() { continue; }
            let arg = arg_exprs[idx];
            match &arg.kind {
                ast::ExprKind::Ident { name, .. } => {
                    self.check_closure_escape(name, format!("{}({}, ...)", fn_name, name));
                    if !self.env.mutable_vars.contains(&sym(name)) {
                        self.emit(err(
                            format!("cannot pass immutable binding '{}' to `mut` parameter of {}()", name, fn_name),
                            self.immutable_mut_arg_hint(name),
                            format!("call to {}()", fn_name),
                        ).with_code("E032"));
                    } else if let Some(place) = place_path(arg) {
                        places.push((place, arg));
                    }
                }
                ast::ExprKind::Member { .. } | ast::ExprKind::TupleIndex { .. } => {
                    match Self::place_root(arg) {
                        Some(root) if self.env.mutable_vars.contains(&sym(root)) => {
                            self.check_closure_escape(root, format!("{}({}..., ...)", fn_name, root));
                            if let Some(place) = place_path(arg) {
                                places.push((place, arg));
                            }
                        }
                        Some(root) => {
                            self.emit(err(
                                format!("cannot mutate a field of immutable binding '{}' via `mut` parameter of {}()", root, fn_name),
                                self.immutable_mut_arg_hint(root),
                                format!("call to {}()", fn_name),
                            ).with_code("E032"));
                        }
                        None => {
                            self.emit(err(
                                format!("cannot pass a temporary expression to `mut` parameter of {}()", fn_name),
                                "Pass a mutable `var` binding (or a field/element of one)",
                                format!("call to {}()", fn_name),
                            ).with_code("E032"));
                        }
                    }
                }
                _ => {
                    self.emit(err(
                        format!("cannot pass a temporary expression to `mut` parameter of {}()", fn_name),
                        "Pass a mutable `var` binding instead",
                        format!("call to {}()", fn_name),
                    ).with_code("E032"));
                }
            }
        }
        self.reject_overlapping_mut_args(fn_name, &places);
    }
    fn immutable_mut_arg_hint(&self, name: &str) -> String {
        if self.env.param_vars.contains(&sym(name)) {
            let ty = self.env.lookup_var(name).map(|t| t.display()).unwrap_or_else(|| "T".to_string());
            format!(
                "'{name}' is a parameter, and parameters are immutable: declare it `mut {name}: {ty}` so the write reaches the caller's value (the caller then passes a `var`), or copy it into a local `var` if the caller must not see the write"
            )
        } else {
            format!(
                "Declare '{name}' with `var` instead of `let` to allow mutation (a helper that writes its caller's value takes it as a `mut` parameter instead)"
            )
        }
    }
    fn place_root(expr: &ast::Expr) -> Option<&str> {
        match &expr.kind {
            ast::ExprKind::Ident { name, .. } => Some(name.as_str()),
            ast::ExprKind::Member { object, .. } | ast::ExprKind::TupleIndex { object, .. } => {
                Self::place_root(object)
            }
            _ => None,
        }
    }

    fn reject_overlapping_mut_args(&mut self, fn_name: &str, places: &[Place]) {
        let mut reported = HashSet::new();
        for (j, (later, arg)) in places.iter().enumerate() {
            let Some((earlier, _)) = places[..j].iter().find(|(earlier, _)| overlaps(earlier, later)) else {
                continue;
            };
            if !reported.insert(later) {
                continue;
            }
            let (message, fix) = overlap_text(fn_name, earlier, later);
            let mut diag = err(
                message,
                format!("Each `mut` parameter is a copy that is written back when {fn_name}() returns, so one write-back would discard what the other wrote. {fix}"),
                format!("call to {fn_name}()"),
            )
            .with_code("E125");
            if let (Some(span), Some(file)) = (arg.span, &self.source_file) {
                diag = diag.at_span(file, span);
            }
            self.emit(diag);
        }
    }
}

fn place_path(expr: &ast::Expr) -> Option<Vec<String>> {
    match &expr.kind {
        ast::ExprKind::Ident { name } => Some(vec![name.to_string()]),
        ast::ExprKind::Member { object, field } => extend_path(object, field.to_string()),
        ast::ExprKind::TupleIndex { object, index } => extend_path(object, index.to_string()),
        _ => None,
    }
}

fn extend_path(object: &ast::Expr, last: String) -> Option<Vec<String>> {
    let mut path = place_path(object)?;
    path.push(last);
    Some(path)
}

fn overlaps(a: &[String], b: &[String]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y)
}

fn overlap_text(fn_name: &str, earlier: &[String], later: &[String]) -> (String, String) {
    let (a, b) = (earlier.join("."), later.join("."));
    if a == b {
        return (
            format!("'{a}' is passed to two `mut` parameters of {fn_name}()"),
            format!("Pass a separate `var` for one of them (`var other = {a}`), or give {fn_name}() one `mut` parameter"),
        );
    }
    let (whole, part) = if earlier.len() < later.len() { (&a, &b) } else { (&b, &a) };
    (
        format!("'{part}' is part of '{whole}', and both are passed to `mut` parameters of {fn_name}()"),
        format!("Pass only '{whole}' and let {fn_name}() write the part through it, or pass a separate `var` for the part"),
    )
}
