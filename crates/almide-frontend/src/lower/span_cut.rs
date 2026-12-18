//! A span cut from bytes, lowered (#5509, the third of the three reads).
//!
//! `let s = bytes.span(b, at, n)` binds `s` to the position the span starts
//! at, after `bytes.__cut` checks once that n bytes of b are there; a
//! `bytes.need(r, n)` first binds r's bytes and moves r past the n. A read
//! of `s` at a constant k (E140 holds k inside n) becomes the read of the
//! bytes at `s + k`, with no check of its own: the wasm emitter knows the cut
//! covers it (`Emitter::learn_cut`); the other targets read in place.

use super::expressions::lower_expr;
use super::LowerCtx;
use crate::types::Ty;
use almide_base::intern::sym;
use almide_ir::*;
use almide_lang::ast;

fn bytes_field(e: &ast::Expr) -> Option<&str> {
    let ast::ExprKind::Member { object, field } = &e.kind else { return None };
    matches!(&object.kind, ast::ExprKind::Ident { name } if name.as_str() == "bytes").then(|| field.as_str())
}

fn int_literal(e: &ast::Expr) -> Option<i64> {
    match &e.kind {
        ast::ExprKind::Int { raw, .. } => Some(crate::literals::int_value(raw)),
        ast::ExprKind::Paren { expr } => int_literal(expr),
        _ => None,
    }
}

fn form_name(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::TypeName { name } | ast::ExprKind::Ident { name } => Some(name.as_str().to_string()),
        ast::ExprKind::Member { field, .. } => Some(field.as_str().to_string()),
        _ => None,
    }
}

fn bytes_call(ctx: &LowerCtx, func: &str, args: Vec<IrExpr>, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let def_id = ctx.def_map.get(&sym(&format!("bytes.{func}"))).copied();
    ctx.mk(IrExprKind::Call { target: CallTarget::Module { module: sym("bytes"), func: sym(func), def_id }, args, type_args: Vec::new() }, ty, span)
}

/// `let s = bytes.span(..)` / `bytes.need(..)` with a constant length.
pub(super) fn lower_cut_bind(ctx: &mut LowerCtx, name: &str, value: &ast::Expr, mutability: Mutability, span: Option<ast::Span>) -> Option<IrStmtKind> {
    if mutability != Mutability::Let {
        return None;
    }
    let ast::ExprKind::Call { callee, args, .. } = &value.kind else { return None };
    let which = bytes_field(callee)?;
    let (n, base_arg) = match (which, args.as_slice()) {
        ("span", [b, _, n]) => (int_literal(n)?, b),
        ("need", [r, n]) => (int_literal(n)?, r),
        _ => return None,
    };
    let int = |ctx: &LowerCtx, v: i64| ctx.mk(IrExprKind::LitInt { value: v }, Ty::Int, span);
    let mut pre: Vec<IrStmt> = Vec::new();
    let base_ir = lower_expr(ctx, base_arg);
    let start = if which == "span" {
        let at = lower_expr(ctx, &args[1]);
        let base = match base_ir.kind {
            IrExprKind::Var { id } => id,
            _ => {
                let tmp = ctx.var_table.alloc(sym("__span_of"), Ty::Bytes, Mutability::Let, span);
                pre.push(IrStmt { kind: IrStmtKind::Bind { var: tmp, mutability: Mutability::Let, ty: Ty::Bytes, value: base_ir }, span });
                tmp
            }
        };
        let b = ctx.mk(IrExprKind::Var { id: base }, Ty::Bytes, span);
        (base, bytes_call(ctx, "__cut", vec![b, at, int(ctx, n)], Ty::Int, span))
    } else {
        // The Reader's bytes, bound beside the span: r may move on, and
        // its bytes stay what the span reads.
        let data = ctx.mk(IrExprKind::Member { object: Box::new(base_ir.clone()), field: sym("data") }, Ty::Bytes, span);
        let tmp = ctx.var_table.alloc(sym("__need_of"), Ty::Bytes, Mutability::Let, span);
        pre.push(IrStmt { kind: IrStmtKind::Bind { var: tmp, mutability: Mutability::Let, ty: Ty::Bytes, value: data }, span });
        let taken = bytes_call(ctx, "__take_need", vec![base_ir, int(ctx, n)], Ty::Int, span);
        let b = ctx.mk(IrExprKind::Var { id: tmp }, Ty::Bytes, span);
        (tmp, bytes_call(ctx, "__cut", vec![b, taken, int(ctx, n)], Ty::Int, span))
    };
    let (base, cut) = start;
    let value = if pre.is_empty() {
        cut
    } else {
        ctx.mk(IrExprKind::Block { stmts: pre, expr: Some(Box::new(cut)) }, Ty::Int, span)
    };
    let var = ctx.define_var(name, Ty::Int, Mutability::Let, span);
    ctx.span_cuts.insert(var, (base, n));
    Some(IrStmtKind::Bind { var, mutability: Mutability::Let, ty: Ty::Int, value })
}

/// The binds a cut needs before it (`lower_cut_bind`'s block) go in the
/// enclosing list, so they live as long as the span.
pub(super) fn hoist_cut_preludes(ctx: &LowerCtx, stmts: Vec<IrStmt>) -> Vec<IrStmt> {
    if ctx.span_cuts.is_empty() {
        return stmts;
    }
    let mut out = Vec::with_capacity(stmts.len());
    for st in stmts {
        match st.kind {
            IrStmtKind::Bind { var, mutability, ty, value: IrExpr { kind: IrExprKind::Block { stmts: pre, expr: Some(cut) }, .. } }
                if ctx.span_cuts.contains_key(&var) =>
            {
                out.extend(pre);
                out.push(IrStmt { kind: IrStmtKind::Bind { var, mutability, ty, value: *cut }, span: st.span });
            }
            kind => out.push(IrStmt { kind, span: st.span }),
        }
    }
    out
}

/// A read of a cut span: `bytes.get_int(s, k, Form)`, `get_float`,
/// `get_bool`, `len`, `to_bytes`.
pub(super) fn lower_cut_read(ctx: &mut LowerCtx, callee: &ast::Expr, args: &[ast::Expr], span: Option<ast::Span>) -> Option<IrExpr> {
    if ctx.span_cuts.is_empty() {
        return None;
    }
    let func = bytes_field(callee)?;
    let ast::ExprKind::Ident { name } = &args.first()?.kind else { return None };
    let at = ctx.lookup_var(name)?;
    let &(base, n) = ctx.span_cuts.get(&at)?;
    let var = |ctx: &LowerCtx, id: VarId, ty: Ty| ctx.mk(IrExprKind::Var { id }, ty, span);
    let int = |ctx: &LowerCtx, v: i64| ctx.mk(IrExprKind::LitInt { value: v }, Ty::Int, span);
    let pos = |ctx: &LowerCtx, k: i64| {
        let s = var(ctx, at, Ty::Int);
        if k == 0 { s } else { ctx.mk(IrExprKind::BinOp { op: BinOp::AddInt, left: Box::new(s), right: Box::new(int(ctx, k)) }, Ty::Int, span) }
    };
    match func {
        "len" => Some(int(ctx, n)),
        "to_bytes" => {
            let b = var(ctx, base, Ty::Bytes);
            Some(bytes_call(ctx, "slice", vec![b, pos(ctx, 0), pos(ctx, n)], Ty::Bytes, span))
        }
        "get_bool" => {
            let k = int_literal(args.get(1)?)?;
            let b = var(ctx, base, Ty::Bytes);
            Some(bytes_call(ctx, "__read_bool", vec![b, pos(ctx, k)], Ty::Bool, span))
        }
        "get_int" | "get_float" => {
            let float = func == "get_float";
            let k = int_literal(args.get(1)?)?;
            let suffix = crate::bytes_forms::form_suffix(&form_name(args.get(2)?)?, float, false)?;
            let ty = if float { Ty::Float } else { Ty::Int };
            let b = var(ctx, base, Ty::Bytes);
            let p = pos(ctx, k);
            // One-byte reads and the f16 BE read have no unchecked primitive
            // on every target: they read through the checked function.
            let read = match suffix {
                "u8" => bytes_call(ctx, "__index", vec![b, p], Ty::Int, span),
                "i8" | "f16_be" => bytes_call(ctx, &format!("get_{suffix}"), vec![b, p], ty, span),
                _ => bytes_call(ctx, &format!("__read_{suffix}"), vec![b, p], ty, span),
            };
            Some(read)
        }
        _ => None,
    }
}
