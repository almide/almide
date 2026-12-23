use almide_ir::{IrExpr, IrMatchArm, IrPattern};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::types_table::NamedDef;
use crate::*;

#[path = "arm_rests.rs"]
pub(crate) mod arm_rests;

impl Emitter<'_> {
    pub(crate) fn lower_match(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result: Option<SliceTy>,
    ) -> Result<(), EmitError> {
        self.lower_match_at(subject, arms, result, false)
    }

    pub(crate) fn lower_match_at(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result: Option<SliceTy>,
        tail: bool,
    ) -> Result<(), EmitError> {
        if arms.is_empty() {
            return unsup("match:no-arms");
        }
        let subj_ty = self.lower(subject, None)?;
        let source = self.dying_subject(subject, subj_ty);
        let outer = std::mem::replace(&mut self.shell_source, source);
        let guarded = arms.iter().any(|a| a.guard.is_some());
        let scr = if guarded {
            self.hold_val(subj_ty)?
        } else {
            match subj_ty.val_type() {
                ValType::I64 => self.scr_i64_local,
                ValType::F64 => self.scr_f64_local,
                _ => self.scr_i32_local,
            }
        };
        self.f.instructions().local_set(scr);
        self.witness_branch_open();
        let mark = self.arm_rests.mark();
        let r = self.lower_arm_chain(arms, subj_ty, scr, result, tail);
        self.settle_shells(subject, arms.len());
        self.shell_source = outer;
        if r.is_err() {
            self.arm_rests.truncate(mark);
        }
        self.witness_branch_close();
        if guarded {
            self.release_val(subj_ty);
        }
        r
    }

    pub(crate) fn lower_arm_chain(
        &mut self,
        arms: &[IrMatchArm],
        subj_ty: SliceTy,
        scr: u32,
        result: Option<SliceTy>,
        tail: bool,
    ) -> Result<(), EmitError> {
        let arm = &arms[0];
        self.witness_branch_arm();
        let irrefutable = pattern_irrefutable(&arm.pattern);
        if irrefutable && arm.guard.is_none() {
            self.emit_pattern_binds(&arm.pattern, subj_ty, scr)?;
            self.witness_pattern_views(&arm.pattern);
            let shell = self.shell_open(arm, subj_ty, result.is_some());
            self.hold_arm_rests(&arm.pattern);
            self.lower_arm_body(&arm.body, result, tail)?;
            self.shell_close(shell)?;
            self.release_arm_rests(&arm.pattern);
            return Ok(());
        }
        let split = self.witness_guard_splits(arm);
        match &arm.guard {
            None => self.emit_pattern_test(&arm.pattern, subj_ty, scr)?,
            Some(g) if irrefutable => {
                self.emit_pattern_binds(&arm.pattern, subj_ty, scr)?;
                self.witness_pattern_views(&arm.pattern);
                self.hold_arm_rests(&arm.pattern);
                self.lower(g, Some(BOOL))?;
                self.settle_guard_rests(&arm.pattern);
            }
            Some(g) => {
                let verdict = self.rest_verdict_local(&arm.pattern)?;
                self.emit_pattern_test(&arm.pattern, subj_ty, scr)?;
                let vt = if verdict.is_some() { BlockType::Empty } else { BlockType::Result(ValType::I32) };
                self.f.instructions().if_(vt);
                let verdict_at = self.arm_anchor_here();
                self.witness_verdict_open(split);
                if split {
                    self.witness_branch_anchor(verdict_at);
                }
                self.emit_pattern_binds(&arm.pattern, subj_ty, scr)?;
                self.witness_pattern_views(&arm.pattern);
                self.hold_arm_rests(&arm.pattern);
                self.lower(g, Some(BOOL))?;
                self.settle_guard_rests(&arm.pattern);
                if let Some(v) = verdict {
                    self.f.instructions().local_set(v);
                }
                let failed_at = self.arm_anchor();
                self.witness_verdict_close(split, failed_at);
                self.f.instructions().else_();
                self.arm_anchor_bind(failed_at);
                if verdict.is_none() {
                    self.f.instructions().i32_const(0);
                }
                self.f.instructions().end();
                if let Some(v) = verdict {
                    self.f.instructions().local_get(v);
                    self.release_i32();
                }
            }
        }
        let bt = match result {
            Some(t) => BlockType::Result(t.val_type()),
            None => BlockType::Empty,
        };
        self.f.instructions().if_(bt);
        let body_at = self.arm_anchor_here();
        self.witness_select_open(split);
        if arm.guard.is_none() || split {
            self.witness_branch_anchor(body_at);
        }
        self.shift_loop_labels(1);
        let r = (|| {
            let mut shell = None;
            if arm.guard.is_none() {
                self.emit_pattern_binds(&arm.pattern, subj_ty, scr)?;
                self.witness_pattern_views(&arm.pattern);
                shell = self.shell_open(arm, subj_ty, result.is_some());
                self.hold_arm_rests(&arm.pattern);
            }
            self.lower_arm_body(&arm.body, result, tail)?;
            self.shell_close(shell)?;
            self.release_arm_rests(&arm.pattern);
            self.f.instructions().else_();
            let else_at = self.arm_anchor_here();
            if arms.len() == 2 && arm.guard.is_none() && arms[1].guard.is_none() && result_halves(&arm.pattern, &arms[1].pattern) {
                let last = &arms[1];
                self.witness_branch_arm();
                self.witness_branch_anchor(else_at);
                self.emit_pattern_binds(&last.pattern, subj_ty, scr)?;
                self.witness_pattern_views(&last.pattern);
                self.lower_arm_body(&last.body, result, tail)
            } else if arms.len() > 1 {
                self.lower_arm_chain(&arms[1..], subj_ty, scr, result, tail)
            } else {
                self.f.instructions().unreachable();
                Ok(())
            }
        })();
        self.shift_loop_labels(-1);
        self.witness_select_close(split);
        r?;
        self.f.instructions().end();
        Ok(())
    }

    pub(crate) fn lower_arm_body(
        &mut self,
        body: &IrExpr,
        result: Option<SliceTy>,
        tail: bool,
    ) -> Result<(), EmitError> {
        self.branch_depth += 1;
        let r = match result {
            Some(ty) => {
                self.in_tail = tail;
                self.lower(body, Some(ty)).map(|_| {
                    if self.rc_droppable(ty) && !self.rc_owned_result(body) {
                        self.rc_inc_top();
                    }
                    if self.rc_droppable(ty) {
                        self.witness_arm_value(body);
                    }
                })
            }
            None if self.stmt_arm_raises(body) => self.lower(body, Some(SliceTy::Unit)).map(|_| ()),
            None => self.lower_stmt_expr(body),
        };
        self.branch_depth -= 1;
        r
    }

    fn stmt_arm_raises(&self, body: &IrExpr) -> bool {
        matches!(body.kind, almide_ir::IrExprKind::ResultErr { .. })
            && !self.in_main
            && matches!(self.fn_ret, Some(SliceTy::Result(..)))
    }

    pub(crate) fn emit_pattern_test(
        &mut self,
        p: &IrPattern,
        subj_ty: SliceTy,
        scr: u32,
    ) -> Result<(), EmitError> {
        match (p, subj_ty) {
            (IrPattern::As { inner, .. }, _) => self.emit_pattern_test(inner, subj_ty, scr),
            (IrPattern::Literal { expr }, SliceTy::Scalar(s)) => {
                self.f.instructions().local_get(scr);
                self.lower(expr, Some(SliceTy::Scalar(s)))?;
                self.emit_scalar_eq(s);
                Ok(())
            }
            (IrPattern::None, SliceTy::Option(_)) => {
                self.f.instructions().local_get(scr).i32_eqz();
                Ok(())
            }
            (IrPattern::Some { inner }, SliceTy::Option(h)) => {
                if pattern_irrefutable(inner) {
                    self.f.instructions().local_get(scr).i32_const(0).i32_ne();
                    return Ok(());
                }
                let et = self.types.el(h);
                self.f.instructions().local_get(scr).if_(BlockType::Result(ValType::I32));
                self.f.instructions().local_get(scr);
                self.load_opt_slot(et);
                self.test_nested(inner, et)?;
                self.f.instructions().else_().i32_const(0).end();
                Ok(())
            }
            (IrPattern::Constructor { name, args }, SliceTy::Named(ti)) => {
                self.test_ctor_pattern(name, args, ti, scr)
            }
            (IrPattern::Tuple { elements }, SliceTy::Tuple(id)) => {
                let fields = self.types.tuple_def(id).fields;
                if elements.len() != fields.len() {
                    return unsup("pattern:tuple-arity");
                }
                self.f.instructions().i32_const(1);
                for (k, (ep, (fty, off))) in elements.iter().zip(fields).enumerate() {
                    if pattern_irrefutable(ep) {
                        continue;
                    }
                    self.f.instructions().if_(BlockType::Result(ValType::I32));
                    self.f.instructions().local_get(scr);
                    self.load_ty_slot(fty, off);
                    self.fw_field(subj_ty, None, k);
                    self.test_nested(ep, fty)?;
                    self.f.instructions().else_().i32_const(0).end();
                }
                Ok(())
            }
            (IrPattern::RecordPattern { name, fields, .. }, SliceTy::Named(ti)) => {
                match &self.types.def(ti) {
                    NamedDef::Variant(v) => {
                        let Some(c) = v.cases.iter().find(|c| c.name == name.as_str()) else {
                            return unsup(&format!("pattern:case-unknown:{name}"));
                        };
                        let tag = c.tag;
                        self.f.instructions().local_get(scr).i32_load(slot_memarg(almide_layout::SUM_TAG));
                        self.fw_tag(subj_ty);
                        self.f.instructions().i32_const(tag as i32).i32_eq();
                    }
                    _ => {
                        self.f.instructions().i32_const(1);
                    }
                }
                let refutable: Vec<(&str, &IrPattern)> = fields
                    .iter()
                    .filter_map(|fp| fp.pattern.as_ref().map(|p| (fp.name.as_str(), p)))
                    .filter(|(_, p)| !pattern_irrefutable(p))
                    .collect();
                if refutable.is_empty() {
                    return Ok(());
                }
                let layout = self.record_pattern_layout(name, ti)?;
                let case = self.fw_case(subj_ty, name);
                for (fname, fpat) in refutable {
                    let Some(pos) = layout.iter().position(|(n, ..)| n == fname) else {
                        return unsup("pattern:record-unknown-field");
                    };
                    let (fty, off) = (layout[pos].1, layout[pos].2);
                    self.f.instructions().if_(BlockType::Result(ValType::I32));
                    self.f.instructions().local_get(scr);
                    self.load_ty_slot(fty, off);
                    self.fw_field(subj_ty, case, pos);
                    self.test_nested(fpat, fty)?;
                    self.f.instructions().else_().i32_const(0).end();
                }
                Ok(())
            }
            (IrPattern::Ok { inner }, SliceTy::Result(o, _))
            | (IrPattern::Err { inner }, SliceTy::Result(_, o)) => {
                let want_tag = i32::from(matches!(p, IrPattern::Err { .. }));
                self.f
                    .instructions()
                    .local_get(scr)
                    .i32_load(slot_memarg(almide_layout::SUM_TAG))
                    .i32_const(want_tag)
                    .i32_eq();
                self.fw_res_tag_back(3);
                if pattern_irrefutable(inner) {
                    return Ok(());
                }
                let et = self.types.el(o);
                self.f.instructions().if_(BlockType::Result(ValType::I32));
                self.f.instructions().local_get(scr);
                self.load_res_slot(et);
                self.test_nested(inner, et)?;
                self.f.instructions().else_().i32_const(0).end();
                Ok(())
            }
            (IrPattern::List { elements, rest }, SliceTy::List(h)) => {
                let et = self.types.el(h);
                let stride = et.slot_size();
                self.f.instructions().local_get(scr);
                self.f.instructions().i32_load(len_memarg());
                self.f.instructions().i32_const((elements.len() as u32 * stride) as i32);
                if rest.is_some() {
                    self.f.instructions().i32_ge_u();
                } else {
                    self.f.instructions().i32_eq();
                }
                for (i, ep) in elements.iter().enumerate() {
                    if pattern_irrefutable(ep) {
                        continue;
                    }
                    self.f.instructions().if_(BlockType::Result(ValType::I32));
                    self.f.instructions().local_get(scr);
                    self.load_ty_slot(et, i as u32 * stride);
                    self.test_nested(ep, et)?;
                    self.f.instructions().else_().i32_const(0).end();
                }
                Ok(())
            }
            _ => unsup(&format!("pattern:{}", pattern_name(p))),
        }
    }

    pub(crate) fn test_ctor_pattern(
        &mut self,
        name: &str,
        args: &[IrPattern],
        ti: u32,
        scr: u32,
    ) -> Result<(), EmitError> {
                let (tag, fields) = {
                    let NamedDef::Variant(v) = &self.types.def(ti) else {
                        return unsup("pattern:ctor-of-record");
                    };
                    let Some(c) = v.cases.iter().find(|c| c.name == name) else {
                        return unsup(&format!("pattern:ctor-unknown:{name}"));
                    };
                    let fs: Vec<(SliceTy, u32)> =
                        c.fields.iter().map(|f| (f.ty, f.offset)).collect();
                    (c.tag, fs)
                };
                if args.len() != fields.len() {
                    return unsup("pattern:ctor-arity");
                }
                let subj_ty = SliceTy::Named(ti);
                let case = self.fw_case(subj_ty, name);
                self.f.instructions().local_get(scr).i32_load(slot_memarg(almide_layout::SUM_TAG));
                self.fw_tag(subj_ty);
                self.f.instructions().i32_const(tag as i32).i32_eq();
                for (k, (ap, (fty, off))) in args.iter().zip(fields).enumerate() {
                    if pattern_irrefutable(ap) {
                        continue;
                    }
                    self.f.instructions().if_(BlockType::Result(ValType::I32));
                    self.f.instructions().local_get(scr);
                    self.load_ty_slot(fty, off);
                    self.fw_field(subj_ty, case, k);
                    self.test_nested(ap, fty)?;
                    self.f.instructions().else_().i32_const(0).end();
                }
                Ok(())
                }

    pub(crate) fn emit_pattern_binds(
        &mut self,
        p: &IrPattern,
        subj_ty: SliceTy,
        scr: u32,
    ) -> Result<(), EmitError> {
        match p {
            IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => Ok(()),
            IrPattern::As { var, inner, .. } => {
                let Some(&(idx, _)) = self.locals.get(var) else {
                    return unsup("bind:unmapped");
                };
                self.f.instructions().local_get(scr).local_set(idx);
                self.emit_pattern_binds(inner, subj_ty, scr)
            }
            IrPattern::Bind { var, .. } => {
                let Some(&(idx, _)) = self.locals.get(var) else {
                    return unsup("bind:unmapped");
                };
                self.f.instructions().local_get(scr).local_set(idx);
                Ok(())
            }
            IrPattern::Some { inner } => {
                let SliceTy::Option(s) = subj_ty else {
                    return unsup("pattern:some-on-non-option");
                };
                self.bind_inner(inner, s, almide_layout::OPTION_FIELD, scr, Some(crate::field_witness::Sum::Opt))
            }
            IrPattern::Ok { inner } => {
                let SliceTy::Result(o, _) = subj_ty else {
                    return unsup("pattern:ok-on-non-result");
                };
                self.bind_inner(inner, o, almide_layout::SUM_FIELD, scr, Some(crate::field_witness::Sum::Res))
            }
            IrPattern::Err { inner } => {
                let SliceTy::Result(_, e) = subj_ty else {
                    return unsup("pattern:err-on-non-result");
                };
                self.bind_inner(inner, e, almide_layout::SUM_FIELD, scr, Some(crate::field_witness::Sum::Res))
            }
            IrPattern::List { elements, rest } => {
                let SliceTy::List(h) = subj_ty else {
                    return unsup("pattern:list-on-nonlist");
                };
                let stride = self.types.el(h).slot_size();
                for (i, ep) in elements.iter().enumerate() {
                    self.bind_inner(ep, h, i as u32 * stride, scr, None)?;
                }
                if let Some(r) = rest
                    && let IrPattern::Bind { var, .. } = r.as_ref()
                {
                        let Some(&(idx, _)) = self.locals.get(var) else {
                            return unsup("bind:unmapped");
                        };
                        let dropped = (elements.len() as u32 * stride) as i32;
                        let hc = self.hold_i32()?;
                        let mut i = self.f.instructions();
                        i.local_get(scr).i32_load(len_memarg());
                        i.i32_const(dropped).i32_sub().local_set(hc);
                        i.local_get(hc).call(F_ALLOC).local_set(idx);
                        i.local_get(idx).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                        i.local_get(scr)
                            .i32_const(almide_layout::PAYLOAD as i32 + dropped)
                            .i32_add();
                        i.local_get(hc);
                        i.call(F_COPY);
                        let _ = i;
                        if let SliceTy::List(h) = subj_ty {
                            let elem = self.types.el(h);
                            self.emit_inc_elems(idx, elem);
                        }
                        self.release_i32();
                }
                Ok(())
            }
            IrPattern::Tuple { elements } => {
                let SliceTy::Tuple(ti) = subj_ty else {
                    return unsup("pattern:tuple-on-nontuple");
                };
                let def = self.types.tuple_def(ti);
                if def.fields.len() != elements.len() {
                    return unsup("pattern:tuple-arity");
                }
                for (k, (ep, (fty, off))) in elements.iter().zip(def.fields).enumerate() {
                    match ep {
                        IrPattern::Wildcard | IrPattern::Literal { .. } => {}
                        IrPattern::Bind { var, .. } => {
                            let Some(&(idx, _)) = self.locals.get(var) else {
                                return unsup("bind:unmapped");
                            };
                            self.f.instructions().local_get(scr);
                            self.load_ty_slot(fty, off);
                            self.fw_field(subj_ty, None, k);
                            self.f.instructions().local_set(idx);
                        }
                        other => {
                            self.f.instructions().local_get(scr);
                            self.load_ty_slot(fty, off);
                            self.fw_field(subj_ty, None, k);
                            self.bind_nested(other, fty)?;
                        }
                    }
                }
                Ok(())
            }
            IrPattern::RecordPattern { name, fields, .. } => {
                self.emit_record_pattern_binds(name, fields, subj_ty, scr)
            }
            IrPattern::Constructor { name, args } => {
                self.bind_ctor_fields(name, args, subj_ty, scr)
            }
        }
    }

    pub(crate) fn bind_inner(
        &mut self,
        inner: &IrPattern,
        h: ETy,
        field: u32,
        scr: u32,
        sum: Option<crate::field_witness::Sum>,
    ) -> Result<(), EmitError> {
        match inner {
            IrPattern::Wildcard | IrPattern::Literal { .. } => Ok(()),
            IrPattern::Bind { var, .. } => {
                let Some(&(idx, _)) = self.locals.get(var) else {
                    return unsup("bind:unmapped");
                };
                let et = self.types.el(h);
                self.f.instructions().local_get(scr);
                self.load_slot_of(sum, et, field);
                self.f.instructions().local_set(idx);
                Ok(())
            }
            nested => {
                let et = self.types.el(h);
                self.f.instructions().local_get(scr);
                self.load_slot_of(sum, et, field);
                self.bind_nested(nested, et)
            }
        }
    }

    pub(crate) fn test_nested(&mut self, ap: &IrPattern, fty: SliceTy) -> Result<(), EmitError> {
        let h = self.hold_val(fty)?;
        self.f.instructions().local_set(h);
        self.emit_pattern_test(ap, fty, h)?;
        self.release_val(fty);
        Ok(())
    }

    pub(crate) fn bind_nested(&mut self, ap: &IrPattern, fty: SliceTy) -> Result<(), EmitError> {
        let h = self.hold_val(fty)?;
        self.f.instructions().local_set(h);
        self.emit_pattern_binds(ap, fty, h)?;
        self.release_val(fty);
        Ok(())
    }

    pub(crate) fn emit_scalar_eq(&mut self, s: Scalar) {
        match s {
            Scalar::Int => self.f.instructions().i64_eq(),
            Scalar::Float => self.f.instructions().f64_eq(),
            Scalar::Bool => self.f.instructions().i32_eq(),
            Scalar::Str | Scalar::Bytes => self.f.instructions().call(F_STR_EQ),
        };
    }

    fn bind_ctor_fields(
        &mut self,
        name: &str,
        args: &[IrPattern],
        subj_ty: SliceTy,
        scr: u32,
    ) -> Result<(), EmitError> {

                let SliceTy::Named(ti) = subj_ty else {
                    return unsup("pattern:ctor-on-non-named");
                };
                let fields: Vec<(SliceTy, u32)> = {
                    let NamedDef::Variant(v) = &self.types.def(ti) else {
                        return unsup("pattern:ctor-of-record");
                    };
                    let Some(c) = v.cases.iter().find(|c| c.name == name) else {
                        return unsup(&format!("pattern:ctor-unknown:{name}"));
                    };
                    c.fields.iter().map(|f| (f.ty, f.offset)).collect()
                };
                let case = self.fw_case(subj_ty, name);
                for (k, (ap, (fty, off))) in args.iter().zip(fields).enumerate() {
                    match ap {
                        IrPattern::Wildcard | IrPattern::Literal { .. } => {}
                        IrPattern::Bind { var, .. } => {
                            let Some(&(idx, _)) = self.locals.get(var) else {
                                return unsup("bind:unmapped");
                            };
                            self.f.instructions().local_get(scr);
                            self.load_ty_slot(fty, off);
                            self.fw_field(subj_ty, case, k);
                            self.f.instructions().local_set(idx);
                        }
                        nested => {
                            self.f.instructions().local_get(scr);
                            self.load_ty_slot(fty, off);
                            self.fw_field(subj_ty, case, k);
                            self.bind_nested(nested, fty)?;
                        }
                    }
                }
                Ok(())
    }
}

impl Emitter<'_> {
    fn emit_record_pattern_binds(
        &mut self,
        name: &str,
        fields: &[almide_ir::IrFieldPattern],
        subj_ty: SliceTy,
        scr: u32,
    ) -> Result<(), EmitError> {
                let SliceTy::Named(ti) = subj_ty else {
                    return unsup("pattern:record-on-non-named");
                };
                let finfo = self.record_pattern_layout(name, ti)?;
                let case = self.fw_case(subj_ty, name);
                for fp in fields {
                    let Some((pos, fty, off)) = finfo
                        .iter()
                        .position(|(n, ..)| *n == fp.name)
                        .map(|k| (k, finfo[k].1, finfo[k].2))
                    else {
                        return unsup("pattern:record-unknown-field");
                    };
                    match &fp.pattern {
                        None => return unsup("pattern:record-shorthand"),
                        Some(IrPattern::Wildcard) | Some(IrPattern::Literal { .. }) => {}
                        Some(IrPattern::Bind { var, .. }) => {
                            let Some(&(idx, _)) = self.locals.get(var) else {
                                return unsup("bind:unmapped");
                            };
                            self.f.instructions().local_get(scr);
                            self.load_ty_slot(fty, off);
                            self.fw_field(subj_ty, case, pos);
                            self.f.instructions().local_set(idx);
                        }
                        Some(other) => {
                            self.f.instructions().local_get(scr);
                            self.load_ty_slot(fty, off);
                            self.fw_field(subj_ty, case, pos);
                            self.bind_nested(other, fty)?;
                        }
                    }
                }
                Ok(())
    }

    pub(crate) fn record_pattern_layout(&self, name: &str, ti: u32) -> Result<Vec<(String, SliceTy, u32)>, EmitError> {
        match &self.types.def(ti) {
            NamedDef::Variant(v) => {
                let Some(c) = v.cases.iter().find(|c| c.name == name) else {
                    return unsup(&format!("pattern:case-unknown:{name}"));
                };
                Ok(c.fields.iter().map(|f| (f.name.clone(), f.ty, f.offset)).collect())
            }
            NamedDef::Record(r) => Ok(r.fields.iter().map(|f| (f.name.clone(), f.ty, f.offset)).collect()),
            NamedDef::Excluded => unsup("pattern:record-excluded"),
        }
    }
}

fn result_halves(a: &IrPattern, b: &IrPattern) -> bool {
    match (a, b) {
        (IrPattern::Ok { inner: x }, IrPattern::Err { inner: y }) | (IrPattern::Err { inner: x }, IrPattern::Ok { inner: y }) => {
            pattern_irrefutable(x) && pattern_irrefutable(y)
        }
        _ => false,
    }
}

pub(crate) fn named_rests(p: &IrPattern, out: &mut Vec<almide_ir::VarId>) {
    match p {
        IrPattern::List { elements, rest } => {
            if let Some(IrPattern::Bind { var, .. }) = rest.as_deref() {
                out.push(*var);
            }
            elements.iter().for_each(|e| named_rests(e, out));
        }
        IrPattern::As { inner, .. } | IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
            named_rests(inner, out)
        }
        IrPattern::Constructor { args: ps, .. } | IrPattern::Tuple { elements: ps } => ps.iter().for_each(|e| named_rests(e, out)),
        IrPattern::RecordPattern { fields, .. } => {
            fields.iter().filter_map(|f| f.pattern.as_ref()).for_each(|e| named_rests(e, out))
        }
        _ => {}
    }
}
