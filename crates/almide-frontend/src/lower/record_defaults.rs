use std::collections::HashMap;
use crate::ast;
use almide_ir::*;
use crate::types::Ty;
use crate::intern::{Sym, sym};
use super::LowerCtx;
use super::expressions::lower_expr;

pub(super) fn collect_field_defaults(ctx: &mut LowerCtx, prog: &ast::Program) {
    let Some(module) = ctx.current_module else { return };
    let mut out: HashMap<Sym, Vec<(Sym, ast::Expr)>> = HashMap::new();
    let mut put = |key: String, fields: &[ast::FieldType]| {
        let defs: Vec<(Sym, ast::Expr)> = fields.iter()
            .filter_map(|f| f.default.as_ref().map(|d| (f.name, d.clone())))
            .collect();
        if !defs.is_empty() {
            out.insert(sym(&key), defs);
        }
    };
    for decl in &prog.decls {
        let ast::Decl::Type { name, ty, .. } = decl else { continue };
        let key = format!("{}.{}", module, name);
        match ty {
            ast::TypeExpr::Record { fields } | ast::TypeExpr::OpenRecord { fields } => put(key, fields),
            ast::TypeExpr::Variant { cases, .. } => {
                for c in cases {
                    if let ast::VariantCase::Record { name: case, fields } = c {
                        put(format!("{}.{}", key, case), fields);
                    }
                }
            }
            _ => {}
        }
    }
    ctx.field_defaults = out;
}

pub(super) fn fill_field_defaults(ctx: &mut LowerCtx, ctor: Option<Sym>, ty: &Ty, fields: &mut Vec<(Sym, IrExpr)>) {
    let Some(ctor) = ctor else { return };
    let case_key = match ty {
        Ty::Named(t, _) => Some(sym(&format!("{}.{}", t, ctor))),
        _ => None,
    };
    let Some(defaults) = ctx.field_defaults.get(&ctor)
        .or_else(|| case_key.and_then(|k| ctx.field_defaults.get(&k)))
        .cloned()
    else { return };
    let missing: Vec<(Sym, ast::Expr)> = defaults.into_iter()
        .filter(|(f, _)| !fields.iter().any(|(n, _)| n == f))
        .collect();
    if missing.is_empty() {
        return;
    }
    let locals = ctx.scopes.split_off(1);
    let const_params = std::mem::take(&mut ctx.const_param_vars);
    for (field, default) in &missing {
        let value = lower_expr(ctx, default);
        fields.push((*field, value));
    }
    ctx.scopes.extend(locals);
    ctx.const_param_vars = const_params;
}
