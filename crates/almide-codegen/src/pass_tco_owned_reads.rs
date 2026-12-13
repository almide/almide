#[derive(Default)]
struct OwnedReadCensus {
    bare: u32,
    other: u32,
    lambda: u32,
    source: u32,
}

impl OwnedReadCensus {
    fn only_bare(&self) -> bool {
        self.bare == 1 && self.other == 0 && self.source == 0 && self.lambda == 0
    }
    fn only_source(&self) -> bool {
        self.source == 1 && self.bare == 0 && self.other == 0 && self.lambda == 0
    }
}

struct OwnedReadCensusVisitor<'a> {
    tracked: &'a HashSet<VarId>,
    lambda_depth: u32,
    out: &'a mut HashMap<VarId, OwnedReadCensus>,
}

impl OwnedReadCensusVisitor<'_> {
    fn note_bare(&mut self, id: VarId) {
        let c = self.out.entry(id).or_default();
        if self.lambda_depth > 0 { c.lambda += 1 } else { c.bare += 1 }
    }
    fn note_shielded(&mut self, id: VarId) {
        let c = self.out.entry(id).or_default();
        if self.lambda_depth > 0 { c.lambda += 1 } else { c.other += 1 }
    }
    fn note_source(&mut self, id: VarId) {
        let c = self.out.entry(id).or_default();
        if self.lambda_depth > 0 { c.lambda += 1 } else { c.source += 1 }
    }
    fn shielded_var(&self, e: &IrExpr) -> Option<VarId> {
        match &e.kind {
            IrExprKind::Var { id } if self.tracked.contains(id) => Some(*id),
            _ => None,
        }
    }
}

impl almide_ir::visit::IrVisitor for OwnedReadCensusVisitor<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        use almide_ir::visit::walk_expr;
        match &e.kind {
            IrExprKind::Var { id } => {
                if self.tracked.contains(id) { self.note_bare(*id); }
            }
            IrExprKind::Borrow { expr, .. } => {
                if let Some(id) = self.shielded_var(expr) { self.note_shielded(id); }
                else { self.visit_expr(expr); }
            }
            IrExprKind::Member { object, .. } => {
                if let Some(id) = self.shielded_var(object) { self.note_shielded(id); }
                else { self.visit_expr(object); }
            }
            IrExprKind::IndexAccess { object, index } => {
                if let Some(id) = self.shielded_var(object) { self.note_shielded(id); }
                else { self.visit_expr(object); }
                self.visit_expr(index);
            }
            IrExprKind::MapAccess { object, key } => {
                if let Some(id) = self.shielded_var(object) { self.note_shielded(id); }
                else { self.visit_expr(object); }
                self.visit_expr(key);
            }
            IrExprKind::RuntimeCall { symbol, args } if crate::owned_source::takes_source_either_way(symbol.as_str()) => {
                match args.split_first() {
                    Some((first, rest)) if let Some(id) = either_way_source(first).filter(|id| self.tracked.contains(id)) => {
                        self.note_source(id);
                        rest.iter().for_each(|a| self.visit_expr(a));
                    }
                    _ => walk_expr(self, e),
                }
            }
            IrExprKind::Block { .. } if let Some(id) = crate::owned_source::hoisted_source(e).filter(|id| self.tracked.contains(id)) => {
                self.note_source(id);
            }
            IrExprKind::Lambda { body, .. } => {
                self.lambda_depth += 1;
                self.visit_expr(body);
                self.lambda_depth -= 1;
            }
            _ => walk_expr(self, e),
        }
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        use almide_ir::visit::walk_stmt;
        match &s.kind {
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. } => {
                if self.tracked.contains(target) { self.note_shielded(*target); }
            }
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                if self.tracked.contains(dst) { self.note_shielded(*dst); }
                if self.tracked.contains(src) { self.note_shielded(*src); }
            }
            IrStmtKind::RcInc { var } | IrStmtKind::RcDec { var } => {
                if self.tracked.contains(var) { self.note_shielded(*var); }
            }
            _ => {}
        }
        walk_stmt(self, s);
    }
}

fn either_way_source(arg: &IrExpr) -> Option<VarId> {
    crate::owned_source::borrowed_var(arg)
}

fn move_either_way_sources(expr: IrExpr, moved: &HashSet<VarId>) -> IrExpr {
    if moved.is_empty() { return expr; }
    let mut expr = expr.map_children(&mut |c| move_either_way_sources(c, moved));
    if let IrExprKind::RuntimeCall { symbol, args } = &mut expr.kind
        && crate::owned_source::takes_source_either_way(symbol.as_str())
        && let Some(first) = args.first_mut()
        && either_way_source(first).is_some_and(|id| moved.contains(&id))
    {
        let IrExprKind::Borrow { expr: var, .. } = std::mem::replace(&mut first.kind, IrExprKind::Unit) else { unreachable!() };
        *first = *var;
    }
    expr
}

fn rebind_of(stmt: &mut IrStmt, p: VarId) -> Option<&mut IrExpr> {
    let value = match &mut stmt.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => value,
        _ => return None,
    };
    let IrExprKind::Clone { expr } = &value.kind else { return None };
    matches!(&expr.kind, IrExprKind::Var { id } if *id == p).then_some(value)
}

fn move_statement_sources(mut stmts: Vec<IrStmt>, tail: &IrExpr, f: &TailFrame<'_>) -> Vec<IrStmt> {
    let Some(args) = tail_self_call_args(tail, f.fn_name) else { return stmts };
    let reassigned: HashSet<VarId> = f.params.iter().zip(args)
        .filter(|((p, _), arg)| carried_var(arg) != Some(*p))
        .map(|((p, _), _)| *p)
        .filter(|p| f.owned_params.contains(p))
        .collect();
    let mut later: HashMap<VarId, OwnedReadCensus> = HashMap::new();
    for arg in args {
        census_owned_reads(arg, &reassigned, false, &mut later);
    }
    let mut moves: Vec<HashSet<VarId>> = vec![HashSet::new(); stmts.len()];
    for k in (0..stmts.len()).rev() {
        let mut here: HashMap<VarId, OwnedReadCensus> = HashMap::new();
        census_owned_reads_stmt(&stmts[k], &reassigned, &mut here);
        for (p, c) in &here {
            if c.only_source() && !later.contains_key(p) {
                moves[k].insert(*p);
            }
            if c.only_bare() && !later.contains_key(p)
                && let Some(value) = rebind_of(&mut stmts[k], *p)
                && let IrExprKind::Clone { expr } = std::mem::replace(&mut value.kind, IrExprKind::Unit)
            {
                *value = *expr;
            }
        }
        for (p, _) in here {
            later.entry(p).or_default().other += 1;
        }
    }
    stmts.into_iter().zip(moves)
        .map(|(s, moved)| s.map_exprs(&mut |e| move_either_way_sources(e, &moved)))
        .collect()
}

fn tail_self_call_args<'a>(e: &'a IrExpr, fn_name: &str) -> Option<&'a [IrExpr]> {
    let call = match &e.kind {
        IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => expr.as_ref(),
        _ => e,
    };
    match &call.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if *name == fn_name => Some(args),
        _ => None,
    }
}

fn census_owned_reads_stmt(s: &IrStmt, tracked: &HashSet<VarId>, out: &mut HashMap<VarId, OwnedReadCensus>) {
    if tracked.is_empty() { return; }
    use almide_ir::visit::IrVisitor;
    OwnedReadCensusVisitor { tracked, lambda_depth: 0, out }.visit_stmt(s);
}

fn census_owned_reads(
    e: &IrExpr,
    tracked: &HashSet<VarId>,
    in_lambda: bool,
    out: &mut HashMap<VarId, OwnedReadCensus>,
) {
    if tracked.is_empty() { return; }
    use almide_ir::visit::IrVisitor;
    let mut v = OwnedReadCensusVisitor {
        tracked,
        lambda_depth: if in_lambda { 1 } else { 0 },
        out,
    };
    v.visit_expr(e);
}

fn tco_owned_candidates(
    func: &IrFunction,
    kept_borrow: &HashSet<usize>,
    always_clone_vars: &HashSet<VarId>,
) -> HashSet<VarId> {
    let mut set: HashSet<VarId> = func.params.iter().enumerate().filter_map(|(i, p)| {
        if kept_borrow.contains(&i) { return None; }
        if always_clone_vars.contains(&p.var) { return None; }
        if matches!(p.ty, Ty::Fn { .. } | Ty::TypeVar(_)) { return None; }
        if almide_ir::top_let_storage::clone_free(&p.ty) { return None; }
        Some(p.var)
    }).collect();
    if set.is_empty() { return set; }
    let mut census: HashMap<VarId, OwnedReadCensus> = HashMap::new();
    census_owned_reads(&func.body, &set, false, &mut census);
    set.retain(|p| census.get(p).is_none_or(|c| c.lambda == 0));
    set
}

fn keep_bare_var(
    child: Box<IrExpr>,
    wrap: &HashSet<VarId>,
    except: &HashSet<VarId>,
) -> Box<IrExpr> {
    if matches!(&child.kind, IrExprKind::Var { .. }) {
        child
    } else {
        Box::new(wrap_owned_reads_except(*child, wrap, except))
    }
}

fn wrap_owned_reads_except(expr: IrExpr, wrap: &HashSet<VarId>, except: &HashSet<VarId>) -> IrExpr {
    if wrap.is_empty() { return expr; }
    let IrExpr { kind, ty, span, def_id } = expr;
    let kind = match kind {
        IrExprKind::Var { id } if wrap.contains(&id) && !except.contains(&id) => {
            IrExprKind::Clone {
                expr: Box::new(IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id }),
            }
        }
        IrExprKind::Borrow { expr: inner, as_str, mutable } => IrExprKind::Borrow {
            expr: keep_bare_var(inner, wrap, except),
            as_str,
            mutable,
        },
        IrExprKind::Member { object, field } => IrExprKind::Member {
            object: keep_bare_var(object, wrap, except),
            field,
        },
        IrExprKind::IndexAccess { object, index } => IrExprKind::IndexAccess {
            object: keep_bare_var(object, wrap, except),
            index: Box::new(wrap_owned_reads_except(*index, wrap, except)),
        },
        IrExprKind::MapAccess { object, key } => IrExprKind::MapAccess {
            object: keep_bare_var(object, wrap, except),
            key: Box::new(wrap_owned_reads_except(*key, wrap, except)),
        },
        IrExprKind::Clone { expr: inner } => IrExprKind::Clone {
            expr: keep_bare_var(inner, wrap, except),
        },
        IrExprKind::Lambda { params, body, lambda_id } => {
            IrExprKind::Lambda { params, body, lambda_id }
        }
        other => {
            return IrExpr { kind: other, ty, span, def_id }
                .map_children(&mut |c| wrap_owned_reads_except(c, wrap, except));
        }
    };
    IrExpr { kind, ty, span, def_id }
}

fn wrap_owned_reads(expr: IrExpr, owned: &HashSet<VarId>) -> IrExpr {
    if owned.is_empty() { return expr; }
    wrap_owned_reads_except(expr, owned, &HashSet::new())
}

fn wrap_owned_reads_stmt(stmt: IrStmt, owned: &HashSet<VarId>) -> IrStmt {
    if owned.is_empty() { return stmt; }
    let except = HashSet::new();
    stmt.map_exprs(&mut |e| wrap_owned_reads_except(e, owned, &except))
}
