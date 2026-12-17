use std::collections::HashMap;

use wasm_encoder::ValType;

use crate::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum NamedOp {
    Eq,
    Cmp,
    EqTy,
    CmpTy,
    KeyEq,
    KeyEqTy,
    HashTy,
}

#[derive(Clone, PartialEq)]
pub(crate) enum Helper {
    JsonValue { float_to_string: u32, frags: JsonFrags },
    JsonQuote { frags: JsonFrags, ctrl: CtrlFrags },
    ReprQuote { frags: JsonFrags },
    JsonValuePretty { float_to_string: u32, frags: JsonFrags, pfrags: PrettyFrags },
    ValueField { find: u32, key_off: u32, val_off: u32 },
    ValueKeys,
    ValueEq { key_off: u32, val_off: u32 },
    Utf8Lossy,
    ErrText,
    NamedOp { op: NamedOp, ti: u32 },
    ScanDeep { key: crate::ETy },
    BytesToString { inv_pre: u32, inv_mid: u32, inc_pre: u32 },
    MapReserve,
    ScanF64,
    ScanF64Key,
    StringSplit,
    StringSplitByte,
    WindowMove,
    DisplayNamed { ti: u32, irk: u32 },
    DisplayTy { ety: u32, irk: u32 },
    MapIdxSideGet,
    MapIdxSideRaw,
    MapIdxSideSet { raw: u32 },
    MapIdxForget { side_get: u32, side_set: u32 },
    MapIdxHash { key: crate::map_index::IdxKey },
    MapIdxBuild { key: crate::map_index::IdxKey, hash: u32, ord_build: u32 },
    MapIdxFind { key: crate::map_index::IdxKey, fns: crate::map_index::IdxFns, build: u32 },
    MapIdxAppend { key: crate::map_index::IdxKey, fns: crate::map_index::IdxFns, grow: u32 },
    MapIdxGrow { key: crate::map_index::IdxKey, hash: u32, from_index: u32 },
    MapIdxKill { key: crate::map_index::IdxKey, fns: crate::map_index::IdxFns, build: u32 },
    MapIdxSettle { key: crate::map_index::IdxKey, fns: crate::map_index::IdxFns },
    MapIdxDead { side_get: u32 },
    MapOrdRot { left: bool },
    MapOrdBalance { rot_l: u32, rot_r: u32 },
    MapOrdDelMin { balance: u32 },
    MapOrdInsert { key: crate::map_index::IdxKey, balance: u32 },
    MapOrdDelete { key: crate::map_index::IdxKey, balance: u32, delmin: u32 },
    MapOrdFind { key: crate::map_index::IdxKey },
    MapOrdNew,
    MapOrdAdd { key: crate::map_index::IdxKey, insert: u32 },
    MapOrdFromIndex { add: u32, new: u32 },
    MapOrdBuildAll { key: crate::map_index::IdxKey, add: u32, new: u32 },
    DropList { elem_dec: u32 },
    IncElems,
    CopyElems { inc_elems: u32 },
    CowElems { inc_elems: u32 },
    DropShape { ty: SliceTy },
    DeepDropPush { gq: u32 },
    DeepDropDrain { gq: u32, gd: u32, drop_ty: u32 },
    IncShape { ty: SliceTy },
    DropMapSpine { side_clear: u32 },
    DropEntries { stride: u32, slots: [Option<(u32, u32)>; 2], side_clear: u32 },
    IncEntries { stride: u32, slots: [Option<u32>; 2] },
    CopyEntries { inc_entries: u32 },
    DropEnv { slots: Vec<(u32, u32)> },
    DropFn { ti: u32 },
    DropCell { elem_dec: Option<u32> },
    DropHttpCall,
    AppendRaw,
    AppendI64Raw,
    AppendBoolRaw { true_base: u32, false_base: u32 },
    PrintI64 { import: u32 },
    FanStart { hook: u32, params: Vec<ValType> },
    FanWait,
    FanTake { hook: u32, ret: Option<ValType> },
    VsetEmpty,
    VsetUnique { dec_value: u32, tag: i32 },
    VsetFind { hash: u32, key_off: u32 },
    VsetPush { hash: u32, key_off: u32 },
    VsetNests { val_off: u32 },
    VsetSteps { fns: crate::value_set_path::VsetFns },
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PrettyFrags {
    pub(crate) nl: u32,
    pub(crate) colon_sp: u32,
    pub(crate) comma_nl: u32,
    pub(crate) indent2: u32,
    pub(crate) empty_arr: u32,
    pub(crate) empty_obj: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CtrlFrags {
    pub(crate) esc_u00: u32,
    pub(crate) hex_digits: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct JsonFrags {
    pub(crate) null_: u32,
    pub(crate) true_: u32,
    pub(crate) false_: u32,
    pub(crate) esc_backslash: u32,
    pub(crate) esc_quote: u32,
    pub(crate) esc_n: u32,
    pub(crate) esc_r: u32,
    pub(crate) esc_t: u32,
    pub(crate) quote: u32,
    pub(crate) comma: u32,
    pub(crate) colon: u32,
    pub(crate) lbrack: u32,
    pub(crate) rbrack: u32,
    pub(crate) lbrace: u32,
    pub(crate) rbrace: u32,
}

#[derive(Default)]
pub(crate) struct FnWork {
    pub(crate) host_ops: std::cell::RefCell<std::collections::BTreeSet<i32>>,
    pub(crate) entries: std::cell::RefCell<Vec<TableEntry>>,
    pub(crate) entry_ids: std::cell::RefCell<HashMap<TableEntry, u32>>,
    pub(crate) itypes: std::cell::RefCell<Vec<WasmSig>>,
    pub(crate) itype_ids: std::cell::RefCell<HashMap<WasmSig, u32>>,
    pub(crate) itype_base: std::cell::Cell<u32>,
    pub(crate) lifted: std::cell::RefCell<Vec<LiftedLambda>>,
    pub(crate) helpers: std::cell::RefCell<Vec<Helper>>,
    pub(crate) helper_base: std::cell::Cell<u32>,
    pub(crate) bounded_lines: std::cell::Cell<bool>,
    pub(crate) split_search_linked: std::cell::Cell<bool>,
    pub(crate) bounded_fired: std::cell::Cell<bool>,
    pub(crate) display_bodies: std::cell::RefCell<HashMap<(u32, u32), DisplayBuild>>,
    pub(crate) display_irs: std::cell::RefCell<Vec<Ty>>,
    pub(crate) display_ty_bodies: std::cell::RefCell<HashMap<(u32, u32), DisplayBuild>>,
    pub(crate) named_bodies: std::cell::RefCell<HashMap<(NamedOp, u32), DisplayBuild>>,
    pub(crate) scan_bodies: std::cell::RefCell<HashMap<crate::ETy, DisplayBuild>>,
    pub(crate) drop_bodies: std::cell::RefCell<Vec<(Helper, Option<wasm_encoder::Function>)>>,
    pub(crate) region_pure: crate::region::RegionPure,
    pub(crate) global_reach: std::cell::RefCell<Vec<crate::global_reach::Reach>>,
    pub(crate) runs_kept_closures: Vec<bool>,
    pub(crate) private_mut: Vec<Vec<bool>>,
    pub(crate) frozen_globals: std::collections::HashSet<crate::GVar>,
    /// The variables the source declared `Buf` (#5509), by var space: the
    /// checker has proved nothing else holds their block, so a write through
    /// one is made in place with no shared-block test.
    pub(crate) unique_vars: std::collections::HashSet<(u32, almide_ir::VarId)>,
    pub(crate) region_used: std::cell::Cell<bool>,
    pub(crate) meter_reads_pending: std::cell::Cell<u32>,
    pub(crate) meter_reads: std::cell::RefCell<HashMap<String, u32>>,
    pub(crate) deep_global_base: std::cell::Cell<u32>,
    pub(crate) deep_globals_used: std::cell::Cell<bool>,
    pub(crate) disp_tail: std::cell::RefCell<Option<Vec<&'static str>>>,
}

pub(crate) enum DisplayBuild {
    Built(wasm_encoder::Function),
    Failed,
}

impl FnWork {
    pub(crate) fn slot(&self, e: TableEntry) -> u32 {
        if let Some(&i) = self.entry_ids.borrow().get(&e) {
            return i + 1;
        }
        let mut v = self.entries.borrow_mut();
        let i = v.len() as u32;
        v.push(e.clone());
        self.entry_ids.borrow_mut().insert(e, i);
        i + 1
    }

    pub(crate) fn itype(&self, params: Vec<ValType>, ret: Option<ValType>) -> u32 {
        let key = (params, ret);
        if let Some(&i) = self.itype_ids.borrow().get(&key) {
            return self.itype_base.get() + i;
        }
        let mut v = self.itypes.borrow_mut();
        let i = v.len() as u32;
        v.push(key.clone());
        self.itype_ids.borrow_mut().insert(key, i);
        self.itype_base.get() + i
    }

    pub(crate) fn display_ir_key(&self, ir: Option<&Ty>) -> u32 {
        match ir {
            Some(Ty::Named(_, args)) if !args.is_empty() => self.display_ir_key_any(ir),
            _ => 0,
        }
    }

    pub(crate) fn display_ir_key_any(&self, ir: Option<&Ty>) -> u32 {
        let Some(t) = ir else { return 0 };
        let mut irs = self.display_irs.borrow_mut();
        let pos = irs.iter().position(|x| x == t).unwrap_or_else(|| {
            irs.push(t.clone());
            irs.len() - 1
        });
        pos as u32 + 1
    }

    pub(crate) fn display_ir(&self, irk: u32) -> Option<Ty> {
        irk.checked_sub(1).and_then(|i| self.display_irs.borrow().get(i as usize).cloned())
    }

    pub(crate) fn helper(&self, h: Helper) -> u32 {
        let mut v = self.helpers.borrow_mut();
        if let Some(pos) = v.iter().position(|x| *x == h) {
            return self.helper_base.get() + pos as u32;
        }
        let pos = v.len() as u32;
        v.push(h);
        self.helper_base.get() + pos
    }

    pub(crate) fn register_lambda(&self, ll: LiftedLambda) -> u32 {
        let mut v = self.lifted.borrow_mut();
        let i = v.len() as u32;
        v.push(ll);
        i
    }

    pub(crate) fn register_closure_lambda(
        &self,
        params: Vec<(almide_ir::VarId, crate::SliceTy)>,
        ret: Option<crate::SliceTy>,
        effect_raw: Option<crate::SliceTy>,
        body: almide_ir::IrExpr,
        captures: Vec<(almide_ir::VarId, crate::SliceTy, u32, bool)>,
        (var_space, cur_module): (u32, Option<&str>),
    ) -> u32 {
        self.register_lambda(crate::LiftedLambda {
            site_name: None,
            params,
            ret,
            effect_raw,
            body,
            captures,
            var_space,
            cur_module: cur_module.map(str::to_string),
            charge_hop: true,
        })
    }
}

