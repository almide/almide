use almide_ir::IrExpr;
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

#[path = "witness_walkers.rs"]
pub(crate) mod witness_walkers;

const OP_READ_TEXT: i32 = 1;
const OP_WRITE: i32 = 2;
const OP_EXISTS: i32 = 4;
const OP_IS_DIR: i32 = 5;
const OP_IS_FILE: i32 = 6;
const OP_MKDIR_P: i32 = 7;
const OP_REMOVE: i32 = 8;
const OP_REMOVE_ALL: i32 = 9;
const OP_CREATE_TEMP_DIR: i32 = 10;
const OP_LIST_DIR: i32 = 11;
const OP_READ_LINES: i32 = 12;
const OP_READ_TEXT_IF_EXISTS: i32 = 13;
const OP_WRITE_BYTES: i32 = 15;
const OP_APPEND: i32 = 16;
const OP_APPEND_BYTES: i32 = crate::host_ops::nth(crate::host_ops::FS_APPEND_BYTES, 0);
const OP_APPEND_SYNCED: i32 = crate::host_ops::nth(crate::host_ops::FS_APPEND_SYNCED, 0);
pub(crate) const OP_FOLD_LINES: i32 = 51;
pub(crate) const OP_FOR_EACH_LINE: i32 = 52;

impl Emitter<'_> {
    pub(crate) fn lower_fs_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let out = match (func, args) {
            ("read_text", [p]) => {
                self.fs_call_1(p, OP_READ_TEXT)?;
                self.fs_result_string()?
            }
            ("create_temp_dir", [p]) => {
                self.fs_call_1(p, OP_CREATE_TEMP_DIR)?;
                self.fs_result_string()?
            }
            ("write_text", [p, c]) => {
                self.fs_call_str2(p, c, OP_WRITE)?;
                self.fs_result_unit()?
            }
            ("append_text", [p, c]) => {
                self.fs_call_str2(p, c, OP_APPEND)?;
                self.fs_result_unit()?
            }
            ("append_text_synced", [p, c]) => {
                self.fs_call_str2(p, c, OP_APPEND_SYNCED)?;
                self.fs_result_unit()?
            }
            ("write_bytes", [p, bs]) => {
                self.fs_call_path_bytes(p, bs, OP_WRITE_BYTES, "fs-write-bytes-of")?;
                self.fs_result_unit()?
            }
            ("append_bytes", [p, bs]) => {
                self.fs_call_path_bytes(p, bs, OP_APPEND_BYTES, "fs-append-bytes-of")?;
                self.fs_result_unit()?
            }
            ("mkdir_p", [p]) => {
                self.fs_call_1(p, OP_MKDIR_P)?;
                self.fs_result_unit()?
            }
            ("remove", [p]) => {
                self.fs_call_1(p, OP_REMOVE)?;
                self.fs_result_unit()?
            }
            ("remove_all", [p]) => {
                self.fs_call_1(p, OP_REMOVE_ALL)?;
                self.fs_result_unit()?
            }
            ("exists" | "is_dir" | "is_file", [p]) => {
                let op = match func {
                    "exists" => OP_EXISTS,
                    "is_dir" => OP_IS_DIR,
                    _ => OP_IS_FILE,
                };
                self.fs_call_1(p, op)?;
                self.f.instructions().i32_wrap_i64();
                BOOL
            }
            _ => return self.lower_fs_call_b(func, args),
        };
        Ok(Some(Some(Lowered::owned(out))))
    }

    fn fs_call_path_bytes(&mut self, p: &IrExpr, bs: &IrExpr, op: i32, wall: &str) -> Result<(), EmitError> {
        self.lower_arg(p, Some(STR), ArgMode::Borrow)?;
        let hp = self.hold_i32()?;
        self.f.instructions().local_set(hp);
        match self.lower_arg(bs, None, ArgMode::Borrow)? {
            SliceTy::Scalar(Scalar::Bytes) => {}
            other => return unsup(&format!("{wall}:{other:?}")),
        }
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.note_host_op(op);
        let mut i = self.f.instructions();
        i.i32_const(op);
        i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hp).i32_load(len_memarg());
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_load(len_memarg());
        i.call(F_FS_CALL);
        let _ = i;
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn fs_call_1(&mut self, p: &IrExpr, op: i32) -> Result<(), EmitError> {
        self.note_host_op(op);
        self.lower_arg(p, Some(STR), ArgMode::Borrow)?;
        let hp = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hp);
        i.i32_const(op);
        i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hp).i32_load(len_memarg());
        i.i32_const(0).i32_const(0);
        i.call(F_FS_CALL);
        let _ = i;
        self.release_i32();
        Ok(())
    }

    pub(crate) fn fs_call_str2(&mut self, p: &IrExpr, c: &IrExpr, op: i32) -> Result<(), EmitError> {
        self.fs_call_two((p, STR), (c, STR), op)
    }

    pub(crate) fn fs_call_two(&mut self, (p, pt): (&IrExpr, SliceTy), (c, ct): (&IrExpr, SliceTy), op: i32) -> Result<(), EmitError> {
        self.note_host_op(op);
        self.lower_arg(p, Some(pt), ArgMode::Borrow)?;
        let hp = self.hold_i32()?;
        self.f.instructions().local_set(hp);
        self.lower_arg(c, Some(ct), ArgMode::Borrow)?;
        let hc = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hc);
        i.i32_const(op);
        i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hp).i32_load(len_memarg());
        i.local_get(hc).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hc).i32_load(len_memarg());
        i.call(F_FS_CALL);
        let _ = i;
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn fs_result_string(&mut self) -> Result<SliceTy, EmitError> {
        let hret = self.hold_i64()?;
        let hb = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hret);
        i.local_get(hret).i64_const(0xFFFF_FFFF).i64_and().i32_wrap_i64().call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
        let hs = self.tmp_i32_local;
        i.i32_const(16).call(F_ALLOC).local_set(hs);
        i.local_get(hs);
        i.local_get(hret).i64_const(32).i64_shr_s().i32_wrap_i64();
        i.i32_store(slot_memarg(almide_layout::SUM_TAG));
        i.local_get(hs).local_get(hb).i32_store(slot_memarg(almide_layout::SUM_FIELD));
        i.local_get(hs);
        let _ = i;
        self.release_i32();
        self.release_i64();
        let sh = self.types.intern(STR);
        Ok(SliceTy::Result(sh, sh))
    }

    pub(crate) fn fs_result_text_lossy(&mut self) -> Result<SliceTy, EmitError> {
        let t = self.fs_result_string()?;
        let inv_pre = self.pool.intern("invalid UTF-8: invalid utf-8 sequence of ");
        let inv_mid = self.pool.intern(" bytes from index ");
        let inc_pre = self.pool.intern("invalid UTF-8: incomplete utf-8 byte sequence from index ");
        let check = self.work.helper(crate::work::Helper::BytesToString { inv_pre, inv_mid, inc_pre });
        let lossy = self.work.helper(crate::work::Helper::Utf8Lossy);
        let hs = self.hold_i32()?;
        let hb = self.hold_i32()?;
        let hr = self.hold_i32()?;
        let tag = slot_memarg(almide_layout::SUM_TAG);
        let field = slot_memarg(almide_layout::SUM_FIELD);
        let mut i = self.f.instructions();
        i.local_set(hs);
        i.local_get(hs).i32_load(tag).i32_eqz().if_(BlockType::Empty);
        i.local_get(hs).i32_load(field).local_tee(hb).call(check).local_set(hr);
        i.local_get(hr).i32_load(field).call(F_DEC_FLAT);
        i.local_get(hr).i32_load(tag).if_(BlockType::Empty);
        i.local_get(hs).local_get(hb).call(lossy).i32_store(field);
        i.local_get(hb).call(F_DEC_FLAT);
        i.end();
        i.local_get(hr).call(F_DEC_FLAT);
        i.end();
        i.local_get(hs);
        for _ in 0..3 {
            self.arm_temp_released();
        }
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(t)
    }

    pub(crate) fn fs_result_unit(&mut self) -> Result<SliceTy, EmitError> {
        let hret = self.hold_i64()?;
        let hb = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hret);
        i.local_get(hret).i64_const(32).i64_shr_s().i32_wrap_i64().i32_const(1).i32_eq();
        i.if_(BlockType::Result(ValType::I32));
        i.local_get(hret).i64_const(0xFFFF_FFFF).i64_and().i32_wrap_i64().call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
        let hs = self.tmp_i32_local;
        i.i32_const(16).call(F_ALLOC).local_set(hs);
        let failed = self.fw_res_site(STR);
        self.f.instructions().local_get(hs).i32_const(1).i32_store(slot_memarg(almide_layout::SUM_TAG));
        self.fw_store(failed, 0);
        self.f.instructions().local_get(hs).local_get(hb).i32_store(slot_memarg(almide_layout::SUM_FIELD));
        self.fw_store(failed, 1);
        let mut i = self.f.instructions();
        i.local_get(hs);
        i.else_();
        i.i32_const(16).call(F_ALLOC).local_tee(hb);
        let done = self.fw_res_site(SliceTy::Unit);
        self.f.instructions().i32_const(0).i32_store(slot_memarg(almide_layout::SUM_TAG));
        self.fw_store(done, 0);
        self.f.instructions().local_get(hb).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_FIELD));
        self.fw_store(done, 1);
        let mut i = self.f.instructions();
        i.local_get(hb);
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        let uh = self.types.intern(SliceTy::Unit);
        let sh = self.types.intern(STR);
        Ok(SliceTy::Result(uh, sh))
    }

    pub(crate) fn fs_result_string_list(&mut self) -> Result<SliceTy, EmitError> {
        let (hraw, hlen, herr) = self.fs_frames_or_err()?;
        let hlist = self.hold_i32()?;
        self.f.instructions().i32_const(0).call(F_ALLOC).local_set(hlist);
        self.fs_frames_foreach(hraw, hlen, |em| {
            let hline = em.tmp_i32_local;
            em.f.instructions().local_set(hline);
            em.f.instructions().local_get(hlist).local_get(hline).call(F_LIST_PUSH_4).local_set(hlist);
            Ok(())
        })?;
        self.fs_frames_release_raw(hraw, herr);
        let hs = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_get(herr).if_(BlockType::Result(ValType::I32));
            i.local_get(hlist).call(F_DEC_FLAT);
            i.local_get(herr);
            let _ = i;
            self.arm_temp_released();
            let mut i = self.f.instructions();
            i.else_();
            i.i32_const(16).call(F_ALLOC).local_tee(hs).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hs).local_get(hlist).i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.local_get(hs);
            i.end();
        }
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        let sh = self.types.intern(STR);
        let lh = self.types.intern(SliceTy::List(sh));
        Ok(SliceTy::Result(lh, sh))
    }

    pub(crate) fn fs_frames_or_err(&mut self) -> Result<(u32, u32, u32), EmitError> {
        let hret = self.hold_i64()?;
        let hraw = self.hold_i32()?;
        let hlen = self.hold_i32()?;
        let herr = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hret);
        i.local_get(hret).i64_const(0xFFFF_FFFF).i64_and().i32_wrap_i64().local_set(hlen);
        i.local_get(hlen).call(F_ALLOC).local_set(hraw);
        i.local_get(hraw).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
        i.i32_const(0).local_set(herr);
        i.local_get(hret).i64_const(32).i64_shr_s().i32_wrap_i64().i32_const(1).i32_eq();
        i.if_(BlockType::Empty);
        let hs = self.tmp_i32_local;
        i.i32_const(16).call(F_ALLOC).local_set(hs);
        i.local_get(hs).i32_const(1).i32_store(slot_memarg(almide_layout::SUM_TAG));
        i.local_get(hs).local_get(hraw).i32_store(slot_memarg(almide_layout::SUM_FIELD));
        i.local_get(hs).local_set(herr);
        i.i32_const(0).local_set(hlen);
        i.end();
        let _ = i;
        self.release_i64();
        Ok((hraw, hlen, herr))
    }

    pub(crate) fn fs_stream_frames_or_err(&mut self) -> Result<(u32, u32, u32, u32), EmitError> {
        let hst = self.hold_i64()?;
        self.f.instructions().local_tee(hst);
        let (hraw, hlen, herr) = self.fs_frames_or_err()?;
        let hmsg = self.hold_i32()?;
        let hoff = self.hold_i32()?;
        let hfl = self.hold_i32()?;
        let pay = almide_layout::PAYLOAD as i32;
        let mut i = self.f.instructions();
        i.i32_const(0).local_set(hmsg);
        i.local_get(hst).i64_const(32).i64_shr_s().i32_wrap_i64().i32_const(3).i32_eq();
        i.if_(BlockType::Empty);
        i.i32_const(0).local_set(hoff);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hraw).local_get(hoff).i32_add().i32_load(slot_memarg(0)).local_set(hfl);
        i.local_get(hoff).i32_const(4).i32_add().local_get(hfl).i32_add();
        i.local_get(hlen).i32_ge_u().br_if(1);
        i.local_get(hoff).i32_const(4).i32_add().local_get(hfl).i32_add().local_set(hoff);
        i.br(0).end().end();
        i.local_get(hfl).call(F_ALLOC).local_tee(hmsg).i32_const(pay).i32_add();
        i.local_get(hraw).i32_const(pay).i32_add().local_get(hoff).i32_add().i32_const(4).i32_add();
        i.local_get(hfl).memory_copy(0, 0);
        i.local_get(hoff).local_set(hlen);
        i.end();
        self.release_i32();
        self.release_i32();
        self.release_i64();
        Ok((hraw, hlen, herr, hmsg))
    }

    pub(crate) fn fs_stream_land_err(&mut self, hmsg: u32, slot: u32, keep_first: bool) {
        let dec_str = self.dec_fn_of(STR);
        let hs = self.tmp_i32_local;
        let mut i = self.f.instructions();
        i.local_get(hmsg).if_(BlockType::Empty);
        if keep_first {
            i.local_get(slot).if_(BlockType::Empty);
            i.local_get(hmsg).call(dec_str);
            let _ = i;
            self.arm_temp_released();
            i = self.f.instructions();
            i.else_();
        }
        i.i32_const(16).call(F_ALLOC).local_set(hs);
        i.local_get(hs).i32_const(1).i32_store(slot_memarg(almide_layout::SUM_TAG));
        i.local_get(hs).local_get(hmsg).i32_store(slot_memarg(almide_layout::SUM_FIELD));
        i.local_get(hs).local_set(slot);
        if keep_first {
            i.end();
        }
        i.end();
    }

    pub(crate) fn fs_frames_release_raw(&mut self, hraw: u32, herr: u32) {
        let mut i = self.f.instructions();
        i.local_get(herr).i32_eqz().if_(BlockType::Empty);
        i.local_get(hraw).call(F_DEC_FLAT);
        i.end();
        self.arm_temp_released();
    }

    pub(crate) fn fs_frames_foreach(
        &mut self,
        hraw: u32,
        hlen: u32,
        body: impl FnOnce(&mut Self) -> Result<(), EmitError>,
    ) -> Result<(), EmitError> {
        let hoff = self.hold_i32()?;
        let hfl = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hoff);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hoff).local_get(hlen).i32_ge_u().br_if(1);
            i.local_get(hraw).local_get(hoff).i32_add().i32_load(slot_memarg(0)).local_set(hfl);
            i.local_get(hfl).call(F_ALLOC);
            i.local_tee(self.scr_i32_local);
            i.i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hraw)
                .i32_const(almide_layout::PAYLOAD as i32)
                .i32_add()
                .local_get(hoff)
                .i32_add()
                .i32_const(4)
                .i32_add();
            i.local_get(hfl);
            i.memory_copy(0, 0);
            i.local_get(self.scr_i32_local);
        }
        body(self)?;
        {
            let mut i = self.f.instructions();
            i.local_get(hoff).i32_const(4).i32_add().local_get(hfl).i32_add().local_set(hoff);
            i.br(0).end().end();
        }
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn fs_frames_foreach_borrowed(
        &mut self,
        hraw: u32,
        hlen: u32,
        act: Option<(&IrExpr, crate::fs::witness_walkers::WalkAcc)>,
        body: impl FnOnce(&mut Self, Option<u32>) -> Result<(), EmitError>,
    ) -> Result<(), EmitError> {
        let hln = self.hold_i32()?;
        let dec_str = self.dec_fn_of(STR);
        self.fs_frames_foreach(hraw, hlen, |em| {
            let line = match act {
                Some((cb, acc)) => em.witness_line_open(cb, acc),
                None => {
                    em.witness_decline("fs:closure-route");
                    None
                }
            };
            em.f.instructions().local_tee(hln);
            body(em, line)?;
            em.f.instructions().local_get(hln).call(dec_str);
            if act.is_some() {
                em.witness_line_close(line);
            }
            Ok(())
        })?;
        self.release_i32();
        Ok(())
    }
}

impl Emitter<'_> {
    fn lower_fs_call_b(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let out = match (func, args) {
            ("list_dir", [p]) => {
                self.fs_call_1(p, OP_LIST_DIR)?;
                self.fs_result_string_list()?
            }
            ("read_lines", [p]) => {
                self.fs_call_1(p, OP_READ_LINES)?;
                self.fs_result_string_list()?
            }
            ("read_text_if_exists", [p]) => {
                self.fs_call_1(p, OP_READ_TEXT_IF_EXISTS)?;
                let hret = self.hold_i64()?;
                let hb = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.local_set(hret);
                    i.local_get(hret).i64_const(32).i64_shr_s().i32_wrap_i64().i32_const(2).i32_eq();
                    i.if_(BlockType::Result(ValType::I32));
                    i.i32_const(16)
                        .call(F_ALLOC)
                        .local_tee(hb)
                        .i32_const(0)
                        .i32_store(slot_memarg(almide_layout::SUM_TAG));
                    i.local_get(hb).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_FIELD));
                    i.local_get(hb);
                    i.else_();
                    i.local_get(hret);
                }
                let _ = self.fs_result_string()?;
                {
                    let mut i = self.f.instructions();
                    i.local_set(hb);
                    i.local_get(hb).i32_load(slot_memarg(almide_layout::SUM_TAG)).i32_eqz();
                    i.if_(BlockType::Empty);
                    let hs = self.tmp_i32_local;
                    i.i32_const(4).call(F_ALLOC).local_set(hs);
                    i.local_get(hs);
                    i.local_get(hb).i32_load(slot_memarg(almide_layout::SUM_FIELD));
                    i.i32_store(slot_memarg(almide_layout::OPTION_FIELD));
                    i.local_get(hb).local_get(hs).i32_store(slot_memarg(almide_layout::SUM_FIELD));
                    i.end();
                    i.local_get(hb);
                    i.end();
                }
                self.release_i32();
                self.release_i64();
                let sh = self.types.intern(STR);
                let oh = self.types.intern(SliceTy::Option(sh));
                SliceTy::Result(oh, sh)
            }
            ("fold_lines", [p, init, cb]) => {
                let (params, body) = self.hof_lambda(cb, 2)?;
                let Some(acc_ty) = slice_ty_of(&init.ty, self.types) else {
                    return unsup(&format!("fs-fold-acc:{}", ty_name(&init.ty)));
                };
                self.lower_arg(init, Some(acc_ty), ArgMode::Retain)?;
                self.f.instructions().local_set(params[0]);
                self.fs_call_1(p, OP_FOLD_LINES)?;
                let (hraw, hlen, herr, hmsg) = self.fs_stream_frames_or_err()?;
                let acc_dec = self.elem_is_handle(acc_ty).then(|| self.dec_fn_of(acc_ty));
                self.fs_frames_foreach_borrowed(hraw, hlen, Some((cb, crate::fs::witness_walkers::WalkAcc::Carried(Some(params[0])))), |em, _| {
                    em.f.instructions().local_set(params[1]);
                    em.lower_fold_body(cb, body, acc_ty)?;
                    em.rc_share_guard(body, acc_ty);
                    if let Some(dec) = acc_dec {
                        em.f.instructions().local_get(params[0]).call(dec);
                    }
                    em.witness_fold_step(body, params[0], acc_ty);
                    em.f.instructions().local_set(params[0]);
                    Ok(())
                })?;
                self.fs_frames_release_raw(hraw, herr);
                self.fs_stream_land_err(hmsg, herr, false);
                self.witness_walk_result(acc_ty);
                let hs = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.local_get(herr).if_(BlockType::Result(ValType::I32));
                    if let Some(dec) = acc_dec {
                        i.local_get(params[0]).call(dec);
                    }
                    i.local_get(herr);
                    i.else_();
                    i.i32_const(16)
                        .call(F_ALLOC)
                        .local_tee(hs)
                        .i32_const(0)
                        .i32_store(slot_memarg(almide_layout::SUM_TAG));
                    i.local_get(hs).local_get(params[0]);
                }
                self.store_ty_slot(acc_ty, almide_layout::SUM_FIELD);
                self.f.instructions().local_get(hs).end();
                for _ in 0..5 {
                    self.release_i32();
                }
                SliceTy::Result(self.types.intern(acc_ty), self.types.intern(STR))
            }
            ("for_each_line", [p, cb]) => {
                let (params, body) = self.hof_lambda(cb, 1)?;
                self.fs_call_1(p, OP_FOR_EACH_LINE)?;
                let (hraw, hlen, herr, hmsg) = self.fs_stream_frames_or_err()?;
                self.fs_frames_foreach_borrowed(hraw, hlen, Some((cb, crate::fs::witness_walkers::WalkAcc::Carried(None))), |em, _| {
                    em.f.instructions().local_set(params[0]);
                    em.lower_stmt_expr(body)?;
                    Ok(())
                })?;
                self.fs_frames_release_raw(hraw, herr);
                self.fs_stream_land_err(hmsg, herr, false);
                let hs = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.local_get(herr).if_(BlockType::Result(ValType::I32));
                    i.local_get(herr);
                    i.else_();
                    i.i32_const(16)
                        .call(F_ALLOC)
                        .local_tee(hs)
                        .i32_const(0)
                        .i32_store(slot_memarg(almide_layout::SUM_TAG));
                    i.local_get(hs).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_FIELD));
                    i.local_get(hs);
                    i.end();
                }
                for _ in 0..5 {
                    self.release_i32();
                }
                SliceTy::Result(self.types.intern(SliceTy::Unit), self.types.intern(STR))
            }
            ("fold_lines_range", [p, s, e, init, cb]) => self.lower_fs_fold_lines_range(p, s, e, init, cb)?,
            ("fold_lines_chunked", [p, w, init, cb]) => self.lower_fs_fold_lines_chunked(p, w, init, cb)?,
            _ => return self.lower_fs_meta_call(func, args),
        };
        Ok(Some(Some(Lowered::owned(out))))
    }
}
