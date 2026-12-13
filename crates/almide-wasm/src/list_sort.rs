use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn push_float_order_key(i: &mut wasm_encoder::InstructionSink<'_>, l: u32) {
    i.i64_const(0x7FF8_0000_0000_0000);
    i.local_get(l);
    i.local_get(l).i64_const(63).i64_shr_s().i64_const(1).i64_shr_u();
    i.i64_xor();
    i.local_get(l).i64_const(0x7FFF_FFFF_FFFF_FFFF).i64_and();
    i.i64_const(0x7FF0_0000_0000_0000).i64_gt_s();
    i.select();
}

enum NamedCmpShape {
    Record(Vec<(SliceTy, u32)>),
    Variant(Vec<(u32, Vec<(SliceTy, u32)>)>),
}

impl Emitter<'_> {
    pub(crate) fn emit_val_cmp(&mut self, t: SliceTy) -> Result<(), EmitError> {
        if self.hold_i32_depth + self.cmp_hold_need(t) <= crate::emitter::HOLD_I32_POOL {
            return self.emit_val_cmp_level(t);
        }
        use crate::work::NamedOp;
        let ti = self.types.intern(t).index() as u32;
        if matches!(self.work.named_bodies.borrow().get(&(NamedOp::CmpTy, ti)), Some(crate::work::DisplayBuild::Failed)) {
            return unsup("cmp-helper-failed");
        }
        let idx = self.work.helper(Helper::NamedOp { op: NamedOp::CmpTy, ti });
        self.f.instructions().call(idx);
        Ok(())
    }

    fn emit_result_cmp(&mut self, o: ETy, er: ETy) -> Result<(), EmitError> {
        let (ot, et) = (self.types.el(o), self.types.el(er));
        let hb = self.hold_i32()?;
        let ha = self.hold_i32()?;
        let tag = slot_memarg(almide_layout::SUM_TAG);
        {
            let mut i = self.f.instructions();
            i.local_set(hb).local_set(ha);
            i.local_get(ha).i32_load(tag).local_get(hb).i32_load(tag).i32_ne();
            i.if_(BlockType::Result(ValType::I32));
            i.i32_const(-1).i32_const(1);
            i.local_get(ha).i32_load(tag).local_get(hb).i32_load(tag).i32_lt_u().select();
            i.else_();
            i.local_get(ha).i32_load(tag).i32_eqz().if_(BlockType::Result(ValType::I32));
        }
        for (side, ty) in [(0, ot), (1, et)] {
            if side == 1 {
                self.f.instructions().else_();
            }
            self.f.instructions().local_get(ha);
            self.load_ty_slot(ty, almide_layout::SUM_FIELD);
            self.f.instructions().local_get(hb);
            self.load_ty_slot(ty, almide_layout::SUM_FIELD);
            self.emit_val_cmp(ty)?;
        }
        self.f.instructions().end().end();
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    fn cmp_hold_need(&self, t: SliceTy) -> u32 {
        match t {
            BOOL => 2,
            SliceTy::Tuple(ti) => {
                3 + self.types.tuple_def(ti).fields.iter().map(|(f, _)| self.cmp_hold_need(*f)).max().unwrap_or(0)
            }
            SliceTy::List(h) => 5 + self.cmp_hold_need(self.types.el(h)),
            SliceTy::Option(h) => 2 + self.cmp_hold_need(self.types.el(h)),
            SliceTy::Result(o, e) => {
                2 + self.cmp_hold_need(self.types.el(o)).max(self.cmp_hold_need(self.types.el(e)))
            }
            _ => 0,
        }
    }

    pub(crate) fn emit_val_cmp_level(&mut self, t: SliceTy) -> Result<(), EmitError> {
        match t {
            INT | FLOAT => {
                let hb = self.hold_i64()?;
                let ha = self.hold_i64()?;
                {
                    let mut i = self.f.instructions();
                    if t == FLOAT {
                        i.i64_reinterpret_f64().local_set(hb);
                        i.i64_reinterpret_f64().local_set(ha);
                        for l in [ha, hb] {
                            push_float_order_key(&mut i, l);
                            i.local_set(l);
                        }
                    } else {
                        i.local_set(hb).local_set(ha);
                    }
                    i.local_get(ha).local_get(hb).i64_lt_s().if_(BlockType::Result(ValType::I32));
                    i.i32_const(-1);
                    i.else_();
                    i.local_get(ha).local_get(hb).i64_gt_s();
                    i.end();
                }
                self.release_i64();
                self.release_i64();
            }
            BOOL => {
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_set(hb).local_set(ha);
                i.local_get(ha).local_get(hb).i32_lt_u().if_(BlockType::Result(ValType::I32));
                i.i32_const(-1);
                i.else_();
                i.local_get(ha).local_get(hb).i32_gt_u();
                i.end();
                let _ = i;
                self.release_i32();
                self.release_i32();
            }
            STR | SliceTy::Scalar(Scalar::Bytes) => {
                self.f.instructions().call(F_STR_CMP);
            }
            SliceTy::Unit => {
                self.f.instructions().drop();
                self.f.instructions().drop();
                self.f.instructions().i32_const(0);
            }
            SliceTy::Result(o, er) => self.emit_result_cmp(o, er)?,
            SliceTy::Tuple(ti) => {
                let fields = self.types.tuple_def(ti).fields;
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                let hc = self.hold_i32()?;
                self.f.instructions().local_set(hb).local_set(ha);
                for (n, (fty, off)) in fields.iter().enumerate() {
                    self.f.instructions().local_get(ha);
                    self.load_ty_slot(*fty, *off);
                    self.f.instructions().local_get(hb);
                    self.load_ty_slot(*fty, *off);
                    self.emit_val_cmp(*fty)?;
                    let mut i = self.f.instructions();
                    i.local_tee(hc);
                    if n + 1 < fields.len() {
                        i.i32_eqz().if_(BlockType::Result(ValType::I32));
                    }
                }
                let mut i = self.f.instructions();
                for _ in 0..fields.len().saturating_sub(1) {
                    i.else_();
                    i.local_get(hc);
                    i.end();
                }
                if fields.is_empty() {
                    i.i32_const(0);
                }
                let _ = i;
                self.release_i32();
                self.release_i32();
                self.release_i32();
            }
            SliceTy::List(h) => {
                let el = self.types.el(h);
                let stride = el.slot_size() as i32;
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                let hc = self.hold_i32()?;
                let hk = self.hold_i32()?;
                let hn = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.local_set(hb).local_set(ha);
                    i.i32_const(0).local_set(hc);
                    i.local_get(ha).i32_load(len_memarg());
                    i.local_get(hb).i32_load(len_memarg());
                    i.local_get(ha)
                        .i32_load(len_memarg())
                        .local_get(hb)
                        .i32_load(len_memarg())
                        .i32_lt_u();
                    i.select().local_set(hn);
                    i.i32_const(0).local_set(hk);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(hk).local_get(hn).i32_ge_u().br_if(1);
                    i.local_get(ha)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_get(hk)
                        .i32_add();
                }
                self.load_ty_slot_at(el);
                self.f
                    .instructions()
                    .local_get(hb)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .local_get(hk)
                    .i32_add();
                self.load_ty_slot_at(el);
                self.emit_val_cmp(el)?;
                {
                    let mut i = self.f.instructions();
                    i.local_tee(hc).i32_const(0).i32_ne().br_if(1);
                    i.local_get(hk).i32_const(stride).i32_add().local_set(hk);
                    i.br(0).end().end();
                    i.local_get(hc).i32_eqz().if_(BlockType::Result(ValType::I32));
                    i.local_get(ha)
                        .i32_load(len_memarg())
                        .local_get(hb)
                        .i32_load(len_memarg())
                        .i32_lt_u()
                        .if_(BlockType::Result(ValType::I32));
                    i.i32_const(-1);
                    i.else_();
                    i.local_get(ha)
                        .i32_load(len_memarg())
                        .local_get(hb)
                        .i32_load(len_memarg())
                        .i32_gt_u();
                    i.end();
                    i.else_();
                    i.local_get(hc);
                    i.end();
                }
                for _ in 0..5 {
                    self.release_i32();
                }
            }
            SliceTy::Option(h) => {
                let et = self.types.el(h);
                let hb = self.hold_i32()?;
                let ha = self.hold_i32()?;
                {
                    let mut i = self.f.instructions();
                    i.local_set(hb).local_set(ha);
                    i.local_get(ha).i32_eqz().if_(BlockType::Result(ValType::I32));
                    i.i32_const(0).i32_const(-1).local_get(hb).i32_eqz().select();
                    i.else_();
                    i.local_get(hb).i32_eqz().if_(BlockType::Result(ValType::I32));
                    i.i32_const(1);
                    i.else_();
                    i.local_get(ha);
                }
                self.load_ty_slot(et, almide_layout::OPTION_FIELD);
                self.f.instructions().local_get(hb);
                self.load_ty_slot(et, almide_layout::OPTION_FIELD);
                self.emit_val_cmp(et)?;
                self.f.instructions().end().end();
                self.release_i32();
                self.release_i32();
            }
            SliceTy::Named(ti) => {
                if matches!(
                    self.work.named_bodies.borrow().get(&(crate::work::NamedOp::Cmp, ti)),
                    Some(crate::work::DisplayBuild::Failed)
                ) {
                    return unsup("cmp-helper-failed");
                }
                let idx = self.work.helper(Helper::NamedOp { op: crate::work::NamedOp::Cmp, ti });
                self.f.instructions().call(idx);
            }
            other => return unsup(&format!("list-cmp-elem:{other:?}")),
        }
        Ok(())
    }

    pub(crate) fn emit_named_cmp(&mut self, ti: u32) -> Result<(), EmitError> {
        let def = match &self.types.def(ti) {
            crate::types_table::NamedDef::Record(r) => {
                NamedCmpShape::Record(r.fields.iter().map(|f| (f.ty, f.offset)).collect())
            }
            crate::types_table::NamedDef::Variant(v) => NamedCmpShape::Variant(
                v.cases.iter().map(|c| (c.tag, c.fields.iter().map(|f| (f.ty, f.offset)).collect())).collect(),
            ),
            crate::types_table::NamedDef::Excluded => return unsup("cmp-named-excluded"),
        };
        match def {
            NamedCmpShape::Record(fields) => self.emit_field_chain_cmp(&fields),
            NamedCmpShape::Variant(cases) => self.emit_variant_cmp(&cases),
        }
    }

    fn emit_field_chain_cmp(&mut self, fields: &[(SliceTy, u32)]) -> Result<(), EmitError> {
        let hb = self.hold_i32()?;
        let ha = self.hold_i32()?;
        let hc = self.hold_i32()?;
        self.f.instructions().local_set(hb).local_set(ha);
        for (n, (fty, off)) in fields.iter().enumerate() {
            self.f.instructions().local_get(ha);
            self.load_ty_slot(*fty, *off);
            self.f.instructions().local_get(hb);
            self.load_ty_slot(*fty, *off);
            self.emit_val_cmp(*fty)?;
            let mut i = self.f.instructions();
            i.local_tee(hc);
            if n + 1 < fields.len() {
                i.i32_eqz().if_(BlockType::Result(ValType::I32));
            }
        }
        let mut i = self.f.instructions();
        for _ in 0..fields.len().saturating_sub(1) {
            i.else_();
            i.local_get(hc);
            i.end();
        }
        if fields.is_empty() {
            i.i32_const(0);
        }
        let _ = i;
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    fn emit_variant_cmp(&mut self, cases: &[(u32, Vec<(SliceTy, u32)>)]) -> Result<(), EmitError> {
        let m = slot_memarg(almide_layout::SUM_TAG);
        let hb = self.hold_i32()?;
        let ha = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_set(hb).local_set(ha);
            i.local_get(ha).i32_load(m).local_get(hb).i32_load(m).i32_ne();
            i.if_(BlockType::Result(ValType::I32));
            i.i32_const(-1);
            i.i32_const(1);
            i.local_get(ha).i32_load(m).local_get(hb).i32_load(m).i32_lt_u();
            i.select();
            i.else_();
        }
        let payload: Vec<&(u32, Vec<(SliceTy, u32)>)> = cases.iter().filter(|(_, fs)| !fs.is_empty()).collect();
        let arms = payload.len();
        for (tag, fields) in &payload {
            self.f.instructions().local_get(ha).i32_load(m).i32_const(*tag as i32).i32_eq();
            self.f.instructions().if_(BlockType::Result(ValType::I32));
            self.f.instructions().local_get(ha).local_get(hb);
            self.emit_field_chain_cmp(fields)?;
            self.f.instructions().else_();
        }
        self.f.instructions().i32_const(0);
        for _ in 0..arms {
            self.f.instructions().end();
        }
        self.f.instructions().end();
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn emit_merge_sort(&mut self, elem: SliceTy) -> Result<(), EmitError> {
        let stride = elem.slot_size() as i32;
        let ha = self.hold_i32()?;
        let hb2 = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hlo = self.hold_i32()?;
        let hmid = self.hold_i32()?;
        let hhi = self.hold_i32()?;
        let hi_ = self.hold_i32()?;
        let hj = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let hsrc = self.scr_i32_local;
        let htmp = self.tmp_i32_local;
        {
            let mut i = self.f.instructions();
            i.local_set(ha);
            i.local_get(ha).i32_load(len_memarg()).i32_const(stride).i32_div_u().local_set(hn);
            i.local_get(hn).i32_const(stride).i32_mul().call(F_ALLOC).local_set(hb2);
            i.i32_const(1).local_set(hw);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hw).local_get(hn).i32_ge_u().br_if(1);
            i.i32_const(0).local_set(hlo);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hlo).local_get(hn).i32_ge_u().br_if(1);
            i.local_get(hlo).local_get(hw).i32_add().local_set(hmid);
            i.local_get(hn)
                .local_get(hmid)
                .local_get(hmid)
                .local_get(hn)
                .i32_gt_u()
                .select()
                .local_set(hmid);
            i.local_get(hlo).local_get(hw).i32_const(1).i32_shl().i32_add().local_set(hhi);
            i.local_get(hn)
                .local_get(hhi)
                .local_get(hhi)
                .local_get(hn)
                .i32_gt_u()
                .select()
                .local_set(hhi);
            i.local_get(hlo).local_set(hi_);
            i.local_get(hmid).local_set(hj);
            i.local_get(hlo).local_set(hk);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hk).local_get(hhi).i32_ge_u().br_if(1);
            i.local_get(hj).local_get(hhi).i32_ge_u();
            i.if_(BlockType::Result(ValType::I32));
            i.i32_const(1);
            i.else_();
            i.local_get(hi_).local_get(hmid).i32_ge_u();
            i.if_(BlockType::Result(ValType::I32));
            i.i32_const(0);
            i.else_();
        }
        self.emit_le_flag(elem, ha, hi_, hj)?;
        {
            let mut i = self.f.instructions();
            i.end();
            i.end();
            i.if_(BlockType::Result(ValType::I32));
            i.local_get(hi_);
            i.local_get(hi_).i32_const(1).i32_add().local_set(hi_);
            i.else_();
            i.local_get(hj);
            i.local_get(hj).i32_const(1).i32_add().local_set(hj);
            i.end();
            i.local_set(hsrc);
            i.local_get(hb2).local_get(hk).i32_const(stride).i32_mul().i32_add();
            i.local_get(ha).local_get(hsrc).i32_const(stride).i32_mul().i32_add();
            if stride == 8 {
                i.i64_load(slot_memarg(0)).i64_store(slot_memarg(0));
            } else {
                i.i32_load(slot_memarg(0)).i32_store(slot_memarg(0));
            }
            i.local_get(hk).i32_const(1).i32_add().local_set(hk);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hlo).local_get(hw).i32_const(1).i32_shl().i32_add().local_set(hlo);
            i.br(0);
            i.end();
            i.end();
            i.local_get(ha).local_set(htmp);
            i.local_get(hb2).local_set(ha);
            i.local_get(htmp).local_set(hb2);
            i.local_get(hw).i32_const(1).i32_shl().local_set(hw);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hb2).call(F_FREE);
            i.local_get(ha);
        }
        for _ in 0..10 {
            self.release_i32();
        }
        Ok(())
    }

    pub(crate) fn emit_merge_sort_by(
        &mut self,
        k: SliceTy,
        elem: SliceTy,
        hka: u32,
        hva: u32,
        hn: u32,
    ) -> Result<(), EmitError> {
        let (kstride, vstride) = (k.slot_size() as i32, elem.slot_size() as i32);
        let key_release = if self.elem_is_handle(k) {
            self.dec_fn_of(SliceTy::List(self.types.intern(k)))
        } else {
            F_FREE
        };
        let hkb = self.hold_i32()?;
        let hvb = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hlo = self.hold_i32()?;
        let hmid = self.hold_i32()?;
        let hhi = self.hold_i32()?;
        let hi_ = self.hold_i32()?;
        let hj = self.hold_i32()?;
        let hk_ = self.hold_i32()?;
        let hsrc = self.scr_i32_local;
        let htmp = self.tmp_i32_local;
        {
            let mut i = self.f.instructions();
            i.local_get(hn).i32_const(kstride).i32_mul().call(F_ALLOC).local_set(hkb);
            i.local_get(hn).i32_const(vstride).i32_mul().call(F_ALLOC).local_set(hvb);
            i.i32_const(1).local_set(hw);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hw).local_get(hn).i32_ge_u().br_if(1);
            i.i32_const(0).local_set(hlo);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hlo).local_get(hn).i32_ge_u().br_if(1);
            i.local_get(hlo).local_get(hw).i32_add().local_set(hmid);
            i.local_get(hn)
                .local_get(hmid)
                .local_get(hmid)
                .local_get(hn)
                .i32_gt_u()
                .select()
                .local_set(hmid);
            i.local_get(hlo).local_get(hw).i32_const(1).i32_shl().i32_add().local_set(hhi);
            i.local_get(hn)
                .local_get(hhi)
                .local_get(hhi)
                .local_get(hn)
                .i32_gt_u()
                .select()
                .local_set(hhi);
            i.local_get(hlo).local_set(hi_);
            i.local_get(hmid).local_set(hj);
            i.local_get(hlo).local_set(hk_);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hk_).local_get(hhi).i32_ge_u().br_if(1);
            i.local_get(hj).local_get(hhi).i32_ge_u();
            i.if_(BlockType::Result(ValType::I32));
            i.i32_const(1);
            i.else_();
            i.local_get(hi_).local_get(hmid).i32_ge_u();
            i.if_(BlockType::Result(ValType::I32));
            i.i32_const(0);
            i.else_();
        }
        self.emit_le_flag(k, hka, hi_, hj)?;
        {
            let mut i = self.f.instructions();
            i.end();
            i.end();
            i.if_(BlockType::Result(ValType::I32));
            i.local_get(hi_);
            i.local_get(hi_).i32_const(1).i32_add().local_set(hi_);
            i.else_();
            i.local_get(hj);
            i.local_get(hj).i32_const(1).i32_add().local_set(hj);
            i.end();
            i.local_set(hsrc);
            for (dst, src, stride) in [(hkb, hka, kstride), (hvb, hva, vstride)] {
                i.local_get(dst).local_get(hk_).i32_const(stride).i32_mul().i32_add();
                i.local_get(src).local_get(hsrc).i32_const(stride).i32_mul().i32_add();
                if stride == 8 {
                    i.i64_load(slot_memarg(0)).i64_store(slot_memarg(0));
                } else {
                    i.i32_load(slot_memarg(0)).i32_store(slot_memarg(0));
                }
            }
            i.local_get(hk_).i32_const(1).i32_add().local_set(hk_);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hlo).local_get(hw).i32_const(1).i32_shl().i32_add().local_set(hlo);
            i.br(0);
            i.end();
            i.end();
            for (a, b) in [(hka, hkb), (hva, hvb)] {
                i.local_get(a).local_set(htmp);
                i.local_get(b).local_set(a);
                i.local_get(htmp).local_set(b);
            }
            i.local_get(hw).i32_const(1).i32_shl().local_set(hw);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hka).call(key_release);
            i.local_get(hkb).call(F_FREE);
            i.local_get(hvb).call(F_FREE);
            i.local_get(hva);
        }
        if key_release != F_FREE {
            self.arm_temp_released();
        }
        for _ in 0..9 {
            self.release_i32();
        }
        Ok(())
    }

    pub(crate) fn emit_le_flag(&mut self, elem: SliceTy, ha: u32, hi_: u32, hj: u32) -> Result<(), EmitError> {
        let stride = elem.slot_size() as i32;
        let mut i = self.f.instructions();
        let addr = |i: &mut wasm_encoder::InstructionSink<'_>, idx: u32| {
            i.local_get(ha).local_get(idx).i32_const(stride).i32_mul().i32_add();
        };
        match elem {
            FLOAT => {
                let t = self.scr_i64_local;
                for idx in [hi_, hj] {
                    addr(&mut i, idx);
                    i.i64_load(slot_memarg(0)).local_set(t);
                    push_float_order_key(&mut i, t);
                }
                i.i64_le_s();
            }
            INT => {
                addr(&mut i, hi_);
                i.i64_load(slot_memarg(0));
                addr(&mut i, hj);
                i.i64_load(slot_memarg(0));
                i.i64_le_s();
            }
            BOOL => {
                addr(&mut i, hi_);
                i.i32_load(slot_memarg(0));
                addr(&mut i, hj);
                i.i32_load(slot_memarg(0));
                i.i32_le_u();
            }
            STR => {
                addr(&mut i, hi_);
                i.i32_load(slot_memarg(0));
                addr(&mut i, hj);
                i.i32_load(slot_memarg(0));
                i.call(F_STR_CMP).i32_const(0).i32_le_s();
            }
            _ => {
                addr(&mut i, hi_);
                i.i32_load(slot_memarg(0));
                addr(&mut i, hj);
                i.i32_load(slot_memarg(0));
                let _ = i;
                self.emit_val_cmp(elem)?;
                self.f.instructions().i32_const(0).i32_le_s();
            }
        }
        Ok(())
    }

}
