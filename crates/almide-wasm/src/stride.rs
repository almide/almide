use std::collections::HashMap;

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{BinOp, IrExpr, IrExprKind, IrStmt, IrStmtKind, Mutability, UnOp, VarId};
use almide_types::types::Ty;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::EmitError;

static FIRED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn fired() -> u64 {
    FIRED.load(std::sync::atomic::Ordering::Relaxed)
}

const MAX_BODY_STMTS: usize = 8;

fn lit(e: &IrExpr) -> Option<i64> {
    match e.kind {
        IrExprKind::LitInt { value } => Some(value),
        _ => None,
    }
}

pub(crate) fn parity(e: &IrExpr, ivar: VarId, defs: &HashMap<VarId, &IrExpr>) -> Option<bool> {
    match &e.kind {
        IrExprKind::Var { id } if *id == ivar => Some(false),
        IrExprKind::Var { id } => parity(defs.get(id)?, ivar, defs),
        IrExprKind::UnOp { op: UnOp::NegInt, operand } => parity(operand, ivar, defs),
        IrExprKind::BinOp { op: BinOp::MulInt, left, right } => match (lit(left), lit(right)) {
            (_, Some(k)) if k & 1 == 1 => parity(left, ivar, defs),
            (Some(k), _) if k & 1 == 1 => parity(right, ivar, defs),
            _ => None,
        },
        IrExprKind::BinOp { op: BinOp::AddInt | BinOp::SubInt, left, right } => match (lit(left), lit(right)) {
            (_, Some(k)) => Some(parity(left, ivar, defs)? ^ (k & 1 == 1)),
            (Some(k), _) => Some(parity(right, ivar, defs)? ^ (k & 1 == 1)),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn affine(e: &IrExpr, p: VarId) -> Option<(i64, i64)> {
    match &e.kind {
        IrExprKind::Var { id } if *id == p => Some((1, 0)),
        IrExprKind::LitInt { value } => Some((0, *value)),
        IrExprKind::UnOp { op: UnOp::NegInt, operand } => {
            let (k, c) = affine(operand, p)?;
            Some((k.wrapping_neg(), c.wrapping_neg()))
        }
        IrExprKind::BinOp { op: BinOp::AddInt, left, right } => {
            let ((a, b), (c, d)) = (affine(left, p)?, affine(right, p)?);
            Some((a.wrapping_add(c), b.wrapping_add(d)))
        }
        IrExprKind::BinOp { op: BinOp::SubInt, left, right } => {
            let ((a, b), (c, d)) = (affine(left, p)?, affine(right, p)?);
            Some((a.wrapping_sub(c), b.wrapping_sub(d)))
        }
        IrExprKind::BinOp { op: BinOp::MulInt, left, right } => match (lit(left), lit(right)) {
            (_, Some(m)) => affine(left, p).map(|(k, c)| (k.wrapping_mul(m), c.wrapping_mul(m))),
            (Some(m), _) => affine(right, p).map(|(k, c)| (k.wrapping_mul(m), c.wrapping_mul(m))),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn parity_test(cond: &IrExpr, ivar: VarId, defs: &HashMap<VarId, &IrExpr>) -> Option<bool> {
    match &cond.kind {
        IrExprKind::UnOp { op: UnOp::Not, operand } => parity_test(operand, ivar, defs).map(|q| !q),
        IrExprKind::BinOp { op: op @ (BinOp::Eq | BinOp::Neq), left, right } => {
            let m = match (lit(left), lit(right)) {
                (_, Some(0)) => left,
                (Some(0), _) => right,
                _ => return None,
            };
            let IrExprKind::BinOp { op: BinOp::ModInt, left: e, right: two } = &m.kind else { return None };
            if lit(two) != Some(2) {
                return None;
            }
            let c = parity(e, ivar, defs)?;
            Some(if *op == BinOp::Eq { c } else { !c })
        }
        _ => None,
    }
}

pub(crate) fn pure_int(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::LitInt { .. } | IrExprKind::Var { .. } => e.ty == Ty::Int,
        IrExprKind::UnOp { op: UnOp::NegInt, operand } => pure_int(operand),
        IrExprKind::BinOp { op: BinOp::AddInt | BinOp::SubInt | BinOp::MulInt, left, right } => {
            pure_int(left) && pure_int(right)
        }
        _ => false,
    }
}

fn is_continue(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Continue => true,
        IrExprKind::Block { stmts, expr: Some(t) } if stmts.is_empty() => is_continue(t),
        IrExprKind::Block { stmts, expr: None } => {
            matches!(stmts.as_slice(), [IrStmt { kind: IrStmtKind::Expr { expr }, .. }] if is_continue(expr))
        }
        _ => false,
    }
}

fn is_unit(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::Unit) || matches!(&e.kind, IrExprKind::Block { stmts, expr: None } if stmts.is_empty())
}

struct Refuse {
    ivar: VarId,
    hit: bool,
}

impl IrVisitor for Refuse {
    fn visit_expr(&mut self, e: &IrExpr) {
        if self.hit {
            return;
        }
        if matches!(
            e.kind,
            IrExprKind::Break | IrExprKind::Continue | IrExprKind::Lambda { .. } | IrExprKind::While { .. } | IrExprKind::ForIn { .. }
        ) {
            self.hit = true;
            return;
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if self.hit {
            return;
        }
        if matches!(&s.kind, IrStmtKind::Assign { var, .. } if *var == self.ivar) {
            self.hit = true;
            return;
        }
        walk_stmt(self, s);
    }
}

pub(crate) enum Bounds<'e> {
    Exprs(&'e IrExpr, &'e IrExpr),
    Locals(u32, u32),
}

pub(crate) struct Stride {
    keep: bool,
    body: Vec<IrStmt>,
}

pub(crate) fn stride_plan(ivar: VarId, body: &[IrStmt]) -> Option<Stride> {
    if body.len() > MAX_BODY_STMTS + 1 {
        return None;
    }
    let mut defs: HashMap<VarId, &IrExpr> = HashMap::new();
    let mut at = 0;
    while let Some(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: Ty::Int, value }, .. }) = body.get(at) {
        if !pure_int(value) {
            break;
        }
        defs.insert(*var, value);
        at += 1;
    }
    let keep = match &body.get(at)?.kind {
        IrStmtKind::Guard { cond, else_ } if is_continue(else_) => parity_test(cond, ivar, &defs)?,
        IrStmtKind::Expr { expr: IrExpr { kind: IrExprKind::If { cond, then, else_ }, .. } }
            if is_continue(then) && is_unit(else_) =>
        {
            !parity_test(cond, ivar, &defs)?
        }
        _ => return None,
    };
    let rest: Vec<IrStmt> = body[..at].iter().chain(&body[at + 1..]).cloned().collect();
    let mut scan = Refuse { ivar, hit: false };
    rest.iter().for_each(|s| scan.visit_stmt(s));
    (!scan.hit).then_some(Stride { keep, body: rest })
}

impl Emitter<'_> {
    pub(crate) fn try_strided_range(
        &mut self,
        var: VarId,
        bounds: Bounds<'_>,
        inclusive: bool,
        body: &[IrStmt],
    ) -> Result<bool, EmitError> {
        if self.metered || self.cells.contains(&var) {
            return Ok(false);
        }
        let Some(&(vi, ty)) = self.locals.get(&var) else { return Ok(false) };
        if ty != crate::INT {
            return Ok(false);
        }
        let Some(plan) = stride_plan(var, body) else { return Ok(false) };
        match bounds {
            Bounds::Exprs(start, end) => {
                self.lower(start, Some(crate::INT))?;
                self.f.instructions().local_set(vi);
                self.lower(end, Some(crate::INT))?;
            }
            Bounds::Locals(sl, el) => {
                self.f.instructions().local_get(sl).local_set(vi).local_get(el);
            }
        }
        let end = self.hold_i64()?;
        self.f.instructions().local_set(end);
        let n = self.strided_header(vi, end, inclusive, plan.keep)?;
        let base = self.hold_i64()?;
        self.f.instructions().local_get(vi).local_set(base);
        self.strided_lane_open(n);
        self.witness_loop_open();
        self.f.instructions().local_get(base).local_set(vi);
        self.lower_loop_body(&plan.body, false)?;
        self.f.instructions().local_get(base).i64_const(2).i64_add().local_set(vi);
        self.lower_loop_body(&plan.body, false)?;
        self.witness_loop_close();
        self.f.instructions().local_get(base).i64_const(4).i64_add().local_set(base);
        self.strided_middle(n);
        self.f.instructions().local_get(base).local_set(vi);
        self.release_i64();
        self.witness_loop_open();
        self.lower_loop_body(&plan.body, false)?;
        self.witness_loop_close();
        self.strided_footer();
        self.release_i64();
        Ok(true)
    }

    pub(crate) fn strided_header(&mut self, vi: u32, end: u32, inclusive: bool, keep: bool) -> Result<u32, EmitError> {
        let d = self.hold_i64()?;
        let n = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.block(BlockType::Empty);
        i.local_get(vi).local_get(end);
        if inclusive { i.i64_gt_s() } else { i.i64_ge_s() };
        i.br_if(0);
        i.local_get(end).local_get(vi).i64_sub();
        if !inclusive {
            i.i64_const(1).i64_sub();
        }
        i.local_set(d);
        i.local_get(vi).i64_const(i64::from(keep)).i64_xor().i64_const(1).i64_and().local_set(n);
        i.local_get(n).local_get(d).i64_gt_u().br_if(0);
        i.local_get(vi).local_get(n).i64_add().local_set(vi);
        i.local_get(d).local_get(n).i64_sub().i64_const(1).i64_shr_u().i64_const(1).i64_add().local_set(n);
        Ok(n)
    }

    pub(crate) fn strided_lane_open(&mut self, n: u32) {
        let mut i = self.f.instructions();
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(n).i64_const(2).i64_lt_u().br_if(1);
    }

    pub(crate) fn strided_middle(&mut self, n: u32) {
        let mut i = self.f.instructions();
        i.local_get(n).i64_const(2).i64_sub().local_set(n).br(0).end().end();
        i.local_get(n).i64_eqz().br_if(0);
    }

    pub(crate) fn strided_footer(&mut self) {
        self.f.instructions().end();
        self.release_i64();
        self.release_i64();
        FIRED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn witness_fused_reopen(&mut self, acc: u32, t: crate::SliceTy) {
        let carried = self.rc_droppable(t);
        let Some(w) = self.witness.as_mut() else { return };
        w.loop_open();
        w.fused_open();
        if carried {
            w.carried_owned(acc);
        }
    }
}
