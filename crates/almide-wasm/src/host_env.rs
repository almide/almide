use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::fs_meta::{
    OP_ARGS, OP_CWD, OP_ENV_GET, OP_ENV_OS, OP_ENV_VARS, OP_STDIN_TAKE, OP_STDOUT_RAW,
};
use crate::host_text::HostText;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_host_call(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let out = match (module, func, args) {
            ("env", "get", [name]) => {
                self.fs_call_1(name, OP_ENV_GET)?;
                let hret = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_set(hret);
                i.local_get(hret).i64_const(32).i64_shr_s().i32_wrap_i64().i32_const(2).i32_eq();
                i.if_(BlockType::Result(wasm_encoder::ValType::I32));
                i.i32_const(almide_layout::NULL_ADDR as i32);
                i.else_();
                let _ = i;
                let hb = self.hold_i32()?;
                let hd = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_get(hret)
                    .i64_const(0xFFFF_FFFF)
                    .i64_and()
                    .i32_wrap_i64()
                    .call(F_ALLOC)
                    .local_set(hb);
                i.local_get(hb)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .call(F_HOST_READ);
                let _ = i;
                self.host_text_check(hb, hd);
                self.host_text_release(hd);
                self.f.instructions().if_(BlockType::Result(wasm_encoder::ValType::I32));
                let hs = self.tmp_i32_local;
                let mut i = self.f.instructions();
                i.i32_const(4).call(F_ALLOC).local_set(hs);
                i.local_get(hs).local_get(hb).i32_store(slot_memarg(almide_layout::OPTION_FIELD));
                i.local_get(hs);
                i.else_();
                let _ = i;
                self.host_text_release(hb);
                let mut i = self.f.instructions();
                i.i32_const(almide_layout::NULL_ADDR as i32);
                i.end();
                i.end();
                let _ = i;
                self.release_i32();
                self.release_i32();
                self.release_i64();
                Some(Lowered::owned(SliceTy::Option(self.types.intern(STR))))
            }
            ("env", "__set", [k, v]) => {
                self.fs_call_str2(k, v, crate::fs_meta::OP_ENV_SET)?;
                Some(Lowered::owned(self.fs_result_unit()?))
            }
            ("http", "get", [u]) => {
                self.fs_call_1(u, crate::fs_meta::OP_HTTP_GET)?;
                Some(Lowered::owned(self.fs_result_text_lossy()?))
            }
            ("http", "delete", [u]) => {
                self.fs_call_1(u, crate::fs_meta::OP_HTTP_DELETE)?;
                Some(Lowered::owned(self.fs_result_text_lossy()?))
            }
            ("http", "post", [u, b]) => {
                self.fs_call_str2(u, b, crate::fs_meta::OP_HTTP_POST)?;
                Some(Lowered::owned(self.fs_result_text_lossy()?))
            }
            ("http", "put", [u, b]) => {
                self.fs_call_str2(u, b, crate::fs_meta::OP_HTTP_PUT)?;
                Some(Lowered::owned(self.fs_result_text_lossy()?))
            }
            ("http", "patch", [u, b]) => {
                self.fs_call_str2(u, b, crate::fs_meta::OP_HTTP_PATCH)?;
                Some(Lowered::owned(self.fs_result_text_lossy()?))
            }
            ("http", "__http_framed_text", [u, f]) => {
                self.fs_call_str2(u, f, crate::fs_meta::OP_HTTP_FRAMED_TEXT)?;
                Some(Lowered::owned(self.fs_result_text_lossy()?))
            }
            ("http", "__http_framed_status", [u, f]) => {
                self.fs_call_str2(u, f, crate::fs_meta::OP_HTTP_FRAMED_STATUS)?;
                Some(Lowered::owned(self.fs_result_text_lossy()?))
            }
            ("env", "__environ", []) => {
                self.fs_call_0(OP_ENV_VARS)?;
                Some(Lowered::owned(self.frames_to_string_list(false, HostText::Omitted)?))
            }
            ("env", "os", []) => {
                self.fs_call_0(OP_ENV_OS)?;
                self.fs_take_text()?;
                Some(Lowered::owned(STR))
            }
            ("env", "cwd", []) => {
                self.fs_call_0(OP_CWD)?;
                Some(Lowered::owned(self.fs_result_string()?))
            }
            ("env", "args", []) => {
                self.fs_call_0(OP_ARGS)?;
                Some(Lowered::owned(self.frames_to_string_list(true, HostText::Lossy)?))
            }
            ("io", "read_all", []) => {
                self.io_read_all()?;
                Some(Lowered::owned(STR))
            }
            ("datetime", "now", []) => {
                self.wall_now_div(1_000_000_000);
                Some(Lowered::scalar(INT))
            }
            ("datetime", "now_ms", []) => {
                self.wall_now_div(1_000_000);
                Some(Lowered::scalar(INT))
            }
            ("datetime", "monotonic_ns", []) => {
                self.fs_call_0(crate::fs_meta::OP_MONO_NOW)?;
                Some(Lowered::scalar(INT))
            }
            ("io", "read_line", []) => {
                self.io_read_line_opt()?;
                Some(Lowered::owned(SliceTy::Option(self.types.intern(STR))))
            }
            ("io", "__write_stdout", [b]) => {
                self.lower_arg(b, Some(SliceTy::Scalar(Scalar::Bytes)), ArgMode::Borrow)?;
                self.io_stdout_raw()?;
                None
            }
            ("io", "__write_stderr", [b]) => {
                self.lower_arg(b, Some(SliceTy::Scalar(Scalar::Bytes)), ArgMode::Borrow)?;
                self.io_raw(crate::fs_meta::OP_STDERR_RAW)?;
                None
            }
            ("io", "print", [s]) | ("io", "eprint", [s]) => {
                self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
                if func == "eprint" {
                    self.io_raw(crate::fs_meta::OP_STDERR_RAW)?;
                } else {
                    self.io_stdout_raw()?;
                }
                let hb = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.i32_const(16)
                        .call(F_ALLOC)
                        .local_tee(hb)
                        .i32_const(0)
                        .i32_store(slot_memarg(almide_layout::SUM_TAG));
                    i.local_get(hb).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_FIELD));
                    i.local_get(hb);
                }
                self.release_i32();
                let uh = self.types.intern(SliceTy::Unit);
                let sh = self.types.intern(STR);
                Some(Lowered::owned(SliceTy::Result(uh, sh)))
            }
            ("env", "sleep_ms", [ms]) => {
                self.sleep_ms(ms)?;
                let hb = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.i32_const(16)
                        .call(F_ALLOC)
                        .local_tee(hb)
                        .i32_const(0)
                        .i32_store(slot_memarg(almide_layout::SUM_TAG));
                    i.local_get(hb).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_FIELD));
                    i.local_get(hb);
                }
                self.release_i32();
                let uh = self.types.intern(SliceTy::Unit);
                let sh = self.types.intern(STR);
                Some(Lowered::owned(SliceTy::Result(uh, sh)))
            }
            ("io", "__read_stdin_bytes", [n]) => {
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                let hn = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_set(hn);
                i.local_get(hn).i64_const(0).i64_le_s();
                i.if_(BlockType::Result(wasm_encoder::ValType::I32));
                i.i32_const(0).call(F_ALLOC);
                i.else_();
                self.note_host_op(OP_STDIN_TAKE);
                let mut i = self.f.instructions();
                i.i32_const(OP_STDIN_TAKE);
                i.i32_const(0);
                i.local_get(hn).i64_const(0x7FFF_FFFF).i64_lt_s();
                i.if_(BlockType::Result(wasm_encoder::ValType::I64));
                i.local_get(hn);
                i.else_();
                i.i64_const(0x7FFF_FFFF);
                i.end();
                i.i32_wrap_i64();
                i.i32_const(0).i32_const(0);
                i.call(F_FS_CALL);
                let _ = i;
                let hret = self.hold_i64()?;
                let hraw = self.hold_i32()?;
                let hlen = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_set(hret);
                i.local_get(hret).i64_const(0xFFFF_FFFF).i64_and().i32_wrap_i64().local_set(hlen);
                i.local_get(hlen).call(F_ALLOC).local_set(hraw);
                i.local_get(hraw)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .call(F_HOST_READ);
                let _ = i;
                let mut i = self.f.instructions();
                i.local_get(hraw);
                i.end();
                let _ = i;
                self.release_i32();
                self.release_i32();
                self.release_i64();
                self.release_i64();
                Some(Lowered::owned(SliceTy::Scalar(Scalar::Bytes)))
            }
            _ => return Ok(None),
        };
        Ok(Some(out))
    }

    fn sleep_ms(&mut self, ms: &IrExpr) -> Result<(), EmitError> {
        self.lower_arg(ms, Some(INT), ArgMode::Borrow)?;
        let hm = self.hold_i64()?;
        self.f.instructions().local_set(hm);
        self.emit_det_cut_check();
        self.sleep_until_the_deadline(hm)?;
        self.note_host_op(crate::fs_meta::OP_SLEEP_MS);
        let mut i = self.f.instructions();
        i.i32_const(crate::fs_meta::OP_SLEEP_MS);
        i.i32_const(0);
        i.local_get(hm).i64_const(0).i64_lt_s();
        i.if_(BlockType::Result(wasm_encoder::ValType::I64));
        i.i64_const(0);
        i.else_();
        i.local_get(hm).i64_const(0x7FFF_FFFF).i64_lt_s();
        i.if_(BlockType::Result(wasm_encoder::ValType::I64));
        i.local_get(hm);
        i.else_();
        i.i64_const(0x7FFF_FFFF);
        i.end();
        i.end();
        i.i32_wrap_i64();
        i.i32_const(0).i32_const(0);
        i.call(F_FS_CALL);
        i.drop();
        let _ = i;
        self.emit_wait_cut();
        self.release_i64();
        Ok(())
    }

    fn wall_now_div(&mut self, per_unit: i64) {
        self.note_host_op(crate::fs_meta::OP_WALL_NOW);
        let mut i = self.f.instructions();
        i.i32_const(crate::fs_meta::OP_WALL_NOW);
        i.i32_const(0).i32_const(0).i32_const(0).i32_const(0);
        i.call(F_FS_CALL);
        i.i64_const(per_unit).i64_div_s();
    }

    fn io_stdout_raw(&mut self) -> Result<(), EmitError> {
        self.io_raw(OP_STDOUT_RAW)
    }

    pub(crate) fn io_raw(&mut self, op: i32) -> Result<(), EmitError> {
        let hb = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hb);
        self.note_host_op(op);
        let mut i = self.f.instructions();
        i.i32_const(op);
        i.i32_const(0).i32_const(0);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_load(len_memarg());
        i.call(F_FS_CALL);
        i.drop();
        let _ = i;
        self.release_i32();
        Ok(())
    }
}

impl Emitter<'_> {
    pub(crate) fn frames_to_string_list(&mut self, skip0: bool, text: HostText) -> Result<SliceTy, EmitError> {
        let (hraw, hlen, herr) = self.fs_frames_or_err()?;
        let hlist = self.hold_i32()?;
        let hfirst = self.hold_i32()?;
        let hdec = self.hold_i32()?;
        self.f.instructions().i32_const(0).call(F_ALLOC).local_set(hlist);
        self.f.instructions().i32_const(i32::from(skip0)).local_set(hfirst);
        self.fs_frames_foreach(hraw, hlen, |em| {
            let hline = em.tmp_i32_local;
            em.f.instructions().local_set(hline);
            em.f.instructions().local_get(hfirst).if_(BlockType::Empty);
            em.f.instructions().i32_const(0).local_set(hfirst);
            em.f.instructions().local_get(hline).call(F_DEC_FLAT);
            em.arm_temp_released();
            em.f.instructions().else_();
            em.host_text_frame(text, (hline, hlist, hdec));
            em.f.instructions().end();
            Ok(())
        })?;
        self.fs_frames_release_raw(hraw, herr);
        self.f.instructions().local_get(hlist);
        for _ in 0..6 {
            self.release_i32();
        }
        Ok(SliceTy::List(self.types.intern(STR)))
    }

    pub(crate) fn settle_want(&mut self, e: &IrExpr, got: SliceTy, want: Option<SliceTy>) -> Result<SliceTy, EmitError> {
        match want {
            Some(w) if got != w && !(w == SliceTy::Unit && self.unit_from_carrier(e, got)) => {
                unsup(&format!("ty-mismatch:{got:?}-vs-{w:?}"))
            }
            Some(w) => Ok(w),
            None => Ok(got),
        }
    }

    pub(crate) fn unit_from_carrier(&mut self, e: &IrExpr, ty: SliceTy) -> bool {
        let SliceTy::Result(u, s) = ty else { return false };
        if self.types.el(u) != SliceTy::Unit || self.types.el(s) != STR {
            return false;
        }
        self.discard_result(e, ty);
        self.f.instructions().i32_const(0);
        true
    }
}
