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
                self.emit_local_cow(*id, F_COW, scr);
                self.witness_mut_rebind(*id, false);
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

    pub(crate) fn emit_read_field_bytes_cow(&mut self, b: &IrExpr) -> Result<bool, EmitError> {
        let IrExprKind::Member { object, field } = &b.kind else {
            return Ok(false);
        };
        let IrExprKind::Var { id } = &object.kind else {
            return Ok(false);
        };
        let Some((idx, rty, global)) = self.mut_var(id) else {
            return Ok(false);
        };
        let SliceTy::Named(ti) = rty else {
            return Ok(false);
        };
        let off = {
            let crate::types_table::NamedDef::Record(r) = self.types.def(ti) else {
                return Ok(false);
            };
            match r.fields.iter().find(|f| f.name == field.as_str()) {
                Some(fi) if fi.ty == BYTES => fi.offset,
                _ => return Ok(false),
            }
        };
        let (rcow, bcow) = (self.cow_fn_of(rty), self.cow_fn_of(BYTES));
        let hr = self.hold_i32()?;
        self.emit_read_mut_var(id, idx, rty, global);
        self.f.instructions().call(rcow).local_tee(hr);
        self.emit_store_mut_var(*id, idx, rty, global)?;
        self.witness_mut_rebind(*id, global);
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
