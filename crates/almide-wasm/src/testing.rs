use almide_ir::IrExpr;
use almide_types::types::Ty;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_testing_assert(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        if let Some(out) = self.lower_abort_site_op(func, args)? {
            return Ok(Some(Some(out)));
        }
        let msg = match (func, args) {
            ("assert_gt" | "assert_lt", [a, b]) if a.ty == Ty::Int && b.ty == Ty::Int => {
                self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                self.lower_arg(b, Some(INT), ArgMode::Borrow)?;
                let mut i = self.f.instructions();
                if func == "assert_gt" {
                    i.i64_gt_s();
                } else {
                    i.i64_lt_s();
                }
                if func == "assert_gt" { "assert_gt failed\n" } else { "assert_lt failed\n" }
            }
            ("assert_approx", [a, b, eps]) => {
                self.lower_arg(a, Some(FLOAT), ArgMode::Borrow)?;
                self.lower_arg(b, Some(FLOAT), ArgMode::Borrow)?;
                self.f.instructions().f64_sub().f64_abs();
                self.lower_arg(eps, Some(FLOAT), ArgMode::Borrow)?;
                self.f.instructions().f64_lt();
                "assert_approx failed\n"
            }
            ("assert_contains", [_, _]) => {
                self.lower_linked_call("string", "contains", args, false)?;
                "assert_contains failed\n"
            }
            ("assert_some" | "assert_none", [o]) => {
                let SliceTy::Option(_) = self.lower_arg(o, None, ArgMode::Borrow)? else {
                    return unsup(&format!("testing-{func}-of-nonoption"));
                };
                let mut i = self.f.instructions();
                i.i32_eqz();
                if func == "assert_some" {
                    i.i32_eqz();
                    "assert_some failed: got None\n"
                } else {
                    "assert_none failed\n"
                }
            }
            ("assert_ok" | "assert_err", [r]) => {
                let SliceTy::Result(..) = self.lower_arg(r, None, ArgMode::Borrow)? else {
                    return unsup(&format!("testing-{func}-of-nonresult"));
                };
                let mut i = self.f.instructions();
                i.i32_load(slot_memarg(almide_layout::SUM_TAG));
                if func == "assert_ok" {
                    i.i32_eqz();
                    "assert_ok failed\n"
                } else {
                    i.i32_const(0).i32_ne();
                    "assert_err failed\n"
                }
            }
            _ => return Ok(None),
        };
        self.f.instructions().i32_eqz().if_(BlockType::Empty);
        let line = IrExpr {
            kind: almide_ir::IrExprKind::LitStr { value: msg.to_string() },
            ty: almide_types::types::Ty::String,
            span: None,
            def_id: None,
        };
        self.lower(&line, Some(STR))?;
        self.io_raw(crate::fs_meta::OP_STDERR_RAW)?;
        self.f.instructions().i32_const(1).call(F_EXIT_IMPORT).unreachable().end();
        Ok(Some(None))
    }

    fn lower_abort_site_op(&mut self, func: &str, args: &[IrExpr]) -> Result<Option<Lowered>, EmitError> {
        match (func, args) {
            ("__abort_site_selected", []) => {
                self.fs_call_0(crate::fs_meta::OP_ABORT_SITE_SELECTED)?;
                Ok(Some(Lowered::owned(INT)))
            }
            ("__abort_site_run", [site]) => {
                self.lower_arg(site, Some(INT), ArgMode::Borrow)?;
                let hs = self.hold_i64()?;
                self.note_host_op(crate::fs_meta::OP_ABORT_SITE_RUN);
                let mut i = self.f.instructions();
                i.local_set(hs);
                i.i32_const(crate::fs_meta::OP_ABORT_SITE_RUN);
                i.i32_const(0);
                i.local_get(hs).i32_wrap_i64();
                i.i32_const(0).i32_const(0);
                i.call(F_FS_CALL);
                let _ = i;
                self.release_i64();
                Ok(Some(Lowered::owned(self.frames_to_string_list(false, crate::host_text::HostText::Trusted)?)))
            }
            _ => Ok(None),
        }
    }
}
