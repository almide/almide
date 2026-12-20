use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrPattern, IrStmt, IrStmtKind, Mutability, VarId};
use almide_types::types::Ty;

use crate::emitter::Emitter;
use crate::SliceTy;

#[derive(Default)]
struct Writes(HashMap<VarId, usize>);

impl Writes {
    fn note(&mut self, v: VarId) {
        *self.0.entry(v).or_insert(0) += 1;
    }
}

impl IrVisitor for Writes {
    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { var, .. } | IrStmtKind::Assign { var, .. } = &s.kind {
            self.note(*var);
        }
        walk_stmt(self, s);
    }

    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.note(*var);
                for v in var_tuple.iter().flatten() {
                    self.note(*v);
                }
            }
            IrExprKind::Lambda { params, .. } => {
                for (v, _) in params {
                    self.note(*v);
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.note(*var);
        }
        walk_pattern(self, p);
    }
}

pub(crate) type Range = (i64, i64);

const MAX_STEP: i64 = 1 << 20;

#[derive(Default)]
struct Assigned(HashSet<VarId>);

impl IrVisitor for Assigned {
    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { var, .. } | IrStmtKind::Assign { var, .. } = &s.kind {
            self.0.insert(*var);
        }
        walk_stmt(self, s);
    }

    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.0.insert(*var);
                self.0.extend(var_tuple.iter().flatten().copied());
            }
            IrExprKind::Lambda { params, .. } => self.0.extend(params.iter().map(|(v, _)| *v)),
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.0.insert(*var);
        }
        walk_pattern(self, p);
    }
}

fn assigned_in(stmts: &[IrStmt]) -> HashSet<VarId> {
    let mut a = Assigned::default();
    for s in stmts {
        a.visit_stmt(s);
    }
    a.0
}

fn nested_assigned(s: &IrStmt) -> HashSet<VarId> {
    match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => {
            let mut a = Assigned::default();
            a.visit_expr(value);
            a.0
        }
        _ => assigned_in(std::slice::from_ref(s)),
    }
}

fn fits(lo: i128, hi: i128) -> Option<(i128, i128)> {
    (lo >= i128::from(i64::MIN) && hi <= i128::from(i64::MAX) && lo <= hi).then_some((lo, hi))
}

fn lit(e: &IrExpr) -> Option<i64> {
    match e.kind {
        IrExprKind::LitInt { value } => Some(value),
        _ => None,
    }
}

fn increment(s: &IrStmt) -> Option<(VarId, i64)> {
    let IrStmtKind::Assign { var, value } = &s.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::AddInt, left, right } = &value.kind else { return None };
    let is_v = |e: &IrExpr| matches!(e.kind, IrExprKind::Var { id } if id == *var);
    let c = if is_v(left) { lit(right)? } else if is_v(right) { lit(left)? } else { return None };
    (0..=MAX_STEP).contains(&c).then_some((*var, c))
}

impl Emitter<'_> {
    fn rangeable(&self, v: VarId) -> bool {
        self.locals.get(&v).is_some_and(|&(_, t)| t == crate::INT) && !self.cells.contains(&v)
    }

    pub(crate) fn int_range(&self, e: &IrExpr) -> Option<Range> {
        self.range128(e).map(|(lo, hi)| (lo as i64, hi as i64))
    }

    fn range128(&self, e: &IrExpr) -> Option<(i128, i128)> {
        if e.ty != Ty::Int {
            return None;
        }
        match &e.kind {
            IrExprKind::LitInt { value } => Some((i128::from(*value), i128::from(*value))),
            IrExprKind::Var { id } => match self.int_ranges.get(id) {
                Some(&(lo, hi)) => Some((i128::from(lo), i128::from(hi))),
                None if !self.locals.contains_key(id) => {
                    self.global_constants.get(&(self.var_space, *id)).map(|&v| (i128::from(v.min(0)), i128::from(v.max(0))))
                }
                None => None,
            },
            IrExprKind::IndexAccess { object, .. } if object.ty == Ty::Bytes => Some((0, 255)),
            IrExprKind::Block { expr: Some(tail), .. } => self.range128(tail),
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } if module.as_str() == "int" => {
                self.bit_range(func.as_str(), args)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } if module.as_str() == "bytes" => {
                self.read_range(func.as_str(), args)
            }
            IrExprKind::BinOp { op, left, right } => {
                let (a, b) = self.range128(left)?;
                match op {
                    BinOp::DivInt | BinOp::ModInt => {
                        let c = i128::from(lit(right)?);
                        if c <= 0 {
                            return None;
                        }
                        if matches!(op, BinOp::DivInt) {
                            fits(a / c, b / c)
                        } else if a >= 0 {
                            fits(0, b.min(c - 1))
                        } else {
                            fits(-(c - 1), c - 1)
                        }
                    }
                    BinOp::AddInt | BinOp::SubInt | BinOp::MulInt => {
                        let (c, d) = self.range128(right)?;
                        match op {
                            BinOp::AddInt => fits(a + c, b + d),
                            BinOp::SubInt => fits(a - d, b - c),
                            _ => {
                                let p = [a * c, a * d, b * c, b * d];
                                fits(*p.iter().min()?, *p.iter().max()?)
                            }
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn bit_range(&self, func: &str, args: &[IrExpr]) -> Option<(i128, i128)> {
        let [a, b] = args else { return None };
        let by = lit(b).filter(|k| (0..=63).contains(k));
        match func {
            "band" => {
                let cap = |e: &IrExpr| self.range128(e).filter(|(lo, _)| *lo >= 0).map(|(_, hi)| hi);
                match (cap(a), cap(b)) {
                    (Some(x), Some(y)) => Some((0, x.min(y))),
                    (Some(x), None) | (None, Some(x)) => Some((0, x)),
                    (None, None) => None,
                }
            }
            "bshr_logical" => {
                let k = by?;
                match self.range128(a).filter(|(lo, _)| *lo >= 0) {
                    Some((lo, hi)) => Some((lo >> k, hi >> k)),
                    None if k >= 1 => Some((0, (1i128 << (64 - k)) - 1)),
                    None => None,
                }
            }
            "bshr" => {
                let k = by?;
                let (lo, hi) = self.range128(a).unwrap_or((i128::from(i64::MIN), i128::from(i64::MAX)));
                Some((lo >> k, hi >> k))
            }
            "bshl" => {
                let k = by?;
                let (lo, hi) = self.range128(a)?;
                fits(lo << k, hi << k)
            }
            _ => None,
        }
    }

    fn read_range(&self, func: &str, args: &[IrExpr]) -> Option<(i128, i128)> {
        let (span, fallback) = match args {
            [_, _] if !func.contains('#') => return crate::bytes_rw::read_span(func),
            [_, _, d] if func == crate::emit::front_desugar::BYTES_GET_OR => ((0, 255), d),
            [_, _, _, d] => (crate::bytes_rw::read_span(func.strip_suffix(crate::bytes::READ_OR_SUFFIX)?)?, d),
            _ => return None,
        };
        let (lo, hi) = self.range128(fallback)?;
        Some((span.0.min(lo), span.1.max(hi)))
    }

    pub(crate) fn int_nonneg(&self, e: &IrExpr) -> bool {
        self.int_range(e).is_some_and(|(lo, _)| lo >= 0)
    }

    pub(crate) fn ranges_enter_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Expr { expr } = &s.kind
            && let IrExprKind::While { cond, body } = &expr.kind
        {
            let mut entry: HashMap<VarId, Range> = HashMap::new();
            if !self.int_ranges.is_empty() {
                let mut a = Assigned::default();
                a.visit_expr(cond);
                for st in body {
                    a.visit_stmt(st);
                }
                entry = a.0.iter().filter_map(|v| self.int_ranges.get(v).map(|&r| (*v, r))).collect();
            }
            self.loop_entry_ranges = Some((std::ptr::from_ref::<IrExpr>(&**cond) as usize, entry));
        }
        if !self.int_ranges.is_empty() {
            for v in nested_assigned(s) {
                self.int_ranges.remove(&v);
            }
        }
        self.end_floors_in(s);
        self.end_cuts_in(s);
    }

    pub(crate) fn ranges_leave_stmt(&mut self, s: &IrStmt) {
        let learned = match &s.kind {
            IrStmtKind::Bind { var, value, .. } | IrStmtKind::Assign { var, value } if self.rangeable(*var) => {
                self.int_range(value).map(|r| (*var, r))
            }
            _ => None,
        };
        if !self.int_ranges.is_empty() {
            for v in assigned_in(std::slice::from_ref(s)) {
                self.int_ranges.remove(&v);
            }
        }
        if let Some((v, r)) = learned {
            self.int_ranges.insert(v, r);
        }
        self.end_floors_in(s);
        self.learn_floor(s);
        self.end_cuts_in(s);
        self.learn_cut(s);
    }

    pub(crate) fn ranges_leave_list(&mut self, stmts: &[IrStmt], tail: Option<&IrExpr>) {
        if !self.int_ranges.is_empty() {
            let mut writes = Writes::default();
            for s in stmts {
                writes.visit_stmt(s);
            }
            let assigned: Vec<VarId> = writes.0.keys().copied().collect();
            let mut kept: Vec<VarId> = stmts
                .iter()
                .filter_map(|s| match &s.kind {
                    IrStmtKind::Bind { var, mutability: Mutability::Let, .. }
                        if writes.0.get(var) == Some(&1) && self.int_ranges.contains_key(var) =>
                    {
                        Some(*var)
                    }
                    _ => None,
                })
                .collect();
            if !kept.is_empty()
                && let Some(t) = tail
            {
                writes.visit_expr(t);
                kept.retain(|v| writes.0.get(v) == Some(&1));
            }
            for v in assigned {
                if !kept.contains(&v) {
                    self.int_ranges.remove(&v);
                }
            }
        }
        self.drop_floors_of(stmts);
        self.drop_cuts_of(stmts);
    }

    pub(crate) fn ranges_enter_loop(&mut self, cond: &IrExpr, body: &[IrStmt]) -> HashMap<VarId, Range> {
        let key = std::ptr::from_ref::<IrExpr>(cond) as usize;
        let entry = match self.loop_entry_ranges.take() {
            Some((k, e)) if k == key => e,
            _ => HashMap::new(),
        };
        let mut a = Assigned::default();
        a.visit_expr(cond);
        for st in body {
            a.visit_stmt(st);
        }
        for v in &a.0 {
            self.int_ranges.remove(v);
        }
        entry
    }

    pub(crate) fn ranges_leave_loop(&mut self, cond: &IrExpr, body: &[IrStmt]) {
        let mut a = Assigned::default();
        a.visit_expr(cond);
        for st in body {
            a.visit_stmt(st);
        }
        for v in a.0 {
            self.int_ranges.remove(&v);
        }
    }

    pub(crate) fn induction_ranges(
        &self,
        cond: &IrExpr,
        body: &[IrStmt],
        entry: &HashMap<VarId, Range>,
    ) -> Vec<(VarId, Range, Range)> {
        let mut out = Vec::new();
        for (k, st) in body.iter().enumerate() {
            let Some((v, c)) = increment(st) else { continue };
            let Some(&(lo0, hi0)) = entry.get(&v) else { continue };
            if !self.rangeable(v) || Self::assignments_of(cond, body, v) != 1 {
                continue;
            }
            let c = i128::from(c);
            let by_cond = match &cond.kind {
                IrExprKind::BinOp { op: op @ (BinOp::Lt | BinOp::Lte), left, right }
                    if matches!(left.kind, IrExprKind::Var { id } if id == v) =>
                {
                    self.range128(right).map(|(_, x)| if matches!(op, BinOp::Lt) { x - 1 } else { x })
                }
                _ => None,
            };
            let by_access = body[..k]
                .iter()
                .filter_map(|s| self.access_stride(s, v))
                .max()
                .map(|stride| i128::from(u32::MAX) / i128::from(stride) - 1);
            let Some(ub) = [by_cond, by_access].into_iter().flatten().min() else { continue };
            let head_hi = i128::from(hi0).max(ub + c);
            let Some((lo, hi)) = fits(i128::from(lo0), head_hi) else { continue };
            let body_hi = by_cond.map_or(hi, |b| hi.min(b));
            let Some(body_r) = fits(lo, body_hi) else { continue };
            out.push((v, (lo as i64, hi as i64), (body_r.0 as i64, body_r.1 as i64)));
        }
        out
    }

    fn assignments_of(cond: &IrExpr, body: &[IrStmt], v: VarId) -> usize {
        struct Count(VarId, usize);
        impl IrVisitor for Count {
            fn visit_stmt(&mut self, s: &IrStmt) {
                if let IrStmtKind::Bind { var, .. } | IrStmtKind::Assign { var, .. } = &s.kind
                    && *var == self.0
                {
                    self.1 += 1;
                }
                walk_stmt(self, s);
            }
            fn visit_expr(&mut self, e: &IrExpr) {
                match &e.kind {
                    IrExprKind::ForIn { var, var_tuple, .. }
                        if *var == self.0 || var_tuple.iter().flatten().any(|x| *x == self.0) =>
                    {
                        self.1 += 2;
                    }
                    IrExprKind::Lambda { .. } => self.1 += 2,
                    _ => {}
                }
                walk_expr(self, e);
            }
            fn visit_pattern(&mut self, p: &IrPattern) {
                if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p
                    && *var == self.0
                {
                    self.1 += 2;
                }
                walk_pattern(self, p);
            }
        }
        let mut c = Count(v, 0);
        c.visit_expr(cond);
        for s in body {
            c.visit_stmt(s);
        }
        c.1
    }

    fn access_stride(&self, s: &IrStmt, v: VarId) -> Option<u32> {
        match &s.kind {
            IrStmtKind::IndexAssign { target, index, value } => {
                let own = matches!(index.kind, IrExprKind::Var { id } if id == v).then(|| self.list_stride(*target)).flatten();
                own.or_else(|| self.completed_access(index, v)).or_else(|| self.completed_access(value, v))
            }
            IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => self.completed_access(value, v),
            IrStmtKind::Expr { expr } => self.completed_access(expr, v),
            _ => None,
        }
    }

    fn list_stride(&self, xs: VarId) -> Option<u32> {
        if self.cells.contains(&xs) {
            return None;
        }
        let &(_, SliceTy::List(h)) = self.locals.get(&xs)? else { return None };
        let s = self.types.el(h).slot_size();
        (s > 0).then_some(s)
    }

    fn completed_access(&self, e: &IrExpr, v: VarId) -> Option<u32> {
        let sub = |x: &IrExpr| self.completed_access(x, v);
        match &e.kind {
            IrExprKind::IndexAccess { object, index } => {
                let own = match (&object.kind, &index.kind) {
                    (IrExprKind::Var { id: xs }, IrExprKind::Var { id }) if *id == v => self.list_stride(*xs),
                    _ => None,
                };
                own.or_else(|| sub(object)).or_else(|| sub(index))
            }
            IrExprKind::BinOp { op: BinOp::And | BinOp::Or, left, .. } => sub(left),
            IrExprKind::BinOp { left, right, .. } => sub(left).or_else(|| sub(right)),
            IrExprKind::UnOp { operand, .. } => sub(operand),
            IrExprKind::If { cond, .. } => sub(cond),
            IrExprKind::Call { args, .. } => args.iter().find_map(sub),
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => sub(object),
            IrExprKind::Block { stmts, expr } => {
                stmts.iter().find_map(|s| self.access_stride(s, v)).or_else(|| expr.as_deref().and_then(sub))
            }
            _ => None,
        }
    }
}
