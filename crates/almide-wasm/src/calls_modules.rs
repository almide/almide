//! Module-surface call dispatch, split from `calls.rs` for the 800-line
//! file discipline: the three-stage `lower_module_call` chain (special
//! forms → qualified table → verified self-host whitelist). `calls.rs`
//! keeps the user-call/ctor/print lowerings and the linked-call tail.

use almide_ir::{CallTarget, IrExpr};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    /// Module-surface dispatch — special forms first, then the qualified
    /// table and the verified self-host whitelist. Split from
    /// `lower_call_at` for the complexity budget.
    pub(crate) fn lower_module_call(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
        tail: bool,
        ret_hint: Option<SliceTy>,
    ) -> Result<Option<SliceTy>, EmitError> {
        // The ONE reader of an arm's ownership declaration (arm.rs): the
        // result the arm declared `Owned` — a fresh block, or the
        // registry-table callee's handed-over credit — marks this call
        // node so the bind / assign / return / argument routes take no
        // borrow +1 (`rc_owned_result`). A `View` or a `Scalar` marks
        // nothing. There is no list and no default: the arm said.
        // The arguments' half of the declaration (arm.rs `ArgMode`): the
        // scope releases every temporary an arm only BORROWED once the op
        // is done and its result sits on the stack ($dec_flat is
        // stack-neutral).
        let depth = self.borrowed_temps.len();
        let hooks_before = self.witness.as_ref().map(|w| w.arg_hooks());
        // #4277: the arm's instruction window, for the RC byte check.
        let arm_from = self.f.byte_len();
        let window = crate::witness::rc::window_open();
        let lowered = self.arm_scope(|em| {
            let l = em.lower_module_call_dispatch(target, args, tail, ret_hint)?;
            // The witness audit (#1696 step 4): the arm fired one argument
            // hook per argument, and declared no droppable View — or the
            // frame declines, before the promotion below adds a +1.
            if let (Some(before), CallTarget::Module { module, func, .. }) = (hooks_before, target)
            {
                em.witness_module_result(&format!("{module}.{func}"), args, before);
            }
            // A `View` into a temporary this scope releases next would
            // dangle: it takes its share BEFORE the release (below).
            Ok(match l {
                Some(l) if l.own == Own::View && em.borrowed_temps.len() > depth => {
                    Some(em.promote_escaping_view(l))
                }
                other => other,
            })
        });
        let lowered = match lowered {
            Ok(l) => l,
            Err(e) => {
                crate::witness::rc::window_dropped(window);
                return Err(e);
            }
        };
        crate::witness::rc::arm(window, arm_from, self.f.byte_len());
        Ok(lowered.map(|l| {
            if l.own == Own::Owned && self.rc_droppable(l.ty) {
                self.mark_owned_call(target);
            }
            l.ty
        }))
    }

    /// Run a compound routine's route — the emitter's choice point between
    /// an in-place or fused routine (append, string building, a map edit)
    /// and the general lowering (#4277 / #4278). When the route is `taken`,
    /// its instruction window is recorded: RC the routine does inside itself
    /// is the routine's own, accounted by the witness at the operation.
    pub(crate) fn routine<T>(
        &mut self,
        taken: impl Fn(&T) -> bool,
        route: impl FnOnce(&mut Self) -> Result<T, EmitError>,
    ) -> Result<T, EmitError> {
        let from = self.f.byte_len();
        let window = crate::witness::rc::window_open();
        let out = route(self);
        match &out {
            Ok(o) if taken(o) => crate::witness::rc::routine(window, from, self.f.byte_len()),
            _ => crate::witness::rc::window_dropped(window),
        }
        out
    }

    fn lower_module_call_dispatch(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
        tail: bool,
        ret_hint: Option<SliceTy>,
    ) -> ArmResult {
        if let CallTarget::Module { module, func, .. } = target
            && module.as_str() == crate::scalar_answer::REGISTER_OPS
        {
            return self.lower_register_op(func.as_str(), args, ret_hint);
        }
        if let Some(out) = self.lower_novel_callback_arm(target, args, ret_hint)? {
            return Ok(out);
        }
        if let Some(out) = self.lower_string_ext(target, args)? {
            return Ok(out);
        }
        if let Some(out) = self.lower_scalar_ext(target, args)? {
            return Ok(out);
        }
        match target {
            CallTarget::Module { module, func, .. }
                if module.as_str() == "process" && func.as_str() == "exit" =>
            {
                // The abort floor (C-153 family): surface the code to the
                // host import, then trap. The host records the code BEFORE
                // the unwind, so exit-code parity is exact; the trailing
                // `unreachable` keeps the stack polymorphic (nothing after
                // `process.exit` executes on any target).
                match args.first() {
                    Some(a) => {
                        self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                        self.f.instructions().i32_wrap_i64();
                    }
                    None => {
                        self.f.instructions().i32_const(1);
                    }
                }
                // #4203: mark the exit as the program's own, after the code is
                // evaluated (an abort inside it stays an abort).
                self.note_host_op(crate::fs_meta::OP_EXIT_MARK);
                let mut i = self.f.instructions();
                i.i32_const(crate::fs_meta::OP_EXIT_MARK)
                    .i32_const(0)
                    .i32_const(0)
                    .i32_const(0)
                    .i32_const(0);
                i.call(F_FS_CALL).drop();
                let _ = i;
                // Record the same process-ending continuation as a panic:
                // no frame credit is released after the host exits, and
                // unreachable value arms must not invent a returned credit.
                let plan = self.exit_plan(crate::exit_plan::Continuation::Abort);
                self.emit_exit(&plan);
                self.f.instructions().call(F_EXIT_IMPORT).unreachable();
                Ok(None)
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "int" && func.as_str() == "to_string" && args.len() == 1 =>
            {
                self.lower_arg(&args[0], Some(INT), ArgMode::Borrow)?;
                self.f.instructions().call(F_INT_TO_STRING);
                // A fresh block at rc 1 — declared owned (#2004: the bind
                // route's borrow +1 left every `int.to_string` temporary at
                // rc 1 forever).
                Ok(Some(Lowered::owned(STR)))
            }
            // Two-value i64 min/max — one select each.
            CallTarget::Module { module, func, .. }
                if module.as_str() == "int"
                    && matches!(func.as_str(), "max" | "min")
                    && args.len() == 2 =>
            {
                let is_max = func.as_str() == "max";
                self.lower_arg(&args[0], Some(INT), ArgMode::Borrow)?;
                let ha = self.hold_i64()?;
                self.f.instructions().local_set(ha);
                self.lower_arg(&args[1], Some(INT), ArgMode::Borrow)?;
                let hb = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_set(hb);
                // select(v1, v2, cond) = cond ? v1 : v2
                i.local_get(ha).local_get(hb);
                i.local_get(ha).local_get(hb);
                if is_max {
                    i.i64_gt_s();
                } else {
                    i.i64_lt_s();
                }
                i.select();
                let _ = i;
                self.release_i64();
                self.release_i64();
                Ok(Some(Lowered::scalar(INT)))
            }
            // i64 → f64 is one wasm op; f64.convert_i64_s IS Rust's
            // `as f64` (IEEE round-to-nearest-even), bit-exact.
            CallTarget::Module { module, func, .. }
                if module.as_str() == "int"
                    && func.as_str() == "__raw_to_float"
                    && args.len() == 1 =>
            {
                self.lower_arg(&args[0], Some(INT), ArgMode::Borrow)?;
                self.f.instructions().f64_convert_i64_s();
                Ok(Some(Lowered::scalar(FLOAT)))
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "string"
                    && matches!(func.as_str(), "len" | "length")
                    && args.len() == 1 =>
            {
                self.lower_arg(&args[0], Some(STR), ArgMode::Borrow)?;
                self.f.instructions().call(F_STR_LEN_CHARS);
                Ok(Some(Lowered::scalar(INT)))
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "json" && func.as_str() == "stringify" && args.len() == 1 =>
            {
                self.lower_arg(&args[0], Some(SliceTy::Value), ArgMode::Borrow)?;
                self.emit_value_stringify()?;
                Ok(Some(Lowered::owned(STR)))
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "json"
                    && func.as_str() == "stringify_pretty"
                    && args.len() == 1 =>
            {
                self.lower_arg(&args[0], Some(SliceTy::Value), ArgMode::Borrow)?;
                self.emit_value_stringify_pretty()?;
                Ok(Some(Lowered::owned(STR)))
            }
            _ => self.lower_module_call_b(target, args, tail, ret_hint),
        }
    }

    /// The two ops a heap half of a `mut` fn's answer rides its register by
    /// (#5292, scalar_answer.rs). `hand#(x)` keeps the block, as a store into
    /// a container does, and answers its handle as the `Int` the register
    /// holds; `take#(reg)` hands that one credit to the taker, as a call hands
    /// over its result.
    fn lower_register_op(&mut self, func: &str, args: &[IrExpr], ret_hint: Option<SliceTy>) -> ArmResult {
        let [a] = args else { return unsup("register-op-arity") };
        if func == crate::scalar_answer::HAND {
            let got = self.lower_arg(a, None, ArgMode::Retain)?;
            if !self.rc_droppable(got) {
                return unsup("register-op:hand-non-block");
            }
            self.f.instructions().i64_extend_i32_u();
            return Ok(Some(Lowered::scalar(INT)));
        }
        let Some(ty) = ret_hint.filter(|&t| func == crate::scalar_answer::TAKE && self.rc_droppable(t)) else {
            return unsup("register-op:take-non-block");
        };
        self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
        self.f.instructions().i32_wrap_i64();
        Ok(Some(Lowered::owned(ty)))
    }

    /// Module dispatch, second third (mechanical split — first-match
    /// order preserved).
    pub(crate) fn lower_module_call_b(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
        tail: bool,
        ret_hint: Option<SliceTy>,
    ) -> ArmResult {
        match target {
            CallTarget::Module { module, func, .. }
                if (module.as_str() == "option" || module.as_str() == "result")
                    && func.as_str() == "unwrap_or"
                    && args.len() == 2 =>
            {
                // `unwrap_or` is an ordinary STRICT call: the default is
                // evaluated before the selection, as native does — a default
                // that aborts (`int.clamp(3, 3, 1)`) aborts on an `ok`
                // receiver too. The branch form that evaluated it only in
                // the none/err arm was the lazy `??` (≡ unwrap_or_else)
                // semantics under the eager name (#1906). The receiver
                // still lowers first (its side effects come first in source
                // order); the default lands in a held local of its type.
                let got = self.lower_arg(&args[0], None, ArgMode::Borrow)?;
                let (et, is_option) = match got {
                    SliceTy::Option(h) => (self.types.el(h), true),
                    SliceTy::Result(o, _) => (self.types.el(o), false),
                    other => return unsup(&format!("unwrap-or-of:{other:?}")),
                };
                self.f.instructions().local_set(self.scr_i32_local);
                let hrecv = self.hold_i32()?;
                self.f
                    .instructions()
                    .local_get(self.scr_i32_local)
                    .local_set(hrecv);
                self.lower_arg(&args[1], Some(et), ArgMode::Retain)?;
                let hdef = match et.val_type() {
                    ValType::I64 => self.hold_i64()?,
                    ValType::F64 => self.hold_f64()?,
                    _ => self.hold_i32()?,
                };
                {
                    let mut i = self.f.instructions();
                    i.local_set(hdef);
                    i.local_get(hrecv);
                    if is_option {
                        i.i32_eqz();
                    } else {
                        i.i32_load(slot_memarg(almide_layout::SUM_TAG))
                            .i32_const(0)
                            .i32_ne();
                    }
                    i.if_(BlockType::Result(et.val_type()));
                    i.local_get(hdef);
                    i.else_().local_get(hrecv);
                }
                self.load_ty_slot(
                    et,
                    if is_option {
                        almide_layout::OPTION_FIELD
                    } else {
                        almide_layout::SUM_FIELD
                    },
                );
                // The payload handed out is a SHARE of the receiver's (+1):
                // with the retained default, both branches hand back an
                // owned value (#2010 stage 2c).
                self.arm_share_handle_top(et);
                // #2969: the default was evaluated (strict) and retained, and
                // this branch does not hand it back — its credit ends here.
                self.arm_release_hold(hdef, et, &args[1]);
                self.f.instructions().end();
                match et.val_type() {
                    ValType::I64 => self.release_i64(),
                    ValType::F64 => self.release_f64(),
                    _ => self.release_i32(),
                }
                self.release_i32();
                Ok(Some(Lowered::owned(et)))
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "matrix" => {
                if let Some(out) = self.lower_matrix_call(func.as_str(), args)? {
                    return Ok(out);
                }
                // No arm: the prim-free compositions (stdlib/matrix_fused.almd,
                // whitelist.rs MATRIX_COMPOSITIONS) link like any audited
                // self-host body — their leaves are the arms above. Anything
                // else stays the honest `call:matrix.<fn>` wall.
                self.lower_linked_call("matrix", func.as_str(), args, tail)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "fan" => {
                if let Some(out) = self.lower_fan_module_call(func.as_str(), args)? {
                    return Ok(out);
                }
                unsup(&format!("call:fan.{func}"))
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "fs" => {
                if let Some(out) = self.lower_fs_call(func.as_str(), args)? {
                    return Ok(out);
                }
                // An fs fn written in Almide over the host ops (the rooted
                // family, #4022) takes the linked route; one with neither
                // walls as `call:fs.<func>` there, as before.
                self.lower_linked_call("fs", func.as_str(), args, tail)
            }
            CallTarget::Module { module, func, .. }
                if matches!(module.as_str(), "env" | "io" | "process") =>
            {
                if let Some(out) = self.lower_host_call(module.as_str(), func.as_str(), args)? {
                    return Ok(out);
                }
                // The subprocess family (#2589) is self-hosted over the
                // `__proc_*` leaves (stdlib/process_wasm.almd): the registry
                // route, as http's non-host fns take it.
                // io's handle layer (R-L0-44: `io.read` / `io.write` over a
                // handle, the streams' `__stdin_read` / `__stdout_write`) is
                // Almide over the leaves above, and takes the same route.
                if matches!(module.as_str(), "process" | "io") {
                    return self.lower_module_call_c(target, args, tail, ret_hint);
                }
                // `env.set` is written in Almide over its `__set` op (#4200):
                // the linked route, as fs's rooted family takes it.
                if module.as_str() == "env" {
                    return self.lower_linked_call("env", func.as_str(), args, tail);
                }
                unsup(&format!("call:{module}.{func}"))
            }
            // datetime.now (#2703) and datetime.monotonic_ns are the two host
            // reads in the module; the rest of it is self-host and keeps the
            // generic route.
            CallTarget::Module { module, func, .. }
                if module.as_str() == "datetime"
                    && matches!(func.as_str(), "now" | "monotonic_ns") =>
            {
                if let Some(out) = self.lower_host_call("datetime", func.as_str(), args)? {
                    return Ok(out);
                }
                unsup(&format!("call:{module}.{func}"))
            }
            // datetime.now_ms (R-datetime-01): the third clock read.
            CallTarget::Module { module, func, .. }
                if module.as_str() == "datetime" && func.as_str() == "now_ms" =>
            {
                if let Some(out) = self.lower_host_call("datetime", func.as_str(), args)? {
                    return Ok(out);
                }
                unsup(&format!("call:{module}.{func}"))
            }
            // http (#1710): the ported client fns take the host route; the
            // REST of the family keeps its pre-port path (self-host /
            // honest wall) — walling here regressed the pure constructors
            // (http.response measured lower before the port).
            CallTarget::Module { module, func, .. } if module.as_str() == "http" => {
                if let Some(out) = self.lower_host_call("http", func.as_str(), args)? {
                    return Ok(out);
                }
                // The family's pre-port route verbatim (`_ =>` below): the
                // self-host registry serves the pure fns (url_decode, the
                // response constructors) exactly as before the port.
                self.lower_module_call_c(target, args, tail, ret_hint)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "value" => {
                if let Some(out) = self.lower_value_call(func.as_str(), args)? {
                    return Ok(out);
                }
                // A value fn written in Almide (the Option readers and the Path
                // family, #4220) takes the linked route, as fs's rooted family
                // does; one with neither walls as `call:value.<func>` there.
                self.lower_linked_call("value", func.as_str(), args, tail)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "bytes" => {
                self.lower_bytes_call(func.as_str(), args, tail)
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "string" && func.as_str() == "split" && args.len() == 2 =>
            {
                self.lower_string_split(&args[0], &args[1])
            }
            _ => self.lower_module_call_c(target, args, tail, ret_hint),
        }
    }

    /// Module dispatch, final third + the qualified fallback.
    pub(crate) fn lower_module_call_c(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
        tail: bool,
        ret_hint: Option<SliceTy>,
    ) -> ArmResult {
        match target {
            CallTarget::Module { module, func, .. }
                if module.as_str() == "string"
                    && func.as_str() == "slice"
                    && (args.len() == 2 || args.len() == 3) =>
            {
                self.lower_arg(&args[0], Some(STR), ArgMode::Borrow)?;
                self.lower_arg(&args[1], Some(INT), ArgMode::Borrow)?;
                if let Some(e) = args.get(2) {
                    self.lower_arg(e, Some(INT), ArgMode::Borrow)?;
                } else {
                    // the surface's `end` default: i64::MAX ("to the end")
                    self.f.instructions().i64_const(i64::MAX);
                }
                self.f.instructions().call(F_STR_SLICE);
                Ok(Some(Lowered::owned(STR)))
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "string" && func.as_str() == "repeat" && args.len() == 2 =>
            {
                self.lower_arg(&args[0], Some(STR), ArgMode::Borrow)?;
                self.lower_arg(&args[1], Some(INT), ArgMode::Borrow)?;
                self.f.instructions().call(F_STR_REPEAT);
                Ok(Some(Lowered::owned(STR)))
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "list" => {
                self.lower_list_call(func.as_str(), args, ret_hint)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "map" => {
                self.lower_map_call(func.as_str(), args, ret_hint)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "set" => {
                self.lower_set_call(func.as_str(), args, ret_hint)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "prim" => {
                self.lower_prim_call(func.as_str(), args)
            }
            CallTarget::Module { module, func, .. } => {
                // The option/result intrinsic combinator matrix first —
                // its source-level siblings (flatten, to_list, zip on the
                // result side, …) fall through to the linked path below.
                if matches!(module.as_str(), "option" | "result")
                    && let Some(out) =
                        self.lower_sum_combinator(module.as_str(), func.as_str(), args)?
                {
                    return Ok(out);
                }
                if module.as_str() == "random"
                    && let Some(out) = self.lower_random_call("random", func.as_str(), args)?
                {
                    return Ok(out);
                }
                if module.as_str() == "testing"
                    && let Some(out) = self.lower_testing_assert(func.as_str(), args)?
                {
                    return Ok(out);
                }
                self.lower_linked_call(module.as_str(), func.as_str(), args, tail)
            }
            _ => unreachable!("module dispatch"),
        }
    }
}

impl Emitter<'_> {
    /// Mark this call node's result as OWNED by the caller (#1990 /
    /// #2004): read by `rc_owned_result` through the node's identity.
    pub(crate) fn mark_owned_call(&mut self, target: &CallTarget) {
        self.owned_call_marks.mark_target(target);
    }
}

/// The test-only NOVEL ARM (decision row witness.subset-gate): when a test
/// names a `(module, func)`, its calls are lowered by an arm the witness gate
/// has never seen — one that takes a literal callback with neither a loop
/// activation nor a closure value (the callback is not lowered at all), every
/// other argument an ordinary borrowed argument, and a scalar zero for its
/// result. The module-call audit must refuse the frame
/// (`module-arm:unaudited`), whatever the gate's arm table says. Process-wide;
/// `tests/decision_novel_test.rs` is its one user.
static NOVEL_CALLBACK_ARM: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// Test hook: lower `module.func` by the novel arm above (`None`: off).
#[doc(hidden)]
pub fn test_novel_callback_arm(arm: Option<(&str, &str)>) {
    *NOVEL_CALLBACK_ARM.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = arm.map(|(m, f)| (m.to_string(), f.to_string()));
}

impl Emitter<'_> {
    /// [`test_novel_callback_arm`]'s arm, for the call it names.
    fn lower_novel_callback_arm(&mut self, target: &CallTarget, args: &[IrExpr], ret_hint: Option<SliceTy>) -> Result<Option<Option<Lowered>>, EmitError> {
        let CallTarget::Module { module, func, .. } = target else { return Ok(None) };
        let armed = NOVEL_CALLBACK_ARM.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .is_some_and(|(m, f)| m == module.as_str() && f == func.as_str());
        if !armed {
            return Ok(None);
        }
        for a in args {
            if !matches!(a.kind, almide_ir::IrExprKind::Lambda { .. }) {
                self.lower_arg(a, None, ArgMode::Borrow)?;
                self.f.instructions().drop();
            }
        }
        let ty = ret_hint.unwrap_or(INT);
        if ty == BOOL {
            self.f.instructions().i32_const(0);
        } else {
            self.f.instructions().i64_const(0);
        }
        Ok(Some(Some(Lowered::scalar(ty))))
    }
}
