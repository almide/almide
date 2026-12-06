use std::collections::BTreeSet;

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrPattern, IrStmt, IrStmtKind, VarId};

use crate::bytes_rw::{borrows_buffer, is_scalar_buffer_read, is_scalar_buffer_store, is_window_store};
use crate::emitter::{Emitter, HOLD_I64_POOL};

const HEADROOM: u32 = HOLD_I64_POOL / 2;

pub(crate) type Keeps<'a> = &'a dyn Fn(&CallTarget, usize) -> bool;

pub(crate) fn width_in_name(func: &str) -> u8 {
    if func.contains("16") {
        2
    } else if func.contains("32") {
        4
    } else if func.contains("64") {
        8
    } else {
        1
    }
}

fn windows_of(target: &CallTarget, args: &[IrExpr]) -> Vec<(usize, u8)> {
    let CallTarget::Module { module, func, .. } = target else { return Vec::new() };
    let (m, f) = (module.as_str(), func.as_str());
    if m != "bytes" {
        return Vec::new();
    }
    let literal = || match args.get(2).map(|a| &a.kind) {
        Some(IrExprKind::LitInt { value }) => u8::try_from(*value).ok().filter(|w| *w > 0),
        _ => None,
    };
    if let Some((n, at)) = crate::bytes_copy::fixed_windows(f, args) {
        return at.iter().map(|k| (*k, n as u8)).collect();
    }
    if f == crate::equal_run::BYTES_SAME8 {
        let w = crate::equal_run::STEP as u8;
        return vec![(0, w), (2, w)];
    }
    if f == crate::emit::front_desugar::BYTES_GET_OR {
        return vec![(0, 1)];
    }
    if f == crate::emit::front_desugar::BYTES_ROOM || f.ends_with(crate::bytes::READ_OR_SUFFIX) {
        return literal().map(|w| vec![(0, w)]).unwrap_or_default();
    }
    if is_scalar_buffer_read(m, f) || is_scalar_buffer_store(m, f) {
        return vec![(0, width_in_name(f))];
    }
    Vec::new()
}

#[derive(Default)]
struct Scan {
    windows: BTreeSet<(VarId, u8)>,
    refused: BTreeSet<VarId>,
    handed: Vec<(VarId, CallTarget, usize)>,
    opaque: bool,
}

impl IrVisitor for Scan {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Call { target, args, .. } => {
                let windows = windows_of(target, args);
                let callee = match target {
                    CallTarget::Named { name } => Some(CallTarget::Named { name: *name }),
                    CallTarget::Module { module, func, .. } => Some(CallTarget::Module { module: *module, func: *func, def_id: None }),
                    CallTarget::Method { .. } | CallTarget::Computed { .. } => None,
                };
                for (k, a) in args.iter().enumerate() {
                    match (&a.kind, windows.iter().find(|(at, _)| *at == k), &callee) {
                        (IrExprKind::Var { id }, Some(&(_, w)), _) => {
                            self.windows.insert((*id, w));
                        }
                        (IrExprKind::Var { id }, None, Some(callee)) => self.handed.push((*id, callee.clone(), k)),
                        _ => self.visit_expr(a),
                    }
                }
                match target {
                    CallTarget::Method { object, .. } => self.visit_expr(object),
                    CallTarget::Computed { callee } => self.visit_expr(callee),
                    CallTarget::Named { .. } | CallTarget::Module { .. } => {}
                }
                return;
            }
            IrExprKind::IndexAccess { object, index } if matches!(object.kind, IrExprKind::Var { .. }) => {
                self.visit_expr(index);
                return;
            }
            IrExprKind::Var { id } => {
                self.refused.insert(*id);
            }
            k if crate::cow_hoist::is_opaque(k) => self.opaque = true,
            _ => {}
        }
        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        match &stmt.kind {
            IrStmtKind::Bind { var, .. } | IrStmtKind::Assign { var, .. } | IrStmtKind::RcInc { var } | IrStmtKind::RcDec { var } => {
                self.refused.insert(*var);
            }
            IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. } => {
                self.refused.insert(*target);
            }
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.refused.insert(*dst);
                self.refused.insert(*src);
            }
            _ => {}
        }
        walk_stmt(self, stmt);
    }

    fn visit_pattern(&mut self, pat: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = pat {
            self.refused.insert(*var);
        }
        walk_pattern(self, pat);
    }
}

pub(crate) fn stable_windows(cond: Option<&IrExpr>, body: &[IrStmt], keeps: Keeps<'_>) -> Vec<(VarId, u8)> {
    let mut scan = Scan::default();
    if let Some(c) = cond {
        scan.visit_expr(c);
    }
    for st in body {
        scan.visit_stmt(st);
    }
    if scan.opaque || scan.windows.is_empty() {
        return Vec::new();
    }
    let wanted: BTreeSet<VarId> = scan.windows.iter().map(|(v, _)| *v).filter(|v| !scan.refused.contains(v)).collect();
    for (v, callee, k) in &scan.handed {
        if wanted.contains(v) && !scan.refused.contains(v) && !keeps(callee, *k) {
            scan.refused.insert(*v);
        }
    }
    scan.windows.into_iter().filter(|(v, _)| !scan.refused.contains(v)).collect()
}

impl Emitter<'_> {
    fn keeps_length(&self, target: &CallTarget, k: usize) -> bool {
        if self.never_returns(target) {
            return true;
        }
        let callee = match target {
            CallTarget::Module { module, func, .. } => {
                let (m, f) = (module.as_str(), func.as_str());
                if borrows_buffer(m, f, k) || (k == 0 && (is_scalar_buffer_store(m, f) || is_window_store(m, f))) {
                    return true;
                }
                self.table.by_name.get(&format!("{module}.{func}")).copied()
            }
            CallTarget::Named { name } => self.resolve_named_fn(name.as_str()),
            CallTarget::Method { .. } | CallTarget::Computed { .. } => None,
        };
        let user_code = !self.cur_module.is_some_and(almide_types::stdlib_info::is_any_stdlib);
        user_code
            && callee.is_some_and(|j| {
                let info = &self.table.infos[j];
                info.import.is_none() && info.param_mut_decl.get(k) == Some(&false)
            })
    }

    pub(crate) fn hoist_room_limits(&mut self, cond: Option<&IrExpr>, body: &[IrStmt]) -> Result<Vec<(VarId, u8)>, crate::EmitError> {
        let wanted = stable_windows(cond, body, &|t, k| self.keeps_length(t, k));
        let mut added = Vec::new();
        for (v, w) in wanted {
            if self.hold_i64_depth >= HEADROOM {
                break;
            }
            if self.room_limits.contains_key(&(v, w)) || self.cells.contains(&v) {
                continue;
            }
            let Some(&(slot, ty)) = self.locals.get(&v) else { continue };
            if ty != crate::bytes::BYTES {
                continue;
            }
            let limit = self.hold_i64()?;
            let mut i = self.f.instructions();
            i.local_get(slot).i32_load(crate::len_memarg()).i64_extend_i32_u();
            if w > 1 {
                i.local_tee(limit).i64_const(i64::from(w) - 1).i64_sub();
                i.i64_const(0);
                i.local_get(limit).i64_const(i64::from(w)).i64_ge_u();
                i.select();
            }
            i.local_set(limit);
            self.room_limits.insert((v, w), limit);
            added.push((v, w));
        }
        Ok(added)
    }

    pub(crate) fn drop_room_limits(&mut self, added: Vec<(VarId, u8)>) {
        for key in added.into_iter().rev() {
            self.room_limits.remove(&key);
            self.release_i64();
        }
    }

    pub(crate) fn fixed_limits(&self, buffers: [&IrExpr; 2], n: Option<i64>) -> Option<[u32; 2]> {
        let w = u8::try_from(n?).ok()?;
        let limit = |b: &IrExpr| match b.kind {
            IrExprKind::Var { id } => self.room_limits.get(&(id, w)).copied(),
            _ => None,
        };
        Some([limit(buffers[0])?, limit(buffers[1])?])
    }

    pub(crate) fn room_in_loop(&mut self, b: &IrExpr, bh: u32, ih: u32, width: u8) {
        let limit = match b.kind {
            IrExprKind::Var { id } => self.room_limits.get(&(id, width)).copied(),
            _ => None,
        };
        match limit {
            Some(limit) => {
                self.f.instructions().local_get(ih).local_get(limit).i64_lt_u();
            }
            None => self.bytes_room(bh, ih, width),
        }
    }
}
