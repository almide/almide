use std::collections::HashSet;

use almide_ir::{IrExpr, IrExprKind, IrPattern, IrStmt, IrStmtKind, IrStringPart, VarId};

use crate::*;

pub(crate) fn collect_binds(
    e: &IrExpr,
    out: &mut Vec<(VarId, SliceTy)>,
    seen: &mut HashSet<VarId>,
    types: &TypeTable,
) -> Result<(), EmitError> {
    match &e.kind {
        IrExprKind::Block { stmts, expr } => {
            for s in stmts {
                collect_binds_stmt(s, out, seen, types)?;
            }
            if let Some(tail) = expr {
                collect_binds(tail, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::If { cond, then, else_ } => {
            collect_binds(cond, out, seen, types)?;
            collect_binds(then, out, seen, types)?;
            collect_binds(else_, out, seen, types)
        }
        IrExprKind::While { cond, body } => {
            collect_binds(cond, out, seen, types)?;
            for s in body {
                collect_binds_stmt(s, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::ForIn { var, var_tuple, iterable, body } => {
            collect_forin(var, var_tuple.as_deref(), iterable, body, out, seen, types)
        }
        IrExprKind::Match { subject, arms } => {
            collect_binds(subject, out, seen, types)?;
            for arm in arms {
                collect_pattern_binds(&arm.pattern, out, seen, types)?;
                if let Some(g) = &arm.guard {
                    collect_binds(g, out, seen, types)?;
                }
                collect_binds(&arm.body, out, seen, types)?;
            }
            Ok(())
        }
        _ => collect_binds_data(e, out, seen, types),
    }
}

pub(crate) fn collect_binds_data(
    e: &IrExpr,
    out: &mut Vec<(VarId, SliceTy)>,
    seen: &mut HashSet<VarId>,
    types: &TypeTable,
) -> Result<(), EmitError> {
    match &e.kind {
        IrExprKind::List { elements } => {
            for el in elements {
                collect_binds(el, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::IndexAccess { object, index } => {
            collect_binds(object, out, seen, types)?;
            collect_binds(index, out, seen, types)
        }
        IrExprKind::Range { start, end, .. } => {
            collect_binds(start, out, seen, types)?;
            collect_binds(end, out, seen, types)
        }
        IrExprKind::Record { fields, .. } => {
            for (_, fe) in fields {
                collect_binds(fe, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::SpreadRecord { base, fields } => {
            collect_binds(base, out, seen, types)?;
            for (_, fe) in fields {
                collect_binds(fe, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::Member { object, .. } => collect_binds(object, out, seen, types),
        IrExprKind::Tuple { elements } => {
            for el in elements {
                collect_binds(el, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::MapLiteral { entries } => {
            for (k, v) in entries {
                collect_binds(k, out, seen, types)?;
                collect_binds(v, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::TupleIndex { object, .. } => collect_binds(object, out, seen, types),
        other => collect_binds_data_b(other, out, seen, types),
    }
}

pub(crate) fn collect_binds_stmt(
    s: &IrStmt,
    out: &mut Vec<(VarId, SliceTy)>,
    seen: &mut HashSet<VarId>,
    types: &TypeTable,
) -> Result<(), EmitError> {
    match &s.kind {
        IrStmtKind::Bind { var, ty, value, .. } => {
            let Some(sty) = slice_ty_of(ty, types) else {
                return unsup(&format!("bind-ty:{}", ty_name(ty)));
            };
            if seen.insert(*var) {
                out.push((*var, sty));
            }
            collect_binds(value, out, seen, types)
        }
        IrStmtKind::Assign { value, .. } => collect_binds(value, out, seen, types),
        IrStmtKind::BindDestructure { pattern, value } => {
            if !collect_record_destructure_binds(pattern, value, out, seen, types) {
                collect_pattern_binds(pattern, out, seen, types)?;
            }
            collect_binds(value, out, seen, types)
        }
        IrStmtKind::Expr { expr } => collect_binds(expr, out, seen, types),
        IrStmtKind::FieldAssign { value, .. } => collect_binds(value, out, seen, types),
        IrStmtKind::IndexAssign { index, value, .. } => {
            collect_binds(index, out, seen, types)?;
            collect_binds(value, out, seen, types)
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            collect_binds(key, out, seen, types)?;
            collect_binds(value, out, seen, types)
        }
        IrStmtKind::Guard { cond, else_ } => {
            collect_binds(cond, out, seen, types)?;
            collect_binds(else_, out, seen, types)
        }
        _ => Ok(()),
    }
}

fn collect_record_destructure_binds(
    pattern: &IrPattern,
    value: &almide_ir::IrExpr,
    out: &mut Vec<(VarId, SliceTy)>,
    seen: &mut HashSet<VarId>,
    types: &TypeTable,
) -> bool {
    let IrPattern::RecordPattern { name, fields, .. } = pattern else { return false };
    let Some(SliceTy::Named(ti)) = slice_ty_of(&value.ty, types) else { return false };
    let layout: Vec<(String, SliceTy)> = match types.def(ti) {
        crate::types_table::NamedDef::Record(r) => r.fields.iter().map(|f| (f.name.clone(), f.ty)).collect(),
        crate::types_table::NamedDef::Variant(v) => match v.cases.iter().find(|c| c.name == name.as_str()) {
            Some(c) => c.fields.iter().map(|f| (f.name.clone(), f.ty)).collect(),
            None => return false,
        },
        crate::types_table::NamedDef::Excluded => return false,
    };
    for fp in fields {
        match &fp.pattern {
            Some(IrPattern::Bind { var, .. }) => {
                let Some((_, fty)) = layout.iter().find(|(n, _)| n.as_str() == fp.name.as_str()) else { return false };
                if seen.insert(*var) {
                    out.push((*var, *fty));
                }
            }
            Some(other) if collect_pattern_binds(other, out, seen, types).is_err() => return false,
            Some(_) | None => {}
        }
    }
    true
}

pub(crate) fn collect_pattern_binds(
    p: &IrPattern,
    out: &mut Vec<(VarId, SliceTy)>,
    seen: &mut HashSet<VarId>,
    types: &TypeTable,
) -> Result<(), EmitError> {
    match p {
        IrPattern::Bind { var, ty } => {
            let Some(sty) = slice_ty_of(ty, types) else {
                return unsup(&format!("bind-ty:{}", ty_name(ty)));
            };
            if seen.insert(*var) {
                out.push((*var, sty));
            }
            Ok(())
        }
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
            collect_pattern_binds(inner, out, seen, types)
        }
        IrPattern::As { var, ty, inner } => {
            let Some(sty) = slice_ty_of(ty, types) else {
                return unsup(&format!("bind-ty:{}", ty_name(ty)));
            };
            if seen.insert(*var) {
                out.push((*var, sty));
            }
            collect_pattern_binds(inner, out, seen, types)
        }
        IrPattern::RecordPattern { fields, .. } => {
            for fp in fields {
                if let Some(p) = &fp.pattern {
                    collect_pattern_binds(p, out, seen, types)?;
                }
            }
            Ok(())
        }
        IrPattern::Constructor { args, .. }
        | IrPattern::Tuple { elements: args } => {
            for a in args {
                collect_pattern_binds(a, out, seen, types)?;
            }
            Ok(())
        }
        IrPattern::List { elements: args, rest } => {
            for a in args {
                collect_pattern_binds(a, out, seen, types)?;
            }
            if let Some(r) = rest {
                collect_pattern_binds(r, out, seen, types)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn collect_forin(
    var: &VarId,
    var_tuple: Option<&[VarId]>,
    iterable: &IrExpr,
    body: &[IrStmt],
    out: &mut Vec<(VarId, SliceTy)>,
    seen: &mut HashSet<VarId>,
    types: &TypeTable,
) -> Result<(), EmitError> {
            let var_ty = if matches!(iterable.kind, IrExprKind::Range { .. }) {
                Some(INT)
            } else {
                match slice_ty_of(&iterable.ty, types) {
                    Some(SliceTy::List(h)) => Some(types.el(h)),
                    Some(SliceTy::Map(kh, vh)) => {
                        let Some(&[tk, tv]) = var_tuple else {
                            return unsup("forin-map-nontuple");
                        };
                        let (kt, vt) = (types.el(kh), types.el(vh));
                        if seen.insert(*var) {
                            let ti = types.tuple(vec![kt, vt]);
                            out.push((*var, SliceTy::Tuple(ti)));
                        }
                        if seen.insert(tk) {
                            out.push((tk, kt));
                        }
                        if seen.insert(tv) {
                            out.push((tv, vt));
                        }
                        collect_binds(iterable, out, seen, types)?;
                        for s in body {
                            collect_binds_stmt(s, out, seen, types)?;
                        }
                        return Ok(());
                    }
                    _ => None,
                }
            };
            let Some(var_ty) = var_ty else {
                return unsup(&format!("forin-iter-ty:{}", ty_name(&iterable.ty)));
            };
            if seen.insert(*var) {
                out.push((*var, var_ty));
            }
            if let (Some(tvars), SliceTy::Tuple(ti)) = (var_tuple, var_ty) {
                let def = types.tuple_def(ti);
                for (tv, (fty, _)) in tvars.iter().zip(def.fields) {
                    if seen.insert(*tv) {
                        out.push((*tv, fty));
                    }
                }
            }
            collect_binds(iterable, out, seen, types)?;
            for s in body {
                collect_binds_stmt(s, out, seen, types)?;
            }
            Ok(())
}

fn collect_binds_data_b(
    kind: &IrExprKind,
    out: &mut Vec<(VarId, SliceTy)>,
    seen: &mut HashSet<VarId>,
    types: &TypeTable,
) -> Result<(), EmitError> {
    match kind {
        IrExprKind::Lambda { params, body, .. } => {
            for (var, ty) in params {
                let Some(sty) = slice_ty_of(ty, types) else {
                    return unsup(&format!("bind-ty:{}", ty_name(ty)));
                };
                if seen.insert(*var) {
                    out.push((*var, sty));
                }
            }
            collect_binds(body, out, seen, types)
        }
        IrExprKind::Call { target, args, .. } => {
            if let almide_ir::CallTarget::Computed { callee } = target
                && matches!(
                    callee.kind,
                    IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::Block { .. }
                )
            {
                collect_binds(callee, out, seen, types)?;
            }
            for a in args {
                collect_binds(a, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::BinOp { left, right, .. } => {
            collect_binds(left, out, seen, types)?;
            collect_binds(right, out, seen, types)
        }
        IrExprKind::UnOp { operand, .. } => collect_binds(operand, out, seen, types),
        IrExprKind::OptionSome { expr }
        | IrExprKind::ResultOk { expr }
        | IrExprKind::ResultErr { expr }
        | IrExprKind::Try { expr }
        | IrExprKind::Unwrap { expr }
        | IrExprKind::ToOption { expr }
        | IrExprKind::OptionalChain { expr, .. } => collect_binds(expr, out, seen, types),
        IrExprKind::UnwrapOr { expr, fallback } => {
            collect_binds(expr, out, seen, types)?;
            collect_binds(fallback, out, seen, types)
        }
        IrExprKind::Fan { exprs } => {
            for x in exprs {
                collect_binds(x, out, seen, types)?;
            }
            Ok(())
        }
        IrExprKind::StringInterp { parts } => {
            for p in parts {
                if let IrStringPart::Expr { expr } = p {
                    collect_binds(expr, out, seen, types)?;
                }
            }
            Ok(())
        }
        IrExprKind::MapAccess { object, key } => {
            collect_binds(object, out, seen, types)?;
            collect_binds(key, out, seen, types)
        }
        IrExprKind::RuntimeCall { args, .. } => {
            for a in args {
                collect_binds(a, out, seen, types)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
