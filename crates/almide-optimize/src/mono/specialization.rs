use std::collections::HashMap;
use almide_ir::*;
use almide_lang::types::Ty;
use super::utils::ty_to_name;
use super::varid_remap::{collect_var_id, collect_varids_in_expr, remap_expr_varids};

pub(super) fn specialize_function(
    orig: &IrFunction,
    suffix: &str,
    bindings: &HashMap<String, Ty>,
    vt: &mut VarTable,
    globals: &std::collections::HashSet<VarId>,
    operator_requirements: &HashMap<(almide_base::intern::Sym, almide_base::intern::Sym), CallTarget>,
) -> IrFunction {
    let mut old_ids = Vec::new();
    for p in &orig.params { collect_var_id(p.var, &mut old_ids); }
    collect_varids_in_expr(&orig.body, &mut old_ids);

    let mut remap: HashMap<VarId, VarId> = HashMap::with_capacity(old_ids.len());
    for old in &old_ids {
        if remap.contains_key(old) || globals.contains(old) { continue; }
        let info = vt.get(*old);
        let (new_ty, mutability) = (substitute_ty(&info.ty, bindings), info.mutability);
        let new_id = vt.alloc_like(*old, new_ty, mutability);
        remap.insert(*old, new_id);
    }

    let params: Vec<IrParam> = orig.params.iter().enumerate().map(|(i, param)| {
        let open_key = format!("__open_{}", i);
        let new_ty = if let Some(concrete) = bindings.get(&open_key) {
            concrete.clone()
        } else {
            substitute_ty(&param.ty, bindings)
        };
        IrParam {
            var: remap.get(&param.var).copied().unwrap_or(param.var),
            ty: new_ty,
            ..param.clone()
        }
    }).collect();

    let mut body = orig.body.clone();
    substitute_expr_types(&mut body, bindings);
    if !operator_requirements.is_empty() {
        lower_requirement_operators(&mut body, operator_requirements);
    }
    remap_expr_varids(&mut body, &remap);
    if !operator_requirements.is_empty() {
        lower_protocol_order_calls(&mut body, operator_requirements, vt);
    }

    let spec_name = almide_ir::mono_instance_name(orig.name.as_str(), suffix);
    let param_tys: Vec<Ty> = params.iter().map(|p| p.ty.clone()).collect();
    rename_named_calls(&mut body, orig.name.as_str(), &spec_name, &param_tys);

    IrFunction {
        name: spec_name.into(),
        params,
        ret_ty: substitute_ty(&orig.ret_ty, bindings),
        body,
        generics: None,
        is_effect: orig.is_effect,
        is_test: orig.is_test,
        extern_attrs: orig.extern_attrs.clone(),
        export_attrs: orig.export_attrs.clone(),
        attrs: orig.attrs.clone(),
        visibility: orig.visibility.clone(),
        doc: None,
        blank_lines_before: 0,
        def_id: None,
        mutated_params: orig.mutated_params.clone(), module_origin: None,
    }
}

fn requirement_method(op: BinOp) -> Option<&'static str> {
    Some(match op {
        BinOp::AddInt | BinOp::AddFloat => "add",
        BinOp::SubInt | BinOp::SubFloat => "sub",
        BinOp::MulInt | BinOp::MulFloat => "mul",
        BinOp::DivInt | BinOp::DivFloat => "div",
        BinOp::ModInt | BinOp::ModFloat => "rem",
        _ => return None,
    })
}

fn operator_requirement_target(
    ty: &Ty, method: &str,
    table: &HashMap<(almide_base::intern::Sym, almide_base::intern::Sym), CallTarget>,
) -> Option<CallTarget> {
    let Ty::Named(name, _) = ty else { return None };
    let m = almide_base::intern::sym(method);
    table.get(&(*name, m)).cloned().or_else(|| {
        let bare = name.as_str().rsplit_once('.').map(|(_, b)| b)?;
        table.get(&(almide_base::intern::sym(bare), m)).cloned()
    })
}

fn lower_requirement_operators(
    expr: &mut IrExpr,
    table: &HashMap<(almide_base::intern::Sym, almide_base::intern::Sym), CallTarget>,
) {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
    struct Lower<'a> { table: &'a HashMap<(almide_base::intern::Sym, almide_base::intern::Sym), CallTarget> }
    impl IrMutVisitor for Lower<'_> {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            let span = expr.span;
            match &mut expr.kind {
                IrExprKind::BinOp { op, left, right } => {
                    if let Some(method) = requirement_method(*op) {
                        let Some(target) = operator_requirement_target(&left.ty, method, self.table) else { return };
                        let (l, r) = (std::mem::take(&mut **left), std::mem::take(&mut **right));
                        expr.kind = IrExprKind::Call { target, args: vec![l, r], type_args: vec![] };
                    } else if matches!(op, BinOp::Lt | BinOp::Gt | BinOp::Lte | BinOp::Gte) {
                        let Some(target) = operator_requirement_target(&left.ty, "compare", self.table) else { return };
                        let (l, r) = (std::mem::take(&mut **left), std::mem::take(&mut **right));
                        **left = IrExpr {
                            kind: IrExprKind::Call { target, args: vec![l, r], type_args: vec![] },
                            ty: Ty::Int, span, def_id: None,
                        };
                        **right = IrExpr { kind: IrExprKind::LitInt { value: 0 }, ty: Ty::Int, span, def_id: None };
                    }
                }
                IrExprKind::UnOp { op: UnOp::NegInt | UnOp::NegFloat, operand } => {
                    let Some(target) = operator_requirement_target(&operand.ty, "neg", self.table) else { return };
                    let a = std::mem::take(&mut **operand);
                    expr.kind = IrExprKind::Call { target, args: vec![a], type_args: vec![] };
                }
                _ => {}
            }
        }
    }
    Lower { table }.visit_expr_mut(expr);
}

fn lower_protocol_order_calls(
    expr: &mut IrExpr,
    table: &HashMap<(almide_base::intern::Sym, almide_base::intern::Sym), CallTarget>,
    vt: &mut VarTable,
) {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
    use almide_lang::types::constructor::TypeConstructorId as TC;
    struct Lower<'a> {
        table: &'a HashMap<(almide_base::intern::Sym, almide_base::intern::Sym), CallTarget>,
        vt: &'a mut VarTable,
    }
    fn mk(kind: IrExprKind, ty: Ty, span: Option<almide_base::Span>) -> IrExpr {
        IrExpr { kind, ty, span, def_id: None }
    }
    fn list_call(func: &str, args: Vec<IrExpr>, ty: Ty, span: Option<almide_base::Span>) -> IrExpr {
        let target = CallTarget::Module { module: almide_base::intern::sym("list"), func: almide_base::intern::sym(func), def_id: None };
        mk(IrExprKind::Call { target, args, type_args: vec![] }, ty, span)
    }
    impl Lower<'_> {
        fn var(&mut self, prefix: &str, ty: &Ty, span: Option<almide_base::Span>) -> (VarId, IrExpr) {
            let v = self.vt.alloc_fresh(prefix, ty.clone(), Mutability::Let, span);
            (v, mk(IrExprKind::Var { id: v }, ty.clone(), span))
        }
        fn with_comparator(&mut self, expr: &mut IrExpr, elem: &Ty, with: &str) {
            let Some(target) = operator_requirement_target(elem, "compare", self.table) else { return };
            let span = expr.span;
            let IrExprKind::Call { args, .. } = &mut expr.kind else { return };
            let xs = std::mem::take(&mut args[0]);
            let cmp = self.comparator(elem, |e| e, target, span);
            *expr = list_call(with, vec![xs, cmp], expr.ty.clone(), span);
        }
        fn comparator(&mut self, of: &Ty, key: impl Fn(IrExpr) -> IrExpr, target: CallTarget, span: Option<almide_base::Span>) -> IrExpr {
            let (a, ea) = self.var("__order_a", of, span);
            let (b, eb) = self.var("__order_b", of, span);
            let body = mk(IrExprKind::Call { target, args: vec![key(ea), key(eb)], type_args: vec![] }, Ty::Int, span);
            let ty = Ty::Fn { params: vec![of.clone(), of.clone()], ret: Box::new(Ty::Int), is_effect: false };
            mk(IrExprKind::Lambda { params: vec![(a, of.clone()), (b, of.clone())], body: Box::new(body), lambda_id: None }, ty, span)
        }
    }
    impl IrMutVisitor for Lower<'_> {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            let span = expr.span;
            let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &mut expr.kind else { return };
            if module.as_str() != "list" {
                return;
            }
            let func = func.as_str().to_owned();
            let elem = match args.first().map(|a| &a.ty) {
                Some(Ty::Applied(TC::List, e)) if e.len() == 1 => e[0].clone(),
                _ => return,
            };
            match (func.as_str(), args.len()) {
                ("sort", 1) => self.with_comparator(expr, &elem, "sort_with"),
                ("min", 1) => self.with_comparator(expr, &elem, "min_with"),
                ("max", 1) => self.with_comparator(expr, &elem, "max_with"),
                ("sort_by", 2) => {
                    let key_ty = match &args[1].ty {
                        Ty::Fn { ret, .. } => (**ret).clone(),
                        _ => return,
                    };
                    let Some(target) = operator_requirement_target(&key_ty, "compare", self.table) else { return };
                    let list_ty = args[0].ty.clone();
                    let pair = Ty::Tuple(vec![key_ty.clone(), elem.clone()].into());
                    let xs = std::mem::take(&mut args[0]);
                    let f = std::mem::take(&mut args[1]);
                    let (bound, xs_e) = if rereads_to_itself(&xs) {
                        (None, xs)
                    } else {
                        let (v, e) = self.var("__order_xs", &list_ty, span);
                        (Some(IrStmt { kind: IrStmtKind::Bind { var: v, mutability: Mutability::Let, ty: list_ty.clone(), value: xs }, span }), e)
                    };
                    let keys = list_call("map", vec![xs_e.clone(), f], Ty::list(key_ty.clone()), span);
                    let pairs = list_call("zip", vec![keys, xs_e], Ty::list(pair.clone()), span);
                    let first = |p: IrExpr| mk(IrExprKind::TupleIndex { object: Box::new(p), index: 0 }, key_ty.clone(), span);
                    let cmp = self.comparator(&pair, first, target, span);
                    let sorted = list_call("sort_with", vec![pairs, cmp], Ty::list(pair.clone()), span);
                    let halves = Ty::Tuple(vec![Ty::list(key_ty.clone()), expr.ty.clone()].into());
                    let unzipped = list_call("unzip", vec![sorted], halves, span);
                    let out = mk(IrExprKind::TupleIndex { object: Box::new(unzipped), index: 1 }, expr.ty.clone(), span);
                    *expr = match bound {
                        Some(stmt) => mk(IrExprKind::Block { stmts: vec![stmt], expr: Some(Box::new(out)) }, expr.ty.clone(), span),
                        None => out,
                    };
                }
                _ => {}
            }
        }
    }
    fn rereads_to_itself(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. } => true,
            IrExprKind::List { elements } => elements.iter().all(rereads_to_itself),
            _ => false,
        }
    }
    Lower { table, vt }.visit_expr_mut(expr);
}

fn rename_named_calls(expr: &mut IrExpr, from: &str, to: &str, param_tys: &[Ty]) {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
    use almide_base::intern::sym;

    struct Renamer<'a> { from: &'a str, to: &'a str, param_tys: &'a [Ty] }
    impl<'a> IrMutVisitor for Renamer<'a> {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &mut expr.kind {
                if name.as_str() == self.from && !at_other_types(args, self.param_tys) {
                    *name = sym(self.to);
                }
            }
        }
    }

    Renamer { from, to, param_tys }.visit_expr_mut(expr);
}

fn at_other_types(args: &[IrExpr], param_tys: &[Ty]) -> bool {
    let open = |t: &Ty| t.any_child_recursive(&|c| matches!(c, Ty::TypeVar(_) | Ty::Unknown));
    args.len() == param_tys.len()
        && args.iter().zip(param_tys).any(|(a, p)| !open(&a.ty) && !open(p) && a.ty != *p)
}

fn repair_binop_for_types(op: BinOp, left_ty: &Ty, right_ty: &Ty) -> BinOp {
    if let Some(repaired) = repair_binop_for_float(op, left_ty, right_ty) {
        return repaired;
    }
    repair_binop_for_str_or_list(op, left_ty, right_ty)
}

fn repair_binop_for_float(op: BinOp, left_ty: &Ty, right_ty: &Ty) -> Option<BinOp> {
    let is_float = |t: &Ty| matches!(t, Ty::Float | Ty::Float32);
    if !is_float(left_ty) && !is_float(right_ty) { return None; }
    match op {
        BinOp::AddInt => Some(BinOp::AddFloat),
        BinOp::SubInt => Some(BinOp::SubFloat),
        BinOp::MulInt => Some(BinOp::MulFloat),
        BinOp::DivInt => Some(BinOp::DivFloat),
        BinOp::ModInt => Some(BinOp::ModFloat),
        BinOp::PowInt => Some(BinOp::PowFloat),
        _ => None,
    }
}

fn repair_binop_for_str_or_list(op: BinOp, left_ty: &Ty, right_ty: &Ty) -> BinOp {
    if !matches!(op, BinOp::AddInt) { return op; }
    let is_str = |t: &Ty| matches!(t, Ty::String);
    let is_list = |t: &Ty| matches!(t, Ty::Applied(almide_lang::types::TypeConstructorId::List, _));
    if is_str(left_ty) || is_str(right_ty) { return BinOp::ConcatStr; }
    if is_list(left_ty) || is_list(right_ty) { return BinOp::ConcatList; }
    op
}

pub(super) fn substitute_ty(ty: &Ty, bindings: &HashMap<String, Ty>) -> Ty {
    match ty {
        Ty::TypeVar(name) => bindings.get(name.as_str()).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Named(name, args) if args.is_empty() && bindings.contains_key(name.as_str()) => {
            bindings[name.as_str()].clone()
        }
        Ty::OpenRecord { .. } => {
            for (_, concrete) in bindings.iter() {
                if let Ty::Named(_, _) | Ty::Record { .. } = concrete {
                    return concrete.clone();
                }
            }
            ty.map_children(&|child| substitute_ty(child, bindings))
        }
        _ => ty.map_children(&|child| substitute_ty(child, bindings)),
    }
}

fn substitute_expr_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    expr.ty = substitute_ty(&expr.ty, bindings);
    match &mut expr.kind {
        IrExprKind::BinOp { op, left, right } => {
            substitute_expr_types(left, bindings);
            substitute_expr_types(right, bindings);
            *op = repair_binop_for_types(*op, &left.ty, &right.ty);
        }
        IrExprKind::UnOp { .. } | IrExprKind::If { .. }
        | IrExprKind::ForIn { .. } | IrExprKind::While { .. } => substitute_control_types(expr, bindings),
        IrExprKind::Match { .. } => substitute_match_types(expr, bindings),
        IrExprKind::Block { .. } => substitute_block_types(expr, bindings),
        IrExprKind::Call { .. } => substitute_call_types(expr, bindings),
        IrExprKind::List { .. } | IrExprKind::Tuple { .. } | IrExprKind::Record { .. }
        | IrExprKind::SpreadRecord { .. } | IrExprKind::MapLiteral { .. }
        | IrExprKind::Fan { .. } | IrExprKind::RustMacro { .. } => substitute_container_literal_types(expr, bindings),
        IrExprKind::Range { .. } | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
        | IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }
        | IrExprKind::StringInterp { .. } => substitute_container_access_types(expr, bindings),
        IrExprKind::Lambda { body, params, .. } => {
            for (_, ty) in params { *ty = substitute_ty(ty, bindings); }
            substitute_expr_types(body, bindings);
        }
        IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
        | IrExprKind::OptionSome { .. } | IrExprKind::Try { .. }
       
        | IrExprKind::Unwrap { .. } | IrExprKind::ToOption { .. }
        | IrExprKind::Clone { .. } | IrExprKind::Deref { .. }
        | IrExprKind::Borrow { .. } | IrExprKind::BoxNew { .. }
        | IrExprKind::RcWrap { .. } | IrExprKind::ToVec { .. }
        | IrExprKind::OptionalChain { .. } | IrExprKind::UnwrapOr { .. } => substitute_wrap_types(expr, bindings),
        _ => {}
    }
}

fn substitute_control_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    match &mut expr.kind {
        IrExprKind::UnOp { operand, .. } => substitute_expr_types(operand, bindings),
        IrExprKind::If { cond, then, else_ } => {
            substitute_expr_types(cond, bindings);
            substitute_expr_types(then, bindings);
            substitute_expr_types(else_, bindings);
        }
        IrExprKind::ForIn { iterable, body, .. } => {
            substitute_expr_types(iterable, bindings);
            for s in body { substitute_stmt_types(s, bindings); }
        }
        IrExprKind::While { cond, body } => {
            substitute_expr_types(cond, bindings);
            for s in body { substitute_stmt_types(s, bindings); }
        }
        _ => unreachable!(),
    }
}

fn substitute_block_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    let IrExprKind::Block { stmts, expr } = &mut expr.kind else { unreachable!() };
    for s in stmts { substitute_stmt_types(s, bindings); }
    if let Some(e) = expr { substitute_expr_types(e, bindings); }
}

fn substitute_container_literal_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    match &mut expr.kind {
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } | IrExprKind::Fan { exprs: elements } => {
            for e in elements { substitute_expr_types(e, bindings); }
        }
        IrExprKind::Record { fields, .. } => {
            for (_, e) in fields { substitute_expr_types(e, bindings); }
        }
        IrExprKind::SpreadRecord { base, fields } => {
            substitute_expr_types(base, bindings);
            for (_, e) in fields { substitute_expr_types(e, bindings); }
        }
        IrExprKind::MapLiteral { entries } => {
            for (k, v) in entries {
                substitute_expr_types(k, bindings);
                substitute_expr_types(v, bindings);
            }
        }
        IrExprKind::RustMacro { args, .. } => {
            for a in args { substitute_expr_types(a, bindings); }
        }
        _ => unreachable!(),
    }
}

fn substitute_container_access_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    match &mut expr.kind {
        IrExprKind::Range { start, end, .. } => {
            substitute_expr_types(start, bindings);
            substitute_expr_types(end, bindings);
        }
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => {
            substitute_expr_types(object, bindings);
        }
        IrExprKind::IndexAccess { object, index } => {
            substitute_expr_types(object, bindings);
            substitute_expr_types(index, bindings);
        }
        IrExprKind::MapAccess { object, key } => {
            substitute_expr_types(object, bindings);
            substitute_expr_types(key, bindings);
        }
        IrExprKind::StringInterp { parts } => {
            for part in parts {
                if let IrStringPart::Expr { expr } = part {
                    substitute_expr_types(expr, bindings);
                }
            }
        }
        _ => unreachable!(),
    }
}

fn substitute_wrap_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    match &mut expr.kind {
        IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } | IrExprKind::Try { expr }
       
        | IrExprKind::Unwrap { expr } | IrExprKind::ToOption { expr }
        | IrExprKind::Clone { expr } | IrExprKind::Deref { expr }
        | IrExprKind::Borrow { expr, .. } | IrExprKind::BoxNew { expr }
        | IrExprKind::RcWrap { expr, .. } | IrExprKind::ToVec { expr }
        | IrExprKind::OptionalChain { expr, .. } => substitute_expr_types(expr, bindings),
        IrExprKind::UnwrapOr { expr, fallback } => {
            substitute_expr_types(expr, bindings);
            substitute_expr_types(fallback, bindings);
        }
        _ => unreachable!(),
    }
}

fn substitute_match_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    let IrExprKind::Match { subject, arms } = &mut expr.kind else { unreachable!() };
    substitute_expr_types(subject, bindings);
    for arm in arms {
        substitute_pattern_types(&mut arm.pattern, bindings);
        if let Some(g) = &mut arm.guard { substitute_expr_types(g, bindings); }
        substitute_expr_types(&mut arm.body, bindings);
    }
}

fn substitute_call_types(expr: &mut IrExpr, bindings: &HashMap<String, Ty>) {
    let IrExprKind::Call { target, args, .. } = &mut expr.kind else { unreachable!() };
    let mut specialized: Option<(CallTarget, Option<IrExpr>)> = None;
    match target {
        CallTarget::Method { object, method } => {
            let was_generic = matches!(object.ty, Ty::TypeVar(_));
            substitute_expr_types(object, bindings);
            if let Some(t) = requirement_target(method.as_str(), bindings) {
                specialized = Some((t, Some((**object).clone())));
            } else if was_generic && !method.contains('.') {
                if let Some(module) = object.ty.stdlib_module()
                    .filter(|m| almide_lang::stdlib_info::resolve_ufcs_candidates(method.as_str()).contains(m))
                {
                    let t = CallTarget::Module { module: almide_base::intern::sym(module), func: *method, def_id: None };
                    specialized = Some((t, Some((**object).clone())));
                }
            }
        }
        CallTarget::Named { name } => {
            if let Some(t) = requirement_target(name.as_str(), bindings) {
                specialized = Some((t, None));
            }
        }
        CallTarget::Computed { callee: object } => {
            substitute_expr_types(object, bindings);
        }
        _ => {}
    }
    if let Some((t, receiver)) = specialized {
        *target = t;
        if let Some(r) = receiver { args.insert(0, r); }
    }
    for a in args { substitute_expr_types(a, bindings); }
}

fn requirement_target(key: &str, bindings: &HashMap<String, Ty>) -> Option<CallTarget> {
    let (tv_name, method_name) = key.split_once('.')?;
    let concrete_ty = bindings.get(tv_name)?;
    if let Some(module) = concrete_ty.owning_module() {
        let func = match ty_to_name(concrete_ty) {
            Some(n) => almide_lang::stdlib_info::requirement_fn_name(&n, method_name),
            None => method_name.to_string(),
        };
        return Some(CallTarget::Module {
            module: almide_base::intern::sym(module),
            func: almide_base::intern::sym(&func),
            def_id: None,
        });
    }
    let concrete_name = ty_to_name(concrete_ty)?;
    let bare = concrete_name.rsplit_once('.').map_or(concrete_name.as_str(), |(_, t)| t);
    let public = almide_lang::stdlib_info::requirement_public_name(method_name);
    Some(CallTarget::Named { name: almide_base::intern::sym(&format!("{}.{}", bare, public)) })
}

fn substitute_pattern_types(pattern: &mut IrPattern, bindings: &HashMap<String, Ty>) {
    match pattern {
        IrPattern::Bind { ty, .. } => { *ty = substitute_ty(ty, bindings); }
        IrPattern::Constructor { args, .. } => { for a in args { substitute_pattern_types(a, bindings); } }
        IrPattern::Tuple { elements } => { for e in elements { substitute_pattern_types(e, bindings); } }
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => { substitute_pattern_types(inner, bindings); }
        IrPattern::RecordPattern { fields, .. } => { for f in fields { if let Some(p) = &mut f.pattern { substitute_pattern_types(p, bindings); } } }
        IrPattern::As { ty, inner, .. } => {
            *ty = substitute_ty(ty, bindings);
            substitute_pattern_types(inner, bindings);
        }
        IrPattern::List { elements, rest } => {
            for e in elements { substitute_pattern_types(e, bindings); }
            if let Some(r) = rest { substitute_pattern_types(r, bindings); }
        }
        IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => {}
    }
}

fn substitute_stmt_types(stmt: &mut IrStmt, bindings: &HashMap<String, Ty>) {
    match &mut stmt.kind {
        IrStmtKind::Bind { value, ty, .. } => {
            *ty = substitute_ty(ty, bindings);
            substitute_expr_types(value, bindings);
        }
        IrStmtKind::BindDestructure { pattern, value } => {
            substitute_pattern_types(pattern, bindings);
            substitute_expr_types(value, bindings);
        }
        IrStmtKind::Assign { value, .. } => {
            substitute_expr_types(value, bindings);
        }
        IrStmtKind::IndexAssign { index, value, .. } => {
            substitute_expr_types(index, bindings);
            substitute_expr_types(value, bindings);
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            substitute_expr_types(key, bindings);
            substitute_expr_types(value, bindings);
        }
        IrStmtKind::FieldAssign { value, .. } => substitute_expr_types(value, bindings),
        IrStmtKind::ListSwap { a, b, .. } => {
            substitute_expr_types(a, bindings);
            substitute_expr_types(b, bindings);
        }
        IrStmtKind::ListReverse { end, .. } | IrStmtKind::ListRotateLeft { end, .. } => {
            substitute_expr_types(end, bindings);
        }
        IrStmtKind::ListCopySlice { len, .. } => {
            substitute_expr_types(len, bindings);
        }
        IrStmtKind::Expr { expr } => substitute_expr_types(expr, bindings),
        IrStmtKind::Guard { cond, else_ } => {
            substitute_expr_types(cond, bindings);
            substitute_expr_types(else_, bindings);
        }
        IrStmtKind::Comment { .. } | IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => {}
    }
}
