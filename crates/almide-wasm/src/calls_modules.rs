use almide_ir::{CallTarget, IrExpr};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_module_call(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
        tail: bool,
        ret_hint: Option<SliceTy>,
    ) -> Result<Option<SliceTy>, EmitError> {
        let depth = self.borrowed_temps.len();
        let hooks_before = self.witness.as_ref().map(|w| w.arg_hooks());
        let arm_from = self.f.byte_len();
        let window = crate::witness::rc::window_open();
        let lowered = self.arm_scope(|em| {
            let l = em.lower_module_call_dispatch(target, args, tail, ret_hint)?;
            if let (Some(before), CallTarget::Module { module, func, .. }) = (hooks_before, target)
            {
                em.witness_module_result(&format!("{module}.{func}"), args, before);
            }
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
                match args.first() {
                    Some(a) => {
                        self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
                        self.f.instructions().i32_wrap_i64();
                    }
                    None => {
                        self.f.instructions().i32_const(1);
                    }
                }
                self.note_host_op(crate::fs_meta::OP_EXIT_MARK);
                let mut i = self.f.instructions();
                i.i32_const(crate::fs_meta::OP_EXIT_MARK)
                    .i32_const(0)
                    .i32_const(0)
                    .i32_const(0)
                    .i32_const(0);
                i.call(F_FS_CALL).drop();
                let _ = i;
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
                Ok(Some(Lowered::owned(STR)))
            }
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
                self.arm_share_handle_top(et);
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
                self.lower_linked_call("fs", func.as_str(), args, tail)
            }
            CallTarget::Module { module, func, .. }
                if matches!(module.as_str(), "env" | "io" | "process") =>
            {
                if let Some(out) = self.lower_host_call(module.as_str(), func.as_str(), args)? {
                    return Ok(out);
                }
                if matches!(module.as_str(), "process" | "io") {
                    return self.lower_module_call_c(target, args, tail, ret_hint);
                }
                if module.as_str() == "env" {
                    return self.lower_linked_call("env", func.as_str(), args, tail);
                }
                unsup(&format!("call:{module}.{func}"))
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "datetime"
                    && matches!(func.as_str(), "now" | "monotonic_ns") =>
            {
                if let Some(out) = self.lower_host_call("datetime", func.as_str(), args)? {
                    return Ok(out);
                }
                unsup(&format!("call:{module}.{func}"))
            }
            CallTarget::Module { module, func, .. }
                if module.as_str() == "datetime" && func.as_str() == "now_ms" =>
            {
                if let Some(out) = self.lower_host_call("datetime", func.as_str(), args)? {
                    return Ok(out);
                }
                unsup(&format!("call:{module}.{func}"))
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "http" => {
                if let Some(out) = self.lower_host_call("http", func.as_str(), args)? {
                    return Ok(out);
                }
                self.lower_module_call_c(target, args, tail, ret_hint)
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "value" => {
                if let Some(out) = self.lower_value_call(func.as_str(), args)? {
                    return Ok(out);
                }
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
                // The conversions that copy (#5509) copy inside the bytes
                // module, so the copy is listed here, at the call that asks
                // for it, not in the module's body.
                if module.as_str() == "bytes" && copies_block(func.as_str()) {
                    crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::BlockCopy);
                }
                self.lower_linked_call(module.as_str(), func.as_str(), args, tail)
            }
            _ => unreachable!("module dispatch"),
        }
    }
}

impl Emitter<'_> {
    pub(crate) fn mark_owned_call(&mut self, target: &CallTarget) {
        self.owned_call_marks.mark_target(target);
    }
}

/// The bytes conversions (#5509) that hand back a new block: the copy the
/// explain-copies report lists at the call.
fn copies_block(func: &str) -> bool {
    matches!(func, "thaw" | "copy" | "to_bytes")
}

static NOVEL_CALLBACK_ARM: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// Test hook: lower `module.func` by the novel arm above (`None`: off).
#[doc(hidden)]
pub fn test_novel_callback_arm(arm: Option<(&str, &str)>) {
    *NOVEL_CALLBACK_ARM.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = arm.map(|(m, f)| (m.to_string(), f.to_string()));
}

impl Emitter<'_> {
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
