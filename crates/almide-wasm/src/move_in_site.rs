use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_base::intern::Sym;
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrMatchArm, IrPattern, IrStmt, IrStmtKind, VarId};

use super::reads_in_block;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Place {
    Var(VarId),
    Field(VarId, Sym),
}

impl Place {
    fn root(self) -> VarId {
        match self {
            Place::Var(v) | Place::Field(v, _) => v,
        }
    }

    pub(crate) fn of(a: &IrExpr) -> Option<Place> {
        match &a.kind {
            IrExprKind::Var { id } => Some(Place::Var(*id)),
            IrExprKind::Member { object, field } => match &object.kind {
                IrExprKind::Var { id } => Some(Place::Field(*id, *field)),
                _ => None,
            },
            _ => None,
        }
    }

    fn rebound_by(self, s: &IrStmt) -> Option<&IrExpr> {
        match (&s.kind, self) {
            (IrStmtKind::Assign { var, value }, Place::Var(v)) if *var == v => Some(value),
            (IrStmtKind::FieldAssign { target, field, value }, Place::Field(h, f)) if *target == h && *field == f => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(super) struct Subject {
    pub(super) var: VarId,
    pub(super) others: Vec<VarId>,
    pub(super) written: Vec<usize>,
}

#[derive(Clone)]
pub(super) struct MoveIn {
    at: Vec<(usize, Vec<Place>)>,
    pub(super) subject: Option<Subject>,
    pub(super) last: usize,
    frame_tail: Vec<(usize, Vec<Place>)>,
}

impl MoveIn {
    pub(super) fn joined(site: Option<MoveIn>, outer: &Option<MoveIn>) -> Option<MoveIn> {
        let Some(o) = outer else { return site };
        let mut m = site.unwrap_or(MoveIn { at: Vec::new(), subject: None, last: usize::MAX, frame_tail: Vec::new() });
        m.at.extend(o.at.iter().cloned());
        m.frame_tail.extend(o.frame_tail.iter().cloned());
        Some(m)
    }

    pub(super) fn calls(self) -> Vec<(usize, Vec<Place>)> {
        self.at
    }

    pub(super) fn vars_at(&self, args: &[IrExpr]) -> Option<Vec<Place>> {
        let at = args.as_ptr() as usize;
        self.at.iter().find(|(p, _)| *p == at).map(|(_, v)| v.clone())
    }

    pub(super) fn is_frame_tail(&self, args: &[IrExpr], place: Place) -> bool {
        let at = args.as_ptr() as usize;
        self.frame_tail.iter().any(|(p, places)| *p == at && places.contains(&place))
    }
}

pub(super) fn move_in_site(stmts: &[IrStmt], tail: Option<&IrExpr>, i: usize) -> Option<MoveIn> {
    let (value, mut vars, subject, mut last) = match &stmts.get(i)?.kind {
        IrStmtKind::Assign { var, value } => (value, vec![Place::Var(*var)], None, i),
        IrStmtKind::FieldAssign { target, field, value } => (value, vec![Place::Field(*target, *field)], None, i),
        IrStmtKind::Bind { var, value, .. } => match write_backs(stmts, tail, i, *var) {
            Some((vars, subject, last)) => (value, vars.into_iter().map(Place::Var).collect(), subject, last),
            None => (value, arm_rebinds(value), None, i),
        },
        IrStmtKind::BindDestructure { value, .. } => (value, arm_rebinds(value), None, i),
        IrStmtKind::Expr { expr } => (expr, arm_rebinds(expr), None, i),
        _ => return None,
    };
    let mut at = Vec::new();
    exit_calls(value, &[], &mut at);
    if at.is_empty() {
        return None;
    }
    let args = at.iter().flat_map(|(_, args)| args.iter().copied()).collect::<Vec<Place>>();
    for v in args {
        if !vars.contains(&v)
            && let Some(k) = rebound_before_read(stmts, tail, i, v)
        {
            vars.push(v);
            last = last.max(k);
        }
    }
    if vars.is_empty() {
        return None;
    }
    let mut at = Vec::new();
    exit_calls(value, &vars, &mut at);
    (!at.is_empty()).then_some(MoveIn { at, subject, last, frame_tail: Vec::new() })
}

pub(super) fn fold_site(body: &IrExpr, acc: VarId) -> Option<MoveIn> {
    let mut at = Vec::new();
    exit_calls(body, &[Place::Var(acc)], &mut at);
    (!at.is_empty()).then_some(MoveIn { at, subject: None, last: usize::MAX, frame_tail: Vec::new() })
}

pub(super) fn frame_tail_sites(body: &IrExpr) -> Option<MoveIn> {
    let mut at = Vec::new();
    tail_leaves(body, &mut Vec::new(), &mut at);
    let frame_tail = at.clone();
    (!at.is_empty()).then_some(MoveIn { at, subject: None, last: usize::MAX, frame_tail })
}

fn tail_leaves<'e>(e: &'e IrExpr, views: &mut Vec<&'e IrExpr>, out: &mut Vec<(usize, Vec<Place>)>) {
    match &e.kind {
        IrExprKind::Block { stmts, expr: Some(t) } => {
            let n = views.len();
            views.extend(stmts.iter().filter_map(|s| match &s.kind {
                IrStmtKind::BindDestructure { value, .. } => Some(value),
                _ => None,
            }));
            tail_leaves(t, views, out);
            views.truncate(n);
        }
        IrExprKind::If { then, else_, .. } => {
            tail_leaves(then, views, out);
            tail_leaves(else_, views, out);
        }
        IrExprKind::Match { subject, arms } => {
            views.push(subject);
            arms.iter().for_each(|a| tail_leaves(&a.body, views, out));
            views.pop();
        }
        IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => tail_leaves(expr, views, out),
        _ => {
            let mut inner = Vec::new();
            let own = match &e.kind {
                IrExprKind::Call { args, .. } => Some(args.as_ptr() as usize),
                _ => None,
            };
            nested_calls(e, &mut inner);
            for (ptr, places) in inner.into_iter().filter(|(p, _)| Some(*p) != own) {
                let free: Vec<Place> = places
                    .into_iter()
                    .filter(|p| mentions(e, p.root()) == 1 && !views.iter().any(|v| reads(v, p.root())))
                    .collect();
                if !free.is_empty() {
                    out.push((ptr, free));
                }
            }
        }
    }
}

fn nested_calls(e: &IrExpr, out: &mut Vec<(usize, Vec<Place>)>) {
    struct Calls<'o>(&'o mut Vec<(usize, Vec<Place>)>);
    impl IrVisitor for Calls<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::While { .. } | IrExprKind::ForIn { .. } | IrExprKind::Lambda { .. } => return,
                IrExprKind::Call { target, args, .. } if table_call(target) => {
                    self.0.push((args.as_ptr() as usize, args.iter().filter_map(Place::of).collect()));
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    Calls(out).visit_expr(e);
}

fn mentions(e: &IrExpr, var: VarId) -> usize {
    struct Count(VarId, usize);
    impl IrVisitor for Count {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::Var { id } if *id == self.0) {
                self.1 += 1;
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if stmt_targets(s, self.0) {
                self.1 += 1;
            }
            walk_stmt(self, s);
        }
    }
    let mut c = Count(var, 0);
    c.visit_expr(e);
    c.1
}

fn rebound_before_read(stmts: &[IrStmt], tail: Option<&IrExpr>, i: usize, place: Place) -> Option<usize> {
    for (k, s) in stmts.iter().enumerate().skip(i + 1) {
        if let Some(value) = place.rebound_by(s) {
            return (!reads(value, place.root())).then_some(k);
        }
        if stmt_reads(s, place.root()) || leaves(s) {
            return None;
        }
    }
    tail.is_some_and(|t| rebinds_first(t, place)).then_some(i)
}

fn rebinds_first(e: &IrExpr, place: Place) -> bool {
    let var = place.root();
    match &e.kind {
        IrExprKind::Block { stmts, expr } => {
            for s in stmts {
                if let Some(value) = place.rebound_by(s) {
                    return !reads(value, var);
                }
                if stmt_reads(s, var) || leaves(s) {
                    return false;
                }
            }
            expr.as_deref().is_some_and(|t| rebinds_first(t, place))
        }
        IrExprKind::Match { subject, arms } => {
            !reads(subject, var)
                && !arms.is_empty()
                && arms.iter().all(|a| !a.guard.as_ref().is_some_and(|g| reads(g, var)) && rebinds_first(&a.body, place))
        }
        IrExprKind::If { cond, then, else_ } => !reads(cond, var) && rebinds_first(then, place) && rebinds_first(else_, place),
        _ => false,
    }
}

fn write_backs(
    stmts: &[IrStmt],
    tail: Option<&IrExpr>,
    i: usize,
    bound: VarId,
) -> Option<(Vec<VarId>, Option<Subject>, usize)> {
    let (bufs, subject, first) = match stmts.get(i + 1).map(|s| &s.kind) {
        Some(IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value })
            if matches!(&value.kind, IrExprKind::Var { id } if *id == bound) =>
        {
            let binds: Vec<VarId> = elements
                .iter()
                .map(|p| match p {
                    IrPattern::Bind { var, .. } => Some(*var),
                    _ => None,
                })
                .collect::<Option<_>>()?;
            (binds.clone(), Some((bound, binds)), i + 2)
        }
        _ => (vec![bound], None, i + 1),
    };
    let backs: Vec<(VarId, VarId)> = stmts[first..]
        .iter()
        .map_while(|s| match &s.kind {
            IrStmtKind::Assign { var, value } => match &value.kind {
                IrExprKind::Var { id } if bufs.contains(id) => Some((*var, *id)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    if backs.is_empty() {
        return None;
    }
    let subject = subject.and_then(|(t, binds)| {
        let once = reads_in_block(stmts, tail, t) == 1
            && backs.iter().all(|&(_, b)| reads_in_block(stmts, tail, b) == 1);
        let written_back = |b: &VarId| backs.iter().any(|&(_, w)| w == *b);
        once.then(|| Subject {
            var: t,
            others: binds.iter().copied().filter(|b| !written_back(b)).collect(),
            written: binds.iter().enumerate().filter(|(_, b)| written_back(b)).map(|(k, _)| k).collect(),
        })
    });
    Some((backs.iter().map(|&(v, _)| v).collect(), subject, first + backs.len() - 1))
}

fn arm_rebinds(e: &IrExpr) -> Vec<Place> {
    let e = unwrapped(e);
    let IrExprKind::Match { arms, .. } = &e.kind else { return Vec::new() };
    let assigned = |a: &IrMatchArm| -> Vec<Place> {
        match &a.body.kind {
            IrExprKind::Block { stmts, .. } => stmts
                .iter()
                .filter_map(|s| match &s.kind {
                    IrStmtKind::Assign { var, .. } => Some(Place::Var(*var)),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let mut arms = arms.iter();
    let Some(first) = arms.next() else { return Vec::new() };
    let mut vars = assigned(first);
    for a in arms {
        let these = assigned(a);
        vars.retain(|v| these.contains(v));
    }
    vars
}

fn unwrapped(e: &IrExpr) -> &IrExpr {
    match &e.kind {
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => unwrapped(expr),
        _ => e,
    }
}

fn exit_calls(e: &IrExpr, vars: &[Place], out: &mut Vec<(usize, Vec<Place>)>) {
    let take = |args: &[IrExpr]| -> Vec<Place> {
        if !vars.is_empty() {
            return vars.to_vec();
        }
        args.iter().filter_map(Place::of).collect()
    };
    match &e.kind {
        IrExprKind::Call { target, args, .. } if table_call(target) => out.push((args.as_ptr() as usize, take(args))),
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => exit_calls(expr, vars, out),
        IrExprKind::UnwrapOr { expr, fallback } => {
            let mut inner = Vec::new();
            exit_calls(expr, vars, &mut inner);
            for (at, cand) in inner {
                let free: Vec<Place> = cand.into_iter().filter(|p| !reads(fallback, p.root())).collect();
                if !free.is_empty() {
                    out.push((at, free));
                }
            }
        }
        IrExprKind::Block { stmts, expr } => {
            if let Some(t) = expr {
                exit_calls(t, vars, out);
            }
            for (j, st) in stmts.iter().enumerate() {
                let Some(v) = stmt_value(st) else { continue };
                let mut inner = Vec::new();
                exit_calls(v, vars, &mut inner);
                let rest = &stmts[j + 1..];
                for (at, cand) in inner {
                    let free: Vec<Place> = cand
                        .into_iter()
                        .filter(|p| {
                            !rest.iter().any(|s| stmt_reads(s, p.root()) || leaves(s))
                                && !expr.as_deref().is_some_and(|t| reads(t, p.root()))
                        })
                        .collect();
                    if !free.is_empty() {
                        out.push((at, free));
                    }
                }
            }
        }
        IrExprKind::If { then, else_, .. } => {
            exit_calls(then, vars, out);
            exit_calls(else_, vars, out);
        }
        IrExprKind::Match { subject, arms } => {
            arms.iter().for_each(|a| exit_calls(&a.body, vars, out));
            if let IrExprKind::Call { target, args, .. } = &unwrapped(subject).kind
                && table_call(target)
            {
                let free: Vec<Place> = take(args)
                    .into_iter()
                    .filter(|p| !arms.iter().any(|a| a.guard.as_ref().is_some_and(|g| reads(g, p.root())) || reads_before_rebind(&a.body, *p)))
                    .collect();
                if !free.is_empty() {
                    out.push((args.as_ptr() as usize, free));
                }
            }
        }
        _ => {}
    }
}

fn table_call(target: &CallTarget) -> bool {
    matches!(target, CallTarget::Named { .. } | CallTarget::Module { .. })
}

fn reads_before_rebind(e: &IrExpr, place: Place) -> bool {
    let var = place.root();
    let IrExprKind::Block { stmts, expr } = &e.kind else { return reads(e, var) };
    for s in stmts {
        if let Some(value) = place.rebound_by(s) {
            return reads(value, var);
        }
        if stmt_reads(s, var) || leaves(s) {
            return true;
        }
    }
    expr.as_deref().is_some_and(|t| reads(t, var))
}

fn stmt_value(s: &IrStmt) -> Option<&IrExpr> {
    match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } | IrStmtKind::Assign { value, .. } => Some(value),
        IrStmtKind::Expr { expr } => Some(expr),
        _ => None,
    }
}

fn stmt_reads(s: &IrStmt, var: VarId) -> bool {
    let mut f = Finder(var, false);
    f.visit_stmt(s);
    f.1
}

fn leaves(s: &IrStmt) -> bool {
    struct Jump(bool);
    impl IrVisitor for Jump {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Break | IrExprKind::Continue => self.0 = true,
                IrExprKind::While { .. } | IrExprKind::ForIn { .. } | IrExprKind::Lambda { .. } => {}
                _ => walk_expr(self, e),
            }
        }
    }
    if matches!(s.kind, IrStmtKind::Guard { .. }) {
        return true;
    }
    let mut j = Jump(false);
    j.visit_stmt(s);
    j.0
}

fn reads(e: &IrExpr, var: VarId) -> bool {
    let mut f = Finder(var, false);
    f.visit_expr(e);
    f.1
}

struct Finder(VarId, bool);

impl IrVisitor for Finder {
    fn visit_expr(&mut self, e: &IrExpr) {
        if matches!(&e.kind, IrExprKind::Var { id } if *id == self.0) {
            self.1 = true;
        }
        if !self.1 {
            walk_expr(self, e);
        }
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        self.1 |= stmt_targets(s, self.0);
        if !self.1 {
            walk_stmt(self, s);
        }
    }
}

fn stmt_targets(s: &IrStmt, var: VarId) -> bool {
    match &s.kind {
        IrStmtKind::IndexAssign { target, .. }
        | IrStmtKind::MapInsert { target, .. }
        | IrStmtKind::FieldAssign { target, .. }
        | IrStmtKind::ListSwap { target, .. }
        | IrStmtKind::ListReverse { target, .. }
        | IrStmtKind::ListRotateLeft { target, .. }
        | IrStmtKind::RcInc { var: target }
        | IrStmtKind::RcDec { var: target } => *target == var,
        IrStmtKind::ListCopySlice { dst, src, .. } => *dst == var || *src == var,
        _ => false,
    }
}
