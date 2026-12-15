use almide_ir::{BinOp, IrExpr};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::types_table::NamedDef;
use crate::*;

pub(crate) fn has_structural_eq(ty: SliceTy) -> bool {
    match ty {
        SliceTy::Scalar(_)
        | SliceTy::Value
        | SliceTy::Unit
        | SliceTy::List(_)
        | SliceTy::Option(_)
        | SliceTy::Result(..)
        | SliceTy::Named(_)
        | SliceTy::Tuple(_)
        | SliceTy::Map(..)
        | SliceTy::Set(_) => true,
        SliceTy::Fn(_) | SliceTy::Matrix => false,
    }
}

impl Emitter<'_> {
    pub(crate) fn lower_cmp(
        &mut self,
        op: BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        use BinOp::*;
        if matches!(op, Lt | Gt | Lte | Gte) {
            return self.lower_order_cmp(op, left, right);
        }
        if let Some(t) = self.try_lower_rem_zero_test(op, left, right)? {
            return Ok(t);
        }
        let lt = self.lower(left, None)?;
        self.lower(right, Some(lt))?;
        self.emit_val_eq(lt)?;
        if matches!(op, Neq) {
            self.f.instructions().i32_eqz();
        }
        Ok(BOOL)
    }

    pub(crate) fn emit_val_eq(&mut self, ty: SliceTy) -> Result<(), EmitError> {
        self.emit_val_eq_at(ty, &mut Vec::new())
    }

    pub(crate) fn emit_val_eq_at(
        &mut self,
        ty: SliceTy,
        path: &mut Vec<u32>,
    ) -> Result<(), EmitError> {
        let need = self.eq_hold_need(ty, &mut path.clone());
        if self.hold_i32_depth + need > crate::emitter::HOLD_I32_POOL {
            return self.emit_eq_outlined(ty);
        }
        self.emit_val_eq_level(ty, path)
    }

    fn emit_eq_outlined(&mut self, ty: SliceTy) -> Result<(), EmitError> {
        use crate::work::NamedOp;
        let ti = self.types.intern(ty).index() as u32;
        let op = if self.key_eq { NamedOp::KeyEqTy } else { NamedOp::EqTy };
        if matches!(
            self.work.named_bodies.borrow().get(&(op, ti)),
            Some(crate::work::DisplayBuild::Failed)
        ) {
            return unsup("eq-helper-failed");
        }
        let idx = self.work.helper(Helper::NamedOp { op, ti });
        self.f.instructions().call(idx);
        Ok(())
    }

    fn emit_f64_key_eq(&mut self) -> Result<(), EmitError> {
        let hb = self.hold_f64()?;
        let ha = self.hold_f64()?;
        self.f
            .instructions()
            .local_set(hb)
            .local_tee(ha)
            .local_get(hb)
            .f64_eq()
            .local_get(ha)
            .local_get(ha)
            .f64_ne()
            .local_get(hb)
            .local_get(hb)
            .f64_ne()
            .i32_and()
            .i32_or();
        self.release_f64();
        self.release_f64();
        Ok(())
    }

    fn eq_hold_need(&self, ty: SliceTy, path: &mut Vec<u32>) -> u32 {
        match ty {
            SliceTy::List(h) => match self.types.el(h) {
                SliceTy::Scalar(Scalar::Int) | SliceTy::Scalar(Scalar::Bool) => 0,
                el => 5 + self.eq_hold_need(el, path),
            },
            SliceTy::Option(h) => 2 + self.eq_hold_need(self.types.el(h), path),
            SliceTy::Result(o, e) => {
                let (o, e) = (self.types.el(o), self.types.el(e));
                2 + self.eq_hold_need(o, path).max(self.eq_hold_need(e, path))
            }
            SliceTy::Tuple(id) => 2 + self.eq_fields_need(&self.types.tuple_def(id).fields, path),
            SliceTy::Map(_, vh) => 6 + self.eq_hold_need(self.types.el(vh), path),
            SliceTy::Set(_) => 5,
            SliceTy::Named(ti) if !path.contains(&ti) => {
                path.push(ti);
                let need = match &self.types.def(ti) {
                    NamedDef::Record(r) => {
                        let fs: Vec<_> = r.fields.iter().map(|f| (f.ty, f.offset)).collect();
                        2 + self.eq_fields_need(&fs, path)
                    }
                    NamedDef::Variant(v) if v.cases.iter().all(|c| c.fields.is_empty()) => 1,
                    NamedDef::Variant(v) => {
                        let fs: Vec<_> =
                            v.cases.iter().flat_map(|c| c.fields.iter().map(|f| (f.ty, f.offset))).collect();
                        2 + self.eq_fields_need(&fs, path)
                    }
                    NamedDef::Excluded => 0,
                };
                path.pop();
                need
            }
            _ => 0,
        }
    }

    fn eq_fields_need(&self, fields: &[(SliceTy, u32)], path: &mut Vec<u32>) -> u32 {
        fields.iter().map(|(t, _)| self.eq_hold_need(*t, path)).max().unwrap_or(0)
    }

    pub(crate) fn emit_val_eq_level(
        &mut self,
        ty: SliceTy,
        path: &mut Vec<u32>,
    ) -> Result<(), EmitError> {
        match ty {
            INT => {
                self.f.instructions().i64_eq();
            }
            FLOAT if self.key_eq => self.emit_f64_key_eq()?,
            FLOAT => {
                self.f.instructions().f64_eq();
            }
            BOOL => {
                self.f.instructions().i32_eq();
            }
            STR | SliceTy::Scalar(Scalar::Bytes) => {
                self.f.instructions().call(F_STR_EQ);
            }
            SliceTy::Value => {
                let ti = self.types.tuple(vec![STR, SliceTy::Value]);
                let def = self.types.tuple_def(ti);
                let eq = self.work.helper(Helper::ValueEq {
                    key_off: def.fields[0].1,
                    val_off: def.fields[1].1,
                });
                self.f.instructions().call(eq);
            }
            SliceTy::Unit => {
                self.f.instructions().drop();
                self.f.instructions().drop();
                self.f.instructions().i32_const(1);
            }
            SliceTy::List(h)
                if matches!(
                    self.types.el(h),
                    SliceTy::Scalar(Scalar::Int) | SliceTy::Scalar(Scalar::Bool)
                ) =>
            {
                self.f.instructions().call(F_STR_EQ);
            }
            SliceTy::List(h) => self.emit_list_eq(h, path)?,
            SliceTy::Option(h) => self.emit_option_eq(h, path)?,
            SliceTy::Result(o, er) => {
                let (ot, et) = (self.types.el(o), self.types.el(er));
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                self.f.instructions().local_set(hb).local_set(ha);
                let tag = slot_memarg(almide_layout::SUM_TAG);
                self.f.instructions().local_get(ha).i32_load(tag);
                self.fw_res_tag();
                self.f.instructions().local_get(hb).i32_load(tag);
                self.fw_res_tag();
                self.f.instructions().i32_ne().if_(BlockType::Result(ValType::I32));
                self.f.instructions().i32_const(0);
                self.f.instructions().else_();
                self.f.instructions().local_get(ha).i32_load(tag).i32_eqz();
                self.fw_res_tag_back(1);
                self.f.instructions().if_(BlockType::Result(ValType::I32));
                self.f.instructions().local_get(ha);
                self.load_res_slot(ot);
                self.f.instructions().local_get(hb);
                self.load_res_slot(ot);
                self.emit_val_eq_at(ot, path)?;
                self.f.instructions().else_();
                self.f.instructions().local_get(ha);
                self.load_res_slot(et);
                self.f.instructions().local_get(hb);
                self.load_res_slot(et);
                self.emit_val_eq_at(et, path)?;
                self.f.instructions().end().end();
                self.release_i32();
                self.release_i32();
            }
            SliceTy::Named(ti) => {
                if path.contains(&ti) {
                    let op = if self.key_eq { crate::work::NamedOp::KeyEq } else { crate::work::NamedOp::Eq };
                    if matches!(
                        self.work.named_bodies.borrow().get(&(op, ti)),
                        Some(crate::work::DisplayBuild::Failed)
                    ) {
                        return unsup("eq-helper-failed");
                    }
                    let idx = self.work.helper(Helper::NamedOp { op, ti });
                    self.f.instructions().call(idx);
                } else {
                    path.push(ti);
                    self.emit_named_eq(ti, path)?;
                    path.pop();
                }
            }
            SliceTy::Tuple(id) => {
                let fields = self.types.tuple_def(id).fields;
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                self.f.instructions().local_set(hb).local_set(ha);
                self.f.instructions().i32_const(1);
                for (pos, (fty, off)) in fields.into_iter().enumerate() {
                    self.f.instructions().if_(BlockType::Result(ValType::I32));
                    self.f.instructions().local_get(ha);
                    self.load_ty_slot(fty, off);
                    self.fw_field(SliceTy::Tuple(id), None, pos);
                    self.f.instructions().local_get(hb);
                    self.load_ty_slot(fty, off);
                    self.fw_field(SliceTy::Tuple(id), None, pos);
                    self.emit_val_eq_at(fty, path)?;
                    self.f.instructions().else_().i32_const(0).end();
                }
                self.release_i32();
                self.release_i32();
            }
            SliceTy::Map(kh, vh) => {
                let (kt, vt) = (self.types.el(kh), self.types.el(vh));
                let scan = self.keyed_find(kt)?;
                let (koff, voff, esz) = crate::collections::entry_layout(kt, vt);
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                let verdict = self.hold_i32()?;
                let cur = self.hold_i32()?;
                let end = self.hold_i32()?;
                let he = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.local_set(hb).local_set(ha);
                    i.local_get(ha).i32_load(len_memarg());
                    i.local_get(hb).i32_load(len_memarg());
                    i.i32_ne().if_(BlockType::Result(ValType::I32));
                    i.i32_const(0);
                    i.else_();
                    i.i32_const(1).local_set(verdict);
                    i.local_get(ha)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_set(cur);
                    i.local_get(cur).local_get(ha).i32_load(len_memarg()).i32_add().local_set(end);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
                    i.local_get(hb).i32_const(esz as i32).i32_const(koff as i32);
                    i.local_get(cur).i32_const(koff as i32).i32_add();
                }
                self.load_ty_slot_at(kt);
                {
                    let mut i = self.f.instructions();
                    i.call(scan).local_tee(he).i32_eqz().if_(BlockType::Empty);
                    i.i32_const(0).local_set(verdict);
                    i.br(2);
                    i.end();
                    i.local_get(cur).i32_const(voff as i32).i32_add();
                }
                self.load_ty_slot_at(vt);
                self.f.instructions().local_get(he).i32_const(voff as i32).i32_add();
                self.load_ty_slot_at(vt);
                self.emit_val_eq_at(vt, path)?;
                {
                    let mut i = self.f.instructions();
                    i.i32_eqz().if_(BlockType::Empty);
                    i.i32_const(0).local_set(verdict);
                    i.br(2);
                    i.end();
                    i.local_get(cur).i32_const(esz as i32).i32_add().local_set(cur);
                    i.br(0).end().end();
                    i.local_get(verdict);
                    i.end();
                }
                for _ in 0..6 {
                    self.release_i32();
                }
            }
            SliceTy::Set(h) => {
                let et = self.types.el(h);
                let scan = self.keyed_find(et)?;
                let stride = et.slot_size() as i32;
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                let verdict = self.hold_i32()?;
                let cur = self.hold_i32()?;
                let end = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.local_set(hb).local_set(ha);
                    i.local_get(ha).i32_load(len_memarg());
                    i.local_get(hb).i32_load(len_memarg());
                    i.i32_ne().if_(BlockType::Result(ValType::I32));
                    i.i32_const(0);
                    i.else_();
                    i.i32_const(1).local_set(verdict);
                    i.local_get(ha)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_set(cur);
                    i.local_get(cur).local_get(ha).i32_load(len_memarg()).i32_add().local_set(end);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
                    i.local_get(hb).i32_const(stride).i32_const(0);
                    i.local_get(cur);
                }
                self.load_ty_slot_at(et);
                {
                    let mut i = self.f.instructions();
                    i.call(scan).i32_eqz().if_(BlockType::Empty);
                    i.i32_const(0).local_set(verdict);
                    i.br(2);
                    i.end();
                    i.local_get(cur).i32_const(stride).i32_add().local_set(cur);
                    i.br(0).end().end();
                    i.local_get(verdict);
                    i.end();
                }
                for _ in 0..5 {
                    self.release_i32();
                }
            }
            other => return unsup(&format!("binop:eq-{other:?}")),
        }
        Ok(())
    }

    fn emit_list_eq(&mut self, h: ETy, path: &mut Vec<u32>) -> Result<(), EmitError> {
        let el = self.types.el(h);
        let stride = el.slot_size() as i32;
        let hb = self.hold_i32()?;
        let ha = self.hold_i32()?;
        let verdict = self.hold_i32()?;
        let end = self.hold_i32()?;
        let cur = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_set(hb).local_set(ha);
            i.local_get(ha).i32_load(len_memarg());
            i.local_get(hb).i32_load(len_memarg());
            i.i32_ne().if_(BlockType::Result(ValType::I32));
            i.i32_const(0);
            i.else_();
            i.i32_const(1).local_set(verdict);
            i.local_get(ha).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(cur);
            i.local_get(cur).local_get(ha).i32_load(len_memarg()).i32_add().local_set(end);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
            i.local_get(cur);
        }
        self.load_ty_slot_at(el);
        {
            let mut i = self.f.instructions();
            i.local_get(cur).local_get(ha).i32_sub().local_get(hb).i32_add();
        }
        self.load_ty_slot_at(el);
        self.emit_val_eq_at(el, path)?;
        {
            let mut i = self.f.instructions();
            i.i32_eqz().if_(BlockType::Empty);
            i.i32_const(0).local_set(verdict);
            i.br(2);
            i.end();
            i.local_get(cur).i32_const(stride).i32_add().local_set(cur);
            i.br(0);
            i.end();
            i.end();
            i.local_get(verdict);
            i.end();
        }
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn emit_named_eq(&mut self, ti: u32, path: &mut Vec<u32>) -> Result<(), EmitError> {
                enum Shape {
                    Record(Vec<(SliceTy, u32)>),
                    UnitVariant,
                    Variant(Vec<(u32, Vec<(SliceTy, u32)>)>),
                }
                let shape = match &self.types.def(ti) {
                    NamedDef::Record(r) => {
                        Shape::Record(r.fields.iter().map(|f| (f.ty, f.offset)).collect())
                    }
                    NamedDef::Variant(v) => {
                        if v.cases.iter().all(|c| c.fields.is_empty()) {
                            Shape::UnitVariant
                        } else {
                            Shape::Variant(
                                v.cases
                                    .iter()
                                    .map(|c| {
                                        (c.tag, c.fields.iter().map(|f| (f.ty, f.offset)).collect())
                                    })
                                    .collect(),
                            )
                        }
                    }
                    NamedDef::Excluded => return unsup("binop:eq-excluded"),
                };
                match shape {
                    Shape::UnitVariant => {
                        let m = slot_memarg(almide_layout::SUM_TAG);
                        let hb = self.hold_i32()?;
                        self.f.instructions().local_set(hb);
                        self.f.instructions().i32_load(m);
                        self.fw_tag(SliceTy::Named(ti));
                        self.f.instructions().local_get(hb).i32_load(m);
                        self.fw_tag(SliceTy::Named(ti));
                        self.f.instructions().i32_eq();
                        self.release_i32();
                    }
                    Shape::Variant(cases) => {
                        let hb = self.hold_i32()?;
                        let ha = self.hold_i32()?;
                        let m = slot_memarg(almide_layout::SUM_TAG);
                        self.f.instructions().local_set(hb).local_set(ha);
                        self.f.instructions().local_get(ha).i32_load(m);
                        self.fw_tag(SliceTy::Named(ti));
                        self.f.instructions().local_get(hb).i32_load(m);
                        self.fw_tag(SliceTy::Named(ti));
                        self.f.instructions().i32_ne();
                        self.f.instructions().if_(BlockType::Result(ValType::I32));
                        self.f.instructions().i32_const(0);
                        self.f.instructions().else_();
                        let payload: Vec<_> =
                            cases.iter().enumerate().filter(|(_, (_, fs))| !fs.is_empty()).collect();
                        for (case, (tag, fields)) in &payload {
                            self.f.instructions().local_get(ha).i32_load(m);
                            self.fw_tag(SliceTy::Named(ti));
                            self.f.instructions().i32_const(*tag as i32).i32_eq();
                            self.f.instructions().if_(BlockType::Result(ValType::I32));
                            self.f.instructions().i32_const(1);
                            for (pos, (fty, off)) in fields.iter().enumerate() {
                                self.f.instructions().if_(BlockType::Result(ValType::I32));
                                self.f.instructions().local_get(ha);
                                self.load_ty_slot(*fty, *off);
                                self.fw_field(SliceTy::Named(ti), Some(*case), pos);
                                self.f.instructions().local_get(hb);
                                self.load_ty_slot(*fty, *off);
                                self.emit_val_eq_at(*fty, path)?;
                                self.f.instructions().else_().i32_const(0).end();
                            }
                            self.f.instructions().else_();
                        }
                        self.f.instructions().i32_const(1);
                        for _ in &payload {
                            self.f.instructions().end();
                        }
                        self.f.instructions().end();
                        self.release_i32();
                        self.release_i32();
                    }
                    Shape::Record(fields) => {
                        let hb = self.hold_i32()?;
                        let ha = self.hold_i32()?;
                        self.f.instructions().local_set(hb).local_set(ha);
                        self.f.instructions().i32_const(1);
                        for (pos, (fty, off)) in fields.into_iter().enumerate() {
                            self.f.instructions().if_(BlockType::Result(ValType::I32));
                            self.f.instructions().local_get(ha);
                            self.load_ty_slot(fty, off);
                            self.fw_field(SliceTy::Named(ti), None, pos);
                            self.f.instructions().local_get(hb);
                            self.load_ty_slot(fty, off);
                            self.fw_field(SliceTy::Named(ti), None, pos);
                            self.emit_val_eq_at(fty, path)?;
                            self.f.instructions().else_().i32_const(0).end();
                        }
                        self.release_i32();
                        self.release_i32();
                    }
                }
        Ok(())
    }
}

impl Emitter<'_> {
    fn emit_option_eq(&mut self, h: ETy, path: &mut Vec<u32>) -> Result<(), EmitError> {
                let et = self.types.el(h);
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                self.f.instructions().local_set(hb).local_set(ha);
                self.f.instructions().local_get(ha).i32_eqz();
                self.f.instructions().local_get(hb).i32_eqz();
                self.f.instructions().i32_ne().if_(BlockType::Result(ValType::I32));
                self.f.instructions().i32_const(0);
                self.f.instructions().else_();
                self.f.instructions().local_get(ha).i32_eqz();
                self.f.instructions().if_(BlockType::Result(ValType::I32));
                self.f.instructions().i32_const(1);
                self.f.instructions().else_();
                self.f.instructions().local_get(ha);
                self.load_opt_slot(et);
                self.f.instructions().local_get(hb);
                self.load_opt_slot(et);
                self.emit_val_eq_at(et, path)?;
                self.f.instructions().end().end();
                self.release_i32();
                self.release_i32();
        Ok(())
    }
}

impl Emitter<'_> {
    fn lower_order_cmp(&mut self, op: BinOp, left: &IrExpr, right: &IrExpr) -> Result<SliceTy, EmitError> {
        let unsigned = crate::binop::is_uint64(&left.ty) || crate::binop::is_uint64(&right.ty);
        let lt = self.lower(left, None)?;
        self.lower(right, Some(lt))?;
        match lt {
            INT | BOOL => self.emit_order_int_bool(lt, op, unsigned),
            FLOAT | STR => self.emit_order_float_str(lt, op),
            other => {
                self.emit_val_cmp(other)?;
                self.emit_sign_order(op);
            }
        }
        Ok(BOOL)
    }

    fn emit_sign_order(&mut self, op: BinOp) {
        use BinOp::*;
        let mut i = self.f.instructions();
        i.i32_const(0);
        match op {
            Lt => i.i32_lt_s(),
            Gt => i.i32_gt_s(),
            Lte => i.i32_le_s(),
            _ => i.i32_ge_s(),
        };
    }

    fn emit_order_int_bool(&mut self, lt: SliceTy, op: BinOp, unsigned: bool) {
        use BinOp::*;
        let mut i = self.f.instructions();
        match (lt, op, unsigned) {
            (INT, Lt, true) => i.i64_lt_u(),
            (INT, Gt, true) => i.i64_gt_u(),
            (INT, Lte, true) => i.i64_le_u(),
            (INT, Gte, true) => i.i64_ge_u(),
            (INT, Lt, _) => i.i64_lt_s(),
            (INT, Gt, _) => i.i64_gt_s(),
            (INT, Lte, _) => i.i64_le_s(),
            (INT, Gte, _) => i.i64_ge_s(),
            (_, Lt, _) => i.i32_lt_u(),
            (_, Gt, _) => i.i32_gt_u(),
            (_, Lte, _) => i.i32_le_u(),
            (_, _, _) => i.i32_ge_u(),
        };
    }

    fn emit_order_float_str(&mut self, lt: SliceTy, op: BinOp) {
        use BinOp::*;
        let mut i = self.f.instructions();
        if lt == STR {
            i.call(F_STR_CMP).i32_const(0);
            match op {
                Lt => i.i32_lt_s(),
                Gt => i.i32_gt_s(),
                Lte => i.i32_le_s(),
                _ => i.i32_ge_s(),
            };
            return;
        }
        match op {
            Lt => i.f64_lt(),
            Gt => i.f64_gt(),
            Lte => i.f64_le(),
            _ => i.f64_ge(),
        };
    }
}
