use wasm_encoder::ValType;

use crate::emitter::Emitter;
use crate::types_table::NamedDef;
use crate::witness::fields::{self as fw, Kind, Layout};
use crate::SliceTy;

fn width(t: SliceTy) -> u32 {
    match t.val_type() {
        ValType::I64 | ValType::F64 => 8,
        _ => 4,
    }
}

impl Emitter<'_> {
    fn fw_kind(&self, ty: SliceTy, case: Option<usize>) -> Option<(Kind, bool)> {
        if !fw::armed() {
            return None;
        }
        match ty {
            SliceTy::Tuple(ti) => {
                let def = self.types.tuple_def(ti);
                let k = (3 * table_index(ti)? + 2, 0);
                fw::declare(k, &Layout { n: 1, z: def.size, fields: def.fields.iter().map(|&(t, o)| (o, width(t))).collect() });
                Some((k, false))
            }
            SliceTy::Named(ti) => match self.types.def(ti) {
                NamedDef::Record(r) => {
                    let k = (3 * table_index(ti)?, 0);
                    fw::declare(k, &Layout { n: 1, z: r.size, fields: r.fields.iter().map(|f| (f.offset, width(f.ty))).collect() });
                    Some((k, false))
                }
                NamedDef::Variant(v) => {
                    let ti = table_index(ti)?;
                    let n = v.cases.len() as u32;
                    for c in &v.cases {
                        let mut fields = vec![(almide_layout::SUM_TAG, 4)];
                        fields.extend(c.fields.iter().map(|f| (f.offset, width(f.ty))));
                        fw::declare((3 * ti + 1, c.tag), &Layout { n, z: c.size, fields });
                    }
                    let c = v.cases.get(case?)?;
                    Some(((3 * ti + 1, c.tag), true))
                }
                NamedDef::Excluded => None,
            },
            _ => None,
        }
    }

    pub(crate) fn fw_case(&self, ty: SliceTy, name: &str) -> Option<usize> {
        let SliceTy::Named(ti) = ty else { return None };
        match self.types.def(ti) {
            NamedDef::Variant(v) => v.cases.iter().position(|c| c.name == name),
            _ => None,
        }
    }

    pub(crate) fn fw_site(&mut self, ty: SliceTy, case: Option<usize>) -> Option<fw::Site> {
        let (k, _) = self.fw_kind(ty, case)?;
        fw::site(k, self.f)
    }

    pub(crate) fn fw_store(&mut self, site: Option<fw::Site>, i: usize) {
        fw::store(site, i, self.f);
    }

    pub(crate) fn fw_field(&mut self, ty: SliceTy, case: Option<usize>, pos: usize) {
        if let Some((k, variant)) = self.fw_kind(ty, case) {
            fw::access(k, pos + usize::from(variant), self.f);
        }
    }

    pub(crate) fn fw_tag(&mut self, ty: SliceTy) {
        let SliceTy::Named(ti) = ty else { return };
        if !fw::armed() || !matches!(self.types.def(ti), NamedDef::Variant(_)) {
            return;
        }
        let Some(ti) = table_index(ti) else { return };
        let _ = self.fw_kind(ty, None);
        fw::tag(3 * ti + 1, self.f);
    }
}

const SUM_BASE: u32 = 1 << 12;

const SHAPE_BASE: u32 = SUM_BASE + 8;

fn table_index(ti: u32) -> Option<u32> {
    (ti < SUM_BASE).then_some(ti)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sum {
    Opt,
    Res,
}

impl Emitter<'_> {
    fn fw_sum(&mut self, r: u32, l: Layout, i: usize) {
        if !fw::armed() {
            return;
        }
        let k = (3 * (SUM_BASE + r), 0);
        fw::declare(k, &l);
        fw::access(k, i, self.f);
    }

    pub(crate) fn fw_opt(&mut self, t: SliceTy) {
        let w = width(t);
        self.fw_sum(u32::from(w == 8), Layout { n: 1, z: w, fields: vec![(almide_layout::OPTION_FIELD, w)] }, 0);
    }

    pub(crate) fn fw_opt_site(&mut self, t: SliceTy) -> Option<fw::Site> {
        if !fw::armed() {
            return None;
        }
        let w = width(t);
        let k = (3 * (SUM_BASE + u32::from(w == 8)), 0);
        fw::declare(k, &Layout { n: 1, z: w, fields: vec![(almide_layout::OPTION_FIELD, w)] });
        fw::site(k, self.f)
    }

    pub(crate) fn fw_res_site(&mut self, t: SliceTy) -> Option<fw::Site> {
        if !fw::armed() {
            return None;
        }
        let w = width(t);
        let k = (3 * (SUM_BASE + 3 + u32::from(w == 8)), 0);
        fw::declare(k, &Layout { n: 1, z: 16, fields: vec![(almide_layout::SUM_TAG, 4), (almide_layout::SUM_FIELD, w)] });
        fw::site(k, self.f)
    }

    pub(crate) fn fw_shape_site(&mut self, z: u32, fields: &[(u32, u32)]) -> Option<fw::Site> {
        let k = fw::shape(SHAPE_BASE, &Layout { n: 1, z, fields: fields.to_vec() })?;
        fw::site(k, self.f)
    }

    pub(crate) fn fw_empty_site(&mut self) {
        self.fw_shape_site(0, &[]);
    }

    pub(crate) fn fw_slot_width(t: SliceTy) -> u32 {
        width(t)
    }

    pub(crate) fn store_built_opt(&mut self, site: Option<fw::Site>, t: SliceTy) {
        self.store_ty_slot(t, almide_layout::OPTION_FIELD);
        self.fw_store(site, 0);
    }

    fn res_layout() -> Layout {
        Layout { n: 1, z: 16, fields: vec![(almide_layout::SUM_TAG, 4), (almide_layout::SUM_FIELD, 4), (almide_layout::SUM_FIELD, 8)] }
    }

    pub(crate) fn fw_res_tag(&mut self) {
        self.fw_res_tag_back(0);
    }

    pub(crate) fn fw_res_tag_back(&mut self, back: usize) {
        if !fw::armed() {
            return;
        }
        let k = (3 * (SUM_BASE + 2), 0);
        fw::declare(k, &Self::res_layout());
        fw::access_back(k, 0, self.f, back);
    }

    pub(crate) fn fw_res(&mut self, t: SliceTy) {
        let i = if width(t) == 8 { 2 } else { 1 };
        self.fw_sum(2, Self::res_layout(), i);
    }

    pub(crate) fn load_opt_slot(&mut self, t: SliceTy) {
        self.load_ty_slot(t, almide_layout::OPTION_FIELD);
        self.fw_opt(t);
    }

    pub(crate) fn store_opt_slot(&mut self, t: SliceTy) {
        self.store_ty_slot(t, almide_layout::OPTION_FIELD);
        self.fw_opt(t);
    }

    pub(crate) fn load_res_slot(&mut self, t: SliceTy) {
        self.load_ty_slot(t, almide_layout::SUM_FIELD);
        self.fw_res(t);
    }

    pub(crate) fn load_slot_of(&mut self, sum: Option<Sum>, t: SliceTy, field: u32) {
        match sum {
            Some(Sum::Opt) => self.load_opt_slot(t),
            Some(Sum::Res) => self.load_res_slot(t),
            None => self.load_ty_slot(t, field),
        }
    }
}
