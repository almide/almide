use std::collections::HashSet;

use almide_base::intern::sym;
use almide_lang::ast;

use super::{Checker, err, resolve_ty};
use crate::types::{FnSig, Ty};
use almide_lang::types::constructor::TypeConstructorId;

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
                ast::ExprKind::Member { .. } | ast::ExprKind::TupleIndex { .. } | ast::ExprKind::IndexAccess { .. } => {
                    match place_root(arg) {
                        Some(root) if self.env.mutable_vars.contains(&sym(root)) && self.reject_unwritable_element(fn_name, arg) => {}
                        Some(root) if self.env.mutable_vars.contains(&sym(root)) => {
                            self.check_closure_escape(root, format!("{}({}..., ...)", fn_name, root));
                            if let Some(place) = place_path(arg) {
                                places.push((place, arg));
                            }
                        }
                        Some(root) => {
                            self.emit(err(
                                format!("cannot mutate {} of immutable binding '{}' via `mut` parameter of {}()", part_of(arg), root, fn_name),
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
        if places.iter().any(|(_, arg)| passes_an_index(arg)) {
            for (_, arg) in &places {
                self.type_map.insert(arg.id.written_place(), Ty::Unit);
            }
        }
        self.reject_overlapping_mut_args(fn_name, &places);
    }

    fn reject_unwritable_element(&mut self, fn_name: &str, arg: &ast::Expr) -> bool {
        let Some((message, hint)) = self.unwritable_element(arg) else { return false };
        let mut diag = err(message, hint, format!("call to {fn_name}()")).with_code("E032");
        if let (Some(span), Some(file)) = (arg.span, &self.source_file) {
            diag = diag.at_span(file, span);
        }
        self.emit(diag);
        true
    }

    fn unwritable_element(&self, arg: &ast::Expr) -> Option<(String, String)> {
        let mut indexed = false;
        let mut cur = arg;
        loop {
            cur = match &cur.kind {
                ast::ExprKind::IndexAccess { object, index } => {
                    let label = place_label(object);
                    if matches!(index.kind, ast::ExprKind::Range { .. }) {
                        return Some((
                            format!("a slice of `{label}` is a new value, so a `mut` parameter cannot write back into it"),
                            format!("Copy it into a `var`, pass that, and store the elements back one at a time: `var part = {label}[a..<b]`"),
                        ));
                    }
                    let held = self.type_map.get(&object.id).map(|t| resolve_ty(t, &self.uf)).unwrap_or(Ty::Unknown);
                    match self.env.resolve_named(&held) {
                        Ty::Applied(TypeConstructorId::List, _) | Ty::Unknown => {}
                        Ty::Applied(TypeConstructorId::Map, _) => return Some((
                            format!("`{label}[...]` reads an entry of a Map, which may be absent, so a `mut` parameter cannot write into it"),
                            format!("Take the value out, change it and store it back: `var value = {label}[key] ?? start`, pass `value`, then `{label}[key] = value`"),
                        )),
                        _ => return Some((
                            format!("`{label}[...]` is not a place: `{label}` is {}", held.display()),
                            "Only a `List` element can be passed to a `mut` parameter. Copy the value into a `var` and pass that".to_string(),
                        )),
                    }
                    indexed = true;
                    object
                }
                ast::ExprKind::TupleIndex { object, index } if indexed => {
                    let label = place_label(object);
                    return Some((
                        format!("`{label}.{index}` is an element of a tuple, which cannot be written through"),
                        format!("Take it out, change it and build the tuple again: `var part = {label}.{index}` — or use a record, whose fields can be written"),
                    ));
                }
                ast::ExprKind::Member { object, .. } | ast::ExprKind::TupleIndex { object, .. } => object,
                _ => return None,
            };
        }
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

const ELEMENT: &str = "[...]";

pub(crate) fn place_root(expr: &ast::Expr) -> Option<&str> {
    match &expr.kind {
        ast::ExprKind::Ident { name } => Some(name.as_str()),
        ast::ExprKind::Member { object, .. }
        | ast::ExprKind::TupleIndex { object, .. }
        | ast::ExprKind::IndexAccess { object, .. } => place_root(object),
        _ => None,
    }
}

fn passes_an_index(expr: &ast::Expr) -> bool {
    match &expr.kind {
        ast::ExprKind::IndexAccess { .. } => true,
        ast::ExprKind::Member { object, .. } | ast::ExprKind::TupleIndex { object, .. } => passes_an_index(object),
        _ => false,
    }
}

fn part_of(arg: &ast::Expr) -> &'static str {
    if passes_an_index(arg) { "an element" } else { "a field" }
}

fn place_label(expr: &ast::Expr) -> String {
    place_path(expr).map_or_else(|| "value".to_string(), |path| written(&path))
}

fn written(path: &[String]) -> String {
    path.iter().enumerate().fold(String::new(), |label, (at, step)| match step.as_str() {
        ELEMENT => label + ELEMENT,
        _ if at == 0 => step.clone(),
        _ => format!("{label}.{step}"),
    })
}

fn place_path(expr: &ast::Expr) -> Option<Vec<String>> {
    match &expr.kind {
        ast::ExprKind::Ident { name } => Some(vec![name.to_string()]),
        ast::ExprKind::Member { object, field } => extend_path(object, field.to_string()),
        ast::ExprKind::TupleIndex { object, index } => extend_path(object, index.to_string()),
        ast::ExprKind::IndexAccess { object, .. } => extend_path(object, ELEMENT.to_string()),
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
    let (a, b) = (written(earlier), written(later));
    if a == b && earlier.iter().any(|step| step == ELEMENT) {
        return (
            format!("'{a}' is passed to two `mut` parameters of {fn_name}(), and the two indexes may be the same"),
            format!("Pass a separate `var` for one of them and store it back after the call: `var other = {a}`"),
        );
    }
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
