use super::*;

pub(super) fn wrap_fan_with_clones(expr: &mut IrExpr, cx: &mut Cx, scope: &HashSet<VarId>) -> bool {
    let fan_span = expr.span;
    let IrExprKind::Fan { exprs } = &mut expr.kind else { return false };
    let mut bindings = Vec::new();
    for (i, arm) in exprs.iter_mut().enumerate() {
        let mutated = written_vars(arm);
        let captures: Vec<VarId> = almide_ir::free_vars::free_vars(arm, &HashSet::new())
            .into_iter().filter(|v| scope.contains(v)
                && needs_clone_type(&cx.vt.get(*v).ty) && !mutated.contains(v)).collect();
        let move_now: HashSet<VarId> = match fan_span {
            Some(span) => captures.iter().copied()
                .filter(|v| !cx.facts.shared_mut.contains(v))
                .filter(|v| fan_capture_moves(&cx.facts.capture_uses, *v, (span, i as u32)))
                .collect(),
            None => HashSet::new(),
        };
        let (stmts, renames) = capture_bindings(&captures, cx, &mutated, Some("__fan_cap"), &move_now);
        replace_vars(arm, &renames);
        unbox_captures(arm, &renames, &cx.facts.box_binders);
        bindings.extend(stmts);
    }
    if bindings.is_empty() { return false; }
    let body = std::mem::take(expr);
    *expr = IrExpr { ty: body.ty.clone(), span: body.span, def_id: body.def_id,
        kind: IrExprKind::Block { stmts: bindings, expr: Some(Box::new(body)) } };
    true
}

pub(super) fn capture_bindings(
    captures: &[VarId],
    cx: &mut Cx,
    lam_mutated: &HashSet<VarId>,
    prefix: Option<&str>,
    move_now: &HashSet<VarId>,
) -> (Vec<IrStmt>, std::collections::HashMap<VarId, VarId>) {
    let mut stmts = Vec::new();
    let mut renames = std::collections::HashMap::new();

    for &var_id in captures {
        let ty = cx.vt.get(var_id).ty.clone();
        let cap_name = match prefix {
            Some(prefix) => format!("{prefix}_{}", cx.vt.len()),
            None => format!("__cap_{}", var_id.0),
        };
        let cap_var = cx.vt.alloc(
            almide_base::intern::sym(&cap_name),
            ty.clone(),
            Mutability::Let,
            None,
        );
        renames.insert(var_id, cap_var);

        if cx.facts.shared_mut.contains(&var_id) {
            cx.facts.shared_mut.insert(cap_var);
        }

        let borrow = cx.facts.param_borrows.get(&var_id).copied();
        let read = |id: VarId| {
            let var = IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span: None, def_id: None };
            if !cx.facts.box_binders.contains(&id) { return var; }
            IrExpr { kind: IrExprKind::Deref { expr: Box::new(var) }, ty: ty.clone(), span: None, def_id: None }
        };
        let bind_value = match borrow {
            Some(ParamBorrow::RefSlice | ParamBorrow::RefStr) => IrExpr {
                kind: IrExprKind::Clone {
                    expr: Box::new(IrExpr { kind: IrExprKind::Var { id: var_id }, ty: ty.clone(), span: None, def_id: None }),
                },
                ty: ty.clone(), span: None, def_id: None,
            },
            _ if move_now.contains(&var_id) => read(var_id),
            _ if !lam_mutated.contains(&var_id) => IrExpr {
                kind: IrExprKind::Clone { expr: Box::new(read(var_id)) },
                ty: ty.clone(),
                span: None,
                def_id: None,
            },
            _ => read(var_id),
        };

        stmts.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: cap_var,
                mutability: Mutability::Let,
                ty: ty.clone(),
                value: bind_value,
            },
            span: None,
        });
    }

    (stmts, renames)
}

pub(super) fn unbox_captures(body: &mut IrExpr, renames: &HashMap<VarId, VarId>, box_binders: &HashSet<VarId>) {
    struct Unbox(HashSet<VarId>);
    impl almide_ir::visit_mut::IrMutVisitor for Unbox {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            if let IrExprKind::Deref { expr: inner } = &mut e.kind
                && matches!(inner.kind, IrExprKind::Var { id } if self.0.contains(&id))
            {
                *e = std::mem::replace(inner.as_mut(), IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None });
                return;
            }
            almide_ir::visit_mut::walk_expr_mut(self, e);
        }
    }
    let caps: HashSet<VarId> = renames.iter().filter(|(v, _)| box_binders.contains(v)).map(|(_, c)| *c).collect();
    if !caps.is_empty() {
        almide_ir::visit_mut::IrMutVisitor::visit_expr_mut(&mut Unbox(caps), body);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Occurrence {
    pub(super) index: usize,
    pub(super) lambda: Option<u32>,
    pub(super) held: bool,
    pub(super) in_loop: bool,
    pub(super) fan_arm: Option<(almide_base::span::Span, u32)>,
}

#[derive(Default)]
pub(super) struct CaptureUses {
    pub(super) uses: HashMap<VarId, Vec<Occurrence>>,
    pub(super) clean: HashSet<VarId>,
    pub(super) loop_fresh: HashSet<VarId>,
}

pub(super) fn capture_uses(body: &IrExpr) -> CaptureUses {
    if almide_base::env::flag("ALMIDE_CAPTURE_MOVE_OFF") {
        return CaptureUses::default();
    }
    let sites = UseSites::of_expr(body, Site::Result, &ExplicitBorrows);
    let mut out = CaptureUses::default();
    let mut unclean: HashSet<VarId> = HashSet::new();
    for (i, u) in sites.iter().enumerate() {
        out.uses.entry(u.var).or_default().push(Occurrence {
            index: i, lambda: u.outer_lambda, held: u.held_across, in_loop: u.in_loop, fan_arm: u.fan_arm,
        });
        if u.in_mut || u.is_write(true) || matches!(u.site, Site::Borrow { mutable: true }) {
            unclean.insert(u.var);
        }
    }
    out.clean = out.uses.keys().copied().filter(|v| !unclean.contains(v)).collect();
    out.loop_fresh = crate::pass_clone_loops::loop_fresh_union(body);
    out
}

pub(super) fn capture_moves(table: &CaptureUses, var: VarId, lambda: Option<u32>) -> bool {
    let Some(lambda) = lambda else { return false };
    holds_last_occurrence(table, var, |o| o.lambda == Some(lambda))
}

pub(super) fn fan_capture_moves(table: &CaptureUses, var: VarId, arm: (almide_base::span::Span, u32)) -> bool {
    holds_last_occurrence(table, var, |o| o.fan_arm == Some(arm))
}

fn holds_last_occurrence(table: &CaptureUses, var: VarId, inside: impl Fn(&Occurrence) -> bool) -> bool {
    let loop_fresh = table.loop_fresh.contains(&var);
    if !table.clean.contains(&var) {
        return false;
    }
    let Some(uses) = table.uses.get(&var) else { return false };
    let inside: Vec<&Occurrence> = uses.iter().filter(|o| inside(o)).collect();
    if inside.is_empty() {
        return false;
    }
    let last_inside = inside.iter().map(|o| o.index).max().unwrap_or(0);
    let last_any = uses.iter().map(|o| o.index).max().unwrap_or(0);
    last_any == last_inside && !inside.iter().any(|o| o.held || (o.in_loop && !loop_fresh))
}
