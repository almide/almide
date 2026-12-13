use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};

#[derive(Default)]
struct RangeScan {
    candidates: HashMap<VarId, bool>,
    total: HashMap<VarId, usize>,
    heads: HashMap<VarId, usize>,
    tainted: HashSet<VarId>,
    lambda_depth: usize,
}

impl IrVisitor for RangeScan {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } => {
                *self.total.entry(*id).or_default() += 1;
                if self.lambda_depth > 0 {
                    self.tainted.insert(*id);
                }
            }
            IrExprKind::Lambda { .. } => {
                self.lambda_depth += 1;
                walk_expr(self, e);
                self.lambda_depth -= 1;
                return;
            }
            IrExprKind::ForIn { iterable, .. } => {
                if self.lambda_depth == 0
                    && let IrExprKind::Var { id } = &iterable.kind
                {
                    *self.heads.entry(*id).or_default() += 1;
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Bind { var, value, .. } => {
                if let IrExprKind::Range { inclusive, .. } = &value.kind {
                    if self.candidates.insert(*var, *inclusive).is_some() {
                        self.tainted.insert(*var);
                    }
                } else {
                    self.tainted.insert(*var);
                }
            }
            IrStmtKind::Assign { var, .. } => {
                self.tainted.insert(*var);
            }
            _ => {}
        }
        walk_stmt(self, s);
    }
}

pub(crate) fn deferred_ranges_of(body: &IrExpr) -> HashMap<VarId, bool> {
    let mut scan = RangeScan::default();
    scan.visit_expr(body);
    scan.candidates
        .into_iter()
        .filter(|(v, _)| {
            !scan.tainted.contains(v)
                && scan.total.get(v).copied().unwrap_or(0)
                    == scan.heads.get(v).copied().unwrap_or(0)
        })
        .collect()
}

use crate::*;
use wasm_encoder::{BlockType, MemArg};

impl crate::emitter::Emitter<'_> {
    pub(crate) fn lower_range_value(
        &mut self,
        start: &IrExpr,
        end: &IrExpr,
        inclusive: bool,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        let inclusive = &inclusive;
        Ok({

                let hty = SliceTy::List(self.types.intern(INT));
                if let Some(w) = want
                    && w != hty
                {
                    return unsup(&format!("ty-mismatch:range-vs-{w:?}"));
                }
                self.lower(start, Some(INT))?;
                let hs = self.hold_i64()?;
                self.f.instructions().local_set(hs);
                self.lower(end, Some(INT))?;
                let he = self.hold_i64()?;
                let hd = self.hold_i64()?;
                let hb = self.hold_i32()?;
                let hc = self.hold_i32()?;
                let msg = self.pool.intern("out of memory");
                const RANGE_CAP: i64 = ((i32::MAX - 16) / 8) as i64;
                {
                    let mut i = self.f.instructions();
                    i.local_set(he);
                    i.local_get(he).local_get(hs).i64_sub().local_set(hd);
                    i.i64_const(RANGE_CAP + 1);
                    i.local_get(hd);
                    i.local_get(he).local_get(hs).i64_xor();
                    i.local_get(he).local_get(hd).i64_xor();
                    i.i64_and().i64_const(0).i64_lt_s();
                    i.select();
                    i.i64_const(0);
                    i.local_get(he).local_get(hs).i64_gt_s();
                    i.select();
                    i.local_set(hd);
                    if *inclusive {
                        i.local_get(hd).i64_const(1).i64_add();
                        i.local_get(hd);
                        i.local_get(hd).i64_const(RANGE_CAP).i64_le_s();
                        i.select();
                        i.i64_const(0);
                        i.local_get(he).local_get(hs).i64_ge_s();
                        i.select();
                        i.local_set(hd);
                    }
                    i.local_get(hd).i64_const(RANGE_CAP).i64_gt_s();
                    i.if_(BlockType::Empty);
                    i.i32_const(msg as i32);
                }
                self.emit_error_frame_abort();
                self.witness_abort_site();
                const SLOT: u32 = 8;
                const STEP: i32 = 8;
                let list_ty = match hty {
                    SliceTy::List(h) => h.index() as u32,
                    _ => u32::MAX,
                };
                {
                    let mut i = self.f.instructions();
                    i.end();
                    i.local_get(hd)
                        .i64_const(i64::from(SLOT))
                        .i64_mul()
                        .i32_wrap_i64()
                        .call(F_ALLOC)
                        .local_set(hb);
                }
                let site = crate::witness::init::fill_site(almide_layout::PAYLOAD, SLOT, hd, list_ty, self.f);
                {
                    let mut i = self.f.instructions();
                    i.local_get(hb)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_set(hc);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(hd).i64_const(0).i64_le_s().br_if(1);
                    i.local_get(hc).local_get(hs).i64_store(MemArg {
                        offset: 0,
                        align: 2,
                        target: wasm_encoder::MemArgTarget::Memory(0), ordering: None,
                    });
                    i.local_get(hs).i64_const(1).i64_add().local_set(hs);
                    i.local_get(hc).i32_const(STEP).i32_add().local_set(hc);
                    i.local_get(hd).i64_const(1).i64_sub().local_set(hd);
                    i.br(0);
                    i.end();
                    i.end();
                    i.local_get(hb);
                }
                crate::witness::init::fill(site, hd, STEP as u32, self.f);
                self.release_i32();
                self.release_i32();
                self.release_i64();
                self.release_i64();
                self.release_i64();
                hty
        })
    }
}
