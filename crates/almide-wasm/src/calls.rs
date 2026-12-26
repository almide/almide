use almide_ir::{CallTarget, IrExpr, IrExprKind};

use crate::emitter::Emitter;
use crate::types_table::NamedDef;
use crate::writeback_move::{Emptied, Window};
use crate::*;

#[path = "calls_conv.rs"]
mod calls_conv;
#[path = "calls_resolve.rs"]
mod calls_resolve;

pub(crate) const VERIFIED: &[&str] = &[
    "float_to_string",
    "float_to_string_compound",
    "float_to_fixed",
    "float_fmod",
    "float32_to_string",
    "float32_to_string_compound",
    "int_to_string",
    "math_log",
    "math_log2",
    "math_log10",
    "string_trim",
    "list_repeat",
    "list_range",
    "string_to_upper",
    "string_to_lower",
    "string_take_end",
    "string_drop_end",
    "string_from_codepoint",
    "__err_at",
    "__err_at_index",
];
pub(crate) const VERIFIED_SUM_BUILDERS: &[&str] = &[
    "string_byte_slice",
    "string_to_int",
    "float_parse",
    "json_parse",
    "string_split_once",
    "datetime_parse_iso",
];

impl Emitter<'_> {
    pub(crate) fn lower_call(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
    ) -> Result<Option<SliceTy>, EmitError> {
        self.lower_call_at(target, args, false, None)
    }

    pub(crate) fn lower_call_at(
        &mut self,
        target: &CallTarget,
        args: &[IrExpr],
        tail: bool,
        ret_hint: Option<SliceTy>,
    ) -> Result<Option<SliceTy>, EmitError> {
        match target {
            CallTarget::Computed { callee } => {
                let got = self.lower(callee, None)?;
                let SliceTy::Fn(sig) = got else {
                    return unsup(&format!("computed-callee-{got:?}"));
                };
                let def = self.types.fn_sig_def(sig);
                if args.len() != def.params.len() {
                    return unsup("computed-arity");
                }
                let h = self.hold_i32()?;
                self.f.instructions().local_set(h);
                self.f.instructions().local_get(h);
                for (a, p) in args.iter().zip(def.params.iter()) {
                    self.lower(a, Some(*p))?;
                    self.rc_arg_guard(a, *p);
                    self.witness_arg(a, *p);
                }
                self.f.instructions().local_get(h).i32_load(slot_memarg(0));
                let mut ps: Vec<ValType> = vec![ValType::I32];
                ps.extend(def.params.iter().map(|t| t.val_type()));
                let ti = self.work.itype(ps, def.ret.map(SliceTy::val_type));
                let callee_owned = self.rc_owned_result(callee);
                let callee_survives_exit = !callee_owned
                    && match &callee.kind {
                        IrExprKind::Var { id } => self.locals.get(id).is_none_or(|&(idx, _)| {
                            !self.rc_owned.contains(&idx) && !self.rc_frame_params.contains(&idx)
                        }),
                        _ => false,
                    };
                if tail
                    && callee_survives_exit
                    && def.ret.is_some()
                    && def.ret == self.fn_ret
                    && self.tail_transfer_ok(true)
                {
                    let plan = self.exit_plan(crate::exit_plan::Continuation::TailTransfer { replaces_frame: true });
                    self.emit_exit(&plan);
                    self.f.instructions().return_call_indirect(0, ti);
                } else {
                    self.f.instructions().call_indirect(0, ti);
                    if callee_owned {
                        let dec = self.dec_fn_of(got);
                        self.f.instructions().local_get(h).call(dec);
                        self.witness_discard();
                    }
                }
                self.release_i32();
                let _ = ret_hint;
                Ok(def.ret)
            }
            CallTarget::Named { name } if name.as_str() == "println" && args.len() == 1 => {
                self.lower_print(&args[0], F_PRINTLN_IMPORT, F_PRINTLN_BLOCK)?;
                Ok(None)
            }
            CallTarget::Named { name } if name.as_str() == "eprintln" && args.len() == 1 => {
                self.lower_print(&args[0], F_EPRINTLN_IMPORT, F_EPRINTLN_BLOCK)?;
                Ok(None)
            }
            CallTarget::Named { name } if name.as_str() == "panic" && args.len() == 1 => {
                let line = self.owned_call_marks.pin(IrExpr {
                    kind: IrExprKind::BinOp {
                        op: almide_ir::BinOp::ConcatStr,
                        left: Box::new(IrExpr {
                            kind: IrExprKind::LitStr { value: "PANIC: ".to_string() },
                            ty: args[0].ty.clone(),
                            span: None,
                            def_id: None,
                        }),
                        right: Box::new(args[0].clone()),
                    },
                    ty: args[0].ty.clone(),
                    span: args[0].span,
                    def_id: None,
                });
                self.arm_scope(|em| {
                    em.lower_arg(&line, Some(STR), ArgMode::Borrow)?;
                    em.io_raw(crate::fs_meta::OP_STDERR_RAW)
                })?;
                self.f.instructions().i32_const(1).call(F_EXIT_IMPORT).unreachable();
                self.witness_panic(&line);
                Ok(None)
            }
            CallTarget::Named { name }
                if name.as_str() == "__is_null"
                    && args.len() == 1
                    && matches!(
                        slice_ty_of(&args[0].ty, self.types),
                        Some(SliceTy::Value)
                    ) =>
            {
                self.lower(&args[0], Some(SliceTy::Value))?;
                self.f
                    .instructions()
                    .i32_load(slot_memarg(almide_layout::SUM_TAG))
                    .i32_eqz();
                Ok(Some(BOOL))
            }
            CallTarget::Named { name } => {
                let name = name.as_str();
                let by_type = ret_hint.and_then(|h| {
                    let SliceTy::Named(ti) = h else { return None };
                    let NamedDef::Variant(v) = self.types.def(ti) else { return None };
                    Some((ti, v.cases.iter().position(|c| c.name == name)? as u32))
                });
                let ctor = by_type.or_else(|| self.types.ctors.get(name).copied());
                if let Some((ti, ci)) = ctor {
                    return self.lower_variant_ctor(name, ti, ci, args);
                }
                if let Some(t) = self.lower_host_leaf(name, args)? {
                    self.mark_owned_call(target);
                    return Ok(Some(t));
                }
                let Some(i) = self.resolve_named_fn(name) else {
                    if let Some(module) = self.cur_module.filter(|m| almide_types::stdlib_info::is_bundled_module(m)) {
                        let pinned = self.owned_call_marks.pin(IrExpr {
                            kind: IrExprKind::Call {
                                target: CallTarget::Module { module: almide_base::intern::sym(module), func: almide_base::intern::sym(name), def_id: None },
                                args: Vec::new(),
                                type_args: Vec::new(),
                            },
                            ty: almide_types::types::Ty::Unit,
                            span: None,
                            def_id: None,
                        });
                        let IrExprKind::Call { target: fs_target, .. } = &pinned.kind else { unreachable!("pinned call") };
                        let out = self.lower_module_call(fs_target, args, tail, ret_hint)?;
                        if self.owned_call_marks.is_target_marked(fs_target) {
                            self.mark_owned_call(target);
                        }
                        return Ok(out);
                    }
                    return unsup(&format!("call:{name}"));
                };
                let info = &self.table.infos[i];
                if let Some(r) = &info.refuse {
                    return unsup(&format!("call-fn:{name}:{r}"));
                }
                if args.len() != info.params.len() {
                    return unsup(&format!("call-arity:{name}"));
                }
                let (index, ret, params) = (info.wasm_index, info.ret, info.params.clone());
                let tail = tail && info.import.is_none();
                let window = if info.scoped_entry {
                    self.scoped_entry_window(i, name, ret)?;
                    true
                } else {
                    !(tail && ret.is_some() && ret == self.fn_ret)
                        && self.region_window_opens(i, ret, args, &params)
                };
                let save = if window { Some(self.emit_region_save()?) } else { None };
                let loop_form_raw = tail && Some(index) == self.self_index && !self.tail_release_allowed;
                let mut moved: Vec<u32> = Vec::new();
                let param_owned = self.table.infos[i].param_owned.clone();
                let param_mut = self.table.infos[i].param_mut.clone();
                let true_tail = tail && ret.is_some() && ret == self.fn_ret;
                let must_transfer = std::mem::take(&mut self.try_see_through) && true_tail;
                let mut no_transfer = false;
                let append_window_ok = tail
                    && Some(index) == self.self_index
                    && ret.is_some()
                    && ret == self.fn_ret
                    && params.iter().enumerate().all(|(k2, &w2)| {
                        param_owned.get(k2).copied().unwrap_or(true) || !self.rc_droppable(w2)
                    });
                let depth = self.borrowed_temps.len();
                let move_in = self.take_move_in(args, save.is_none(), tail && Some(index) != self.self_index);
                let mut moved_in = Vec::new();
                let handing = if save.is_none() && !loop_form_raw { Window::Open } else { Window::Closed };
                let site = crate::witness::modes::site_begin();
                let region_prev = std::mem::replace(&mut self.region_site, save.is_some().then_some(depth));
                if append_window_ok {
                    self.note_tail_reuse_args(args, true);
                }
                for (k, (a, want)) in args.iter().zip(params).enumerate() {
                    let self_tail = append_window_ok;
                    let self_tail = self_tail && !crate::tail_append::grown_param_is_read_later(a, &args[k + 1..]);
                    if self.tail_str_append_arg(k, a, want, self_tail)?
                        || self.tail_list_append_arg(k, a, want, self_tail)?
                        || self.tail_list_prepend_arg(k, a, want, self_tail)?
                    {
                        self.modes_arg(want, true);
                        continue;
                    }
                    if let Some(idx) = self.try_move_in_arg(&move_in, args, (i, k), want, handing)? {
                        moved_in.push(idx);
                        continue;
                    }
                    if !self.lower_mut_param_arg(a, param_mut.get(k).copied().unwrap_or(false))? {
                        self.lower(a, Some(want))?;
                    }
                    if loop_form_raw && let Some(p) = self.frame_param_var(a) && !moved.contains(&p) {
                        moved.push(p);
                        self.witness_arg_moved(a, want);
                        self.modes_arg(want, true);
                        continue;
                    }
                    let owned_pos = param_owned.get(k).copied().unwrap_or(true);
                    if self.lower_conv_arg(a, want, owned_pos, true_tail, must_transfer)? {
                        no_transfer = true;
                    }
                    if owned_pos && param_mut.get(k).copied().unwrap_or(false) {
                        self.detach_shared_mut_arg(a, i)?;
                    }
                }
                self.region_site = region_prev;
                if append_window_ok {
                    self.note_tail_reuse_args(args, false);
                }
                let nulled: Vec<u32> = moved_in
                    .iter()
                    .filter_map(|e| match *e {
                        Emptied::Var(id, idx, _) if !self.cells.contains(&id) => Some(idx),
                        _ => None,
                    })
                    .collect();
                self.empty_moved_in(&moved_in)?;
                crate::witness::modes::site_end(site, index);
                let parked = self.borrowed_temps.len() > depth;
                self.witness_raw_loop_back(loop_form_raw, &moved);
                self.calls.insert(i);
                if let Some(blk) = save {
                    self.f.instructions().call(index);
                    let reclaimed = self.forget_window_temps(depth);
                    self.emit_region_restore(blk, reclaimed);
                    return Ok(ret);
                }
                if tail
                    && !parked
                    && !no_transfer
                    && ret.is_some()
                    && ret == self.fn_ret
                    && self.tail_transfer_ok(Some(index) != self.self_index)
                {
                    if loop_form_raw {
                        self.tail_consumed.extend(moved.iter().copied());
                    }
                    self.tail_consumed.extend(nulled.iter().copied());
                    let plan = self.exit_plan(crate::exit_plan::Continuation::TailTransfer {
                        replaces_frame: Some(index) != self.self_index,
                    });
                    self.emit_exit(&plan);
                    self.tail_consumed.clear();
                    self.f.instructions().return_call(index);
                } else {
                    debug_assert!(self.tail_consumed.is_empty());
                    self.f.instructions().call(index);
                    self.release_borrowed_temps(depth);
                    self.witness_diverged(i);
                }
                Ok(ret)
            }
            CallTarget::Module { .. } => {
                crate::copy_sites::open_call();
                let from = self.f.byte_len();
                let out = self.lower_module_call(target, args, tail, ret_hint);
                self.close_copy_call(from, out.as_ref().ok().copied().flatten());
                out
            }
            _ => unsup("call:computed-or-method"),
        }
    }

    fn lower_variant_ctor(
        &mut self,
        name: &str,
        ti: u32,
        ci: u32,
        args: &[IrExpr],
    ) -> Result<Option<SliceTy>, EmitError> {
        let (size, tag, fields) = {
            let NamedDef::Variant(v) = &self.types.def(ti) else {
                return unsup("ctor-of-record");
            };
            if v.cases.get(ci as usize).is_none() {
                return unsup("ctor-case");
            }
            let c = &v.cases[ci as usize];
            let fs: Vec<(SliceTy, u32)> = c.fields.iter().map(|f| (f.ty, f.offset)).collect();
            (c.size, c.tag, fs)
        };
        if args.len() != fields.len() {
            return unsup(&format!("ctor-arity:{name}"));
        }
        if fields.is_empty() {
            let mut payload = vec![0u8; size as usize];
            let at = almide_layout::SUM_TAG as usize;
            payload[at..at + 4].copy_from_slice(&tag.to_le_bytes());
            let block = self.pool.intern_block(&payload);
            self.f.instructions().i32_const(block as i32);
            return Ok(Some(SliceTy::Named(ti)));
        }
        let hold = self.hold_i32()?;
        self.emit_alloc_fixed(size, hold);
        self.f.instructions().local_tee(hold);
        let site = self.fw_site(SliceTy::Named(ti), Some(ci as usize));
        self.f.instructions().i32_const(tag as i32).i32_store(slot_memarg(almide_layout::SUM_TAG));
        self.fw_store(site, 0);
        for (k, (a, (fty, off))) in args.iter().zip(fields).enumerate() {
            self.f.instructions().local_get(hold);
            self.lower(a, Some(fty))?;
            self.rc_share_guard(a, fty);
            self.witness_store(a, fty);
            self.store_ty_slot(fty, off);
            self.fw_store(site, k + 1);
        }
        self.f.instructions().local_get(hold);
        self.release_i32();
        Ok(Some(SliceTy::Named(ti)))
    }

    pub(crate) fn lower_print(&mut self, arg: &IrExpr, import: u32, block_print: u32) -> Result<(), EmitError> {
        if self.lower_int_line(arg, import)? {
            return Ok(());
        }
        if let IrExprKind::StringInterp { parts } = &arg.kind {
            let start = self.lower_interp_build(parts)?;
            let flush = if import == F_PRINTLN_IMPORT { F_LINE_PRINTLN } else { F_LINE_EPRINTLN };
            self.f
                .instructions()
                .local_get(start)
                .local_get(self.cursor_local)
                .call(flush)
                .local_get(start)
                .global_set(G_LINE_CURSOR);
            self.release_i32();
            return Ok(());
        }
        self.arm_scope(|em| {
            em.lower_arg(arg, Some(STR), ArgMode::Borrow)?;
            em.f.instructions().call(block_print);
            Ok(())
        })
    }

    pub(crate) fn lower_mut_param_arg(&mut self, a: &IrExpr, is_mut_param: bool) -> Result<bool, EmitError> {
        if !is_mut_param {
            return Ok(false);
        }
        let IrExprKind::Var { id } = &a.kind else {
            crate::copy_sites::as_reason(crate::copy_sites::Reason::FieldPathShared, || self.make_mut_place_unique(a))?;
            return Ok(false);
        };
        let Some((idx, ty, global)) = self.mut_var(id) else {
            return Ok(false);
        };
        if !global && self.cow_prejudged.contains(id) && !self.cells.contains(id) {
            self.emit_read_mut_var(id, idx, ty, false);
            self.witness_judged_earlier(idx);
            self.witness_mut_rebind(*id, false);
            return Ok(true);
        }
        crate::copy_sites::as_reason(crate::copy_sites::Reason::MutArgShared, || self.emit_read_mut_var_cow(id, idx, ty, global))?;
        Ok(true)
    }

    pub(crate) fn lower_linked_call(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
        tail: bool,
    ) -> ArmResult {
        let key = format!("{module}.{func}");
        let Some(i) = self.resolve_qualified(&key) else {
            return unsup(&format!("call:{key}"));
        };
        let info = &self.table.infos[i];
        if let Some(r) = &info.refuse {
            return unsup(&format!("call-fn:{key}:{r}"));
        }
        if args.len() != info.params.len() {
            return unsup(&format!("call-arity:{key}"));
        }
        let (index, ret, params) = (info.wasm_index, info.ret, info.params.clone());
        let tail = tail && info.import.is_none();
        let param_owned = self.table.infos[i].param_owned.clone();
        let true_tail = tail && ret.is_some() && ret == self.fn_ret;
        let must_transfer = std::mem::take(&mut self.try_see_through) && true_tail;
        let depth = self.borrowed_temps.len();
        let mut no_transfer = false;
        let param_mut = crate::cells::linked_param_mut(module, func, args.len(), &self.table.infos[i].param_mut);
        let move_in = self.take_move_in(args, true, tail && Some(index) != self.self_index);
        let mut moved_in = Vec::new();
        let site = crate::witness::modes::site_begin();
        for (k, (a, want)) in args.iter().zip(params).enumerate() {
            if let Some(idx) = self.try_move_in_arg(&move_in, args, (i, k), want, Window::Open)? {
                moved_in.push(idx);
                continue;
            }
            if !self.lower_mut_param_arg(a, param_mut.get(k).copied().unwrap_or(false))? {
                self.lower(a, Some(want))?;
            }
            let owned_pos = param_owned.get(k).copied().unwrap_or(true);
            if self.lower_conv_arg(a, want, owned_pos, true_tail, must_transfer)? {
                no_transfer = true;
            }
            if owned_pos && param_mut.get(k).copied().unwrap_or(false) {
                self.detach_shared_mut_arg(a, i)?;
            }
        }
        self.empty_moved_in(&moved_in)?;
        crate::witness::modes::site_end(site, index);
        let parked = self.borrowed_temps.len() > depth;
        self.calls.insert(i);
        if tail
            && !parked
            && !no_transfer
            && ret.is_some()
            && ret == self.fn_ret
            && self.tail_transfer_ok(Some(index) != self.self_index)
        {
            let plan = self.exit_plan(crate::exit_plan::Continuation::TailTransfer {
                replaces_frame: Some(index) != self.self_index,
            });
            self.emit_exit(&plan);
            self.f.instructions().return_call(index);
        } else {
            self.f.instructions().call(index);
            self.release_borrowed_temps(depth);
            self.witness_diverged(i);
        }
        Ok(ret.map(|t| if self.rc_droppable(t) { Lowered::owned(t) } else { Lowered::scalar(t) }))
    }
}
