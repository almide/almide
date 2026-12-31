use almide_ir::IrExpr;
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

#[path = "fs_fallible.rs"]
mod fs_fallible;
#[path = "fs_fold.rs"]
mod fs_fold;
#[path = "fs_root.rs"]
pub(crate) mod fs_root;

pub(crate) const OP_COPY: i32 = 19;
pub(crate) const OP_RENAME: i32 = 20;
pub(crate) const OP_CREATE_TEMP_FILE: i32 = 21;
pub(crate) const OP_IS_SYMLINK: i32 = 22;
pub(crate) const OP_WALK: i32 = 23;
pub(crate) const OP_READ_LINES_IF_EXISTS: i32 = 24;
pub(crate) const OP_ENV_GET: i32 = 26;
pub(crate) const OP_ENV_OS: i32 = 27;
pub(crate) const OP_TEMP_DIR: i32 = 28;
pub(crate) const OP_ARGS: i32 = 29;
pub(crate) const OP_STDOUT_RAW: i32 = 30;
pub(crate) const OP_STDERR_RAW: i32 = 73;
pub(crate) const OP_STDIN_TAKE: i32 = 35;
pub(crate) const OP_RANDOM_GET: i32 = 32;
pub(crate) const OP_CWD: i32 = 33;
pub(crate) const OP_WALL_NOW: i32 = 34;
pub(crate) const OP_MONO_NOW: i32 = 60;
pub(crate) const OP_METER_CLOCK: i32 = OP_MONO_NOW;
pub(crate) const OP_SLEEP_MS: i32 = 36;
pub(crate) const OP_WAIT_LIMIT: i32 = crate::host_ops::nth(crate::host_ops::WAIT_LIMIT, 0);
pub(crate) const OP_RACE: i32 = crate::host_ops::nth(crate::host_ops::RACE, 0);
pub(crate) const OP_ENV_SET: i32 = 37;
pub(crate) const OP_ENV_VARS: i32 = 77;
pub(crate) const OP_HTTP_GET: i32 = 43;
pub(crate) const OP_HTTP_POST: i32 = 44;
pub(crate) const OP_HTTP_PUT: i32 = 45;
pub(crate) const OP_HTTP_PATCH: i32 = 46;
pub(crate) const OP_HTTP_DELETE: i32 = 47;
pub(crate) const OP_HTTP_FRAMED_TEXT: i32 = 48;
pub(crate) const OP_HTTP_FRAMED_STATUS: i32 = 49;
pub(crate) const OP_HTTP_FRAMED_RESPONSE: i32 = 65;
pub(crate) const OP_HTTP_SERVE_BIND: i32 = 70;
pub(crate) const OP_HTTP_SERVE_NEXT: i32 = 71;
pub(crate) const OP_HTTP_SERVE_REPLY: i32 = 72;
pub(crate) const OP_HTTP_SERVE_RUN: i32 = 75;
pub(crate) const OP_EXIT_MARK: i32 = 76;
pub(crate) const OP_HTTP_CALL_OPEN: i32 = 53;
pub(crate) const OP_HTTP_CALL_STATE: i32 = 54;
pub(crate) const OP_HTTP_CALL_WAIT: i32 = 55;
pub(crate) const OP_HTTP_CALL_READ: i32 = 56;
pub(crate) const OP_HTTP_CALL_CANCEL: i32 = 57;
pub(crate) const OP_HTTP_CALL_STEP: i32 = 58;
pub(crate) const OP_HTTP_CALL_DROP: i32 = 59;
pub(crate) const PROC_LEAVES: &[(&str, i32)] = &[
    ("__proc_exec", 80),
    ("__proc_output", 84),
    ("__proc_kill", 87),
    ("__proc_pid", 89),
    ("__proc_run_cmd", 90),
];
pub(crate) const PROC_CHILD_OPS: std::ops::RangeInclusive<i32> = crate::host_ops::PROC_CHILD;
pub(crate) fn proc_child_op(name: &str) -> Option<i32> {
    let k = match name {
        "__proc_start" => 0,
        "__proc_poll" => 1,
        "__proc_wait" => 2,
        "__proc_stop" => 3,
        "__proc_read_new" => 4,
        "__proc_child_pid" => 5,
        _ => return None,
    };
    Some(*PROC_CHILD_OPS.start() + k)
}
const _: () = assert!(*PROC_CHILD_OPS.end() - *PROC_CHILD_OPS.start() == 5);
pub(crate) const OP_NET_LISTEN: i32 = crate::host_ops::nth(crate::host_ops::TCP, 0);
pub(crate) const OP_NET_ACCEPT: i32 = crate::host_ops::nth(crate::host_ops::TCP, 1);
pub(crate) const OP_NET_CONNECT: i32 = crate::host_ops::nth(crate::host_ops::TCP, 2);
pub(crate) const OP_NET_READ: i32 = crate::host_ops::nth(crate::host_ops::TCP, 3);
pub(crate) const OP_NET_READ_EXACT: i32 = crate::host_ops::nth(crate::host_ops::TCP, 4);
pub(crate) const OP_NET_READ_TIMEOUT: i32 = crate::host_ops::nth(crate::host_ops::TCP, 5);
pub(crate) const OP_NET_WRITE: i32 = crate::host_ops::nth(crate::host_ops::TCP, 6);
pub(crate) const OP_NET_AVAILABLE: i32 = crate::host_ops::nth(crate::host_ops::TCP, 7);
pub(crate) const OP_NET_SET_TIMEOUT: i32 = crate::host_ops::nth(crate::host_ops::TCP, 8);
pub(crate) const OP_NET_CLOSE: i32 = crate::host_ops::nth(crate::host_ops::TCP, 9);
pub(crate) const OP_NET_CLOSE_LISTENER: i32 = crate::host_ops::nth(crate::host_ops::TCP, 10);
pub(crate) const OP_NET_IS_OPEN: i32 = crate::host_ops::nth(crate::host_ops::TCP, 11);
pub(crate) const OP_NET_LOCAL_PORT: i32 = crate::host_ops::nth(crate::host_ops::TCP, 12);
const _: () = assert!(OP_NET_LOCAL_PORT == *crate::host_ops::TCP.end());
/// `testing.assert_aborts` (ADR-0029): the private abort-site pair, served by
/// the embedded host only and only in test builds. 117 runs site `k` (a_len)
/// on a fresh instance of the same module and answers the frames [status,
/// stdout, stderr]; 118 answers the site this instance was started to run,
/// or -1. A stock runtime cannot start an instance, so the p1 op set omits
/// both and a test file that uses them walls to native under the stock
/// runner.
pub const OP_ABORT_SITE_RUN: i32 = 117;
pub const OP_ABORT_SITE_SELECTED: i32 = 118;
/// The two ops above: what the test lane checks a module for.
pub const ABORT_SITE_OPS: [i32; 2] = [OP_ABORT_SITE_RUN, OP_ABORT_SITE_SELECTED];
pub(crate) const OP_STAT: i32 = 38;
pub(crate) const OP_GLOB: i32 = 39;
const OP_READ_BYTES: i32 = 63;
const OP_READ_BYTES_IF_EXISTS: i32 = 64;

impl Emitter<'_> {
    pub(crate) fn lower_fs_meta_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let out = match (func, args) {
            ("copy" | "rename", [a, b]) => {
                let op = if func == "copy" { OP_COPY } else { OP_RENAME };
                self.fs_call_str2(a, b, op)?;
                self.fs_result_unit()?
            }
            ("create_temp_file", [p]) => {
                self.fs_call_1(p, OP_CREATE_TEMP_FILE)?;
                self.fs_result_string()?
            }
            ("is_symlink", [p]) => {
                self.fs_call_1(p, OP_IS_SYMLINK)?;
                self.f.instructions().i32_wrap_i64();
                BOOL
            }
            ("walk", [p]) => {
                self.fs_call_1(p, OP_WALK)?;
                self.fs_result_string_list()?
            }
            ("glob", [p]) => {
                self.fs_call_1(p, OP_GLOB)?;
                self.fs_result_string_list()?
            }
            ("stat", [p]) => {
                self.fs_call_1(p, OP_STAT)?;
                self.fs_result_file_stat()?
            }
            ("temp_dir", []) => {
                self.fs_call_0(OP_TEMP_DIR)?;
                self.fs_take_text()?;
                STR
            }
            ("read_lines_if_exists", [p]) => {
                self.fs_call_1(p, OP_READ_LINES_IF_EXISTS)?;
                let sh = self.types.intern(STR);
                let lh = self.types.intern(SliceTy::List(sh));
                self.fs_if_exists_wrap(lh, |em| {
                    let _ = em.fs_result_string_list()?;
                    Ok(())
                })?
            }
            ("read_bytes", [p]) => {
                self.fs_call_1(p, OP_READ_BYTES)?;
                self.fs_result_bytes()?
            }
            ("read_bytes_if_exists", [p]) => {
                self.fs_call_1(p, OP_READ_BYTES_IF_EXISTS)?;
                let bh = self.types.intern(SliceTy::Scalar(Scalar::Bytes));
                self.fs_if_exists_wrap(bh, |em| {
                    let _ = em.fs_result_bytes()?;
                    Ok(())
                })?
            }
            (f, [p, init, cb]) if almide_ir::mono_base_or_self(f).starts_with("__fallible_fold_lines") => {
                self.lower_fs_fallible_fold(p, init, cb)?
            }
            (f, [p, cb]) if almide_ir::mono_base_or_self(f).starts_with("__fallible_for_each_line") => {
                self.lower_fs_fallible_for_each(p, cb)?
            }
            _ => return self.lower_fs_root_call(func, args),
        };
        Ok(Some(Some(Lowered::owned(out))))
    }

    pub(crate) fn note_host_op(&self, op: i32) {
        self.work.host_ops.borrow_mut().insert(op);
    }

    pub(crate) fn fs_call_0(&mut self, op: i32) -> Result<(), EmitError> {
        self.note_host_op(op);
        let mut i = self.f.instructions();
        i.i32_const(op);
        i.i32_const(0).i32_const(0).i32_const(0).i32_const(0);
        i.call(F_FS_CALL);
        Ok(())
    }

    pub(crate) fn fs_call_stdin_take(&mut self, count: i32) -> Result<(), EmitError> {
        self.note_host_op(OP_STDIN_TAKE);
        let mut i = self.f.instructions();
        i.i32_const(OP_STDIN_TAKE);
        i.i32_const(0).i32_const(count).i32_const(0).i32_const(0);
        i.call(F_FS_CALL);
        Ok(())
    }

    pub(crate) fn fs_take_text(&mut self) -> Result<(), EmitError> {
        let hb = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.i64_const(0xFFFF_FFFF).i64_and().i32_wrap_i64().call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
        i.local_get(hb);
        let _ = i;
        self.release_i32();
        Ok(())
    }

    fn fs_result_file_stat(&mut self) -> Result<SliceTy, EmitError> {
        let ti = self
            .types
            .by_name
            .get("fs.FileStat")
            .or_else(|| self.types.by_name.get("FileStat"))
            .copied()
            .or_else(|| {
                let mut hits = self.types.by_name.iter().filter(|(k, _)| k.ends_with(".FileStat"));
                let first = hits.next()?;
                hits.next().is_none().then_some(*first.1)
            });
        let Some(ti) = ti else {
            return unsup("fs-stat-type:FileStat");
        };
        let crate::types_table::NamedDef::Record(def) = self.types.def(ti) else {
            return unsup("fs-stat-type:not-a-record");
        };
        let slot = |name: &str| def.fields.iter().find(|f| f.name == name).map(|f| (f.ty, f.offset));
        let names = ["size", "is_dir", "is_file", "modified", "device", "inode", "modified_ns", "changed_ns"];
        let Some(slots) = names.iter().map(|n| slot(n)).collect::<Option<Vec<_>>>() else {
            return unsup("fs-stat-type:fields");
        };
        let hret = self.hold_i64()?;
        let hb = self.hold_i32()?;
        let hr = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_set(hret);
            i.local_get(hret).i64_const(32).i64_shr_s().i32_wrap_i64().i32_const(1).i32_eq();
            i.if_(BlockType::Result(ValType::I32));
            i.local_get(hret)
                .i64_const(0xFFFF_FFFF)
                .i64_and()
                .i32_wrap_i64()
                .call(F_ALLOC)
                .local_set(hb);
            i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
            i.i32_const(16).call(F_ALLOC).local_set(hr);
            i.local_get(hr).i32_const(1).i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hr).local_get(hb).i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.local_get(hr);
            i.else_();
            i.i32_const(64).call(F_ALLOC).local_set(hb);
            i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
            i.i32_const(def.size as i32).call(F_ALLOC).local_set(hr);
        }
        for (k, (fty, off)) in slots.into_iter().enumerate() {
            self.f.instructions().local_get(hr).local_get(hb).i64_load(slot_memarg(k as u32 * 8));
            match fty {
                INT => {}
                BOOL => {
                    self.f.instructions().i32_wrap_i64();
                }
                other => return unsup(&format!("fs-stat-field:{other:?}")),
            }
            self.store_ty_slot(fty, off);
        }
        {
            let mut i = self.f.instructions();
            i.local_get(hb).call(F_DEC_FLAT);
            let _ = i;
            self.arm_temp_released();
            let mut i = self.f.instructions();
            i.i32_const(16).call(F_ALLOC).local_set(hb);
            i.local_get(hb).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hb).local_get(hr).i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.local_get(hb);
            i.end();
        }
        self.release_i32();
        self.release_i32();
        self.release_i64();
        Ok(SliceTy::Result(self.types.intern(SliceTy::Named(ti)), self.types.intern(STR)))
    }

    pub(crate) fn fs_result_i64(&mut self) -> Result<SliceTy, EmitError> {
        let hret = self.hold_i64()?;
        let hb = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hret);
        i.local_get(hret).i64_const(32).i64_shr_s().i32_wrap_i64().i32_const(1).i32_eq();
        i.if_(BlockType::Result(ValType::I32));
        i.local_get(hret)
            .i64_const(0xFFFF_FFFF)
            .i64_and()
            .i32_wrap_i64()
            .call(F_ALLOC)
            .local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
        let hs = self.tmp_i32_local;
        i.i32_const(16).call(F_ALLOC).local_set(hs);
        i.local_get(hs).i32_const(1).i32_store(slot_memarg(almide_layout::SUM_TAG));
        i.local_get(hs).local_get(hb).i32_store(slot_memarg(almide_layout::SUM_FIELD));
        i.local_get(hs);
        i.else_();
        i.i32_const(8).call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
        let hs2 = self.tmp_i32_local;
        i.i32_const(16).call(F_ALLOC).local_set(hs2);
        i.local_get(hs2).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_TAG));
        i.local_get(hs2);
        i.local_get(hb).i64_load(slot_memarg(0));
        i.i64_store(slot_memarg(almide_layout::SUM_FIELD));
        i.local_get(hb).call(F_DEC_FLAT);
        let _ = i;
        self.arm_temp_released();
        let mut i = self.f.instructions();
        i.local_get(hs2);
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        Ok(SliceTy::Result(self.types.intern(INT), self.types.intern(STR)))
    }

    pub(crate) fn fs_result_bytes(&mut self) -> Result<SliceTy, EmitError> {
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
        Ok(SliceTy::Result(
            self.types.intern(SliceTy::Scalar(Scalar::Bytes)),
            self.types.intern(STR),
        ))
    }

    fn fs_if_exists_wrap(
        &mut self,
        inner: ETy,
        build: impl FnOnce(&mut Self) -> Result<(), EmitError>,
    ) -> Result<SliceTy, EmitError> {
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
        build(self)?;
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
        let oh = self.types.intern(SliceTy::Option(inner));
        Ok(SliceTy::Result(oh, self.types.intern(STR)))
    }
}

pub(crate) fn body_propagates(cb: &IrExpr) -> bool {
    let IrExprKind::Lambda { body, .. } = &cb.kind else { return false };
    expr_propagates(body)
}

pub(crate) fn expr_propagates(body: &IrExpr) -> bool {
    struct Scan(bool);
    impl almide_ir::visit::IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.0 {
                return;
            }
            if matches!(e.kind, IrExprKind::Try { .. } | IrExprKind::Unwrap { .. }) {
                self.0 = true;
                return;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut s = Scan(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut s, body);
    s.0
}

pub(crate) fn expr_leaves_frame(e: &IrExpr) -> bool {
    struct Scan(bool);
    impl almide_ir::visit::IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.0 {
                return;
            }
            let exits = match &e.kind {
                IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => true,
                IrExprKind::RuntimeCall { .. } => crate::cut_points::is_cut_check(e),
                IrExprKind::Fan { exprs } => exprs.iter().any(|arm| arm.ty.is_result()),
                _ => false,
            };
            if exits {
                self.0 = true;
                return;
            }
            almide_ir::visit::walk_expr(self, e);
        }

        fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
            self.0 |= matches!(s.kind, almide_ir::IrStmtKind::Guard { .. });
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    let mut s = Scan(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut s, e);
    s.0
}
