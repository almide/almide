use crate::visit::IrVisitor;
use crate::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use crate::*;
use almide_base::intern::sym;
use almide_lang::types::Ty;

/// Apply the move-mode rewrite program-wide. Returns `true` when anything
/// changed. See the module doc for the exact convention and exclusions.
pub fn lower_mut_params_move_mode(program: &mut IrProgram) -> bool {
    let hoisted = crate::call_writes::hoist_operands_before_mut_places(program);
    crate::mut_param_option_bang::spell_option_exits(program);
    let mut_fns = collect_mut_fns(program);
    if mut_fns.is_empty() {
        return hoisted;
    }
    let never_err_fns = crate::mut_param_unpropagated::never_err_effect_fn_keys_among(program, &|f| {
        matches!(crate::mut_param_err_carry::channel_err_ty(f), Ty::String)
    });
    let never_err: std::collections::HashSet<String> =
        never_err_fns.iter().filter(|k| mut_fns.contains_key(k.as_str())).cloned().collect();
    let carry = crate::mut_param_err_carry::carry_keys(program, |k| mut_fns.contains_key(k), &never_err_fns);
    rewrite_signatures(program, &mut_fns);
    rewrite_call_sites(program, &mut_fns, &carry);
    crate::mut_param_err_carry::carry_bodies(program, &mut_fns, &carry);
    crate::mut_param_unpropagated::settle(program, &never_err);
    fold_tail_writebacks(program, &mut_fns);
    crate::mut_param_tail_value::fold_value_tail_writebacks(program, &mut_fns);
    hoist_branch_writebacks(program);
    true
}

fn hoist_branch_writebacks(program: &mut IrProgram) {
    {
        let mut h = WritebackHoister { vt: &mut program.var_table };
        for func in program.functions.iter_mut() {
            h.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            h.visit_expr_mut(&mut tl.value);
        }
    }
    for m in &mut program.modules {
        let mut h = WritebackHoister { vt: &mut m.var_table };
        for func in m.functions.iter_mut() {
            h.visit_expr_mut(&mut func.body);
        }
        for tl in &mut m.top_lets {
            h.visit_expr_mut(&mut tl.value);
        }
    }
}

struct WritebackHoister<'a> {
    vt: &'a mut VarTable,
}

fn as_writeback_block(e: &IrExpr) -> Option<(VarId, &IrExpr, Option<Ty>)> {
    let IrExprKind::Block { stmts, expr } = &e.kind else { return None };
    if stmts.len() != 2 {
        return None;
    }
    let IrStmtKind::Assign { var: p, value: av } = &stmts[1].kind else { return None };
    match (&stmts[0].kind, expr.as_deref().map(|t| &t.kind)) {
        (IrStmtKind::Bind { var: buf, value: call, .. }, None | Some(IrExprKind::Unit))
            if matches!(&av.kind, IrExprKind::Var { id } if id == buf)
                && matches!(call.kind, IrExprKind::Call { .. }) =>
        {
            Some((*p, call, None))
        }
        (
            IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value: call },
            Some(IrExprKind::Var { id: tail_id }),
        ) if matches!(call.kind, IrExprKind::Call { .. }) => {
            let [IrPattern::Bind { var: res, ty: res_ty }, IrPattern::Bind { var: buf, .. }] =
                elements.as_slice()
            else {
                return None;
            };
            if tail_id == res && matches!(&av.kind, IrExprKind::Var { id } if id == buf) {
                Some((*p, call, Some(res_ty.clone())))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn assigns_var(e: &IrExpr, var: VarId) -> bool {
    struct Scan {
        var: VarId,
        hit: bool,
    }
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Assign { var, .. } = &s.kind
                && *var == self.var
            {
                self.hit = true;
            }
            if !self.hit {
                crate::visit::walk_stmt(self, s);
            }
        }
    }
    let mut s = Scan { var, hit: false };
    crate::visit::IrVisitor::visit_expr(&mut s, e);
    s.hit
}

impl WritebackHoister<'_> {
    fn try_hoist(&mut self, e: &mut IrExpr) -> bool {
        let arms: Vec<&IrExpr> = match &e.kind {
            IrExprKind::If { then, else_, .. } => vec![then, else_],
            IrExprKind::Match { arms, .. } => arms.iter().map(|a| &a.body).collect(),
            _ => return false,
        };
        let mut agreed: Option<(VarId, Option<Ty>)> = None;
        for a in &arms {
            if let Some((p, _, ref orig)) = as_writeback_block(a) {
                match &agreed {
                    None => agreed = Some((p, orig.clone())),
                    Some((q, prev)) if *q == p && prev == orig => {}
                    _ => return false,
                }
            }
        }
        let Some((p, orig_ty)) = agreed else { return false };
        for a in &arms {
            if as_writeback_block(a).is_none() && assigns_var(a, p) {
                return false;
            }
        }
        if let IrExprKind::Match { subject, arms, .. } = &e.kind {
            if assigns_var(subject, p) {
                return false;
            }
            for a in arms.iter() {
                if let Some(g) = &a.guard
                    && assigns_var(g, p)
                {
                    return false;
                }
            }
        }
        if let IrExprKind::If { cond, .. } = &e.kind
            && assigns_var(cond, p)
        {
            return false;
        }
        let mut_ty = self.vt.get(p).ty.clone();
        let p_read = |ty: Ty| IrExpr {
            kind: IrExprKind::Var { id: p },
            ty,
            span: None,
            def_id: None,
        };
        let span = e.span;
        match orig_ty {
            None => {
                let rewrite = |arm: &mut IrExpr, mut_ty: &Ty| {
                    if let Some((_, _, _)) = as_writeback_block(arm) {
                        let IrExprKind::Block { stmts, .. } = &mut arm.kind else { unreachable!() };
                        let IrStmtKind::Bind { value, .. } = stmts.remove(0).kind else {
                            unreachable!()
                        };
                        *arm = value;
                    } else {
                        let inner = std::mem::replace(
                            arm,
                            IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
                        );
                        arm.kind = IrExprKind::Block {
                            stmts: vec![IrStmt {
                                kind: IrStmtKind::Expr { expr: inner },
                                span: None,
                            }],
                            expr: Some(Box::new(IrExpr {
                                kind: IrExprKind::Var { id: p },
                                ty: mut_ty.clone(),
                                span: None,
                                def_id: None,
                            })),
                        };
                    }
                    arm.ty = mut_ty.clone();
                };
                match &mut e.kind {
                    IrExprKind::If { then, else_, .. } => {
                        rewrite(then, &mut_ty);
                        rewrite(else_, &mut_ty);
                    }
                    IrExprKind::Match { arms, .. } => {
                        for a in arms.iter_mut() {
                            rewrite(&mut a.body, &mut_ty);
                        }
                    }
                    _ => unreachable!(),
                }
                let branch = std::mem::replace(
                    e,
                    IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None },
                );
                let mut branch = branch;
                branch.ty = mut_ty.clone();
                e.kind = IrExprKind::Block {
                    stmts: vec![IrStmt {
                        kind: IrStmtKind::Assign { var: p, value: branch },
                        span,
                    }],
                    expr: None,
                };
                e.ty = Ty::Unit;
            }
            Some(orig) => {
                let tuple_ty = Ty::Tuple(vec![orig.clone(), mut_ty.clone()].into());
                let rewrite = |arm: &mut IrExpr, tuple_ty: &Ty, orig: &Ty, mut_ty: &Ty| {
                    if as_writeback_block(arm).is_some() {
                        let IrExprKind::Block { stmts, .. } = &mut arm.kind else { unreachable!() };
                        let IrStmtKind::BindDestructure { value, .. } = stmts.remove(0).kind
                        else {
                            unreachable!()
                        };
                        *arm = value;
                    } else {
                        let inner = std::mem::replace(
                            arm,
                            IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
                        );
                        arm.kind = IrExprKind::Tuple {
                            elements: vec![inner, IrExpr {
                                kind: IrExprKind::Var { id: p },
                                ty: mut_ty.clone(),
                                span: None,
                                def_id: None,
                            }],
                        };
                        let _ = orig;
                    }
                    arm.ty = tuple_ty.clone();
                };
                match &mut e.kind {
                    IrExprKind::If { then, else_, .. } => {
                        rewrite(then, &tuple_ty, &orig, &mut_ty);
                        rewrite(else_, &tuple_ty, &orig, &mut_ty);
                    }
                    IrExprKind::Match { arms, .. } => {
                        for a in arms.iter_mut() {
                            rewrite(&mut a.body, &tuple_ty, &orig, &mut_ty);
                        }
                    }
                    _ => unreachable!(),
                }
                let res = self.vt.alloc(sym("__mp_hres"), orig.clone(), Mutability::Let, None);
                let buf = self.vt.alloc(sym("__mp_hbuf"), mut_ty.clone(), Mutability::Let, None);
                let mut branch = std::mem::replace(
                    e,
                    IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None },
                );
                branch.ty = tuple_ty.clone();
                e.kind = IrExprKind::Block {
                    stmts: vec![
                        IrStmt {
                            kind: IrStmtKind::BindDestructure {
                                pattern: IrPattern::Tuple {
                                    elements: vec![
                                        IrPattern::Bind { var: res, ty: orig.clone() },
                                        IrPattern::Bind { var: buf, ty: mut_ty.clone() },
                                    ],
                                },
                                value: branch,
                            },
                            span,
                        },
                        IrStmt {
                            kind: IrStmtKind::Assign {
                                var: p,
                                value: IrExpr {
                                    kind: IrExprKind::Var { id: buf },
                                    ty: mut_ty.clone(),
                                    span: None,
                                    def_id: None,
                                },
                            },
                            span,
                        },
                    ],
                    expr: Some(Box::new(IrExpr {
                        kind: IrExprKind::Var { id: res },
                        ty: orig.clone(),
                        span: None,
                        def_id: None,
                    })),
                };
                e.ty = orig;
            }
        }
        let _ = p_read;
        true
    }
}

impl IrMutVisitor for WritebackHoister<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        if matches!(expr.kind, IrExprKind::If { .. } | IrExprKind::Match { .. }) {
            self.try_hoist(expr);
        }
    }
}

fn fold_tail_writebacks(program: &mut IrProgram, mut_fns: &MutFns) {
    for func in program.functions.iter_mut() {
        fold_one_fn_tail_writebacks(func, "", mut_fns);
    }
    for m in program.modules.iter_mut() {
        let scope = m.name.to_string();
        for func in m.functions.iter_mut() {
            fold_one_fn_tail_writebacks(func, &scope, mut_fns);
        }
    }
}

fn fold_one_fn_tail_writebacks(func: &mut IrFunction, scope: &str, mut_fns: &MutFns) {
    let Some(&(idx, ref mut_ty, was_unit, _, ref extra)) = mut_fns.get(&scope_key(scope, func.name.as_str())) else { return };
    if !was_unit || !extra.is_empty() {
        return;
    }
    let Some(p) = func.params.get(idx).map(|prm| prm.var) else { return };
    let IrExprKind::Block { stmts, expr: tail } = &mut func.body.kind else { return };
    if !matches!(tail.as_deref().map(|t| &t.kind), Some(IrExprKind::Var { id }) if *id == p) {
        return;
    }
    let Some(last) = stmts.last_mut() else { return };
    let IrStmtKind::Expr { expr: if_expr } = &mut last.kind else { return };
    if !matches!(if_expr.kind, IrExprKind::If { .. } | IrExprKind::Match { .. }) {
        return;
    }
    let mut folded = if_expr.clone();
    if !fold_if_arms(&mut folded, p, mut_ty, scope, mut_fns) {
        return;
    }
    folded.ty = mut_ty.clone();
    stmts.pop();
    *tail = Some(Box::new(folded));
}

fn fold_if_arms(e: &mut IrExpr, p: VarId, mut_ty: &Ty, scope: &str, mut_fns: &MutFns) -> bool {
    if let IrExprKind::If { then, else_, .. } = &mut e.kind {
        e.ty = mut_ty.clone();
        return fold_if_arms(then, p, mut_ty, scope, mut_fns) && fold_if_arms(else_, p, mut_ty, scope, mut_fns);
    }
    if let IrExprKind::Match { arms, .. } = &mut e.kind {
        e.ty = mut_ty.clone();
        return arms
            .iter_mut()
            .all(|arm| fold_if_arms(&mut arm.body, p, mut_ty, scope, mut_fns));
    }
    let param_read = |span| IrExpr {
        kind: IrExprKind::Var { id: p },
        ty: mut_ty.clone(),
        span,
        def_id: None,
    };
    if let IrExprKind::Block { stmts: _, expr } = &mut e.kind {
        if let Some(t) = expr.as_deref_mut()
            && matches!(
                t.kind,
                IrExprKind::Block { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. }
            )
        {
            if !fold_if_arms(t, p, mut_ty, scope, mut_fns) {
                return false;
            }
            e.ty = mut_ty.clone();
            return true;
        }
    }
    if let IrExprKind::Block { stmts, expr } = &mut e.kind {
        if matches!(expr.as_deref().map(|t| &t.kind), None | Some(IrExprKind::Unit))
            && stmts.len() >= 2
        {
            let is_wb = {
                let assign_ok = matches!(
                    &stmts[stmts.len() - 1].kind,
                    IrStmtKind::Assign { var, value } if *var == p
                        && matches!(&value.kind, IrExprKind::Var { .. })
                );
                let bind_call = match &stmts[stmts.len() - 2].kind {
                    IrStmtKind::Bind { value, .. } => {
                        let inner = match &value.kind {
                            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => expr,
                            _ => value,
                        };
                        matches!(&inner.kind,
                            IrExprKind::Call { target, args, .. }
                                if mut_call_spelling(target).is_some_and(|name| mut_fns.contains_key(&name) || mut_fns.contains_key(&scope_key(scope, &name)))
                                    && args.iter().any(|a| matches!(&a.kind, IrExprKind::Var { id } if *id == p)))
                    }
                    _ => false,
                };
                assign_ok && bind_call
            };
            if is_wb {
                stmts.pop();
                let Some(IrStmt { kind: IrStmtKind::Bind { value, .. }, .. }) = stmts.pop() else {
                    unreachable!("is_wb checked the bind");
                };
                e.ty = mut_ty.clone();
                let IrExprKind::Block { expr, .. } = &mut e.kind else { unreachable!() };
                *expr = Some(Box::new(value));
                return true;
            }
        }
        if matches!(expr.as_deref().map(|t| &t.kind), None | Some(IrExprKind::Unit)) {
            let span = e.span;
            e.ty = mut_ty.clone();
            let IrExprKind::Block { expr, .. } = &mut e.kind else { unreachable!() };
            *expr = Some(Box::new(param_read(span)));
            return true;
        }
        return false;
    }
    if matches!(e.kind, IrExprKind::Unit) {
        *e = param_read(e.span);
        return true;
    }
    if matches!(e.ty, Ty::Unit) {
        let span = e.span;
        let leaf = std::mem::replace(e, param_read(span));
        e.kind = IrExprKind::Block {
            stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: leaf }, span }],
            expr: Some(Box::new(param_read(span))),
        };
        return true;
    }
    false
}

pub(crate) fn scope_key(scope: &str, name: &str) -> String {
    format!("{scope}\u{1}{name}")
}

pub(crate) fn call_spelling(target: &CallTarget) -> Option<String> {
    match target {
        CallTarget::Named { name } => Some(name.to_string()),
        CallTarget::Module { module, .. }
            if almide_lang::stdlib_info::is_any_stdlib(module.as_str()) =>
        {
            None
        }
        CallTarget::Module { module, func, .. } => Some(format!("{module}.{func}")),
        CallTarget::Method { .. } | CallTarget::Computed { .. } => None,
    }
}

pub(crate) fn mut_call_spelling(target: &CallTarget) -> Option<String> {
    match target {
        CallTarget::Module { module, func, .. }
            if almide_lang::stdlib_info::is_any_stdlib(module.as_str())
                && crate::mut_args::stdlib_fn_has_almide_body(module.as_str(), func.as_str()) =>
        {
            Some(format!("{module}.{func}"))
        }
        _ => call_spelling(target),
    }
}

fn collect_mut_fns(program: &IrProgram) -> MutFns {
    let mut name_count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut method_count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for func in program.functions.iter() {
        *name_count.entry(scope_key("", func.name.as_str())).or_insert(0) += 1;
        if func.name.as_str().contains('.') {
            *method_count.entry(func.name.to_string()).or_insert(0) += 1;
        }
    }
    for m in &program.modules {
        for func in &m.functions {
            *name_count.entry(scope_key(m.name.as_str(), func.name.as_str())).or_insert(0) += 1;
            if func.name.as_str().contains('.') {
                *method_count.entry(func.name.to_string()).or_insert(0) += 1;
            }
        }
    }
    let mut mut_fns: MutFns = std::collections::HashMap::new();
    for func in program.functions.iter() {
        if let Some(entry) = mut_fn_entry(func, name_count.get(&scope_key("", func.name.as_str())).copied().unwrap_or(0)) {
            mut_fns.insert(scope_key("", func.name.as_str()), entry);
        }
    }
    for m in &program.modules {
        for func in &m.functions {
            if let Some(entry) = mut_fn_entry(func, name_count.get(&scope_key(m.name.as_str(), func.name.as_str())).copied().unwrap_or(0)) {
                mut_fns.insert(
                    format!(
                        "almide_rt_{}_{}",
                        almide_base::names::module_ident(m.name.as_str()),
                        func.name.as_str().replace('.', "_")
                    ),
                    entry.clone(),
                );
                mut_fns.insert(format!("{}.{}", m.name.as_str(), func.name.as_str()), entry.clone());
                if method_count.get(func.name.as_str()) == Some(&1) {
                    mut_fns.insert(func.name.to_string(), entry.clone());
                }
                mut_fns.insert(scope_key(m.name.as_str(), func.name.as_str()), entry);
            }
        }
    }
    if almide_base::env::flag("ALMIDE_MP_PROBE") {
        for (k, v) in &mut_fns {
            eprintln!("[mp] fn {} → {:?}", k, v);
        }
    }
    mut_fns
}

fn mut_fn_entry(func: &IrFunction, same_scope_count: usize) -> Option<MutEntry> {
    let probe = almide_base::env::flag("ALMIDE_MP_PROBE");
    if func.mutated_params.is_empty() {
        return None;
    }
    if same_scope_count != 1 {
        if probe {
            eprintln!("[mp-reject] {} same_scope_count={}", func.name, same_scope_count);
        }
        return None;
    }
    let mut idxs = func.mutated_params.clone();
    idxs.sort_unstable();
    idxs.dedup();
    let idx = idxs[0];
    let p = func.params.get(idx)?;
    let mut extra = Vec::new();
    for &i in &idxs[1..] {
        extra.push((i, func.params.get(i)?.ty.clone()));
    }
    let was_unit = matches!(func.ret_ty, Ty::Unit);
    let Some(payload) = value_payload_ty(func) else {
        if probe {
            eprintln!("[mp-reject] {} declared-Result effect fn with a non-String err carrier", func.name);
        }
        return None;
    };
    Some((idx, p.ty.clone(), was_unit, payload, extra))
}

fn value_payload_ty(func: &IrFunction) -> Option<Ty> {
    match single_layer_ok_ty(func) {
        Some((ok_ty, err_ty)) => {
            (matches!(err_ty, Ty::String) || crate::mut_param_err_carry::pairable(&func.body, &err_ty)).then_some(ok_ty)
        }
        None => Some(func.ret_ty.clone()),
    }
}

fn single_layer_ok_ty(func: &IrFunction) -> Option<(Ty, Ty)> {
    if !err_channel(func) {
        return None;
    }
    Some((func.ret_ty.result_ok_ty()?, func.ret_ty.result_err_ty()?))
}

pub(crate) fn err_channel(func: &IrFunction) -> bool {
    func.is_effect
        || func
            .ret_ty
            .result_err_ty()
            .is_some_and(|e| !matches!(e, Ty::Unknown) && crate::mut_param_err_carry::pairable(&func.body, &e))
}

fn rewrite_signatures(program: &mut IrProgram, mut_fns: &MutFns) {
    let vt = &mut program.var_table;
    for func in program.functions.iter_mut() {
        rewrite_one_signature(func, "", vt, mut_fns);
    }
    for m in program.modules.iter_mut() {
        let scope = m.name.to_string();
        let mvt = &mut m.var_table;
        for func in m.functions.iter_mut() {
            rewrite_one_signature(func, &scope, mvt, mut_fns);
        }
    }
}

fn rewrite_one_signature(func: &mut IrFunction, scope: &str, vt: &mut VarTable, mut_fns: &MutFns) {
    let Some((entry_idx, _, was_unit, _, extra)) = mut_fns.get(&scope_key(scope, func.name.as_str())).cloned() else { return };
    let Some(&mut_idx) = func.mutated_params.iter().min() else { return };
    if mut_idx != entry_idx {
        return;
    }
    let mut_var = func.params[mut_idx].var;
    let mut_ty = func.params[mut_idx].ty.clone();
    if !extra.is_empty() {
        let mut bufs = vec![(mut_var, mut_ty)];
        bufs.extend(extra.iter().map(|(i, t)| (func.params[*i].var, t.clone())));
        rewrite_multi_body(func, vt, &bufs, was_unit);
    } else if was_unit {
        rewrite_unit_body(func, mut_var, mut_ty);
    } else {
        rewrite_value_body(func, vt, mut_var, mut_ty);
    }
    func.mutated_params.clear();
}

fn rewrite_multi_body(func: &mut IrFunction, vt: &mut VarTable, bufs: &[(VarId, Ty)], was_unit: bool) {
    let channel = err_channel(func);
    let single_layer = single_layer_ok_ty(func).map(|(ok_ty, _)| ok_ty);
    let orig_ty = single_layer.clone().unwrap_or_else(|| func.ret_ty.clone());
    let mut elems: Vec<Ty> = if was_unit { vec![] } else { vec![orig_ty.clone()] };
    elems.extend(bufs.iter().map(|(_, t)| t.clone()));
    let tuple_ty = Ty::Tuple(elems.into());
    func.ret_ty = tuple_ty.clone();
    let reads = || bufs.iter().map(|(v, t)| var_read(*v, t.clone())).collect::<Vec<_>>();
    let mut old_body = std::mem::replace(&mut func.body, unit_placeholder());
    if let Some(ok_ty) = &single_layer {
        strip_ok_layer(&mut old_body, ok_ty);
    }
    let ty = tuple_ty.clone();
    pair_guard_exits(&mut old_body, channel.then_some(&orig_ty), &tuple_ty, &mut |e| {
        let span = e.span;
        let mut elements = if was_unit { vec![] } else { vec![e.clone()] };
        elements.extend(reads());
        let tuple = IrExpr { kind: IrExprKind::Tuple { elements }, ty: ty.clone(), span, def_id: None };
        if was_unit {
            IrExpr {
                kind: IrExprKind::Block {
                    stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: e }, span: None }],
                    expr: Some(Box::new(tuple)),
                },
                ty: ty.clone(),
                span,
                def_id: None,
            }
        } else {
            tuple
        }
    });
    let (stmt, mut elements) = if was_unit {
        (IrStmt { kind: IrStmtKind::Expr { expr: old_body }, span: None }, vec![])
    } else {
        let ret_var = vt.alloc(sym("__mp_ret"), orig_ty.clone(), Mutability::Let, None);
        let bind = IrStmt {
            kind: IrStmtKind::Bind { var: ret_var, mutability: Mutability::Let, ty: orig_ty.clone(), value: old_body },
            span: None,
        };
        (bind, vec![var_read(ret_var, orig_ty)])
    };
    elements.extend(reads());
    let tuple = IrExpr { kind: IrExprKind::Tuple { elements }, ty: tuple_ty.clone(), span: None, def_id: None };
    func.body = IrExpr {
        kind: IrExprKind::Block { stmts: vec![stmt], expr: Some(Box::new(tuple)) },
        ty: tuple_ty,
        span: None,
        def_id: None,
    };
}

fn rewrite_unit_body(func: &mut IrFunction, mut_var: VarId, mut_ty: Ty) {
    let channel = err_channel(func);
    func.ret_ty = mut_ty.clone();
    let mut old_body = std::mem::replace(&mut func.body, unit_placeholder());
    let new_ret = func.ret_ty.clone();
    pair_guard_exits(&mut old_body, channel.then_some(&Ty::Unit), &new_ret, &mut |e| IrExpr {
        ty: mut_ty.clone(),
        span: e.span,
        def_id: None,
        kind: IrExprKind::Block {
            stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: e }, span: None }],
            expr: Some(Box::new(var_read(mut_var, mut_ty.clone()))),
        },
    });
    func.body = IrExpr {
        kind: IrExprKind::Block {
            stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: old_body }, span: None }],
            expr: Some(Box::new(var_read(mut_var, mut_ty))),
        },
        ty: func.ret_ty.clone(),
        span: None,
        def_id: None,
    };
}

fn rewrite_value_body(func: &mut IrFunction, vt: &mut VarTable, mut_var: VarId, mut_ty: Ty) {
    let channel = err_channel(func);
    let single_layer = single_layer_ok_ty(func).map(|(ok_ty, _)| ok_ty);
    let orig_ty = single_layer.clone().unwrap_or_else(|| func.ret_ty.clone());
    let tuple_ty = Ty::Tuple(vec![orig_ty.clone(), mut_ty.clone()].into());
    func.ret_ty = tuple_ty.clone();
    let ret_var = vt.alloc(sym("__mp_ret"), orig_ty.clone(), Mutability::Let, None);
    let mut old_body = std::mem::replace(&mut func.body, unit_placeholder());
    if let Some(ok_ty) = &single_layer {
        strip_ok_layer(&mut old_body, ok_ty);
    }
    pair_guard_exits(&mut old_body, channel.then_some(&orig_ty), &tuple_ty.clone(), &mut |e| IrExpr {
        ty: tuple_ty.clone(),
        span: e.span,
        def_id: None,
        kind: IrExprKind::Tuple { elements: vec![e, var_read(mut_var, mut_ty.clone())] },
    });
    let tuple = IrExpr {
        kind: IrExprKind::Tuple {
            elements: vec![var_read(ret_var, orig_ty.clone()), var_read(mut_var, mut_ty)],
        },
        ty: tuple_ty.clone(),
        span: None,
        def_id: None,
    };
    func.body = IrExpr {
        kind: IrExprKind::Block {
            stmts: vec![IrStmt {
                kind: IrStmtKind::Bind {
                    var: ret_var,
                    mutability: Mutability::Let,
                    ty: orig_ty,
                    value: old_body,
                },
                span: None,
            }],
            expr: Some(Box::new(tuple)),
        },
        ty: tuple_ty,
        span: None,
        def_id: None,
    };
}

fn pair_guard_exits(body: &mut IrExpr, channel: Option<&Ty>, new_ret: &Ty, pair: &mut dyn FnMut(IrExpr) -> IrExpr) {
    struct Pairer<'a> {
        channel: Option<&'a Ty>,
        new_ret: &'a Ty,
        pair: &'a mut dyn FnMut(IrExpr) -> IrExpr,
    }
    fn retype_raise(e: &mut IrExpr, new_ret: &Ty) {
        match &mut e.kind {
            IrExprKind::Block { stmts, expr: Some(t) } if stmts.is_empty() => {
                retype_raise(t, new_ret);
                e.ty = t.ty.clone();
            }
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }
                if matches!(expr.kind, IrExprKind::ResultErr { .. }) =>
            {
                retype_raise(expr, new_ret);
                e.ty = new_ret.clone();
            }
            IrExprKind::ResultErr { .. } => {
                if let Some(err_ty) = e.ty.result_err_ty() {
                    e.ty = Ty::result(new_ret.clone(), err_ty);
                }
            }
            _ => {}
        }
    }
    impl IrMutVisitor for Pairer<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            if !matches!(e.kind, IrExprKind::Lambda { .. }) {
                walk_expr_mut(self, e);
            }
        }
        fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
            walk_stmt_mut(self, stmt);
            if let IrStmtKind::Guard { else_, .. } = &mut stmt.kind {
                if self.channel.is_some() && crate::mut_param_err_carry::raises_err(else_) {
                    retype_raise(else_, self.new_ret);
                } else {
                    if let Some(ok_ty) = self.channel.filter(|t| **t != else_.ty) {
                        strip_ok_layer(else_, ok_ty);
                    }
                    let exit = std::mem::replace(else_, unit_placeholder());
                    *else_ = (self.pair)(exit);
                }
            }
        }
    }
    Pairer { channel, new_ret, pair }.visit_expr_mut(body);
}

pub(crate) fn strip_ok_layer(e: &mut IrExpr, ok_ty: &Ty) {
    match &mut e.kind {
        IrExprKind::ResultOk { expr } => {
            let inner = std::mem::replace(&mut **expr, unit_placeholder());
            *e = inner;
            e.ty = ok_ty.clone();
        }
        IrExprKind::ResultErr { .. } => e.ty = ok_ty.clone(),
        IrExprKind::Block { expr: Some(tail), .. } => {
            strip_ok_layer(tail, ok_ty);
            e.ty = ok_ty.clone();
        }
        IrExprKind::If { then, else_, .. } => {
            strip_ok_layer(then, ok_ty);
            strip_ok_layer(else_, ok_ty);
            e.ty = ok_ty.clone();
        }
        IrExprKind::Match { arms, .. } => {
            for arm in arms.iter_mut() {
                strip_ok_layer(&mut arm.body, ok_ty);
            }
            e.ty = ok_ty.clone();
        }
        _ if e.ty.result_ok_ty().is_some() => {
            let span = e.span;
            let inner = std::mem::replace(e, unit_placeholder());
            *e = IrExpr {
                kind: IrExprKind::Unwrap { expr: Box::new(inner) },
                ty: ok_ty.clone(),
                span,
                def_id: None,
            };
        }
        _ => {}
    }
}

fn var_read(id: VarId, ty: Ty) -> IrExpr {
    IrExpr { kind: IrExprKind::Var { id }, ty, span: None, def_id: None }
}

fn unwraps_option_payload(wrapper: &IrExpr, payload: &Ty) -> bool {
    payload.option_inner().is_some() && wrapper.ty != *payload
}

fn unit_placeholder() -> IrExpr {
    IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None }
}

fn rewrite_call_sites(program: &mut IrProgram, mut_fns: &MutFns, carry: &crate::mut_param_err_carry::Carry) {
    use crate::mut_param_err_carry::{own_buffers, settle_sites, Outliving};
    let root_globals: Vec<VarId> = program.top_lets.iter().map(|tl| tl.var).collect();
    {
        let globals = Outliving::globals(root_globals, &program.var_table);
        let vt = &mut program.var_table;
        let mut rw = CallSiteRewriter::new(mut_fns, vt, String::new(), carry);
        for func in program.functions.iter_mut() {
            rw.outliving = globals.with_buffers(own_buffers(func, "", mut_fns, carry));
            rw.visit_expr_mut(&mut func.body);
        }
        rw.outliving = globals.clone();
        for tl in &mut program.top_lets {
            rw.visit_expr_mut(&mut tl.value);
        }
        let pending = std::mem::take(&mut rw.carry_blocks);
        let bodies = program.functions.iter_mut().map(|f| &mut f.body).chain(program.top_lets.iter_mut().map(|t| &mut t.value));
        settle_sites(bodies, &pending, &mut program.var_table);
    }
    for m in &mut program.modules {
        let scope = m.name.to_string();
        let globals = Outliving::globals(m.top_lets.iter().map(|tl| tl.var), &m.var_table);
        let mut rw = CallSiteRewriter::new(mut_fns, &mut m.var_table, scope.clone(), carry);
        for func in m.functions.iter_mut() {
            rw.outliving = globals.with_buffers(own_buffers(func, &scope, mut_fns, carry));
            rw.visit_expr_mut(&mut func.body);
        }
        rw.outliving = globals.clone();
        for tl in &mut m.top_lets {
            rw.visit_expr_mut(&mut tl.value);
        }
        let pending = std::mem::take(&mut rw.carry_blocks);
        let bodies = m.functions.iter_mut().map(|f| &mut f.body).chain(m.top_lets.iter_mut().map(|t| &mut t.value));
        settle_sites(bodies, &pending, &mut m.var_table);
    }
}

pub(crate) type MutFns = std::collections::HashMap<String, MutEntry>;

pub(crate) type MutEntry = (usize, Ty, bool, Ty, Vec<(usize, Ty)>);

use crate::mut_param_place::{mut_arg_place, writeback_stmts, ArgPlace};

struct CallSiteRewriter<'a> {
    mut_fns: &'a MutFns,
    vt: &'a mut VarTable,
    scope: String,
    carry: &'a crate::mut_param_err_carry::Carry,
    carry_blocks: crate::mut_param_err_carry::Sites,
    outliving: crate::mut_param_err_carry::Outliving,
}

impl IrMutVisitor for CallSiteRewriter<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        if let IrExprKind::Lambda { params, body, .. } = &expr.kind {
            let inner = self.outliving.in_closure(params, body);
            let outer = std::mem::replace(&mut self.outliving, inner);
            walk_expr_mut(self, expr);
            self.outliving = outer;
            return;
        }
        walk_expr_mut(self, expr);

        if crate::mut_param_err_carry::propagate_site(expr, &mut self.carry_blocks, self.vt, &self.outliving) {
            return;
        }
        if self.wrapper_rotation_applies(expr) {
            Self::rotate_wrapper_into_block(expr);
            return;
        }
        if self.result_payload_rotation_applies(expr) {
            Self::rotate_wrapper_onto_tail(expr);
            return;
        }

        if almide_base::env::flag("ALMIDE_MP_PROBE")
            && let IrExprKind::Call { target, .. } = &expr.kind
        {
            eprintln!("[mp-call] scope={:?} target={:?}", self.scope, target);
        }
        let IrExprKind::Call { target, args, .. } = &expr.kind else {
            return;
        };
        let Some(name) = mut_call_spelling(target) else { return };
        let Some((idx, mut_ty, was_unit, callee_ret, extra)) = self.lookup_mut_fn(&name).cloned() else {
            return;
        };
        let carries = self.carry.get(&name).or_else(|| self.carry.get(&scope_key(&self.scope, &name))).cloned();
        if !extra.is_empty() {
            self.rewrite_multi_call(expr, idx, mut_ty, was_unit, callee_ret, &extra);
            self.carry_site(&*expr, carries);
            return;
        }
        let Some(arg) = args.get(idx) else { return };
        let place = mut_arg_place(arg);
        let span = expr.span;

        let orig_ty = callee_ret;
        let mut call = std::mem::replace(
            expr,
            IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
        );

        let buf = self.vt.alloc(sym("__mp_buf"), mut_ty.clone(), Mutability::Let, None);
        let buf_read = |ty: Ty| IrExpr {
            kind: IrExprKind::Var { id: buf },
            ty,
            span: None,
            def_id: None,
        };
        let writeback = writeback_stmts(&place, buf_read(mut_ty.clone()), self.vt, span);

        let (bind_stmt, tail) = if was_unit {
            call.ty = mut_ty.clone();
            let bind = IrStmt {
                kind: IrStmtKind::Bind {
                    var: buf,
                    mutability: Mutability::Let,
                    ty: mut_ty.clone(),
                    value: call,
                },
                span,
            };
            let unit_tail =
                IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None };
            (bind, unit_tail)
        } else {
            let tuple_ty = Ty::Tuple(vec![orig_ty.clone(), mut_ty.clone()].into());
            call.ty = tuple_ty;
            let res = self.vt.alloc(sym("__mp_res"), orig_ty.clone(), Mutability::Let, None);
            let bind = IrStmt {
                kind: IrStmtKind::BindDestructure {
                    pattern: IrPattern::Tuple {
                        elements: vec![
                            IrPattern::Bind { var: res, ty: orig_ty.clone() },
                            IrPattern::Bind { var: buf, ty: mut_ty.clone() },
                        ],
                    },
                    value: call,
                },
                span,
            };
            let res_tail = IrExpr {
                kind: IrExprKind::Var { id: res },
                ty: orig_ty.clone(),
                span: None,
                def_id: None,
            };
            (bind, res_tail)
        };

        let mut stmts = vec![bind_stmt];
        stmts.extend(writeback);
        *expr = IrExpr {
            kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) },
            ty: if was_unit { Ty::Unit } else { orig_ty },
            span,
            def_id: None,
        };
        self.carry_site(&*expr, carries);
    }
}

impl<'a> CallSiteRewriter<'a> {
    fn new(
        mut_fns: &'a MutFns,
        vt: &'a mut VarTable,
        scope: String,
        carry: &'a crate::mut_param_err_carry::Carry,
    ) -> Self {
        CallSiteRewriter { mut_fns, vt, scope, carry, carry_blocks: Default::default(), outliving: Default::default() }
    }

    fn carry_site(&mut self, expr: &IrExpr, carries: Option<Ty>) {
        if let Some(chan) = carries
            && let Some(v) = crate::mut_param_err_carry::site_key(expr)
        {
            self.carry_blocks.insert(v, chan);
        }
    }

    fn rewrite_multi_call(
        &mut self,
        expr: &mut IrExpr,
        idx: usize,
        mut_ty: Ty,
        was_unit: bool,
        orig_ty: Ty,
        extra: &[(usize, Ty)],
    ) {
        let span = expr.span;
        let mut call = std::mem::replace(expr, unit_placeholder());
        let IrExprKind::Call { args, .. } = &call.kind else { unreachable!("the caller matched a Call") };
        let slots: Vec<(usize, Ty)> = std::iter::once((idx, mut_ty)).chain(extra.iter().cloned()).collect();
        let places: Vec<ArgPlace> = slots.iter().map(|(i, _)| args.get(*i).map_or(ArgPlace::None, mut_arg_place)).collect();
        let mut pats = Vec::new();
        let mut elem_tys = Vec::new();
        let res = (!was_unit).then(|| self.vt.alloc(sym("__mp_res"), orig_ty.clone(), Mutability::Let, None));
        if let Some(r) = res {
            pats.push(IrPattern::Bind { var: r, ty: orig_ty.clone() });
            elem_tys.push(orig_ty.clone());
        }
        let mut writebacks = Vec::new();
        for ((_, ty), place) in slots.iter().zip(places) {
            let buf = self.vt.alloc(sym("__mp_buf"), ty.clone(), Mutability::Let, None);
            pats.push(IrPattern::Bind { var: buf, ty: ty.clone() });
            elem_tys.push(ty.clone());
            let read = var_read(buf, ty.clone());
            writebacks.extend(writeback_stmts(&place, read, self.vt, span));
        }
        call.ty = Ty::Tuple(elem_tys.into());
        let mut stmts = vec![IrStmt {
            kind: IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements: pats }, value: call },
            span,
        }];
        stmts.extend(writebacks);
        let (tail, ty) = match res {
            Some(r) => (var_read(r, orig_ty.clone()), orig_ty),
            None => (unit_placeholder(), Ty::Unit),
        };
        *expr = IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, ty, span, def_id: None };
    }

    fn wrapper_rotation_applies(&self, expr: &IrExpr) -> bool {
        let (IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }) = &expr.kind
        else {
            return false;
        };
        let IrExprKind::Block { stmts, expr: tail } = &inner.kind else { return false };
        match stmts.first() {
            Some(IrStmt { kind: IrStmtKind::Bind { value, .. }, .. }) => {
                let IrExprKind::Call { target, .. } = &value.kind else { return false };
                let Some(name) = call_spelling(target) else { return false };
                matches!(self.lookup_mut_fn(&name), Some((_, _, true, _, extra)) if extra.is_empty())
                    && matches!(tail.as_deref().map(|t| &t.kind), Some(IrExprKind::Unit))
            }
            Some(IrStmt { kind: IrStmtKind::BindDestructure { value, .. }, .. }) => {
                let IrExprKind::Call { target, .. } = &value.kind else { return false };
                let Some(name) = call_spelling(target) else { return false };
                let tail = tail.as_deref().map(|t| &t.kind);
                match self.lookup_mut_fn(&name) {
                    Some((_, _, false, payload, _)) => {
                        payload.result_ok_ty().is_none()
                            && !unwraps_option_payload(expr, payload)
                            && matches!(tail, Some(IrExprKind::Var { .. }))
                    }
                    Some((_, _, true, _, extra)) => !extra.is_empty() && matches!(tail, Some(IrExprKind::Unit)),
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn result_payload_rotation_applies(&self, expr: &IrExpr) -> bool {
        let (IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }) = &expr.kind
        else {
            return false;
        };
        let IrExprKind::Block { stmts, expr: tail } = &inner.kind else { return false };
        let Some(IrStmt { kind: IrStmtKind::BindDestructure { value, .. }, .. }) = stmts.first() else {
            return false;
        };
        let IrExprKind::Call { target, .. } = &value.kind else { return false };
        let Some(name) = call_spelling(target) else { return false };
        matches!(self.lookup_mut_fn(&name), Some((_, _, false, payload, _))
            if payload.result_ok_ty().is_some() || unwraps_option_payload(expr, payload))
            && matches!(tail.as_deref().map(|t| &t.kind), Some(IrExprKind::Var { .. }))
    }

    fn rotate_wrapper_onto_tail(expr: &mut IrExpr) {
        let ty = expr.ty.clone();
        let is_unwrap = matches!(expr.kind, IrExprKind::Unwrap { .. });
        let (IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }) =
            std::mem::replace(&mut expr.kind, IrExprKind::Unit)
        else {
            unreachable!("result_payload_rotation_applies checked the wrapper kind");
        };
        let IrExprKind::Block { stmts, expr: Some(tail) } = inner.kind else {
            unreachable!("result_payload_rotation_applies checked the block");
        };
        let span = tail.span;
        let wrapped = if is_unwrap {
            IrExprKind::Unwrap { expr: tail }
        } else {
            IrExprKind::Try { expr: tail }
        };
        let tail = IrExpr { kind: wrapped, ty: ty.clone(), span, def_id: None };
        expr.kind = IrExprKind::Block { stmts, expr: Some(Box::new(tail)) };
        expr.ty = ty;
    }

    fn lookup_mut_fn(&self, name: &str) -> Option<&MutEntry> {
        self.mut_fns.get(name).or_else(|| self.mut_fns.get(&scope_key(&self.scope, name)))
    }

    fn rotate_wrapper_into_block(expr: &mut IrExpr) {
        let span = expr.span;
        let block_ty = {
            let (IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }) =
                &expr.kind
            else {
                unreachable!("wrapper_rotation_applies checked the wrapper kind");
            };
            inner.ty.clone()
        };
        let is_unwrap = matches!(expr.kind, IrExprKind::Unwrap { .. });
        let (IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }) =
            std::mem::replace(&mut expr.kind, IrExprKind::Unit)
        else {
            unreachable!("wrapper_rotation_applies checked the wrapper kind");
        };
        let block = *inner;
        let IrExprKind::Block { mut stmts, expr: tail } = block.kind else {
            unreachable!("wrapper_rotation_applies checked the block");
        };
        {
            let (value, wrapped_ty) = match &mut stmts[0].kind {
                IrStmtKind::Bind { value, ty, .. } => (value, ty.clone()),
                IrStmtKind::BindDestructure { value, .. } => {
                    let ty = value.ty.clone();
                    (value, ty)
                }
                _ => unreachable!("wrapper_rotation_applies checked the bind"),
            };
            let call = std::mem::replace(
                value,
                IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
            );
            let wrapped_kind = if is_unwrap {
                IrExprKind::Unwrap { expr: Box::new(call) }
            } else {
                IrExprKind::Try { expr: Box::new(call) }
            };
            *value = IrExpr { kind: wrapped_kind, ty: wrapped_ty, span, def_id: None };
        }
        expr.kind = IrExprKind::Block { stmts, expr: tail };
        expr.ty = block_ty;
    }
}
