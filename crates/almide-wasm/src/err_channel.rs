use almide_ir::{IrExpr, IrExprKind};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn through_empty_blocks(mut e: &IrExpr) -> &IrExpr {
    while let IrExprKind::Block { stmts, expr: Some(inner) } = &e.kind
        && stmts.is_empty()
    {
        e = inner;
    }
    e
}

impl Emitter<'_> {
    pub(crate) fn propagate_err_joined(
        &mut self,
        carrier_ty: SliceTy,
        ert: SliceTy,
        owned_carrier: bool,
        wc: crate::witness_unwrap::WCarrier,
    ) -> Result<(), EmitError> {
        let car = self.hold_i32()?;
        let blk = self.hold_i32()?;
        let sep = self.pool.intern(", ");
        self.f.instructions().local_get(self.scr_i32_local).local_tee(car);
        self.load_res_slot(ert);
        self.f
            .instructions()
            .i32_const(sep as i32)
            .call(F_LIST_JOIN)
            .local_set(self.tmp_i32_local)
            .i32_const(16)
            .call(F_ALLOC)
            .local_tee(blk)
            .i32_const(1)
            .i32_store(slot_memarg(almide_layout::SUM_TAG))
            .local_get(blk)
            .local_get(self.tmp_i32_local)
            .i32_store(slot_memarg(almide_layout::SUM_FIELD));
        if owned_carrier {
            let dec = self.dec_fn_of(carrier_ty);
            self.f.instructions().local_get(car).call(dec);
        }
        self.witness_repr_built(wc);
        let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
        self.emit_exit(&plan);
        self.f.instructions().local_get(blk).return_();
        self.witness_unwrap_exit(wc, crate::witness_unwrap::Leaves::Fresh);
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn propagate_err_as_repr(
        &mut self,
        carrier_ty: SliceTy,
        ert: SliceTy,
        err_ir: Option<&Ty>,
        owned_carrier: bool,
        wc: crate::witness_unwrap::WCarrier,
    ) -> Result<(), EmitError> {
        let car = self.hold_i32()?;
        self.f.instructions().local_get(self.scr_i32_local).local_set(car);
        self.emit_repr_message(ert, err_ir, |s| {
            s.f.instructions().local_get(car);
            s.load_res_slot(ert);
        })?;
        let msg = self.hold_i32()?;
        let start = self.hold_i32()?;
        self.f.instructions().local_set(msg);
        self.f
            .instructions()
            .i32_const(16)
            .call(F_ALLOC)
            .local_tee(start)
            .i32_const(1)
            .i32_store(slot_memarg(almide_layout::SUM_TAG))
            .local_get(start)
            .local_get(msg)
            .i32_store(slot_memarg(almide_layout::SUM_FIELD));
        if owned_carrier {
            let dec = self.dec_fn_of(carrier_ty);
            self.f.instructions().local_get(car).call(dec);
        }
        self.witness_repr_built(wc);
        let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
        self.emit_exit(&plan);
        self.f.instructions().local_get(start).return_();
        self.witness_unwrap_exit(wc, crate::witness_unwrap::Leaves::Fresh);
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn emit_repr_message(
        &mut self,
        ert: SliceTy,
        err_ir: Option<&Ty>,
        push: impl FnOnce(&mut Self),
    ) -> Result<(), EmitError> {
        let start = self.hold_i32()?;
        self.f
            .instructions()
            .global_get(G_LINE_CURSOR)
            .local_tee(start)
            .local_set(self.cursor_local);
        push(self);
        self.build_depth += 1;
        let shown = self.emit_display_value(ert, false, err_ir);
        self.build_depth -= 1;
        shown?;
        self.f
            .instructions()
            .local_get(start)
            .local_get(self.cursor_local)
            .call(F_BUF_TO_BLOCK)
            .local_get(start)
            .global_set(G_LINE_CURSOR)
            .local_get(start)
            .local_set(self.cursor_local);
        self.release_i32();
        Ok(())
    }

    pub(crate) fn emit_abort_message(
        &mut self,
        ert: SliceTy,
        err_ir: Option<&Ty>,
        push: impl FnOnce(&mut Self),
    ) -> Result<bool, EmitError> {
        if ert == STR {
            push(self);
            return Ok(false);
        }
        if self.is_str_list(ert) {
            push(self);
            let sep = self.pool.intern(", ");
            self.f.instructions().i32_const(sep as i32).call(F_LIST_JOIN);
            return Ok(true);
        }
        self.emit_repr_message(ert, err_ir, push)?;
        Ok(true)
    }
}

impl Emitter<'_> {
    pub(crate) fn try_lower_main_err_carrier(&mut self, e: &IrExpr) -> Result<bool, EmitError> {
        use almide_types::types::{Ty, TypeConstructorId};
        if !self.in_main {
            return Ok(false);
        }
        let Ty::Applied(TypeConstructorId::Result, a) = &e.ty else {
            return Ok(false);
        };
        if a.len() != 2 {
            return Ok(false);
        }
        let got = self.lower(e, None)?;
        let SliceTy::Result(_, eh) = got else {
            self.f.instructions().drop();
            return Ok(true);
        };
        let ert = self.types.el(eh);
        let err_ir = crate::display::ir_arg(Some(&e.ty), 1).cloned();
        let owned_dec = (self.rc_droppable(got) && self.rc_owned_result(e)).then(|| self.dec_fn_of(got));
        self.witness_main_carrier(owned_dec.is_some(), ert != STR);
        let hb = self.scr_i32_local;
        self.f
            .instructions()
            .local_set(hb)
            .local_get(hb)
            .i32_load(slot_memarg(almide_layout::SUM_TAG))
            .if_(BlockType::Empty);
        self.fw_res_tag_back(2);
        self.emit_abort_message(ert, err_ir.as_ref(), |s| {
            s.f.instructions().local_get(hb);
            s.load_res_slot(ert);
        })?;
        self.emit_error_frame_abort();
        if let Some(dec) = owned_dec {
            self.f.instructions().else_().local_get(hb).call(dec);
        }
        self.f.instructions().end();
        Ok(true)
    }
}
