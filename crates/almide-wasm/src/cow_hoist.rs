use std::collections::{BTreeMap, BTreeSet, HashSet};

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrPattern, IrStmt, IrStmtKind, VarId};

#[path = "bounds_facts.rs"]
mod bounds_facts;
pub(crate) use bounds_facts::FixedFact;
#[path = "payload_ptr.rs"]
pub(crate) mod payload_ptr;

const MAX_FLAGS_PER_LOOP: usize = 2;
const HOLD_HEADROOM: u32 = crate::emitter::HOLD_I32_POOL / 2;

pub(crate) type NeverReturns<'a> = &'a dyn Fn(&CallTarget) -> bool;

#[derive(Default)]
struct Scan<'a> {
    written: BTreeSet<VarId>,
    sites: BTreeMap<VarId, usize>,
    exits: HashSet<usize>,
    escaped: BTreeSet<VarId>,
    opaque: bool,
    bytes: Option<NeverReturns<'a>>,
}

impl Scan<'_> {
    fn escape(&mut self, v: VarId) {
        self.escaped.insert(v);
    }

    fn store(&mut self, v: VarId) {
        self.written.insert(v);
        *self.sites.entry(v).or_default() += 1;
    }

    fn byte_call(&mut self, target: &CallTarget, args: &[IrExpr]) -> bool {
        let Some(never_returns) = self.bytes else { return false };
        if let (CallTarget::Module { module, func, .. }, Some(IrExprKind::Var { id })) =
            (target, args.first().map(|a| &a.kind))
        {
            let (m, f) = (module.as_str(), func.as_str());
            let store = crate::bytes_rw::is_scalar_buffer_store(m, f) || crate::bytes_rw::is_window_store(m, f);
            if store || crate::bytes_rw::borrows_buffer(m, f, 0) {
                if store {
                    self.store(*id);
                }
                for (k, a) in args.iter().enumerate().skip(1) {
                    let lent = matches!(a.kind, IrExprKind::Var { .. }) && crate::bytes_rw::borrows_buffer(m, f, k);
                    if !lent {
                        self.visit_expr(a);
                    }
                }
                return true;
            }
        }
        never_returns(target) && args.iter().all(inert_operand)
    }
}

fn inert_operand(e: &IrExpr) -> bool {
    matches!(e.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. }) || inert_cond(e)
}

pub(crate) fn is_opaque(kind: &IrExprKind) -> bool {
    matches!(
        kind,
        IrExprKind::Lambda { .. }
            | IrExprKind::ClosureCreate { .. }
            | IrExprKind::EnvLoad { .. }
            | IrExprKind::IterChain { .. }
            | IrExprKind::InlineRust { .. }
            | IrExprKind::RenderedCall { .. }
            | IrExprKind::Fan { .. }
    )
}

impl IrVisitor for Scan<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        if let IrExprKind::Call { target, args, .. } = &expr.kind
            && self.byte_call(target, args)
        {
            return;
        }
        match &expr.kind {
            IrExprKind::IndexAccess { object, index } if matches!(object.kind, IrExprKind::Var { .. }) => {
                self.visit_expr(index);
                return;
            }
            IrExprKind::Var { id } if !self.exits.contains(&(std::ptr::from_ref(expr) as usize)) => self.escape(*id),
            k if is_opaque(k) => self.opaque = true,
            _ => {}
        }
        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        match &stmt.kind {
            IrStmtKind::IndexAssign { target, index, value } => {
                self.store(*target);
                self.visit_expr(index);
                self.visit_expr(value);
                return;
            }
            IrStmtKind::Bind { var, .. }
            | IrStmtKind::Assign { var, .. }
            | IrStmtKind::RcInc { var }
            | IrStmtKind::RcDec { var } => self.escape(*var),
            IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. } => self.escape(*target),
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.escape(*dst);
                self.escape(*src);
            }
            _ => {}
        }
        walk_stmt(self, stmt);
    }

    fn visit_pattern(&mut self, pat: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = pat {
            self.escape(*var);
        }
        walk_pattern(self, pat);
    }
}

#[derive(Default)]
struct Exits(bool);

impl IrVisitor for Exits {
    fn visit_expr(&mut self, expr: &IrExpr) {
        if matches!(
            expr.kind,
            IrExprKind::Break
                | IrExprKind::Continue
                | IrExprKind::Try { .. }
                | IrExprKind::Unwrap { .. }
                | IrExprKind::TailCall { .. }
                | IrExprKind::Fan { .. }
        ) {
            self.0 = true;
            return;
        }
        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        if matches!(stmt.kind, IrStmtKind::Guard { .. }) {
            self.0 = true;
            return;
        }
        walk_stmt(self, stmt);
    }
}

pub(crate) fn first_iteration_stores(body: &[IrStmt], never_returns: NeverReturns<'_>) -> Vec<VarId> {
    let mut out = BTreeSet::new();
    for (k, st) in body.iter().enumerate() {
        let mut exits = Exits::default();
        exits.visit_stmt(st);
        if exits.0 {
            break;
        }
        match &st.kind {
            IrStmtKind::IndexAssign { target, .. } => {
                out.insert(*target);
            }
            IrStmtKind::Expr { expr } => {
                out.extend(certain_byte_store(expr, never_returns));
                out.extend(crate::mirror_swap::swapped_from_zero(&body[..k], expr));
            }
            _ => {}
        }
    }
    out.into_iter().collect()
}

fn certain_byte_store(e: &IrExpr, never_returns: NeverReturns<'_>) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if crate::bytes_rw::is_scalar_buffer_store(module.as_str(), func.as_str())
                || crate::bytes_rw::is_window_store(module.as_str(), func.as_str()) =>
        {
            match args.first().map(|a| &a.kind) {
                Some(IrExprKind::Var { id }) => Some(*id),
                _ => None,
            }
        }
        IrExprKind::If { then, else_, .. } => {
            let stored = certain_byte_store(then, never_returns)?;
            matches!(&else_.kind, IrExprKind::Call { target, .. } if never_returns(target)).then_some(stored)
        }
        IrExprKind::Block { stmts, expr: Some(tail) }
            if stmts.iter().all(|s| matches!(s.kind, IrStmtKind::Bind { .. })) =>
        {
            certain_byte_store(tail, never_returns)
        }
        IrExprKind::Block { stmts, expr } if expr.as_ref().is_none_or(|t| matches!(t.kind, IrExprKind::Unit)) => {
            let (last, binds) = stmts.split_last()?;
            let IrStmtKind::Expr { expr: store } = &last.kind else { return None };
            binds
                .iter()
                .all(|s| matches!(s.kind, IrStmtKind::Bind { .. }))
                .then(|| certain_byte_store(store, never_returns))
                .flatten()
        }
        _ => None,
    }
}

pub(crate) fn inert_cond(e: &IrExpr) -> bool {
    use almide_ir::BinOp as B;
    let scalar = matches!(e.ty, almide_types::types::Ty::Int | almide_types::types::Ty::Float | almide_types::types::Ty::Bool);
    scalar
        && match &e.kind {
            IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } => true,
            IrExprKind::UnOp { operand, .. } => inert_cond(operand),
            IrExprKind::BinOp { op, left, right } => {
                matches!(
                    op,
                    B::AddInt | B::SubInt | B::MulInt | B::AddFloat | B::SubFloat | B::MulFloat
                        | B::Eq | B::Neq | B::Lt | B::Gt | B::Lte | B::Gte
                ) && inert_cond(left)
                    && inert_cond(right)
            }
            _ => false,
        }
}

pub(crate) fn element_only_writes(cond: Option<&IrExpr>, body: &[IrStmt]) -> Vec<VarId> {
    let mut scan = Scan::default();
    if let Some(c) = cond {
        scan.visit_expr(c);
    }
    for st in body {
        scan.visit_stmt(st);
    }
    if scan.opaque {
        return Vec::new();
    }
    scan.written.difference(&scan.escaped).copied().collect()
}

pub(crate) fn byte_only_writes(
    cond: Option<&IrExpr>,
    body: &[IrStmt],
    never_returns: NeverReturns<'_>,
) -> Vec<VarId> {
    let mut scan = Scan { bytes: Some(never_returns), ..Scan::default() };
    if let Some(c) = cond {
        scan.visit_expr(c);
    }
    for st in body {
        scan.visit_stmt(st);
    }
    if scan.opaque {
        return Vec::new();
    }
    scan.written.difference(&scan.escaped).copied().collect()
}

pub(crate) fn exit_leaves(e: &IrExpr, out: &mut HashSet<usize>) {
    match &e.kind {
        IrExprKind::Var { .. } => {
            out.insert(std::ptr::from_ref(e) as usize);
        }
        IrExprKind::Block { expr: Some(t), .. } => exit_leaves(t, out),
        IrExprKind::If { then, else_, .. } => {
            exit_leaves(then, out);
            exit_leaves(else_, out);
        }
        IrExprKind::Match { arms, .. } => arms.iter().for_each(|a| exit_leaves(&a.body, out)),
        IrExprKind::Tuple { elements } => {
            elements.iter().rev().take_while(|x| matches!(x.kind, IrExprKind::Var { .. })).for_each(|x| exit_leaves(x, out));
        }
        _ => {}
    }
}

pub(crate) fn exit_reads(body: &IrExpr) -> HashSet<usize> {
    use exit_leaves as leaf;
    struct Guards(HashSet<usize>);
    impl IrVisitor for Guards {
        fn visit_expr(&mut self, e: &IrExpr) {
            if !matches!(e.kind, IrExprKind::Lambda { .. }) {
                walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Guard { else_, .. } = &s.kind {
                leaf(else_, &mut self.0);
            }
            walk_stmt(self, s);
        }
    }
    let mut guards = Guards(HashSet::new());
    leaf(body, &mut guards.0);
    guards.visit_expr(body);
    guards.0
}

fn frame_certain_stores(stmts: &[IrStmt], never_returns: NeverReturns<'_>, out: &mut BTreeSet<VarId>) -> bool {
    for st in stmts {
        let held = match &st.kind {
            IrStmtKind::Bind { value, .. } => Some(value),
            IrStmtKind::Expr { expr } => Some(expr),
            _ => None,
        };
        if let Some(IrExpr { kind: IrExprKind::Block { stmts: inner, expr: value }, .. }) = held {
            if !frame_certain_stores(inner, never_returns, out) {
                return false;
            }
            if let Some(v) = value {
                let mut exits = Exits::default();
                exits.visit_expr(v);
                if exits.0 {
                    return false;
                }
                out.extend(certain_byte_store(v, never_returns));
            }
            continue;
        }
        let mut exits = Exits::default();
        exits.visit_stmt(st);
        if exits.0 {
            return false;
        }
        match &st.kind {
            IrStmtKind::IndexAssign { target, .. } => {
                out.insert(*target);
            }
            IrStmtKind::Expr { expr } => out.extend(certain_byte_store(expr, never_returns)),
            _ => {}
        }
    }
    true
}

pub(crate) fn frame_only_writes(body: &IrExpr, never_returns: NeverReturns<'_>) -> Vec<VarId> {
    let mut scan = Scan { bytes: Some(never_returns), exits: exit_reads(body), ..Scan::default() };
    scan.visit_expr(body);
    if scan.opaque {
        return Vec::new();
    }
    scan.sites.iter().filter(|&(v, n)| *n >= 2 && !scan.escaped.contains(v)).map(|(v, _)| *v).collect()
}

struct Reaching<'a, 'b> {
    em: &'a crate::emitter::Emitter<'b>,
    key: crate::GVar,
    hit: bool,
}

impl IrVisitor for Reaching<'_, '_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => self.hit |= self.em.call_reaches(target, self.key),
            IrExprKind::FnRef { .. } => self.hit = true,
            _ => {}
        }
        walk_expr(self, expr);
    }
}

impl crate::emitter::Emitter<'_> {
    pub(crate) fn prejudge_frame_stores(&mut self, body: &IrExpr) {
        self.trust_private_mut_params();
        let IrExprKind::Block { stmts, .. } = &body.kind else { return };
        let mut certain = BTreeSet::new();
        frame_certain_stores(stmts, &|t| self.never_returns(t), &mut certain);
        let only = frame_only_writes(body, &|t| self.never_returns(t));
        if self.callers_unshare_mut_params() {
            certain.extend(only.iter().copied());
        }
        for v in certain {
            let Some(&(idx, ty)) = self.locals.get(&v) else { continue };
            let buffer = matches!(ty, crate::SliceTy::List(_)) || ty == crate::bytes::BYTES;
            if buffer && only.contains(&v) && self.rc_frame_params.contains(&idx) && !self.cells.contains(&v) && !self.cow_prejudged.contains(&v) {
                self.emit_prejudge_cow(v);
                self.cow_prejudged.insert(v);
            }
        }
    }

    fn trust_private_mut_params(&mut self) {
        let Some(own) = self.self_index else { return };
        let Some(i) = self.table.infos.iter().position(|info| info.wasm_index == own) else { return };
        let Some(private) = self.work.private_mut.get(i) else { return };
        let trusted: Vec<VarId> = self
            .locals
            .iter()
            .filter(|&(v, &(idx, ty))| {
                private.get(idx as usize) == Some(&true)
                    && self.table.infos[i].params.get(idx as usize) == Some(&ty)
                    && self.rc_frame_params.contains(&idx)
                    && !self.cells.contains(v)
            })
            .map(|(v, _)| *v)
            .collect();
        self.cow_prejudged.extend(trusted);
    }

    fn callers_unshare_mut_params(&self) -> bool {
        let Some(own) = self.self_index else { return false };
        self.table.infos.iter().find(|i| i.wasm_index == own).is_some_and(|i| i.param_mut.contains(&true) && i.param_mut == i.param_mut_decl)
    }

    pub(crate) fn hoist_cow_flags(
        &mut self,
        cond: Option<&IrExpr>,
        body: &[IrStmt],
    ) -> Result<Vec<VarId>, crate::EmitError> {
        let mut added = Vec::new();
        let lists = element_only_writes(cond, body);
        let bytes = byte_only_writes(cond, body, &|t| self.never_returns(t));
        for (v, is_bytes) in lists.into_iter().map(|v| (v, false)).chain(bytes.into_iter().map(|v| (v, true))) {
            if added.len() >= MAX_FLAGS_PER_LOOP || self.hold_i32_depth >= HOLD_HEADROOM {
                break;
            }
            if self.cow_flags.contains_key(&v) || self.cells.contains(&v) {
                continue;
            }
            if self.rc_frame_params.contains(&self.locals.get(&v).map_or(u32::MAX, |l| l.0)) && self.cow_prejudged.contains(&v) {
                continue;
            }
            let admitted = match self.locals.get(&v) {
                Some(&(_, crate::SliceTy::List(_))) => !is_bytes,
                Some(&(_, ty)) => is_bytes && ty == crate::bytes::BYTES,
                None => false,
            };
            if !admitted {
                continue;
            }
            let flag = self.hold_i32()?;
            self.f.instructions().i32_const(0).local_set(flag);
            self.cow_flags.insert(v, flag);
            added.push(v);
        }
        Ok(added)
    }

    pub(crate) fn never_returns(&self, t: &CallTarget) -> bool {
        if crate::emitter::diverge::is_diverging_call(t) {
            return true;
        }
        let callee = match t {
            CallTarget::Named { name } => self.resolve_named_fn(name.as_str()),
            CallTarget::Module { module, func, .. } => self.table.by_name.get(&format!("{module}.{func}")).copied(),
            _ => None,
        };
        callee.is_some_and(|j| {
            let info = &self.table.infos[j];
            info.diverges && !matches!(info.ret, Some(crate::SliceTy::Result(..)))
        })
    }

    pub(crate) fn cow_hoisted(&self, v: VarId) -> bool {
        self.cow_prejudged.contains(&v) || self.cow_flags.contains_key(&v)
    }

    pub(crate) fn prejudge_first_stores(
        &mut self,
        cond: Option<&IrExpr>,
        body: &[IrStmt],
        emit_runs: &dyn Fn(&mut Self) -> Result<(), crate::EmitError>,
    ) -> Result<Vec<VarId>, crate::EmitError> {
        let certain = first_iteration_stores(body, &|t| self.never_returns(t));
        if certain.is_empty() {
            return Ok(Vec::new());
        }
        let only = element_only_writes(cond, body);
        let only_bytes = byte_only_writes(cond, body, &|t| self.never_returns(t));
        let cands: Vec<VarId> = certain
            .into_iter()
            .filter(|v| {
                !self.cow_prejudged.contains(v)
                    && !self.cells.contains(v)
                    && match self.locals.get(v) {
                        Some(&(_, crate::SliceTy::List(_))) => only.contains(v),
                        Some(&(_, ty)) => ty == crate::bytes::BYTES && only_bytes.contains(v),
                        None => false,
                    }
            })
            .collect();
        if cands.is_empty() {
            return Ok(cands);
        }
        emit_runs(self)?;
        self.f.instructions().if_(wasm_encoder::BlockType::Empty);
        for v in &cands {
            self.emit_prejudge_cow(*v);
        }
        self.f.instructions().end();
        self.cow_prejudged.extend(cands.iter().copied());
        Ok(cands)
    }

    pub(crate) fn judged_run(&self, prev: &IrStmt, cur: &IrStmt) -> Option<VarId> {
        let IrStmtKind::Expr { expr } = &cur.kind else { return None };
        self.judged_after(Some(prev), expr)
    }

    pub(crate) fn judged_after(&self, prev: Option<&IrStmt>, cur: &IrExpr) -> Option<VarId> {
        let IrStmtKind::Expr { expr: before } = &prev?.kind else { return None };
        let g = self.run_store(cur)?;
        (self.run_store(before) == Some(g)).then_some(g)
    }

    fn run_store(&self, expr: &IrExpr) -> Option<VarId> {
        let never = |t: &CallTarget| self.never_returns(t);
        let g = certain_byte_store(expr, &never)?;
        if !matches!(self.mut_var(&g), Some((_, ty, true)) if ty == crate::bytes::BYTES) {
            return None;
        }
        let mut scan = Scan { bytes: Some(&never), ..Scan::default() };
        scan.visit_expr(expr);
        let mut calls = Reaching { em: self, key: (self.var_space, g), hit: false };
        calls.visit_expr(expr);
        (!scan.opaque && !scan.escaped.contains(&g) && !calls.hit).then_some(g)
    }

    fn call_reaches(&self, target: &CallTarget, key: crate::GVar) -> bool {
        let callee = match target {
            CallTarget::Named { name } => self.resolve_named_fn(name.as_str()),
            CallTarget::Module { module, func, .. } => self.table.by_name.get(&format!("{module}.{func}")).copied(),
            CallTarget::Method { .. } | CallTarget::Computed { .. } => return true,
        };
        callee.is_some_and(|j| !matches!(self.work.global_reach.borrow().get(j), Some(Some(set)) if !set.contains(&key)))
    }

    pub(crate) fn emit_read_judged_global(&mut self, id: VarId, idx: u32) {
        self.f.instructions().global_get(idx);
        if let Some(holder) = self.witness_holder(id, true) {
            self.witness_judged_earlier(holder);
        }
        self.witness_mut_rebind(id, true);
    }

    pub(crate) fn drop_prejudged(&mut self, added: Vec<VarId>) {
        for v in added {
            self.cow_prejudged.remove(&v);
        }
    }

    pub(crate) fn drop_cow_flags(&mut self, added: Vec<VarId>) {
        for v in added.into_iter().rev() {
            self.cow_flags.remove(&v);
            self.release_i32();
        }
    }

    pub(crate) fn cow_flag_of(&self, v: VarId) -> Option<u32> {
        self.cow_flags.get(&v).copied()
    }
}
