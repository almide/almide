use almide_ir::{IrExpr, IrExprKind, VarId};

use crate::bytes::BYTES;
use crate::emitter::Emitter;
use crate::rc_ownership::rc_certainly_fresh;
use crate::*;

pub(crate) enum BytesRecv {
    Var { id: VarId, idx: u32, ty: SliceTy, global: bool },
    Temp,
}

impl Emitter<'_> {
    pub(crate) fn bytes_recv(&self, what: &str, b: &IrExpr) -> Result<BytesRecv, EmitError> {
        match &b.kind {
            IrExprKind::Var { id } => match self.mut_var(id) {
                Some((idx, ty, global)) => Ok(BytesRecv::Var { id: *id, idx, ty, global }),
                None => unsup("var:unmapped"),
            },
            IrExprKind::Call { .. } => Ok(BytesRecv::Temp),
            k if rc_certainly_fresh(k) => Ok(BytesRecv::Temp),
            _ => unsup(&format!("bytes-{what}-nonvar")),
        }
    }

    pub(crate) fn emit_read_bytes_recv(
        &mut self,
        recv: &BytesRecv,
        b: &IrExpr,
    ) -> Result<(), EmitError> {
        match recv {
            BytesRecv::Var { id, global: false, .. } if self.cow_hoisted(*id) => {
                let scr = self.scr_i32_local;
                let rebound = self.emit_local_cow(*id, F_COW, scr);
                self.witness_local_cow(*id, rebound);
                self.f.instructions().local_get(scr);
                Ok(())
            }
            BytesRecv::Var { id, idx, ty, global } => {
                self.emit_read_mut_var_cow(id, *idx, *ty, *global)
            }
            BytesRecv::Temp => {
                self.lower(b, Some(BYTES))?;
                if !rc_certainly_fresh(&b.kind) {
                    self.f.instructions().call(F_BLOCK_COPY);
                }
                Ok(())
            }
        }
    }

    fn field_bytes_slot(&self, b: &IrExpr) -> Option<(VarId, u32, SliceTy, bool, u32)> {
        let IrExprKind::Member { object, field } = &b.kind else {
            return None;
        };
        let IrExprKind::Var { id } = &object.kind else {
            return None;
        };
        let (idx, rty, global) = self.mut_var(id)?;
        let SliceTy::Named(ti) = rty else {
            return None;
        };
        let crate::types_table::NamedDef::Record(r) = self.types.def(ti) else {
            return None;
        };
        r.fields.iter().find(|f| f.name == field.as_str() && f.ty == BYTES).map(|fi| (*id, idx, rty, global, fi.offset))
    }

    fn own_field_record(&mut self, id: VarId, idx: u32, rty: SliceTy, global: bool, rcow: u32) -> Result<u32, EmitError> {
        let hr = self.hold_i32()?;
        self.emit_read_mut_var(&id, idx, rty, global);
        self.f.instructions().call(rcow).local_tee(hr);
        self.emit_store_mut_var(id, idx, rty, global)?;
        self.witness_mut_rebind(id, global);
        Ok(hr)
    }

    pub(crate) fn emit_read_field_bytes_cow(&mut self, b: &IrExpr) -> Result<bool, EmitError> {
        let Some((id, idx, rty, global, off)) = self.field_bytes_slot(b) else {
            return Ok(false);
        };
        let (rcow, bcow) = (self.cow_fn_of(rty), self.cow_fn_of(BYTES));
        let hr = self.own_field_record(id, idx, rty, global, rcow)?;
        let scr = self.scr_i32_local;
        {
            let mut i = self.f.instructions();
            i.local_get(hr).i32_load(slot_memarg(off)).call(bcow).local_set(scr);
            i.local_get(hr).local_get(scr);
        }
        self.store_ty_slot(BYTES, off);
        self.f.instructions().local_get(scr);
        self.release_i32();
        Ok(true)
    }

    fn field_bytes_path(&self, b: &IrExpr) -> Option<(VarId, u32, SliceTy, bool, Vec<(SliceTy, u32)>, u32)> {
        let (id, path) = crate::list_mut::record_field_receiver(b)?;
        let (idx, rty, global) = self.mut_var(&id)?;
        let (leaf, inner) = path.split_last()?;
        let mut cur = rty;
        let mut steps = Vec::with_capacity(inner.len());
        for field in inner {
            let (fty, off) = self.record_field_slot(cur, field).ok()?;
            steps.push((fty, off));
            cur = fty;
        }
        let (fty, off) = self.record_field_slot(cur, leaf).ok()?;
        (fty == BYTES).then_some((id, idx, rty, global, steps, off))
    }

    pub(crate) fn emit_push_field_bytes(&mut self, b: &IrExpr, v: &IrExpr) -> Result<bool, EmitError> {
        let Some((id, idx, rty, global, steps, off)) = self.field_bytes_path(b) else {
            return Ok(false);
        };
        self.lower_arg(v, Some(INT), ArgMode::Borrow)?;
        let hv = self.hold_i64()?;
        self.f.instructions().local_set(hv);
        let rcow = self.cow_fn_of(rty);
        let cows: Vec<(u32, u32)> = steps.iter().map(|&(fty, o)| (self.cow_fn_of(fty), o)).collect();
        let bcow = self.cow_fn_of(BYTES);
        let hr = self.own_field_record(id, idx, rty, global, rcow)?;
        let mut parent = hr;
        for &(cow, o) in &cows {
            let h = self.hold_i32()?;
            let mut i = self.f.instructions();
            i.local_get(parent);
            i.local_get(parent).i32_load(slot_memarg(o)).call(cow).local_tee(h);
            i.i32_store(slot_memarg(o));
            parent = h;
        }
        {
            let mut i = self.f.instructions();
            i.local_get(parent);
            i.local_get(parent).i32_load(slot_memarg(off)).call(bcow);
            i.local_get(hv).call(F_BYTES_PUSH);
        }
        self.store_ty_slot(BYTES, off);
        for _ in &cows {
            self.release_i32();
        }
        self.release_i32();
        self.release_i64();
        Ok(true)
    }

    pub(crate) fn emit_bytes_writeback(&mut self, recv: &BytesRecv) -> Result<(), EmitError> {
        self.bytes_writeback(recv, false)
    }

    pub(crate) fn emit_bytes_writeback_fresh(&mut self, recv: &BytesRecv) -> Result<(), EmitError> {
        self.bytes_writeback(recv, true)
    }

    fn bytes_writeback(&mut self, recv: &BytesRecv, fresh: bool) -> Result<(), EmitError> {
        match recv {
            BytesRecv::Var { id, idx, ty, global } if fresh => {
                self.emit_rebind_mut_var_fresh(*id, *idx, *ty, *global)
            }
            BytesRecv::Var { id, idx, ty, global } => {
                self.emit_store_mut_var(*id, *idx, *ty, *global)
            }
            BytesRecv::Temp => {
                self.f.instructions().call(F_DEC_FLAT);
                Ok(())
            }
        }
    }
}
