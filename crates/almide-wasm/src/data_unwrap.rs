use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::witness_unwrap::Leaves;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn abort_frame(&mut self) {
        let plan = self.exit_plan(crate::exit_plan::Continuation::Abort);
        self.emit_exit(&plan);
        self.emit_error_frame_abort();
    }

    fn release_ok_carrier(&mut self, e: &IrExpr, owned_carrier: bool) {
        if !owned_carrier {
            return;
        }
        self.f.instructions().local_get(self.scr_i32_local).call(F_DEC_FLAT);
        self.owned_call_marks.mark(e);
    }

    pub(crate) fn own_carrier_alone(&mut self, expr: &IrExpr, carrier: SliceTy, payload: SliceTy, owned: bool) {
        if !owned || !self.elem_is_handle(payload) || crate::rc_ownership::rc_certainly_fresh(&crate::rc_ownership::rc_tail(expr).kind) {
            return;
        }
        let cow = self.cow_fn_of(carrier);
        self.f.instructions().call(cow);
        crate::witness::bounds::judge(self.f);
    }

    pub(crate) fn is_str_list(&self, t: SliceTy) -> bool {
        matches!(t, SliceTy::List(h) if self.types.el(h) == STR)
    }

    pub(crate) fn lower_try_unwrap(
        &mut self,
        e: &IrExpr,
        expr: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        Ok({
                let node_ty = slice_ty_of(&e.ty, self.types);
                let fn_err = match self.fn_ret {
                    Some(SliceTy::Result(_, fe)) => Some(self.types.el(fe)),
                    _ => None,
                };
                let in_effect = fn_err.is_some();
                if !in_effect
                    && self.in_main
                    && let IrExprKind::ResultErr { expr: m } = &crate::data::err_channel::through_empty_blocks(expr).kind
                    && slice_ty_of(&m.ty, self.types) == Some(STR)
                    && let Some(node) = node_ty
                {
                    self.lower(m, Some(STR))?;
                    self.witness_abort_message(m);
                    self.abort_frame();
                    self.owned_call_marks.mark(e);
                    return Ok(node);
                }
                let in_option_fn =
                    !in_effect && matches!(self.fn_ret, Some(SliceTy::Option(_)));
                if in_option_fn {
                    match self.lower(expr, None)? {
                        SliceTy::Option(h) => {
                            let et = self.types.el(h);
                            let owned_carrier = self.rc_owned_result(expr);
                            self.own_carrier_alone(expr, SliceTy::Option(h), et, owned_carrier);
                            self.f
                                .instructions()
                                .local_tee(self.scr_i32_local)
                                .i32_eqz()
                                .if_(BlockType::Empty);
                            let wc = self.witness_unwrap_open(expr, owned_carrier, false);
                            self.witness_unwrap_propagate(wc, false);
                            let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
                            self.emit_exit(&plan);
                            self.f
                                .instructions()
                                .i32_const(almide_layout::NULL_ADDR as i32)
                                .return_()
                                .end()
                                .local_get(self.scr_i32_local);
                            self.witness_unwrap_exit(wc, Leaves::Nothing);
                            self.witness_unwrap_close();
                            self.load_opt_slot(et);
                            self.release_ok_carrier(e, owned_carrier);
                            self.witness_unwrap_ok(wc, owned_carrier);
                            return Ok(et);
                        }
                        _ => return unsup("unwrap-propagating"),
                    }
                }
                match self.lower(expr, None)? {
                    got @ SliceTy::Option(_)
                        if node_ty == Some(got) =>
                    {
                        got
                    }
                    SliceTy::Option(h) => {
                        let et = self.types.el(h);
                        let owned_carrier = self.rc_owned_result(expr);
                        self.own_carrier_alone(expr, SliceTy::Option(h), et, owned_carrier);
                        self.f
                            .instructions()
                            .local_tee(self.scr_i32_local)
                            .i32_eqz()
                            .if_(BlockType::Empty);
                        let wc = self.witness_unwrap_open(expr, owned_carrier, false);
                        if in_effect {
                            if fn_err != Some(STR) {
                                return unsup("unwrap-none-err-ty");
                            }
                            let none_msg = self.pool.intern("none");
                            self.f
                                .instructions()
                                .i32_const(16)
                                .call(F_ALLOC)
                                .local_tee(self.tmp_i32_local)
                                .i32_const(1)
                                .i32_store(slot_memarg(almide_layout::SUM_TAG))
                                .local_get(self.tmp_i32_local)
                                .i32_const(none_msg as i32)
                                .i32_store(slot_memarg(almide_layout::SUM_FIELD));
                            self.witness_unwrap_propagate(wc, false);
                            let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
                            self.emit_exit(&plan);
                            self.f.instructions().local_get(self.tmp_i32_local).return_();
                            self.witness_unwrap_exit(wc, Leaves::Fresh);
                        } else {
                            let none_msg = self.pool.intern("none");
                            self.f.instructions().i32_const(none_msg as i32);
                            self.abort_frame();
                        }
                        self.f.instructions().end().local_get(self.scr_i32_local);
                        self.witness_unwrap_close();
                        self.load_opt_slot(et);
                        self.release_ok_carrier(e, owned_carrier);
                        self.witness_unwrap_ok(wc, owned_carrier);
                        et
                    }
                    SliceTy::Result(o, er) => {
                        let et = self.types.el(o);
                        let ert = self.types.el(er);
                        let owned_carrier = self.rc_owned_result(expr);
                        self.own_carrier_alone(expr, SliceTy::Result(o, er), et, owned_carrier);
                        self.f
                            .instructions()
                            .local_tee(self.scr_i32_local)
                            .i32_load(slot_memarg(almide_layout::SUM_TAG))
                            .i32_const(0)
                            .i32_ne()
                            .if_(BlockType::Empty);
                        self.fw_res_tag_back(5);
                        let wc = self.witness_unwrap_open(expr, owned_carrier, true);
                        if in_effect && fn_err == Some(STR) && ert != STR && !self.is_str_list(ert) {
                            let err_ir = crate::display::ir_arg(Some(&expr.ty), 1).cloned();
                            self.propagate_err_as_repr(SliceTy::Result(o, er), ert, err_ir.as_ref(), owned_carrier, wc)?;
                        } else if in_effect && fn_err == Some(STR) && self.is_str_list(ert) {
                            self.propagate_err_joined(SliceTy::Result(o, er), ert, owned_carrier, wc)?;
                        } else if in_effect {
                            if fn_err != Some(ert) {
                                return unsup("unwrap-err-ty-mismatch");
                            }
                            if !owned_carrier {
                                self.f.instructions().local_get(self.scr_i32_local).call(F_INC);
                            }
                            self.witness_unwrap_propagate(wc, !owned_carrier);
                            let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
                            self.emit_exit(&plan);
                            self.f.instructions().local_get(self.scr_i32_local).return_();
                            self.witness_unwrap_exit(wc, Leaves::Carrier);
                        } else {
                            let err_ir = crate::display::ir_arg(Some(&expr.ty), 1).cloned();
                            let scr = self.scr_i32_local;
                            let fresh = self.emit_abort_message(ert, err_ir.as_ref(), |s| {
                                s.f.instructions().local_get(scr);
                                s.load_res_slot(ert);
                            })?;
                            self.witness_abort_built(fresh);
                            self.abort_frame();
                        }
                        self.f.instructions().end().local_get(self.scr_i32_local);
                        self.witness_unwrap_close();
                        self.load_res_slot(et);
                        self.release_ok_carrier(e, owned_carrier);
                        self.witness_unwrap_ok(wc, owned_carrier);
                        et
                    }
                    other => return unsup(&format!("unwrap-of:{other:?}")),
                }
        })
    }
}
