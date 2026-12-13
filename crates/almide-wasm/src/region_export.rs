use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::*;

pub(crate) const MEMORY64: bool = false;

pub(crate) const RELEASE_EXPORT: &str = "__region_release";

pub(crate) struct RegionExport {
    pub(crate) name: String,
    pub(crate) inner: u32,
    pub(crate) params: Vec<ValType>,
    pub(crate) narrow: Vec<u32>,
    pub(crate) view: Option<ViewAt>,
    pub(crate) ok_value: Option<Option<ValType>>,
    pub(crate) results: Vec<ValType>,
}

pub(crate) struct ViewAt {
    pub(crate) fallible: bool,
    pub(crate) address_only: bool,
    pub(crate) lease: u32,
    pub(crate) owner: u32,
    pub(crate) off: u32,
    pub(crate) len: u32,
}

impl RegionExport {
    pub(crate) fn export_params(&self) -> Vec<ValType> {
        self.params
            .iter()
            .enumerate()
            .map(|(k, v)| if self.narrowed(k as u32) { ValType::I32 } else { *v })
            .collect()
    }

    pub(crate) fn export_results(&self) -> Vec<ValType> {
        match (&self.view, self.ok_value) {
            (Some(at), _) if at.address_only => vec![ValType::I32],
            (Some(_), _) => vec![ValType::I32, ValType::I32],
            (None, Some(v)) => v.into_iter().collect(),
            (None, None) => self.results.clone(),
        }
    }

    fn narrowed(&self, k: u32) -> bool {
        !MEMORY64 && self.narrow.contains(&k) && self.params.get(k as usize) == Some(&ValType::I64)
    }

    pub(crate) fn hands_out_share(&self) -> bool {
        self.view.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Claimed {
    Plain,
    Region,
    RegionAddress,
    Narrowed,
    OkValue,
}

pub(crate) const TABLE_GLOBALS: u32 = 3;

pub(crate) fn lease_slots(adapters: &[RegionExport]) -> u32 {
    adapters.iter().filter(|a| a.view.as_ref().is_some_and(|v| v.address_only)).count() as u32
}

fn lease_globals(g: u32, k: u32) -> (u32, u32) {
    (g + TABLE_GLOBALS + 2 * k, g + TABLE_GLOBALS + 2 * k + 1)
}

fn end_lease(i: &mut wasm_encoder::InstructionSink<'_>, (la, lb): (u32, u32)) {
    i.global_get(lb).if_(BlockType::Empty);
    i.global_get(lb).call(F_DEC_FLAT);
    i.end();
    i.i32_const(0).global_set(la);
    i.i32_const(0).global_set(lb);
}

#[derive(Default)]
pub(crate) struct Claims {
    names: Vec<String>,
    pub(crate) adapters: Vec<RegionExport>,
}

impl Claims {
    pub(crate) fn prior(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|e| e == name)
    }

    pub(crate) fn claim(
        &mut self,
        f: &almide_ir::IrFunction,
        info: &FnInfo,
        types: &crate::types_table::TypeTable,
        name: &str,
    ) -> Result<Claimed, EmitError> {
        self.names.push(name.to_string());
        let narrow = crate::extern_region::address_params(f);
        let region = crate::extern_region::is_region_export(f);
        let ok_value = if region { None } else { scalar_ok(f, info, types) };
        if !region && narrow.is_empty() && ok_value.is_none() {
            return Ok(Claimed::Plain);
        }
        let view = if region {
            let (fallible, view) = match info.ret {
                Some(SliceTy::Result(ok, _)) => (true, types.el(ok)),
                Some(t) => (false, t),
                None => return unsup("region-export: the wrapper returns nothing"),
            };
            let SliceTy::Named(i) = view else { return unsup("region-export: the view is not a record") };
            let crate::types_table::NamedDef::Record(r) = types.def(i) else { return unsup("region-export: the view is not a record") };
            let at = |n: &str| r.fields.iter().find(|x| x.name == n).map(|x| x.offset);
            let (Some(owner), Some(off), Some(len)) = (at("owner"), at("off"), at("len")) else {
                return unsup("region-export: the view record lacks owner/off/len");
            };
            let address_only = f.export_attrs.iter().any(|a| a.target.as_str() == "wasm" && a.returns_address);
            let lease = lease_slots(&self.adapters);
            Some(ViewAt { fallible, address_only, lease, owner, off, len })
        } else {
            None
        };
        let address_only = view.as_ref().is_some_and(|v| v.address_only);
        self.adapters.push(RegionExport {
            name: name.to_string(),
            inner: info.wasm_index,
            params: info.params.iter().map(|t| t.val_type()).collect(),
            narrow,
            view,
            ok_value,
            results: info.ret.iter().map(|t| t.val_type()).collect(),
        });
        Ok(match (region, ok_value) {
            (true, _) if address_only => Claimed::RegionAddress,
            (true, _) => Claimed::Region,
            (false, Some(_)) => Claimed::OkValue,
            (false, None) => Claimed::Narrowed,
        })
    }
}

fn scalar_ok(f: &almide_ir::IrFunction, info: &FnInfo, types: &crate::types_table::TypeTable) -> Option<Option<ValType>> {
    use almide_types::types::{TypeConstructorId, Ty};
    if !f.is_effect || !f.export_attrs.iter().any(|a| a.target.as_str() == "wasm") {
        return None;
    }
    if matches!(&f.ret_ty, Ty::Applied(c, _) if matches!(c, TypeConstructorId::Result | TypeConstructorId::Option)) {
        return None;
    }
    let Some(SliceTy::Result(ok, _)) = info.ret else { return None };
    match types.el(ok) {
        SliceTy::Scalar(s @ (Scalar::Int | Scalar::Float | Scalar::Bool)) => Some(Some(s.val_type())),
        SliceTy::Unit => Some(None),
        _ => None,
    }
}

fn trap_on_err(i: &mut wasm_encoder::InstructionSink<'_>, res: u32) {
    let p = almide_layout::PAYLOAD;
    i.local_get(res).i32_load(word(p + almide_layout::SUM_TAG));
    i.if_(BlockType::Empty);
    i.local_get(res).i32_load(word(p + almide_layout::SUM_FIELD)).call(F_EPRINTLN_BLOCK);
    i.unreachable();
    i.end();
}

fn word(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

fn dword(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 3, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub(crate) fn adapter(e: &RegionExport, g: u32) -> Function {
    let n = e.params.len() as u32;
    let Some(at) = &e.view else {
        let res = n;
        let mut f = Function::new(if e.ok_value.is_some() { vec![(1, ValType::I32)] } else { vec![] });
        let mut i = f.instructions();
        for k in 0..n {
            i.local_get(k);
            if e.narrowed(k) {
                i.i64_extend_i32_u();
            }
        }
        i.call(e.inner);
        if let Some(val) = e.ok_value {
            let at = almide_layout::PAYLOAD + almide_layout::SUM_FIELD;
            i.local_set(res);
            trap_on_err(&mut i, res);
            match val {
                Some(ValType::I64) => {
                    i.local_get(res).i64_load(dword(at));
                }
                Some(ValType::F64) => {
                    i.local_get(res).f64_load(dword(at));
                }
                Some(_) => {
                    i.local_get(res).i32_load(word(at));
                }
                None => {}
            }
            i.local_get(res).call(F_DEC_FLAT);
        }
        i.end();
        return f;
    };
    let (tb, tn, tc) = (g, g + 1, g + 2);
    let (view, blk, off, len, nb) = (n, n + 1, n + 2, n + 3, n + 4);
    let p = almide_layout::PAYLOAD;
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    for k in 0..n {
        i.local_get(k);
        if e.narrowed(k) {
            i.i64_extend_i32_u();
        }
    }
    i.call(e.inner).local_set(view);
    if at.fallible {
        trap_on_err(&mut i, view);
        i.local_get(view).i32_load(word(p + almide_layout::SUM_FIELD)).local_set(blk);
        i.local_get(view).call(F_DEC_FLAT);
        i.local_get(blk).local_set(view);
    }
    i.local_get(view).i32_load(word(p + at.owner)).local_set(blk);
    i.local_get(view).i64_load(dword(p + at.off)).i32_wrap_i64().local_set(off);
    i.local_get(view).i64_load(dword(p + at.len)).i32_wrap_i64().local_set(len);
    i.local_get(view).call(F_DEC_FLAT);
    if at.address_only {
        lease_tail(&mut i, lease_globals(g, at.lease), (blk, off, len));
        i.end();
        return f;
    }
    i.local_get(blk).i32_eqz().local_get(len).i32_eqz().i32_or().if_(BlockType::Empty);
    i.local_get(blk).if_(BlockType::Empty);
    i.local_get(blk).call(F_DEC_FLAT);
    i.end();
    i.i32_const(0).i32_const(0).return_();
    i.end();
    i.global_get(tn).global_get(tc).i32_eq().if_(BlockType::Empty);
    i.global_get(tc).i32_const(1).i32_shl().i32_const(8).global_get(tc).select().local_set(nb);
    i.local_get(nb).i32_const(3).i32_shl().call(F_ALLOC).local_set(view);
    i.global_get(tb).if_(BlockType::Empty);
    i.local_get(view).i32_const(p as i32).i32_add();
    i.global_get(tb).i32_const(p as i32).i32_add();
    i.global_get(tn).i32_const(3).i32_shl();
    i.call(F_COPY);
    i.global_get(tb).call(F_DEC_FLAT);
    i.end();
    i.local_get(view).global_set(tb);
    i.local_get(nb).global_set(tc);
    i.end();
    i.local_get(blk).i32_const(p as i32).i32_add().local_get(off).i32_add().local_set(off);
    i.global_get(tb).global_get(tn).i32_const(3).i32_shl().i32_add().local_tee(nb);
    i.local_get(off).i32_store(word(p));
    i.local_get(nb).local_get(blk).i32_store(word(p + 4));
    i.global_get(tn).i32_const(1).i32_add().global_set(tn);
    i.local_get(off).local_get(len);
    i.end();
    f
}

fn lease_tail(i: &mut wasm_encoder::InstructionSink<'_>, (la, lb): (u32, u32), (blk, off, len): (u32, u32, u32)) {
    let p = almide_layout::PAYLOAD;
    i.local_get(blk).i32_eqz().local_get(len).i32_eqz().i32_or().if_(BlockType::Empty);
    i.local_get(blk).if_(BlockType::Empty);
    i.local_get(blk).call(F_DEC_FLAT);
    i.end();
    end_lease(i, (la, lb));
    i.i32_const(0).return_();
    i.end();
    i.local_get(blk).i32_const(p as i32).i32_add().local_get(off).i32_add().local_set(off);
    i.local_get(off).global_get(la).i32_eq().local_get(blk).global_get(lb).i32_eq().i32_and().if_(BlockType::Empty);
    i.local_get(blk).call(F_DEC_FLAT);
    i.local_get(off).return_();
    i.end();
    end_lease(i, (la, lb));
    i.local_get(off).global_set(la);
    i.local_get(blk).global_set(lb);
    i.local_get(off);
}

pub(crate) fn release(g: u32, leases: u32) -> Function {
    let (tb, tn) = (g, g + 1);
    let p = almide_layout::PAYLOAD;
    let (k, at, last) = (1u32, 2u32, 3u32);
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(0).i32_eqz().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.i32_const(0).local_set(k);
    i.loop_(BlockType::Empty);
    i.local_get(k).global_get(tn).i32_ge_u().if_(BlockType::Empty);
    for slot in 0..leases {
        let (la, lb) = lease_globals(g, slot);
        i.global_get(la).local_get(0).i32_eq().if_(BlockType::Empty);
        end_lease(&mut i, (la, lb));
        i.return_();
        i.end();
    }
    i.unreachable();
    i.end();
    i.global_get(tb).local_get(k).i32_const(3).i32_shl().i32_add().local_tee(at);
    i.i32_load(word(p)).local_get(0).i32_eq().if_(BlockType::Empty);
    i.local_get(at).i32_load(word(p + 4)).call(F_DEC_FLAT);
    i.global_get(tn).i32_const(1).i32_sub().global_set(tn);
    i.global_get(tb).global_get(tn).i32_const(3).i32_shl().i32_add().local_set(last);
    i.local_get(at).local_get(last).i64_load(dword(p)).i64_store(dword(p));
    i.return_();
    i.end();
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(0);
    i.end();
    i.end();
    f
}
