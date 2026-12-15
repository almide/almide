use std::collections::BTreeSet;

use almide_ir::visit::{walk_stmt, IrVisitor};
use almide_ir::{IrExpr, IrStmt, IrStmtKind, VarId};

use crate::emitter::Emitter;

#[derive(Default)]
struct Writes(BTreeSet<VarId>);

impl IrVisitor for Writes {
    fn visit_stmt(&mut self, stmt: &IrStmt) {
        match &stmt.kind {
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. } => {
                self.0.insert(*target);
            }
            IrStmtKind::ListCopySlice { dst, .. } => {
                self.0.insert(*dst);
            }
            IrStmtKind::RcInc { var } | IrStmtKind::RcDec { var } => {
                self.0.insert(*var);
            }
            _ => {}
        }
        walk_stmt(self, stmt);
    }
}

fn unwritten(cond: Option<&IrExpr>, body: &[IrStmt]) -> Vec<VarId> {
    let mut w = Writes::default();
    for st in body {
        w.visit_stmt(st);
    }
    crate::len_hoist::invariant_counts(cond, body).into_iter().filter(|v| !w.0.contains(v)).collect()
}

impl Emitter<'_> {
    pub(crate) fn hoist_payload_ptrs(
        &mut self,
        cond: Option<&IrExpr>,
        body: &[IrStmt],
        prejudged: &[VarId],
    ) -> Result<Vec<VarId>, crate::EmitError> {
        let mut cands: BTreeSet<VarId> = prejudged.iter().copied().collect();
        cands.extend(self.cow_prejudged.iter().copied().filter(|v| crate::cow_hoist::element_only_writes(cond, body).contains(v)));
        cands.extend(unwritten(cond, body));
        let mut added = Vec::new();
        for v in cands {
            if self.payload_ptrs.contains_key(&v) || self.cells.contains(&v) {
                continue;
            }
            if self.hold_i32_depth >= crate::emitter::HOLD_I32_POOL / 2 {
                break;
            }
            let Some(&(slot, crate::SliceTy::List(_))) = self.locals.get(&v) else {
                continue;
            };
            let ptr = self.hold_i32()?;
            let mut i = self.f.instructions();
            i.local_get(slot).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(ptr);
            self.payload_ptrs.insert(v, ptr);
            added.push(v);
        }
        Ok(added)
    }

    pub(crate) fn drop_payload_ptrs(&mut self, added: Vec<VarId>) {
        for v in added.into_iter().rev() {
            self.payload_ptrs.remove(&v);
            self.release_i32();
        }
    }

    pub(crate) fn payload_ptr_of(&self, v: VarId) -> Option<u32> {
        self.payload_ptrs.get(&v).copied()
    }
}

const MAX_FOLD_BYTES: i64 = 64;
const _: () = assert!(crate::POOL_START as i64 >= MAX_FOLD_BYTES);

pub(crate) fn affine_index(index: &IrExpr) -> Option<(VarId, i64)> {
    use almide_ir::IrExprKind as K;
    match &index.kind {
        K::Var { id } => Some((*id, 0)),
        K::BinOp { op: almide_ir::BinOp::AddInt, left, right } => match (&left.kind, &right.kind) {
            (K::Var { id }, K::LitInt { value }) if (0..=8).contains(value) => Some((*id, *value)),
            _ => None,
        },
        _ => None,
    }
}

impl Emitter<'_> {
    pub(crate) fn emit_elem_addr(
        &mut self,
        list: Option<VarId>,
        block: u32,
        idx: u32,
        index: &IrExpr,
        stride: i64,
    ) -> Result<u64, crate::EmitError> {
        let (base, mut off) = match list.and_then(|v| self.payload_ptr_of(v)) {
            Some(p) => (p, 0u64),
            None => (block, u64::from(almide_layout::PAYLOAD)),
        };
        self.f.instructions().local_get(base);
        match affine_index(index) {
            Some((_, c)) if c > 0 && c * stride <= MAX_FOLD_BYTES => {
                let almide_ir::IrExprKind::BinOp { left, .. } = &index.kind else { unreachable!("affine_index shape") };
                self.lower(left, Some(crate::INT))?;
                off += (c * stride) as u64;
            }
            _ => {
                self.f.instructions().local_get(idx);
            }
        }
        self.f.instructions().i32_wrap_i64().i32_const(stride as i32).i32_mul().i32_add();
        Ok(off)
    }

    pub(crate) fn load_slot_off(&mut self, t: crate::SliceTy, off: u64) {
        let m = wasm_encoder::MemArg { offset: off, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        match t.val_type() {
            wasm_encoder::ValType::I64 => self.f.instructions().i64_load(m),
            wasm_encoder::ValType::F64 => self.f.instructions().f64_load(m),
            _ => self.f.instructions().i32_load(m),
        };
    }

    pub(crate) fn store_slot_off(&mut self, t: crate::SliceTy, off: u64) {
        let m = wasm_encoder::MemArg { offset: off, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        match t.val_type() {
            wasm_encoder::ValType::I64 => self.f.instructions().i64_store(m),
            wasm_encoder::ValType::F64 => self.f.instructions().f64_store(m),
            _ => self.f.instructions().i32_store(m),
        };
    }
}
