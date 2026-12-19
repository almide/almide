use almide_lang::ast;
use almide_base::intern::sym;
use almide_ir::*;
use crate::types::{Ty, TypeConstructorId, TypeEnv};
use super::LowerCtx;
use super::expressions::lower_expr;

fn lower_self_list_set(ctx: &mut LowerCtx, var: VarId, value: &IrExpr, span: Option<almide_base::Span>) -> Option<IrStmtKind> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &value.kind else { return None };
    if module.as_str() != "list" || func.as_str() != "set" || args.len() != 3 {
        return None;
    }
    let IrExprKind::Var { id } = &args[0].kind else { return None };
    if *id != var || ctx.var_table.get(var).ty.is_map() {
        return None;
    }
    let list_ty = args[0].ty.clone();
    let elem_ty = args[2].ty.clone();
    let mk = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span, def_id: None };
    let idx_var = ctx.var_table.alloc(sym("__set_i"), Ty::Int, Mutability::Let, span);
    let val_var = ctx.var_table.alloc(sym("__set_v"), elem_ty.clone(), Mutability::Let, span);
    if elem_ty.is_result() {
        ctx.annotated_result_vars.insert(val_var);
    }
    let idx = |mk: &dyn Fn(IrExprKind, Ty) -> IrExpr| mk(IrExprKind::Var { id: idx_var }, Ty::Int);
    let len = mk(IrExprKind::Call {
        target: CallTarget::Module { module: sym("list"), func: sym("len"), def_id: None },
        args: vec![mk(IrExprKind::Var { id: var }, list_ty)],
        type_args: vec![],
    }, Ty::Int);
    let in_range = mk(IrExprKind::BinOp {
        op: BinOp::And,
        left: Box::new(mk(IrExprKind::BinOp {
            op: BinOp::Gte,
            left: Box::new(idx(&mk)),
            right: Box::new(mk(IrExprKind::LitInt { value: 0 }, Ty::Int)),
        }, Ty::Bool)),
        right: Box::new(mk(IrExprKind::BinOp { op: BinOp::Lt, left: Box::new(idx(&mk)), right: Box::new(len) }, Ty::Bool)),
    }, Ty::Bool);
    let write = IrStmt {
        kind: IrStmtKind::IndexAssign {
            target: var,
            index: idx(&mk),
            value: mk(IrExprKind::Var { id: val_var }, elem_ty.clone()),
        },
        span,
    };
    let guarded = mk(IrExprKind::If {
        cond: Box::new(in_range),
        then: Box::new(mk(IrExprKind::Block { stmts: vec![write], expr: None }, Ty::Unit)),
        else_: Box::new(mk(IrExprKind::Unit, Ty::Unit)),
    }, Ty::Unit);
    let stmts = vec![
        IrStmt { kind: IrStmtKind::Bind { var: idx_var, mutability: Mutability::Let, ty: Ty::Int, value: args[1].clone() }, span },
        IrStmt { kind: IrStmtKind::Bind { var: val_var, mutability: Mutability::Let, ty: elem_ty, value: args[2].clone() }, span },
        IrStmt { kind: IrStmtKind::Expr { expr: guarded }, span },
    ];
    Some(IrStmtKind::Expr { expr: mk(IrExprKind::Block { stmts, expr: None }, Ty::Unit) })
}

pub(super) fn lower_stmt(ctx: &mut LowerCtx, stmt: &ast::Stmt) -> IrStmt {
    let span = stmt_span(stmt);
    let kind = match stmt {
        ast::Stmt::Let { name, ty, value, .. } =>
            lower_bind(ctx, name, ty.as_ref(), value, Mutability::Let, span),
        ast::Stmt::Var { name, ty, value, .. } =>
            lower_bind(ctx, name, ty.as_ref(), value, Mutability::Var, span),
        ast::Stmt::LetDestructure { pattern, value, .. } => {
            let ir_val = lower_expr(ctx, value);
            let ir_pat = lower_pattern(ctx, pattern, &ir_val.ty);
            IrStmtKind::BindDestructure { pattern: ir_pat, value: ir_val }
        }
        ast::Stmt::Assign { name, value, .. } => {
            let ir_val = lower_expr(ctx, value);
            assign_lowered(ctx, name, ir_val, span)
        }
        ast::Stmt::IndexAssign { target, path, index, value, .. } => {
            let mut ir_idx = lower_expr(ctx, index);
            let mut ir_val = lower_expr(ctx, value);
            let write = |ctx: &mut LowerCtx, var: VarId| {
                let slots = index_write_slots(ctx, var);
                if let Some(k) = &slots.0 { coerce_literal_to_sized(&mut ir_idx, k, ctx.env); }
                if let Some(v) = &slots.1 { coerce_literal_to_sized(&mut ir_val, v, ctx.env); }
                if ctx.var_table.get(var).ty.is_map() {
                    IrStmtKind::MapInsert { target: var, key: ir_idx, value: ir_val }
                } else {
                    IrStmtKind::IndexAssign { target: var, index: ir_idx, value: ir_val }
                }
            };
            lower_place_write(ctx, target, path, span, write)
        }
        ast::Stmt::FieldAssign { target, path, field, value, .. } if !path.is_empty() => {
            let mut ir_val = lower_expr(ctx, value);
            let field = *field;
            lower_place_write(ctx, target, path, span, move |ctx, var| {
                coerce_field_write(ctx, var, field, &mut ir_val);
                IrStmtKind::FieldAssign { target: var, field, value: ir_val }
            })
        }
        ast::Stmt::FieldAssign { target, field, value, .. } => {
            let mut ir_val = lower_expr(ctx, value);
            match ctx.lookup_var(target) {
                Some(var) => {
                    coerce_field_write(ctx, var, *field, &mut ir_val);
                    IrStmtKind::FieldAssign { target: var, field: *field, value: ir_val }
                }
                None => {
                    let ty = ir_val.ty.clone();
                    if let Some((var, _)) = crate::lower::expressions::module_top_let_var(
                        ctx, sym(target), *field, &ty,
                    ) {
                        let target_ty = ctx.var_table.get(var).ty.clone();
                        coerce_literal_to_sized(&mut ir_val, &target_ty, ctx.env);
                        IrStmtKind::Assign { var, value: ir_val }
                    } else {
                        IrStmtKind::FieldAssign { target: VarId(0), field: *field, value: ir_val }
                    }
                }
            }
        }
        ast::Stmt::Guard { cond, else_, .. } => {
            let ir_cond = lower_expr(ctx, cond);
            let ir_else = lower_expr(ctx, else_);
            IrStmtKind::Guard { cond: ir_cond, else_: ir_else }
        }
        ast::Stmt::GuardLet { .. } => {
            unreachable!("guard let is desugared by the enclosing block, not lower_stmt")
        }
        ast::Stmt::Expr { expr, .. } => {
            ctx.stmt_pos = true;
            let ir_expr = lower_expr(ctx, expr);
            IrStmtKind::Expr { expr: ir_expr }
        }
        ast::Stmt::Comment { text } => IrStmtKind::Comment { text: text.clone() },
        ast::Stmt::Error { .. } => IrStmtKind::Comment { text: "/* error */".to_string() },
    };

    IrStmt { kind, span }
}

fn index_write_slots(ctx: &LowerCtx, var: VarId) -> (Option<Ty>, Option<Ty>) {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    match ctx.env.resolve_named(&ctx.var_table.get(var).ty) {
        Ty::Applied(TC::List, args) if args.len() == 1 => (None, args.first().cloned()),
        Ty::Applied(TC::Map, args) if args.len() == 2 => (args.first().cloned(), args.get(1).cloned()),
        _ => (None, None),
    }
}

fn coerce_field_write(ctx: &LowerCtx, var: VarId, field: almide_base::intern::Sym, ir_val: &mut IrExpr) {
    let holder_ty = ctx.var_table.get(var).ty.clone();
    let field_ty = ctx.resolve_field_ty(&holder_ty, field.as_str());
    coerce_literal_to_sized(ir_val, &field_ty, ctx.env);
}

fn module_place_root(ctx: &mut LowerCtx, module: almide_base::intern::Sym, path: &[ast::PlaceStep]) -> Option<VarId> {
    let first = *path.first()?.field()?;
    let resolved = ctx.env.import_table.resolve(&module).map_or_else(|| module.to_string(), |s| s.to_string());
    let ty = ctx.env.top_lets.get(&sym(&format!("{resolved}.{first}")))?.clone();
    crate::lower::expressions::module_top_let_var(ctx, module, first, &ty).map(|(var, _)| var)
}

#[derive(Clone, Copy)]
pub(super) enum Slot {
    Field(almide_base::intern::Sym),
    Element(VarId),
    Part(usize),
}

pub(super) struct PlaceLevel {
    pub(super) holder: VarId,
    pub(super) slot: Slot,
    pub(super) tmp: VarId,
    pub(super) ty: Ty,
}

fn lower_place_write(
    ctx: &mut LowerCtx,
    target: &almide_base::intern::Sym,
    path: &[ast::PlaceStep],
    span: Option<almide_base::Span>,
    write: impl FnOnce(&mut LowerCtx, VarId) -> IrStmtKind,
) -> IrStmtKind {
    let (root, path) = match ctx.lookup_var(target) {
        Some(var) => (var, path),
        None => match module_place_root(ctx, *target, path) {
            Some(var) => (var, &path[1..]),
            None => (VarId(0), path),
        },
    };
    if path.is_empty() {
        return write(ctx, root);
    }
    let mk = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span, def_id: None };
    let bind = |var: VarId, mutability: Mutability, ty: Ty, value: IrExpr| {
        IrStmt { kind: IrStmtKind::Bind { var, mutability, ty, value }, span }
    };
    let mut operands_first = Vec::new();
    let mut reads = Vec::new();
    let mut levels: Vec<PlaceLevel> = Vec::new();
    let (mut holder, mut holder_ty) = (root, ctx.var_table.get(root).ty.clone());
    for step in path {
        let object = Box::new(mk(IrExprKind::Var { id: holder }, holder_ty.clone()));
        let held = ctx.env.resolve_named(&holder_ty);
        let (slot, ty, read) = match step {
            ast::PlaceStep::Field(name) => {
                let ty = match held {
                    Ty::Record { fields } | Ty::OpenRecord { fields } =>
                        fields.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown),
                    _ => Ty::Unknown,
                };
                (Slot::Field(*name), ty, IrExprKind::Member { object, field: *name })
            }
            ast::PlaceStep::Index(index) => {
                let value = lower_expr(ctx, index);
                let index_ty = value.ty.clone();
                let at = ctx.var_table.alloc_fresh("__place_index", index_ty.clone(), Mutability::Let, span);
                operands_first.push(bind(at, Mutability::Let, index_ty.clone(), value));
                let ty = match held {
                    Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => args[0].clone(),
                    _ => Ty::Unknown,
                };
                let index = Box::new(mk(IrExprKind::Var { id: at }, index_ty));
                (Slot::Element(at), ty, IrExprKind::IndexAccess { object, index })
            }
        };
        let tmp = ctx.var_table.alloc_fresh("__place", ty.clone(), Mutability::Var, span);
        reads.push(bind(tmp, Mutability::Var, ty.clone(), mk(read, ty.clone())));
        levels.push(PlaceLevel { holder, slot, tmp, ty: ty.clone() });
        (holder, holder_ty) = (tmp, ty);
    }
    let mut innermost = write(ctx, holder);
    let detaches = levels.iter().any(|l| emptied(ctx, &l.ty, span).is_some());
    for operand in almide_ir::call_writes::own_place_operands(&mut innermost).map_or_else(Vec::new, |(_, o)| o) {
        if almide_ir::call_writes::only_reads(operand) && !(detaches && reads_a_container(operand)) {
            continue;
        }
        let ty = operand.ty.clone();
        let tmp = ctx.var_table.alloc_fresh("__place_operand", ty.clone(), Mutability::Let, span);
        let value = std::mem::replace(operand, mk(IrExprKind::Var { id: tmp }, ty.clone()));
        operands_first.push(bind(tmp, Mutability::Let, ty, value));
    }
    let mut stmts = operands_first;
    stmts.append(&mut reads);
    detach_levels(ctx, &levels, span, &mut stmts);
    stmts.push(IrStmt { kind: innermost, span });
    for level in levels.iter().rev() {
        let value = mk(IrExprKind::Var { id: level.tmp }, level.ty.clone());
        stmts.push(store_level(ctx, level, value, span));
    }
    IrStmtKind::Expr { expr: mk(IrExprKind::Block { stmts, expr: None }, Ty::Unit) }
}

pub(super) fn store_level(ctx: &LowerCtx, level: &PlaceLevel, value: IrExpr, span: Option<almide_base::Span>) -> IrStmt {
    let kind = match level.slot {
        Slot::Field(field) => IrStmtKind::FieldAssign { target: level.holder, field, value },
        Slot::Element(at) => {
            let index = IrExpr { kind: IrExprKind::Var { id: at }, ty: ctx.var_table.get(at).ty.clone(), span, def_id: None };
            IrStmtKind::IndexAssign { target: level.holder, index, value }
        }
        Slot::Part(part) => {
            let held = ctx.var_table.get(level.holder).ty.clone();
            let Ty::Tuple(tys) = ctx.env.resolve_named(&held) else { unreachable!("the checker reads a part of a tuple only") };
            let node = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span, def_id: None };
            let mut value = Some(value);
            let elements = tys.iter().enumerate().map(|(index, ty)| match value.take_if(|_| index == part) {
                Some(value) => value,
                None => {
                    let object = Box::new(node(IrExprKind::Var { id: level.holder }, held.clone()));
                    node(IrExprKind::TupleIndex { object, index }, ty.clone())
                }
            }).collect();
            IrStmtKind::Assign { var: level.holder, value: node(IrExprKind::Tuple { elements }, held.clone()) }
        }
    };
    IrStmt { kind, span }
}

pub(super) fn emptied(ctx: &LowerCtx, ty: &Ty, span: Option<almide_base::Span>) -> Option<IrExpr> {
    let ty = ctx.env.resolve_named(ty);
    let kind = match &ty {
        Ty::Applied(TypeConstructorId::List, _) => IrExprKind::List { elements: Vec::new() },
        Ty::Applied(TypeConstructorId::Map, _) => IrExprKind::EmptyMap,
        Ty::String => IrExprKind::LitStr { value: String::new() },
        Ty::Bytes => IrExprKind::Call {
            target: CallTarget::Module { module: sym("bytes"), func: sym("zeros"), def_id: None },
            args: vec![IrExpr { kind: IrExprKind::LitInt { value: 0 }, ty: Ty::Int, span, def_id: None }],
            type_args: Vec::new(),
        },
        _ => return None,
    };
    Some(IrExpr { kind, ty, span, def_id: None })
}

pub(super) fn detach_levels(ctx: &LowerCtx, levels: &[PlaceLevel], span: Option<almide_base::Span>, stmts: &mut Vec<IrStmt>) {
    let mut kept = 0;
    for (n, level) in levels.iter().enumerate() {
        let Some(empty) = emptied(ctx, &level.ty, span) else { continue };
        stmts.push(store_level(ctx, level, empty, span));
        for outer in levels[kept..n].iter().rev() {
            let value = IrExpr { kind: IrExprKind::Var { id: outer.tmp }, ty: outer.ty.clone(), span, def_id: None };
            stmts.push(store_level(ctx, outer, value, span));
        }
        kept = n + 1;
    }
}

pub(super) fn reads_a_container(e: &IrExpr) -> bool {
    struct Scan(bool);
    impl almide_ir::visit::IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 |= matches!(e.kind, IrExprKind::Var { .. })
                && !matches!(e.ty, Ty::Int | Ty::Float | Ty::Bool | Ty::String);
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut scan = Scan(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut scan, e);
    scan.0
}

pub(super) fn stmt_span(stmt: &ast::Stmt) -> Option<ast::Span> {
    match stmt {
        ast::Stmt::Let { span, .. } | ast::Stmt::Var { span, .. }
        | ast::Stmt::Assign { span, .. } | ast::Stmt::Guard { span, .. }
        | ast::Stmt::GuardLet { span, .. }
        | ast::Stmt::Expr { span, .. } | ast::Stmt::IndexAssign { span, .. }
        | ast::Stmt::FieldAssign { span, .. } | ast::Stmt::LetDestructure { span, .. }
        | ast::Stmt::Error { span, .. } => *span,
        ast::Stmt::Comment { .. } => None,
    }
}

pub(super) fn assign_lowered(ctx: &mut LowerCtx, name: &str, mut ir_val: IrExpr, span: Option<ast::Span>) -> IrStmtKind {
    let var = ctx.lookup_var(name).unwrap_or(VarId(0));
    let target_ty = ctx.var_table.get(var).ty.clone();
    coerce_literal_to_sized(&mut ir_val, &target_ty, ctx.env);
    match lower_self_list_set(ctx, var, &ir_val, span) {
        Some(in_place) => in_place,
        None => IrStmtKind::Assign { var, value: ir_val },
    }
}

fn lower_bind(
    ctx: &mut LowerCtx,
    name: &str,
    ty: Option<&ast::TypeExpr>,
    value: &ast::Expr,
    mutability: Mutability,
    span: Option<ast::Span>,
) -> IrStmtKind {
    if let Some(cut) = super::span_cut::lower_cut_bind(ctx, name, value, mutability, span) {
        return cut;
    }
    let ir_val = lower_expr(ctx, value);
    bind_lowered(ctx, name, ty, ir_val, mutability, span)
}

pub(super) fn bind_lowered(
    ctx: &mut LowerCtx,
    name: &str,
    ty: Option<&ast::TypeExpr>,
    mut ir_val: IrExpr,
    mutability: Mutability,
    span: Option<ast::Span>,
) -> IrStmtKind {
    let val_ty = match ty {
        Some(te) => {
            let declared = crate::canonicalize::resolve::resolve_type_expr_in(
                te, Some(&ctx.env.types), ctx.current_module.as_ref().map(|s| s.as_str()));
            override_record_literal_ty(&mut ir_val, &declared, ctx.env);
            ir_val = super::expressions::adapt_fn_value_to_effect_slot(ctx, ir_val, &declared);
            declared
        }
        None => ir_val.ty.clone(),
    };
    let var = ctx.define_var(name, val_ty.clone(), mutability, span);
    if (ty.is_some() || name == "_") && val_ty.is_result() {
        ctx.annotated_result_vars.insert(var);
    }
    IrStmtKind::Bind { var, mutability, ty: val_ty, value: ir_val }
}

fn override_record_literal_ty(ir_val: &mut IrExpr, declared: &Ty, env: &TypeEnv) {
    if matches!(declared, Ty::Named(_, _)) {
        match &mut ir_val.kind {
            IrExprKind::Record { .. } => {
                if matches!(ir_val.ty, Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Unknown) {
                    ir_val.ty = declared.clone();
                }
            }
            IrExprKind::Block { expr: Some(inner), .. } => {
                override_record_literal_ty(inner, declared, env);
                if matches!(ir_val.ty, Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Unknown) {
                    ir_val.ty = declared.clone();
                }
            }
            _ => {}
        }
        coerce_literal_to_sized(ir_val, declared, env);
        return;
    }

    coerce_literal_to_sized(ir_val, declared, env);
}

pub(crate) fn is_sized_numeric(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int8 | Ty::Int16 | Ty::Int32
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float32
    )
}

pub(crate) fn coerce_literal_to_sized(ir_val: &mut IrExpr, declared: &Ty, env: &TypeEnv) {
    use almide_lang::types::constructor::TypeConstructorId;
    if let IrExprKind::Block { expr: Some(tail), .. } = &mut ir_val.kind {
        coerce_literal_to_sized(tail, declared, env);
        return;
    }
    match &mut ir_val.kind {
        IrExprKind::If { then, else_, .. } => {
            coerce_literal_to_sized(then, declared, env);
            coerce_literal_to_sized(else_, declared, env);
            return;
        }
        IrExprKind::Match { arms, .. } => {
            for arm in arms.iter_mut() {
                coerce_literal_to_sized(&mut arm.body, declared, env);
            }
            return;
        }
        _ => {}
    }
    retag_anon_record_nominal(ir_val, declared, env);
    let resolved = env.resolve_named(declared);
    let declared = &resolved;
    if is_sized_numeric(declared) {
        retype_scalar_literal(ir_val, declared);
        return;
    }
    match declared {
        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
            if let IrExprKind::List { elements } = &mut ir_val.kind {
                for e in elements.iter_mut() {
                    coerce_literal_to_sized(e, &args[0], env);
                }
            }
        }
        Ty::Tuple(elem_tys) => coerce_tuple_elements(ir_val, elem_tys, env),
        Ty::Record { fields: decl_fields } | Ty::OpenRecord { fields: decl_fields } =>
            coerce_record_fields(ir_val, decl_fields, env),
        Ty::Applied(TypeConstructorId::Option, _) | Ty::Applied(TypeConstructorId::Result, _) =>
            coerce_carrier_payload(ir_val, declared, env),
        Ty::Fn { ret, is_effect: false, .. } => coerce_lambda_body(ir_val, ret, env),
        _ => {}
    }
}

fn retag_anon_record_nominal(ir_val: &mut IrExpr, declared: &Ty, env: &TypeEnv) {
    if !matches!(declared, Ty::Named(..)) {
        return;
    }
    let IrExprKind::Record { name: None, fields } = &ir_val.kind else { return };
    if !matches!(ir_val.ty, Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Unknown) {
        return;
    }
    let Ty::Record { fields: decl_fields } = env.resolve_named(declared) else { return };
    let same_names = decl_fields.len() == fields.len()
        && decl_fields.iter().all(|(n, _)| fields.iter().any(|(f, _)| f == n));
    if same_names {
        ir_val.ty = declared.clone();
    }
}

fn is_default_width_of(inner: &Ty, slot: &Ty) -> bool {
    let default = match slot {
        Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 => Ty::Int,
        Ty::Float32 => Ty::Float,
        Ty::Named(..) if matches!(inner, Ty::Record { .. } | Ty::OpenRecord { .. }) => return true,
        _ => return inner == slot,
    };
    *inner == default || *inner == *slot || matches!(inner, Ty::Unknown | Ty::TypeVar(_))
}

fn coerce_carrier_payload(ir_val: &mut IrExpr, declared: &Ty, env: &TypeEnv) {
    use almide_lang::types::constructor::TypeConstructorId;
    let Ty::Applied(ctor, slots) = declared else { return };
    let payload_slot = match (&mut ir_val.kind, ctor, slots.as_slice()) {
        (IrExprKind::OptionSome { expr }, TypeConstructorId::Option, [t])
        | (IrExprKind::ResultOk { expr }, TypeConstructorId::Result, [t, _])
        | (IrExprKind::ResultErr { expr }, TypeConstructorId::Result, [_, t]) => {
            coerce_literal_to_sized(expr, t, env);
            Some((expr.ty.clone(), t.clone()))
        }
        (IrExprKind::OptionNone, TypeConstructorId::Option, [_]) => None,
        _ => return,
    };
    if payload_slot.is_some_and(|(have, want)| have != want) {
        return;
    }
    if let Ty::Applied(own, args) = &ir_val.ty
        && own == ctor
        && args.len() == slots.len()
        && args.iter().zip(slots).all(|(a, s)| is_default_width_of(a, s))
    {
        ir_val.ty = declared.clone();
    }
}

fn coerce_lambda_body(ir_val: &mut IrExpr, ret: &Ty, env: &TypeEnv) {
    let IrExprKind::Lambda { body, .. } = &mut ir_val.kind else { return };
    coerce_literal_to_sized(body, ret, env);
    if let Ty::Fn { ret: own, .. } = &mut ir_val.ty
        && **own != *ret
        && is_default_width_of(own, ret)
        && coerced_width(body) == Some(ret)
    {
        **own = ret.clone();
    }
}

fn coerced_width(e: &IrExpr) -> Option<&Ty> {
    match &e.kind {
        IrExprKind::Block { expr: Some(tail), .. } => coerced_width(tail),
        IrExprKind::If { then, .. } => coerced_width(then),
        IrExprKind::Match { arms, .. } => arms.first().and_then(|a| coerced_width(&a.body)),
        _ => Some(&e.ty),
    }
}

fn retype_scalar_literal(ir_val: &mut IrExpr, declared: &Ty) {
    let default = match declared {
        Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 => Ty::Int,
        Ty::Float32 | Ty::Float64 => Ty::Float,
        _ => return,
    };
    if is_default_numeric_tree(ir_val, &default) {
        stamp_numeric_tree(ir_val, declared);
    }
}

fn is_default_numeric_tree(e: &IrExpr, default: &Ty) -> bool {
    if e.ty != *default {
        return false;
    }
    let (neg_op, ops): (almide_ir::UnOp, &[BinOp]) = match (default, &e.kind) {
        (Ty::Int, IrExprKind::LitInt { .. }) | (Ty::Float, IrExprKind::LitFloat { .. }) => return true,
        (Ty::Int, _) => (
            almide_ir::UnOp::NegInt,
            &[BinOp::AddInt, BinOp::SubInt, BinOp::MulInt, BinOp::DivInt, BinOp::ModInt, BinOp::PowInt],
        ),
        (Ty::Float, _) => (
            almide_ir::UnOp::NegFloat,
            &[BinOp::AddFloat, BinOp::SubFloat, BinOp::MulFloat, BinOp::DivFloat, BinOp::ModFloat, BinOp::PowFloat],
        ),
        _ => return false,
    };
    match &e.kind {
        IrExprKind::UnOp { op, operand } if *op == neg_op => is_default_numeric_tree(operand, default),
        IrExprKind::BinOp { op, left, right } => {
            ops.contains(op)
                && is_default_numeric_tree(left, default)
                && is_default_numeric_tree(right, default)
        }
        _ => false,
    }
}

fn stamp_numeric_tree(e: &mut IrExpr, declared: &Ty) {
    e.ty = declared.clone();
    match &mut e.kind {
        IrExprKind::UnOp { operand, .. } => stamp_numeric_tree(operand, declared),
        IrExprKind::BinOp { left, right, .. } => {
            stamp_numeric_tree(left, declared);
            stamp_numeric_tree(right, declared);
        }
        _ => {}
    }
}

fn coerce_tuple_elements(ir_val: &mut IrExpr, elem_tys: &[Ty], env: &TypeEnv) {
    let IrExprKind::Tuple { elements } = &mut ir_val.kind else { return };
    if elements.len() != elem_tys.len() {
        return;
    }
    for (e, t) in elements.iter_mut().zip(elem_tys.iter()) {
        coerce_literal_to_sized(e, t, env);
    }
}

fn coerce_record_fields(ir_val: &mut IrExpr, decl_fields: &[(almide_base::intern::Sym, Ty)], env: &TypeEnv) {
    let IrExprKind::Record { fields, .. } = &mut ir_val.kind else { return };
    for (fname, fvalue) in fields.iter_mut() {
        if let Some((_, fty)) = decl_fields.iter().find(|(n, _)| n == fname) {
            coerce_literal_to_sized(fvalue, fty, env);
        }
    }
}

pub(crate) fn declared_record_ty(env: &TypeEnv, name: almide_base::intern::Sym, cur_mod: Option<&str>) -> Option<Ty> {
    if let Some((_, case)) = env.lookup_ctor_written(name.as_str(), cur_mod) {
        if let crate::types::VariantPayload::Record(fields) = &case.payload {
            return Some(Ty::Record { fields: fields.clone() });
        }
        return None;
    }
    if let Some(ty) = env.types.get(&name) {
        let resolved = env.resolve_named(ty);
        if matches!(resolved, Ty::Record { .. } | Ty::OpenRecord { .. }) {
            return Some(resolved);
        }
    }
    None
}

include!("pattern_lowering.rs");
