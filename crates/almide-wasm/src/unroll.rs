use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{BinOp, IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::EmitError;

const UNROLL: usize = 8;
const MAX_BODY_STMTS: usize = 8;
const MIN_TRIP_LIT: i64 = 1024;

struct Disqualify {
    ivar: VarId,
    hit: bool,
}

impl IrVisitor for Disqualify {
    fn visit_expr(&mut self, e: &IrExpr) {
        if self.hit {
            return;
        }
        match &e.kind {
            IrExprKind::Break
            | IrExprKind::Continue
            | IrExprKind::Lambda { .. }
            | IrExprKind::While { .. }
            | IrExprKind::ForIn { .. } => {
                self.hit = true;
                return;
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if self.hit {
            return;
        }
        if let IrStmtKind::Assign { var, .. } = &s.kind
            && *var == self.ivar
        {
            self.hit = true;
            return;
        }
        walk_stmt(self, s);
    }
}

impl Emitter<'_> {
    pub(crate) fn try_unroll_while(
        &mut self,
        cond: &IrExpr,
        body: &[IrStmt],
    ) -> Result<bool, EmitError> {
        if self.metered {
            return Ok(false);
        }
        let IrExprKind::BinOp { op: BinOp::Lt, left, right } = &cond.kind else {
            return Ok(false);
        };
        let (IrExprKind::Var { id: ivar }, IrExprKind::LitInt { value: bound }) =
            (&left.kind, &right.kind)
        else {
            return Ok(false);
        };
        let (ivar, bound) = (*ivar, *bound);
        if bound < MIN_TRIP_LIT || body.is_empty() || body.len() > MAX_BODY_STMTS {
            return Ok(false);
        }
        let Some(guard) = bound.checked_sub(UNROLL as i64 - 1) else {
            return Ok(false);
        };
        let Some((last, rest)) = body.split_last() else {
            return Ok(false);
        };
        let tail_is_incr = matches!(&last.kind, IrStmtKind::Assign { var, value }
            if *var == ivar
                && matches!(&value.kind, IrExprKind::BinOp { op: BinOp::AddInt, left: al, right: ar }
                    if matches!(&al.kind, IrExprKind::Var { id } if *id == ivar)
                        && matches!(&ar.kind, IrExprKind::LitInt { value: 1 })));
        if !tail_is_incr {
            return Ok(false);
        }
        if self.cells.contains(&ivar) {
            return Ok(false);
        }
        let Some(&(iidx, ity)) = self.locals.get(&ivar) else {
            return Ok(false);
        };
        if ity != crate::INT {
            return Ok(false);
        }
        let mut scan = Disqualify { ivar, hit: false };
        for s in rest {
            scan.visit_stmt(s);
        }
        if scan.hit {
            return Ok(false);
        }

        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        {
            let mut i = self.f.instructions();
            i.local_get(iidx).i64_const(guard).i64_lt_s().i32_eqz().br_if(1);
        }
        self.witness_loop_open();
        for _ in 0..UNROLL {
            self.lower_block_stmts(body, None)?;
        }
        self.witness_loop_close();
        self.f.instructions().br(0).end().end();
        Ok(true)
    }
}
