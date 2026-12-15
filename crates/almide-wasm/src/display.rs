use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::types_table::NamedDef;
use crate::*;

include!("display_map.rs");
include!("display_depth.rs");

impl Emitter<'_> {
    fn append_lit(&mut self, text: &str) {
        let base = self.pool.intern(text);
        self.f
            .instructions()
            .local_get(self.cursor_local)
            .i32_const((base + almide_layout::PAYLOAD) as i32)
            .i32_const(text.len() as i32)
            .call(F_APPEND_COPY)
            .local_set(self.cursor_local);
    }

    pub(crate) fn emit_display_value(
        &mut self,
        got: SliceTy,
        nested: bool,
        ir: Option<&Ty>,
    ) -> Result<(), EmitError> {
        let src = self.display_src.take();
        if let Some(i) = self.declared_repr_fn(ir) {
            return self.emit_declared_repr(i, src);
        }
        self.emit_display_at(got, nested, ir, &mut Vec::new())
    }

    pub(crate) fn emit_float_display(&mut self, key: &str) -> Result<(), EmitError> {
        let Some(i) = self.resolve_qualified(key) else {
            return unsup("interp-part:Float-unlinked");
        };
        let info = &self.table.infos[i];
        if info.refuse.is_some() || info.ret != Some(STR) {
            return unsup("interp-part:Float-impl");
        }
        let idx = info.wasm_index;
        self.calls.insert(i);
        self.witness_discard();
        self.f
            .instructions()
            .call(idx)
            .local_set(self.tmp_i32_local);
        self.f
            .instructions()
            .local_get(self.cursor_local)
            .local_get(self.tmp_i32_local)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(self.tmp_i32_local)
            .i32_load(len_memarg())
            .call(F_APPEND_COPY)
            .local_set(self.cursor_local);
        let dec = self.dec_fn_of(STR);
        self.f.instructions().local_get(self.tmp_i32_local).call(dec);
        Ok(())
    }

    fn emit_int_display(&mut self, unsigned: bool) {
        let (cur, x) = (self.cursor_local, self.scr_i64_local);
        let mut i = self.f.instructions();
        i.local_set(x);
        if unsigned {
            i.local_get(x).i64_const(0).i64_lt_s().if_(BlockType::Empty);
            i.local_get(cur).local_get(x).i64_const(10).i64_div_u().call(F_APPEND_I64).local_set(cur);
            i.local_get(x).i64_const(10).i64_rem_u().local_set(x);
            i.end();
        }
        i.local_get(cur).local_get(x).call(F_APPEND_I64).local_set(cur);
    }

    fn emit_display_level(
        &mut self,
        got: SliceTy,
        nested: bool,
        ir: Option<&Ty>,
        path: &mut Vec<u32>,
    ) -> Result<(), EmitError> {
        match got {
            INT => self.emit_int_display(matches!(ir, Some(Ty::UInt64))),
            BOOL => {
                self.f.instructions().local_set(self.tmp_i32_local);
                self.f
                    .instructions()
                    .local_get(self.cursor_local)
                    .local_get(self.tmp_i32_local)
                    .call(F_APPEND_BOOL)
                    .local_set(self.cursor_local);
            }
            FLOAT => {
                if matches!(ir, Some(Ty::Float32)) {
                    self.emit_float_display("float32.to_string_compound")?;
                } else {
                    self.emit_float_display("float.to_string_compound")?;
                }
            }
            STR => {
                if nested {
                    let frags = self.json_frags();
                    let q = self.work.helper(Helper::ReprQuote { frags });
                    self.f.instructions().local_set(self.tmp_i32_local);
                    self.f
                        .instructions()
                        .local_get(self.cursor_local)
                        .local_get(self.tmp_i32_local)
                        .call(q)
                        .local_set(self.cursor_local);
                } else {
                    self.f.instructions().local_set(self.tmp_i32_local);
                    self.f
                        .instructions()
                        .local_get(self.cursor_local)
                        .local_get(self.tmp_i32_local)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_get(self.tmp_i32_local)
                        .i32_load(len_memarg())
                        .call(F_APPEND_COPY)
                        .local_set(self.cursor_local);
                }
            }
            SliceTy::Option(h) => {
                let et = self.types.el(h);
                let ho = self.hold_i32()?;
                self.f.instructions().local_set(ho);
                self.f.instructions().local_get(ho).i32_eqz().if_(BlockType::Empty);
                self.append_lit("none");
                self.f.instructions().else_();
                self.append_lit("some(");
                self.f.instructions().local_get(ho);
                self.load_opt_slot(et);
                self.disp_last(")", |em| em.emit_display_at(et, true, ir_arg(ir, 0), path))?;
                self.append_lit(")");
                self.f.instructions().end();
                self.release_i32();
            }
            SliceTy::Result(o, e) => {
                let (ot, et) = (self.types.el(o), self.types.el(e));
                let hr = self.hold_i32()?;
                self.f.instructions().local_set(hr);
                self.f
                    .instructions()
                    .local_get(hr)
                    .i32_load(slot_memarg(almide_layout::SUM_TAG))
                    .i32_eqz()
                    .if_(BlockType::Empty);
                self.fw_res_tag_back(3);
                self.append_lit("ok(");
                self.f.instructions().local_get(hr);
                self.load_res_slot(ot);
                self.disp_last(")", |em| em.emit_display_at(ot, true, ir_arg(ir, 0), path))?;
                self.append_lit(")");
                self.f.instructions().else_();
                self.append_lit("err(");
                self.f.instructions().local_get(hr);
                self.load_res_slot(et);
                self.disp_last(")", |em| em.emit_display_at(et, true, ir_arg(ir, 1), path))?;
                self.append_lit(")");
                self.f.instructions().end();
                self.release_i32();
            }
            SliceTy::List(h) => {
                let el = self.types.el(h);
                let stride = el.slot_size() as i32;
                let hb = self.hold_i32()?;
                let end = self.hold_i32()?;
                let cur = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                self.append_lit("[");
                {
                    let mut i = self.f.instructions();
                    i.local_get(hb)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_set(cur);
                    i.local_get(cur)
                        .local_get(hb)
                        .i32_load(len_memarg())
                        .i32_add()
                        .local_set(end);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
                    i.local_get(cur)
                        .local_get(hb)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .i32_ne()
                        .if_(BlockType::Empty);
                }
                self.append_lit(", ");
                self.f.instructions().end();
                self.f.instructions().local_get(cur);
                self.load_ty_slot_at(el);
                self.disp_off(|em| em.emit_display_at(el, true, ir_arg(ir, 0), path))?;
                {
                    let mut i = self.f.instructions();
                    i.local_get(cur).i32_const(stride).i32_add().local_set(cur);
                    i.br(0);
                    i.end();
                    i.end();
                }
                self.append_lit("]");
                self.release_i32();
                self.release_i32();
                self.release_i32();
            }
            SliceTy::Tuple(id) => {
                let fields = self.types.tuple_def(id).fields;
                let hb = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                self.append_lit("(");
                let n = fields.len();
                for (k, (fty, off)) in fields.into_iter().enumerate() {
                    if k > 0 {
                        self.append_lit(", ");
                    }
                    self.f.instructions().local_get(hb);
                    self.load_ty_slot(fty, off);
                    self.fw_field(SliceTy::Tuple(id), None, k);
                    self.disp_part((k + 1 == n).then_some(")"), |em| em.emit_display_at(fty, true, ir_arg(ir, k), path))?;
                }
                self.append_lit(")");
                self.release_i32();
            }
            SliceTy::Named(ti) => {
                if path.contains(&ti) || self.display_outlines(ti, path) {
                    let irk = self.work.display_ir_key(ir);
                    if matches!(
                        self.work.display_bodies.borrow().get(&(ti, irk)),
                        Some(crate::work::DisplayBuild::Failed)
                    ) {
                        return unsup("display-helper-failed");
                    }
                    let idx = self.work.helper(Helper::DisplayNamed { ti, irk });
                    self.emit_display_call(ti, idx)?;
                } else {
                    path.push(ti);
                    self.emit_display_named(ti, ir, path)?;
                    path.pop();
                }
            }
            SliceTy::Set(h) => {
                self.append_lit("set.from_list(");
                self.disp_off(|em| em.emit_display_at(SliceTy::List(h), nested, ir, path))?;
                self.append_lit(")");
            }
            SliceTy::Map(kh, vh) => self.disp_off(|em| em.emit_display_map(kh, vh, ir, path))?,
            SliceTy::Value => {
                let Some(fi) = self.resolve_qualified("float.to_string") else {
                    return unsup("interp-part:Value-float-unlinked");
                };
                let info = &self.table.infos[fi];
                if info.refuse.is_some() || info.ret != Some(STR) {
                    return unsup("interp-part:Value-float-impl");
                }
                let float_idx = info.wasm_index;
                self.calls.insert(fi);
                let frags = self.json_frags();
                let ctrl = self.json_ctrl_frags();
                let _ = self.work.helper(Helper::JsonQuote { frags, ctrl });
                let vj = self.work.helper(Helper::JsonValue { float_to_string: float_idx, frags });
                let hv = self.hold_i32()?;
                self.f.instructions().local_set(hv);
                self.f
                    .instructions()
                    .local_get(self.cursor_local)
                    .local_get(hv)
                    .call(vj)
                    .local_set(self.cursor_local);
                self.release_i32();
            }
            SliceTy::Unit => {
                self.f.instructions().drop();
                self.append_lit("()");
            }
            SliceTy::Scalar(Scalar::Bytes) => {
                let hb = self.hold_i32()?;
                let end = self.hold_i32()?;
                let cur = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                self.append_lit("[");
                {
                    let mut i = self.f.instructions();
                    i.local_get(hb)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_set(cur);
                    i.local_get(cur)
                        .local_get(hb)
                        .i32_load(len_memarg())
                        .i32_add()
                        .local_set(end);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
                    i.local_get(cur)
                        .local_get(hb)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .i32_ne()
                        .if_(BlockType::Empty);
                }
                self.append_lit(", ");
                self.f.instructions().end();
                self.f
                    .instructions()
                    .local_get(cur)
                    .i32_load8_u(wasm_encoder::MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None })
                    .i64_extend_i32_u();
                self.emit_int_display(false);
                {
                    let mut i = self.f.instructions();
                    i.local_get(cur).i32_const(1).i32_add().local_set(cur);
                    i.br(0);
                    i.end();
                    i.end();
                }
                self.append_lit("]");
                self.release_i32();
                self.release_i32();
                self.release_i32();
            }
            other => return unsup(&format!("interp-part:{other:?}")),
        }
        Ok(())
    }

    pub(crate) fn emit_display_named(
        &mut self,
        ti: u32,
        ir: Option<&Ty>,
        path: &mut Vec<u32>,
    ) -> Result<(), EmitError> {
        let name = self.types.name_of(ti);
        match self.types.def(ti) {
            NamedDef::Record(def) => {
                let hb = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                let mut fields: Vec<_> = def.fields.clone();
                let layout_order: Vec<u32> = def.fields.iter().map(|f| f.offset).collect();
                if name.is_empty() {
                    self.append_lit("{ ");
                    fields.sort_by(|a, b| a.name.cmp(&b.name));
                } else {
                    self.append_lit(&format!("{} {{ ", almide_ir::declared_type_name(&name)));
                }
                let n = fields.len();
                for (k, fi) in fields.iter().enumerate() {
                    if k > 0 {
                        self.append_lit(", ");
                    }
                    self.append_lit(&format!("{}: ", fi.name));
                    self.f.instructions().local_get(hb);
                    self.load_ty_slot(fi.ty, fi.offset);
                    if let Some(pos) = layout_order.iter().position(|&o| o == fi.offset) {
                        self.fw_field(SliceTy::Named(ti), None, pos);
                    }
                    let inst = self.types.instance_field_ir(ir, 0, &fi.name);
                    let fir = inst.as_ref().or(fi.ir.as_ref()).or_else(|| record_field_ir(ir, &fi.name));
                    self.disp_part((k + 1 == n).then_some(" }"), |em| em.emit_display_at(fi.ty, true, fir, path))?;
                }
                self.append_lit(" }");
                self.release_i32();
            }
            NamedDef::Variant(ref v) => self.display_variant(v, ir, path)?,
            NamedDef::Excluded => return unsup("interp-part:excluded"),
        }
        Ok(())
    }

    fn display_variant(
        &mut self,
        v: &crate::types_table::VariantDef,
        ir: Option<&Ty>,
        path: &mut Vec<u32>,
    ) -> Result<(), EmitError> {

                let hb = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                for (k, c) in v.cases.iter().enumerate() {
                    let last = k + 1 == v.cases.len();
                    if !last {
                        self.f
                            .instructions()
                            .local_get(hb)
                            .i32_load(slot_memarg(almide_layout::SUM_TAG))
                            .i32_const(c.tag as i32)
                            .i32_eq()
                            .if_(BlockType::Empty);
                    }
                    let record_case =
                        c.fields.first().is_some_and(|f| f.name.parse::<usize>().is_err());
                    if c.fields.is_empty() {
                        self.append_lit(&c.name);
                    } else {
                        self.append_lit(&format!("{}{}", c.name, if record_case { " { " } else { "(" }));
                        let n = c.fields.len();
                        for (j, f) in c.fields.iter().enumerate() {
                            if j > 0 {
                                self.append_lit(", ");
                            }
                            if record_case {
                                self.append_lit(&format!("{}: ", f.name));
                            }
                            self.f.instructions().local_get(hb);
                            self.load_ty_slot(f.ty, f.offset);
                            let inst = self.types.instance_field_ir(ir, c.tag as usize, &f.name);
                            let fir = inst.as_ref().or(f.ir.as_ref());
                            let close = if record_case { " }" } else { ")" };
                            self.disp_part((j + 1 == n).then_some(close), |em| em.emit_display_at(f.ty, true, fir, path))?;
                        }
                        self.append_lit(if record_case { " }" } else { ")" });
                    }
                    if !last {
                        self.f.instructions().else_();
                    }
                }
                for _ in 0..v.cases.len().saturating_sub(1) {
                    self.f.instructions().end();
                }
                self.release_i32();
        Ok(())
    }
}

#[path = "display_helpers.rs"]
mod helpers;
pub(crate) use helpers::{build_display_helpers, ir_arg};
use helpers::{build_helper_body, record_field_ir, Shell};
