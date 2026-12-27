use std::collections::{HashMap, HashSet};

use almide_ir::speculation::is_speculation_safe;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_types::types::Ty;

use crate::emit::front_desugar::BYTES_ROOM;

const WIDEST: i64 = u8::MAX as i64;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Place {
    root: Option<(VarId, i64)>,
    plus: i64,
}

type Lets<'a> = HashMap<VarId, &'a IrExpr>;

fn place_of(e: &IrExpr, lets: &Lets<'_>) -> Option<Place> {
    match &e.kind {
        IrExprKind::LitInt { value } => Some(Place { root: None, plus: *value }),
        IrExprKind::Var { id } => match lets.get(id) {
            Some(value) => place_of(value, lets),
            None => (e.ty == Ty::Int).then_some(Place { root: Some((*id, 1)), plus: 0 }),
        },
        IrExprKind::BinOp { op, left, right } => {
            let (l, r) = (place_of(left, lets)?, place_of(right, lets)?);
            match (op, l.root, r.root) {
                (BinOp::AddInt, a, None) | (BinOp::AddInt, None, a) => Some(Place { root: a, plus: l.plus.wrapping_add(r.plus) }),
                (BinOp::SubInt, a, None) => Some(Place { root: a, plus: l.plus.wrapping_sub(r.plus) }),
                (BinOp::MulInt, Some((v, m)), None) => Some(Place { root: Some((v, m.wrapping_mul(r.plus))), plus: l.plus.wrapping_mul(r.plus) }),
                (BinOp::MulInt, None, Some((v, m))) => Some(Place { root: Some((v, m.wrapping_mul(l.plus))), plus: r.plus.wrapping_mul(l.plus) }),
                (BinOp::MulInt, None, None) => Some(Place { root: None, plus: l.plus.wrapping_mul(r.plus) }),
                _ => None,
            }
        }
        _ => None,
    }
}

struct Read {
    buffer: IrExpr,
    place: Place,
    width: i64,
    load: IrExpr,
    stop: IrExpr,
}

fn bytes_call(e: &IrExpr) -> Option<(&str, &[IrExpr])> {
    match &e.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } if module.as_str() == "bytes" => {
            Some((func.as_str(), args))
        }
        _ => None,
    }
}

fn var_of(e: &IrExpr) -> Option<VarId> {
    match e.kind {
        IrExprKind::Var { id } => Some(id),
        _ => None,
    }
}

pub(crate) fn never_returns(e: &IrExpr) -> bool {
    e.ty == Ty::Never
        || match &e.kind {
            IrExprKind::Call { target, .. } => crate::emitter::diverge::is_diverging_call(target),
            IrExprKind::Block { expr: Some(tail), .. } => never_returns(tail),
            _ => false,
        }
}

fn pure_let(s: &IrStmt) -> Option<(VarId, &IrExpr)> {
    match &s.kind {
        IrStmtKind::Bind { var, mutability: Mutability::Let, value, .. } if is_speculation_safe(value) => Some((*var, value)),
        _ => None,
    }
}

fn read_of(value: &IrExpr, outer: &Lets<'_>) -> Option<Read> {
    let mut lets = outer.clone();
    let mut core = value;
    while let IrExprKind::Block { stmts, expr: Some(tail) } = &core.kind {
        for s in stmts {
            let (var, value) = pure_let(s)?;
            lets.insert(var, value);
        }
        core = tail;
    }
    let IrExprKind::If { cond, then, else_ } = &core.kind else { return None };
    let (room, [buffer, pos, IrExpr { kind: IrExprKind::LitInt { value: width }, .. }]) = bytes_call(cond)? else { return None };
    let (load, [from, at]) = bytes_call(then)? else { return None };
    let b = var_of(buffer)?;
    let place = place_of(pos, &lets)?;
    let reads = room == BYTES_ROOM && load.starts_with("__read_") && crate::bytes_rw::is_scalar_buffer_read("bytes", load);
    let fits = *width == i64::from(crate::room_limit::width_in_name(load));
    if !reads || !fits || lets.contains_key(&b) || var_of(from) != Some(b) || place_of(at, &lets) != Some(place) || !never_returns(else_) {
        return None;
    }
    let IrExprKind::Call { target: CallTarget::Named { .. } | CallTarget::Module { .. }, args, .. } = &else_.kind else { return None };
    let settled = args.iter().all(|a| match &a.kind {
        IrExprKind::LitStr { .. } | IrExprKind::LitInt { .. } => true,
        IrExprKind::Var { id } if *id == b => true,
        _ => place_of(a, &lets) == Some(place),
    });
    settled.then(|| Read { buffer: buffer.clone(), place, width: *width, load: (**then).clone(), stop: (**else_).clone() })
}

fn int(kind: IrExprKind, span: Option<almide_ir::Span>) -> IrExpr {
    IrExpr { kind, ty: Ty::Int, span, def_id: None }
}

fn lit(value: i64, span: Option<almide_ir::Span>) -> IrExpr {
    int(IrExprKind::LitInt { value }, span)
}

fn plus(e: IrExpr, k: i64) -> IrExpr {
    if k == 0 {
        return e;
    }
    let span = e.span;
    int(IrExprKind::BinOp { op: BinOp::AddInt, left: Box::new(e), right: Box::new(lit(k, span)) }, span)
}

fn spell(p: Place, span: Option<almide_ir::Span>) -> IrExpr {
    let Some((v, m)) = p.root else { return lit(p.plus, span) };
    let v = int(IrExprKind::Var { id: v }, span);
    let scaled = if m == 1 {
        v
    } else {
        int(IrExprKind::BinOp { op: BinOp::MulInt, left: Box::new(v), right: Box::new(lit(m, span)) }, span)
    };
    plus(scaled, p.plus)
}

fn block(stmts: Vec<IrStmt>, tail: IrExpr) -> IrExpr {
    let (ty, span) = (tail.ty.clone(), tail.span);
    IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, ty, span, def_id: None }
}

fn when(cond: IrExpr, then: IrExpr, else_: IrExpr) -> IrExpr {
    let (ty, span) = (then.ty.clone(), cond.span);
    IrExpr { kind: IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) }, ty, span, def_id: None }
}

fn room(buffer: &IrExpr, pos: IrExpr, width: i64) -> IrExpr {
    let span = pos.span;
    let target = CallTarget::Module { module: almide_base::intern::sym("bytes"), func: almide_base::intern::sym(BYTES_ROOM), def_id: None };
    let args = vec![buffer.clone(), pos, lit(width, span)];
    IrExpr { kind: IrExprKind::Call { target, args, type_args: Vec::new() }, ty: Ty::Bool, span, def_id: None }
}

fn bind(var: VarId, value: IrExpr) -> IrStmt {
    let span = value.span;
    IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: value.ty.clone(), value }, span }
}

struct Group {
    low: i64,
    high: i64,
    members: Vec<usize>,
}

fn stop_at(r: &Read, pos: IrExpr) -> IrExpr {
    let mut stop = r.stop.clone();
    let b = var_of(&r.buffer);
    if let IrExprKind::Call { args, .. } = &mut stop.kind {
        for a in args {
            let kept = matches!(a.kind, IrExprKind::LitStr { .. } | IrExprKind::LitInt { .. }) || var_of(a) == b;
            if !kept {
                *a = pos.clone();
            }
        }
    }
    stop
}

fn load_at(r: &Read, at: VarId, low: i64) -> IrExpr {
    let mut load = r.load.clone();
    if let IrExprKind::Call { args, .. } = &mut load.kind {
        args[1] = plus(int(IrExprKind::Var { id: at }, load.span), r.place.plus.wrapping_sub(low));
    }
    load
}

fn checked_once(g: &Group, reads: &[(usize, VarId, Read)], vt: &mut VarTable) -> (Vec<IrStmt>, VarId) {
    let first = &reads[g.members[0]].2;
    let span = first.load.span;
    let start = vt.alloc_fresh("__start", Ty::Int, Mutability::Let, span);
    let at = vt.alloc_fresh("__at", Ty::Int, Mutability::Let, span);
    let from = || int(IrExprKind::Var { id: start }, span);
    let mut each = Vec::new();
    let mut last = None;
    for (k, m) in g.members.iter().enumerate() {
        let r = &reads[*m].2;
        let pos = || plus(from(), r.place.plus.wrapping_sub(g.low));
        if k + 1 == g.members.len() {
            last = Some(stop_at(r, pos()));
            break;
        }
        let unit = IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None };
        each.push(IrStmt { kind: IrStmtKind::Expr { expr: when(room(&r.buffer, pos(), r.width), unit, stop_at(r, pos())) }, span });
    }
    let Some(last) = last else { return (Vec::new(), at) };
    let test = room(&first.buffer, from(), g.high - g.low);
    let place = Place { root: first.place.root, plus: g.low };
    (vec![bind(start, spell(place, span)), bind(at, when(test, from(), block(each, last)))], at)
}

fn groups_of(reads: &[(usize, VarId, Read)]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for (k, (_, _, r)) in reads.iter().enumerate() {
        let Some(end) = r.place.plus.checked_add(r.width) else { continue };
        if let Some(g) = out.last_mut() {
            let of = &reads[g.members[0]].2;
            let (low, high) = (g.low.min(r.place.plus), g.high.max(end));
            let near = high.checked_sub(low).is_some_and(|w| w <= WIDEST);
            if var_of(&of.buffer) == var_of(&r.buffer) && of.place.root == r.place.root && near {
                (g.low, g.high) = (low, high);
                g.members.push(k);
                continue;
            }
        }
        out.push(Group { low: r.place.plus, high: end, members: vec![k] });
    }
    out
}

fn conjuncts(e: IrExpr, out: &mut Vec<IrExpr>) {
    match e.kind {
        IrExprKind::BinOp { op: BinOp::And, left, right } => {
            conjuncts(*left, out);
            conjuncts(*right, out);
        }
        _ => out.push(e),
    }
}

fn all_of(parts: Vec<IrExpr>) -> Option<IrExpr> {
    parts.into_iter().reduce(|l, r| {
        let span = l.span;
        IrExpr { kind: IrExprKind::BinOp { op: BinOp::And, left: Box::new(l), right: Box::new(r) }, ty: Ty::Bool, span, def_id: None }
    })
}

struct Uses<'a> {
    of: &'a HashSet<VarId>,
    seen: HashSet<VarId>,
}

impl IrVisitor for Uses<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let IrExprKind::Var { id } = &e.kind
            && self.of.contains(id)
        {
            self.seen.insert(*id);
        }
        walk_expr(self, e);
    }
}

fn used_in(of: &HashSet<VarId>, visit: impl FnOnce(&mut Uses<'_>)) -> HashSet<VarId> {
    let mut u = Uses { of, seen: HashSet::new() };
    visit(&mut u);
    u.seen
}

fn is_unit(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Unit => true,
        IrExprKind::Block { stmts, expr } => stmts.is_empty() && expr.as_ref().is_none_or(|t| is_unit(t)),
        _ => false,
    }
}

fn sink(loads: Vec<IrStmt>, next: Option<IrStmt>, rest: &[IrStmt], tail: Option<&IrExpr>) -> Vec<IrStmt> {
    let mut out = Vec::new();
    let Some(next) = next else { return loads };
    let IrStmtKind::Expr { expr: IrExpr { kind: IrExprKind::If { cond, then, else_ }, ty, span, def_id } } = next.kind else {
        out.extend(loads);
        out.push(next);
        return out;
    };
    let names: HashSet<VarId> = loads.iter().filter_map(pure_bind_var).collect();
    let mut late = names.clone();
    for v in used_in(&names, |u| {
        rest.iter().for_each(|s| u.visit_stmt(s));
        tail.into_iter().for_each(|t| u.visit_expr(t));
    }) {
        late.remove(&v);
    }
    let mut parts = Vec::new();
    conjuncts(*cond, &mut parts);
    for v in used_in(&names, |u| {
        parts.first().into_iter().for_each(|p| u.visit_expr(p));
        u.visit_expr(&else_);
    }) {
        late.remove(&v);
    }
    let cut = parts.iter().position(|p| !used_in(&late, |u| u.visit_expr(p)).is_empty()).unwrap_or(parts.len());
    let whole = |parts: Vec<IrExpr>, then: IrExpr, else_: IrExpr| match all_of(parts) {
        Some(cond) => IrExpr { kind: IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) }, ty: ty.clone(), span, def_id },
        None => then,
    };
    let quiet = parts[..cut].iter().all(is_speculation_safe);
    if late.is_empty() || !quiet || (cut < parts.len() && !is_unit(&else_)) {
        out.extend(loads);
        out.push(IrStmt { kind: IrStmtKind::Expr { expr: whole(parts, *then, *else_) }, span: next.span });
        return out;
    }
    let (inside, before): (Vec<IrStmt>, Vec<IrStmt>) = loads.into_iter().partition(|s| pure_bind_var(s).is_some_and(|v| late.contains(&v)));
    let after = parts.split_off(cut);
    let inner = block(inside, whole(after, *then, (*else_).clone()));
    out.extend(before);
    out.push(IrStmt { kind: IrStmtKind::Expr { expr: whole(parts, inner, *else_) }, span: next.span });
    out
}

fn pure_bind_var(s: &IrStmt) -> Option<VarId> {
    match &s.kind {
        IrStmtKind::Bind { var, .. } => Some(*var),
        _ => None,
    }
}

struct Grouper<'a> {
    vt: &'a mut VarTable,
    local: HashSet<VarId>,
    changed: bool,
}

impl Grouper<'_> {
    fn regroup(&mut self, stmts: &mut Vec<IrStmt>, tail: Option<&IrExpr>) {
        let mut from = 0;
        while from < stmts.len() {
            let mut lets: Lets<'_> = HashMap::new();
            let mut reads: Vec<(usize, VarId, Read)> = Vec::new();
            let mut end = from;
            for s in &stmts[from..] {
                if let Some((v, value)) = pure_let(s) {
                    lets.insert(v, value);
                } else if let IrStmtKind::Bind { var, mutability: Mutability::Let, value, .. } = &s.kind
                    && let Some(r) = read_of(value, &lets)
                    && var_of(&r.buffer).is_some_and(|b| self.local.contains(&b))
                {
                    reads.push((end, *var, r));
                } else {
                    break;
                }
                end += 1;
            }
            if reads.len() < 2 {
                from = end + 1;
                continue;
            }
            let groups = groups_of(&reads);
            if groups.iter().all(|g| g.members.len() < 2) {
                from = end + 1;
                continue;
            }
            let mut head: Vec<IrStmt> = Vec::new();
            let mut loads: Vec<IrStmt> = Vec::new();
            for (k, s) in stmts[from..end].iter().enumerate() {
                if !reads.iter().any(|(at, _, _)| *at == from + k) {
                    head.push(s.clone());
                }
            }
            for g in &groups {
                if let [only] = g.members.as_slice() {
                    head.push(stmts[reads[*only].0].clone());
                    continue;
                }
                let (checks, at) = checked_once(g, &reads, self.vt);
                head.extend(checks);
                for m in &g.members {
                    let (_, var, r) = &reads[*m];
                    loads.push(bind(*var, load_at(r, at, g.low)));
                }
            }
            let names: HashSet<VarId> = reads.iter().map(|(_, v, _)| *v).collect();
            if head.iter().any(|s| !used_in(&names, |u| u.visit_stmt(s)).is_empty()) {
                from = end + 1;
                continue;
            }
            let after = stmts.split_off(end);
            stmts.truncate(from);
            let mut after = after.into_iter();
            let next = after.next();
            let rest: Vec<IrStmt> = after.collect();
            stmts.extend(head);
            stmts.extend(sink(loads, next, &rest, tail));
            from = stmts.len();
            stmts.extend(rest);
            self.changed = true;
        }
    }
}

impl IrMutVisitor for Grouper<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        match &mut e.kind {
            IrExprKind::Block { stmts, expr } => self.regroup(stmts, expr.as_deref()),
            IrExprKind::While { body, .. } | IrExprKind::ForIn { body, .. } => self.regroup(body, None),
            _ => {}
        }
    }
}

struct Checked(usize);

impl IrVisitor for Checked {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let Some((BYTES_ROOM, _)) = bytes_call(e) {
            self.0 += 1;
        }
        if self.0 < 2 {
            walk_expr(self, e);
        }
    }
}

fn worth_a_look(body: &IrExpr) -> bool {
    let mut c = Checked(0);
    c.visit_expr(body);
    c.0 >= 2
}

pub(crate) fn check_reads_together(ir: &IrProgram) -> Option<IrProgram> {
    let spaces = std::iter::once(&ir.functions).chain(ir.modules.iter().map(|m| &m.functions));
    if crate::fuel::program_has_regions(ir) || !spaces.flatten().any(|f| worth_a_look(&f.body)) {
        return None;
    }
    let mut out = ir.clone();
    let mut changed = false;
    let mut each = |fns: &mut [almide_ir::IrFunction], vt: &mut VarTable| {
        for f in fns.iter_mut().filter(|f| !f.is_scoped_fn() && !f.is_scoped_block_entry() && worth_a_look(&f.body)) {
            let mut local = crate::loop_sums::bound_in(&f.body);
            local.extend(f.params.iter().map(|p| p.var));
            let mut g = Grouper { vt: &mut *vt, local, changed: false };
            g.visit_expr_mut(&mut f.body);
            changed |= g.changed;
        }
    };
    each(&mut out.functions, &mut out.var_table);
    for m in out.modules.iter_mut() {
        each(&mut m.functions, &mut m.var_table);
    }
    changed.then_some(out)
}
