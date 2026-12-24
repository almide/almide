use almide_ir::{IrExpr, IrExprKind};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::types_table::NamedDef;
use crate::*;

#[path = "err_channel.rs"]
pub(crate) mod err_channel;

#[path = "data_unwrap.rs"]
mod data_unwrap;

impl Emitter<'_> {
    pub(crate) fn lower_sum(
        &mut self,
        e: &IrExpr,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        let got = match &e.kind {
            IrExprKind::OptionNone => match want.map_or_else(|| self.infer(e), Ok)? {
                SliceTy::Option(s) => {
                    self.f.instructions().i32_const(almide_layout::NULL_ADDR as i32);
                    SliceTy::Option(s)
                }
                other => return unsup(&format!("ty-mismatch:none-vs-{other:?}")),
            },
            IrExprKind::OptionSome { expr } => self.lower_option_some(e, expr, want)?,
            IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } => {
                let is_ok = matches!(&e.kind, IrExprKind::ResultOk { .. });
                let (hty, o, er) = match want.map_or_else(|| self.infer(e), Ok)? {
                    SliceTy::Result(o, er) => (SliceTy::Result(o, er), o, er),
                    other => return self.lower_err_raise(e, is_ok, other),
                };
                let side = self.types.el(if is_ok { o } else { er });
                if crate::fs_meta::expr_leaves_frame(expr) {
                    let tag = i32::from(!is_ok);
                    self.lower_payload_then_box(expr, side, 16, Some(tag), almide_layout::SUM_FIELD)?;
                    return Ok(hty);
                }
                let hold = self.hold_i32()?;
                self.f
                    .instructions()
                    .i32_const(16)
                    .call(F_ALLOC)
                    .local_tee(hold);
                let site = self.fw_res_site(side);
                self.f
                    .instructions()
                    .i32_const(i32::from(!is_ok))
                    .i32_store(slot_memarg(almide_layout::SUM_TAG));
                self.fw_store(site, 0);
                self.f.instructions().local_get(hold);
                self.lower(expr, Some(side))?;
                self.rc_share_guard(expr, side);
                self.witness_store(expr, side);
                self.store_ty_slot(side, almide_layout::SUM_FIELD);
                self.fw_store(site, 1);
                self.f.instructions().local_get(hold);
                self.release_i32();
                hty
            }
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => {
                self.lower_try_unwrap(e, expr)?
            }
            IrExprKind::UnwrapOr { expr, fallback } => match self.lower(expr, None)? {
                SliceTy::Option(h) => {
                    let et = self.types.el(h);
                    self.f
                        .instructions()
                        .local_tee(self.scr_i32_local)
                        .i32_eqz()
                        .if_(BlockType::Result(et.val_type()));
                    let then_at = self.arm_anchor_here();
                    self.witness_branch_open();
                    self.witness_branch_arm();
                    self.witness_branch_anchor(then_at);
                    self.lower(fallback, Some(et))?;
                    self.witness_unwrap_or_arm(e, Some(fallback), et);
                    self.f.instructions().else_();
                    let else_at = self.arm_anchor_here();
                    self.f.instructions().local_get(self.scr_i32_local);
                    self.witness_branch_arm();
                    self.witness_branch_anchor(else_at);
                    self.load_opt_slot(et);
                    self.own_unwrap_or_join(e, fallback, et);
                    self.witness_unwrap_or_arm(e, None, et);
                    self.witness_branch_close();
                    self.f.instructions().end();
                    et
                }
                SliceTy::Result(o, er) if self.rc_owned_result(expr) => {
                    self.own_carrier_alone(expr, SliceTy::Result(o, er), self.types.el(o), true);
                    self.lower_unwrap_or_owned_result(e, fallback, (o, er))?
                }
                SliceTy::Result(o, _) => {
                    let et = self.types.el(o);
                    self.f
                        .instructions()
                        .local_tee(self.scr_i32_local)
                        .i32_load(slot_memarg(almide_layout::SUM_TAG))
                        .i32_const(0)
                        .i32_ne()
                        .if_(BlockType::Result(et.val_type()));
                    self.fw_res_tag_back(5);
                    let then_at = self.arm_anchor_here();
                    self.witness_branch_open();
                    self.witness_branch_arm();
                    self.witness_branch_anchor(then_at);
                    self.lower(fallback, Some(et))?;
                    self.witness_unwrap_or_arm(e, Some(fallback), et);
                    self.f.instructions().else_();
                    let else_at = self.arm_anchor_here();
                    self.f.instructions().local_get(self.scr_i32_local);
                    self.witness_branch_arm();
                    self.witness_branch_anchor(else_at);
                    self.load_res_slot(et);
                    self.own_unwrap_or_join(e, fallback, et);
                    self.witness_unwrap_or_arm(e, None, et);
                    self.witness_branch_close();
                    self.f.instructions().end();
                    et
                }
                other => return unsup(&format!("unwrap-or-of:{other:?}")),
            },
            IrExprKind::ToOption { expr } => match self.lower(expr, None)? {
                SliceTy::Result(o, er) => {
                    let et = self.types.el(o);
                    let owned_carrier = self.rc_owned_result(expr);
                    self.own_carrier_alone(expr, SliceTy::Result(o, er), et, owned_carrier);
                    self.witness_to_option(owned_carrier, et);
                    let err_dec = owned_carrier.then(|| self.dec_fn_of(SliceTy::Result(o, er)));
                    let hr = self.hold_i32()?;
                    let hc = self.hold_i32()?;
                    self.f
                        .instructions()
                        .local_set(hr)
                        .local_get(hr)
                        .i32_load(slot_memarg(almide_layout::SUM_TAG))
                        .i32_const(0)
                        .i32_ne()
                        .if_(BlockType::Result(ValType::I32));
                    self.fw_res_tag_back(5);
                    if let Some(dec) = err_dec {
                        self.f.instructions().local_get(hr).call(dec);
                    }
                    self.f
                        .instructions()
                        .i32_const(0)
                        .else_()
                        .i32_const(et.slot_size() as i32)
                        .call(F_ALLOC)
                        .local_tee(hc);
                    let site = self.fw_opt_site(et);
                    self.f.instructions().local_get(hr);
                    self.load_res_slot(et);
                    if !owned_carrier {
                        self.share_handle_top(et);
                    }
                    self.store_built_opt(site, et);
                    if owned_carrier {
                        self.f.instructions().local_get(hr).call(F_DEC_FLAT);
                    }
                    self.f.instructions().local_get(hc).end();
                    self.release_i32();
                    self.release_i32();
                    self.owned_call_marks.mark(e);
                    SliceTy::Option(o)
                }
                got @ SliceTy::Option(_) => got,
                other => return unsup(&format!("to-option-of:{other:?}")),
            },
            other => return unsup(&format!("expr:{}", expr_kind_name(other))),
        };
        Ok(got)
    }

    fn lower_err_raise(
        &mut self,
        e: &IrExpr,
        is_ok: bool,
        raw: SliceTy,
    ) -> Result<SliceTy, EmitError> {
        if is_ok
            && let IrExprKind::ResultOk { expr } = &e.kind
            && matches!(self.fn_ret, Some(SliceTy::Result(..)))
        {
            self.lower(expr, Some(raw))?;
            if self.rc_droppable(raw) && !self.rc_owned_result(expr) {
                let from = self.f.byte_len();
                let window = crate::witness::rc::window_open();
                self.rc_inc_top();
                if matches!(crate::rc_ownership::rc_tail(expr).kind, IrExprKind::Var { .. }) {
                    let src = self.witness_src_local(expr);
                    if let Some(w) = self.witness.as_mut()
                        && !w.carrier_share_out(src)
                    {
                        w.poison();
                    }
                } else {
                    self.witness_decline("effect:carrier:ok-borrowed");
                }
                crate::witness::rc::arm(window, from, self.f.byte_len());
            }
            return Ok(raw);
        }
        if !is_ok
            && !self.in_main
            && self.region_repair.is_none()
            && let Some(ret @ SliceTy::Result(..)) = self.fn_ret
        {
            self.lower(e, Some(ret))?;
            let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
            self.witness_err_raise_arm();
            self.emit_exit(&plan);
            self.witness_err_raise_leave();
            self.f.instructions().return_();
            return Ok(raw);
        }
        unsup(&format!("ty-mismatch:result-vs-{raw:?}"))
    }

    pub(crate) fn lower_record(
        &mut self,
        e: &IrExpr,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        let got = match &e.kind {
            IrExprKind::Tuple { elements } => {
                let ty = want.map_or_else(|| self.infer(e), Ok)?;
                let SliceTy::Tuple(ti) = ty else {
                    return unsup(&format!("ty-mismatch:tuple-vs-{ty:?}"));
                };
                let def = self.types.tuple_def(ti);
                if def.fields.len() != elements.len() {
                    return unsup("tuple-arity");
                }
                let hold = self.hold_i32()?;
                self.f.instructions().i32_const(def.size as i32).call(F_ALLOC).local_set(hold);
                let site = self.fw_site(ty, None);
                for (k, (el, (fty, off))) in elements.iter().zip(def.fields).enumerate() {
                    self.f.instructions().local_get(hold);
                    self.lower(el, Some(fty))?;
                    self.rc_share_guard(el, fty);
                    self.witness_store(el, fty);
                    self.store_ty_slot(fty, off);
                    self.fw_store(site, k);
                }
                self.f.instructions().local_get(hold);
                self.release_i32();
                ty
            }
            IrExprKind::TupleIndex { object, index } => {
                let ty = self.lower(object, None)?;
                let SliceTy::Tuple(ti) = ty else {
                    return unsup(&format!("tuple-index-of:{ty:?}"));
                };
                let def = self.types.tuple_def(ti);
                let Some(&(fty, off)) = def.fields.get(*index) else {
                    return unsup("tuple-index-oob");
                };
                self.load_ty_slot(fty, off);
                self.fw_field(ty, None, *index);
                fty
            }
            IrExprKind::Record { name: None, fields } => {
                let ty = want.map_or_else(|| self.infer(e), Ok)?;
                let SliceTy::Named(ti) = ty else {
                    return unsup(&format!("ty-mismatch:anon-record-vs-{ty:?}"));
                };
                let NamedDef::Record(def) = &self.types.def(ti) else {
                    return unsup("anon-record-non-record-ty");
                };
                if def.fields.len() != fields.len() {
                    return unsup("anon-record-defaults");
                }
                let mut slots = Vec::new();
                for (fname, _) in fields {
                    match def.fields.iter().position(|fi| fi.name == fname.as_str()) {
                        Some(k) => slots.push((def.fields[k].ty, def.fields[k].offset, k)),
                        None => return unsup("anon-record-unknown-field"),
                    }
                }
                let size = def.size;
                let hold = self.hold_i32()?;
                self.f.instructions().i32_const(size as i32).call(F_ALLOC).local_set(hold);
                let site = self.fw_site(ty, None);
                for ((_, fexpr), (fty, off, k)) in fields.iter().zip(slots) {
                    self.f.instructions().local_get(hold);
                    self.lower(fexpr, Some(fty))?;
                    self.rc_share_guard(fexpr, fty);
                    self.witness_store(fexpr, fty);
                    self.store_ty_slot(fty, off);
                    self.fw_store(site, k);
                }
                self.f.instructions().local_get(hold);
                self.release_i32();
                ty
            }
            IrExprKind::Record { name, fields } if name.is_some() => {
                self.lower_named_record(e, name, fields, want)?
            }
            IrExprKind::SpreadRecord { base, fields } => {
                self.lower_spread_record(e, base, fields, want)?
            }
            IrExprKind::Member { object, field } => {
                let ty = self.lower(object, None)?;
                let SliceTy::Named(ti) = ty else {
                    return unsup(&format!("member-of:{ty:?}"));
                };
                let NamedDef::Record(def) = &self.types.def(ti) else {
                    return unsup("member-of-variant");
                };
                let Some(pos) = def.fields.iter().position(|fi| fi.name == field.as_str()) else {
                    return unsup("record-unknown-field");
                };
                let (fty, off) = (def.fields[pos].ty, def.fields[pos].offset);
                if !self.try_take_slot(e, fty, (ty, pos))? {
                    self.load_ty_slot(fty, off);
                    self.fw_field(ty, None, pos);
                }
                fty
            }
            other => return unsup(&format!("expr:{}", expr_kind_name(other))),
        };
        Ok(got)
    }
}


impl Emitter<'_> {
    pub(crate) fn lower_spread_record(
        &mut self,
        _e: &IrExpr,
        base: &IrExpr,
        fields: &[(almide_base::intern::Sym, IrExpr)],
        _want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        if let Some(ty) = self.routine(|r: &Option<_>| r.is_some(), |em| em.try_spread_dying(base, fields))? {
            return Ok(ty);
        }
        Ok({

                let ty = self.lower(base, None)?;
                let SliceTy::Named(ti) = ty else {
                    return unsup(&format!("spread-of:{ty:?}"));
                };
                let NamedDef::Record(def) = &self.types.def(ti) else {
                    return unsup("spread-of-variant");
                };
                let mut slots = Vec::new();
                for (fname, _) in fields {
                    match def.fields.iter().position(|fi| fi.name == fname.as_str()) {
                        Some(k) => slots.push((def.fields[k].ty, def.fields[k].offset, k)),
                        None => return unsup("record-unknown-field"),
                    }
                }
                let hold = self.hold_i32()?;
                let copy = self.copy_fn_of(ty);
                if self.rc_owned_result(base) {
                    let src = self.hold_i32()?;
                    let dec = self.dec_fn_of(ty);
                    self.f.instructions().local_tee(src).call(copy).local_set(hold);
                    self.f.instructions().local_get(src).call(dec);
                    self.release_i32();
                    self.witness_owned_released(base, ty);
                } else {
                    if !crate::witness_unwrap::slot_read_of_var(base) {
                        self.witness_decline("SpreadRecord-base:borrowed");
                    }
                    self.f.instructions().call(copy).local_set(hold);
                }
                for ((_, fexpr), (fty, off, k)) in fields.iter().zip(slots) {
                    if let Some(dec) = self.elem_is_handle(fty).then(|| self.dec_fn_of(fty)) {
                        self.slot_release(|em| {
                            em.f.instructions().local_get(hold).i32_load(slot_memarg(off));
                            em.fw_field(ty, None, k);
                            em.f.instructions().call(dec);
                            Ok(())
                        })?;
                    }
                    self.f.instructions().local_get(hold);
                    self.lower(fexpr, Some(fty))?;
                    self.rc_share_guard(fexpr, fty);
                    self.witness_store(fexpr, fty);
                    self.store_ty_slot(fty, off);
                    self.fw_field(ty, None, k);
                }
                self.f.instructions().local_get(hold);
                self.release_i32();
                ty
        })
    }
}

impl Emitter<'_> {
    fn lower_named_record(
        &mut self,
        e: &IrExpr,
        name: &Option<almide_base::intern::Sym>,
        fields: &[(almide_base::intern::Sym, IrExpr)],
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        Ok({

                let ty = want.map_or_else(|| self.infer(e), Ok)?;
                let SliceTy::Named(ti) = ty else {
                    return unsup(&format!("ty-mismatch:record-vs-{ty:?}"));
                };
                if let NamedDef::Variant(v) = &self.types.def(ti) {
                    let Some(cname) = name else {
                        return unsup("record-case-unnamed");
                    };
                    let Some(c) = v.cases.iter().find(|c| c.name == cname.as_str()) else {
                        return unsup("record-case-unknown");
                    };
                    let mut slots = Vec::new();
                    for (fname, _) in fields {
                        match c.fields.iter().position(|fi| fi.name == fname.as_str()) {
                            Some(k) => slots.push((c.fields[k].ty, c.fields[k].offset, k)),
                            None => return unsup("record-case-unknown-field"),
                        }
                    }
                    let mut defaults = Vec::new();
                    for (k, fi) in c.fields.iter().enumerate() {
                        if fields.iter().any(|(fname, _)| fi.name == fname.as_str()) {
                            continue;
                        }
                        let Some(d) = &fi.default else {
                            return unsup("record-case-missing-field");
                        };
                        defaults.push((fi.ty, fi.offset, d.clone(), k));
                    }
                    let (size, tag) = (c.size, c.tag);
                    let case = v.cases.iter().position(|x| x.name == cname.as_str());
                    let hold = self.hold_i32()?;
                    self.f.instructions().i32_const(size as i32).call(F_ALLOC).local_tee(hold);
                    let site = self.fw_site(ty, case);
                    self.f.instructions().i32_const(tag as i32).i32_store(slot_memarg(almide_layout::SUM_TAG));
                    self.fw_store(site, 0);
                    for (fty, off, d, k) in defaults {
                        self.f.instructions().local_get(hold);
                        self.witness_record_default(&d);
                        self.lower(&d, Some(fty))?;
                        self.rc_share_guard(&d, fty);
                        self.witness_store(&d, fty);
                        self.store_ty_slot(fty, off);
                        self.fw_store(site, k + 1);
                    }
                    for ((_, fexpr), (fty, off, k)) in fields.iter().zip(slots) {
                        self.f.instructions().local_get(hold);
                        self.lower(fexpr, Some(fty))?;
                        self.rc_share_guard(fexpr, fty);
                        self.witness_store(fexpr, fty);
                        self.store_ty_slot(fty, off);
                        self.fw_store(site, k + 1);
                    }
                    self.f.instructions().local_get(hold);
                    self.release_i32();
                    return Ok(ty);
                }
                let NamedDef::Record(def) = &self.types.def(ti) else {
                    return unsup("record-of-variant-ty");
                };
                let size = def.size;
                let mut slots = Vec::new();
                for (fname, _) in fields {
                    match def.fields.iter().position(|fi| fi.name == fname.as_str()) {
                        Some(k) => slots.push((def.fields[k].ty, def.fields[k].offset, k)),
                        None => return unsup("record-unknown-field"),
                    }
                }
                let mut defaults = Vec::new();
                for (k, fi) in def.fields.iter().enumerate() {
                    if fields.iter().any(|(fname, _)| fi.name == fname.as_str()) {
                        continue;
                    }
                    let Some(d) = &fi.default else {
                        return unsup("record-missing-field");
                    };
                    defaults.push((fi.ty, fi.offset, d.clone(), k));
                }
                let hold = self.hold_i32()?;
                self.f.instructions().i32_const(size as i32).call(F_ALLOC).local_set(hold);
                let site = self.fw_site(ty, None);
                for ((_, fexpr), (fty, off, k)) in fields.iter().zip(slots) {
                    self.f.instructions().local_get(hold);
                    self.lower(fexpr, Some(fty))?;
                    self.rc_share_guard(fexpr, fty);
                    self.witness_store(fexpr, fty);
                    self.store_ty_slot(fty, off);
                    self.fw_store(site, k);
                }
                for (fty, off, d, k) in defaults {
                    self.f.instructions().local_get(hold);
                    self.witness_record_default(&d);
                    self.lower(&d, Some(fty))?;
                    self.rc_share_guard(&d, fty);
                    self.witness_store(&d, fty);
                    self.store_ty_slot(fty, off);
                    self.fw_store(site, k);
                }
                self.f.instructions().local_get(hold);
                self.release_i32();
                ty
        })
    }
}

impl Emitter<'_> {
    fn lower_option_some(
        &mut self,
        e: &IrExpr,
        expr: &IrExpr,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
                let (hty, s) = match want.map_or_else(|| self.infer(e), Ok)? {
                    SliceTy::Option(h) => (SliceTy::Option(h), self.types.el(h)),
                    other => return unsup(&format!("ty-mismatch:some-vs-{other:?}")),
                };
                if crate::fs_meta::expr_leaves_frame(expr) {
                    self.lower_payload_then_box(expr, s, s.slot_size() as i32, None, almide_layout::OPTION_FIELD)?;
                    return Ok(hty);
                }
                let hold = self.hold_i32()?;
                self.f
                    .instructions()
                    .i32_const(s.slot_size() as i32)
                    .call(F_ALLOC)
                    .local_tee(hold);
                let site = self.fw_opt_site(s);
                self.lower(expr, Some(s))?;
                self.rc_share_guard(expr, s);
                self.witness_store(expr, s);
                if site.is_some() {
                    self.store_ty_slot(s, almide_layout::OPTION_FIELD);
                    self.fw_store(site, 0);
                } else {
                    self.store_opt_slot(s);
                }
                self.f.instructions().local_get(hold);
                self.release_i32();
        Ok(hty)
    }
}

impl Emitter<'_> {
    fn lower_payload_then_box(
        &mut self,
        expr: &IrExpr,
        side: SliceTy,
        size: i32,
        tag: Option<i32>,
        field: u32,
    ) -> Result<(), EmitError> {
        self.lower(expr, Some(side))?;
        self.rc_share_guard(expr, side);
        self.witness_store(expr, side);
        let val = self.hold_val(side)?;
        self.f.instructions().local_set(val);
        let hold = self.hold_i32()?;
        self.f.instructions().i32_const(size).call(F_ALLOC).local_set(hold);
        debug_assert!(field == if tag.is_some() { almide_layout::SUM_FIELD } else { almide_layout::OPTION_FIELD });
        debug_assert!(size as u32 == if tag.is_some() { 16 } else { side.slot_size() });
        let site = if tag.is_some() { self.fw_res_site(side) } else { self.fw_opt_site(side) };
        if let Some(tag) = tag {
            self.f.instructions().local_get(hold).i32_const(tag).i32_store(slot_memarg(almide_layout::SUM_TAG));
            self.fw_store(site, 0);
        }
        self.f.instructions().local_get(hold).local_get(val);
        self.store_ty_slot(side, field);
        self.fw_store(site, usize::from(tag.is_some()));
        self.f.instructions().local_get(hold);
        self.release_i32();
        self.release_val(side);
        Ok(())
    }
}

impl Emitter<'_> {
    fn own_unwrap_or_join(&mut self, e: &IrExpr, fallback: &IrExpr, et: SliceTy) {
        if !self.unwrap_or_owns_join(e, fallback, et) {
            return;
        }
        self.rc_inc_top();
        self.owned_call_marks.mark(e);
    }

    fn lower_unwrap_or_owned_result(
        &mut self,
        e: &IrExpr,
        fallback: &IrExpr,
        (o, er): (crate::ETy, crate::ETy),
    ) -> Result<SliceTy, EmitError> {
        let et = self.types.el(o);
        let droppable = self.rc_droppable(et);
        let carrier_dec = self.dec_fn_of(SliceTy::Result(o, er));
        let temp = self.witness.as_mut().map(|w| w.temp_born());
        self.f
            .instructions()
            .local_tee(self.scr_i32_local)
            .i32_load(slot_memarg(almide_layout::SUM_TAG))
            .i32_const(0)
            .i32_ne()
            .if_(BlockType::Result(et.val_type()));
        self.fw_res_tag_back(5);
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        self.f.instructions().local_get(self.scr_i32_local).call(carrier_dec);
        if let (Some(w), Some(t)) = (self.witness.as_mut(), temp) {
            w.temp_ops(t, "d");
        }
        self.lower(fallback, Some(et))?;
        if droppable {
            if !self.rc_owned_result(fallback) {
                self.rc_inc_top();
            }
            self.witness_share_or_move(fallback, "unwrap-or:owned-carrier-fallback");
        }
        self.f.instructions().else_();
        let else_at = self.arm_anchor_here();
        self.f.instructions().local_get(self.scr_i32_local);
        self.witness_branch_arm();
        self.witness_branch_anchor(else_at);
        self.load_res_slot(et);
        self.f.instructions().local_get(self.scr_i32_local).call(F_DEC_FLAT);
        if let (Some(w), Some(t)) = (self.witness.as_mut(), temp) {
            w.temp_ops(t, "d");
        }
        self.witness_branch_close();
        self.f.instructions().end();
        if droppable {
            self.owned_call_marks.mark(e);
        }
        Ok(et)
    }

    pub(crate) fn unwrap_or_owns_join(&self, e: &IrExpr, fallback: &IrExpr, et: SliceTy) -> bool {
        self.rc_droppable(et)
            && (crate::arg_temps::bindable_ty(&e.ty) || matches!(e.ty, Ty::Fn { .. }))
            && crate::arg_temps::unwrap_or_joins_owned(e)
            && self.rc_owned_result(fallback)
    }
}
