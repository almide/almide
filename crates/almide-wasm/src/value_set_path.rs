use almide_ir::IrExpr;
use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::arm::ArgMode;
use crate::emitter::Emitter;
use crate::value::{VT_ARRAY, VT_OBJECT};
use crate::work::Helper;
use crate::*;

const MAX_DEPTH: i32 = almide_base::json_limits::JSON_MAX_DEPTH as i32;
pub(crate) const SCAN_BYTES: i32 = 16 * 4;
const MIN_SLOTS: i32 = 32;

const PAY: u32 = almide_layout::SUM_FIELD;
const IDX: u32 = crate::value::OBJECT_INDEX;
const TAG: u32 = almide_layout::SUM_TAG;
const I_PAIRS: u32 = 0;
const I_COUNT: u32 = 4;
const I_MASK: u32 = 8;
const I_SLOTS: u32 = 12;

fn word(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

fn rc() -> MemArg {
    word(almide_layout::RC.offset)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct VsetFns {
    pub(crate) empty: u32,
    pub(crate) uniq_obj: u32,
    pub(crate) uniq_arr: u32,
    pub(crate) find: u32,
    pub(crate) push: u32,
    pub(crate) dec_value: u32,
    pub(crate) dec_pair: u32,
    pub(crate) key_off: u32,
    pub(crate) val_off: u32,
    pub(crate) pair_size: u32,
    pub(crate) is_key_off: u32,
    pub(crate) name_off: u32,
    pub(crate) index_off: u32,
}

fn unique(i: &mut wasm_encoder::InstructionSink<'_>, b: u32) {
    i.local_get(b).global_get(G_LINE_END).i32_ge_u();
    i.local_get(b).i32_load(rc()).i32_const(1).i32_eq();
    i.i32_and();
}

fn new_object(i: &mut wasm_encoder::InstructionSink<'_>, pairs: u32, scratch: u32) {
    i.i32_const(16).call(F_ALLOC).local_tee(scratch);
    crate::value::store_object_tag(i);
    i.local_get(scratch).local_get(pairs).i32_store(slot_memarg(PAY));
    i.local_get(scratch);
}

fn emit_empty() -> Function {
    let (p, b) = (0u32, 1u32);
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.i32_const(0).call(F_ALLOC).local_set(p);
    new_object(&mut i, p, b);
    i.end();
    f
}

fn emit_unique(dec_value: u32, tag: i32) -> Function {
    let (v, p, q, n, j, b) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).i32_load(slot_memarg(PAY)).local_set(p);
    unique(&mut i, v);
    unique(&mut i, p);
    i.i32_and().if_(BlockType::Empty);
    i.local_get(v).return_();
    i.end();
    i.local_get(p).i32_load(len_memarg()).local_tee(n).call(F_ALLOC).local_set(q);
    i.local_get(q).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.local_get(p).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.local_get(n).call(F_COPY);
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(n).i32_ge_u().br_if(1);
    i.local_get(q).local_get(j).i32_add().i32_load(slot_memarg(0)).call(F_INC);
    i.local_get(j).i32_const(4).i32_add().local_set(j);
    i.br(0).end().end();
    i.i32_const(16).call(F_ALLOC).local_tee(b);
    i.i64_const(i64::from(tag)).i64_store(slot_memarg(TAG));
    i.local_get(b).local_get(q).i32_store(slot_memarg(PAY));
    i.local_get(v).call(dec_value);
    i.local_get(b);
    i.end();
    f
}

fn pair_key(i: &mut wasm_encoder::InstructionSink<'_>, p: u32, j: u32, key_off: u32) {
    i.local_get(p).local_get(j).i32_add().i32_load(slot_memarg(0));
    i.i32_load(slot_memarg(key_off));
}

fn probe_empty(i: &mut wasm_encoder::InstructionSink<'_>, ix: u32, mask: u32, h: u32, q: u32) {
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(ix).local_get(h).i32_const(2).i32_shl().i32_add().local_tee(q);
    i.i32_load(slot_memarg(I_SLOTS)).i32_eqz().br_if(1);
    i.local_get(h).i32_const(1).i32_add().local_get(mask).i32_and().local_set(h);
    i.br(0).end().end();
}

fn emit_find(hash: u32, key_off: u32) -> Function {
    let (v, name) = (0u32, 1u32);
    let (p, n, j, ix, mask, h, q, cap) = (2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 8u32, 9u32);
    let mut f = Function::new([(8, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).i32_load(slot_memarg(PAY)).local_tee(p).i32_load(len_memarg()).local_set(n);
    i.local_get(n).i32_const(SCAN_BYTES).i32_lt_u().if_(BlockType::Empty);
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(n).i32_ge_u().br_if(1);
    pair_key(&mut i, p, j, key_off);
    i.local_get(name).call(F_STR_EQ).if_(BlockType::Empty);
    i.local_get(j).return_();
    i.end();
    i.local_get(j).i32_const(4).i32_add().local_set(j);
    i.br(0).end().end();
    i.i32_const(-1).return_();
    i.end();
    i.local_get(v).i32_load(slot_memarg(IDX)).local_tee(ix).i32_eqz();
    i.local_get(ix).i32_load(slot_memarg(I_PAIRS)).local_get(p).i32_ne().i32_or();
    i.local_get(ix).i32_load(slot_memarg(I_COUNT)).local_get(n).i32_const(2).i32_shr_u().i32_ne().i32_or();
    i.local_get(ix).i32_load(rc()).i32_const(1).i32_ne().i32_or();
    i.if_(BlockType::Empty);
    i.local_get(ix).call(F_DEC_FLAT);
    i.i32_const(MIN_SLOTS).local_set(cap);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cap).local_get(n).i32_ge_u().br_if(1);
    i.local_get(cap).i32_const(1).i32_shl().local_set(cap);
    i.br(0).end().end();
    i.local_get(cap).i32_const(2).i32_shl().i32_const(I_SLOTS as i32).i32_add().call(F_ALLOC).local_set(ix);
    i.local_get(ix).i32_const((almide_layout::PAYLOAD + I_SLOTS) as i32).i32_add();
    i.i32_const(0).local_get(cap).i32_const(2).i32_shl().memory_fill(0);
    i.local_get(ix).local_get(p).i32_store(slot_memarg(I_PAIRS));
    i.local_get(ix).local_get(n).i32_const(2).i32_shr_u().i32_store(slot_memarg(I_COUNT));
    i.local_get(ix).local_get(cap).i32_const(1).i32_sub().local_tee(mask).i32_store(slot_memarg(I_MASK));
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(n).i32_ge_u().br_if(1);
    pair_key(&mut i, p, j, key_off);
    i.call(hash).local_get(mask).i32_and().local_set(h);
    probe_empty(&mut i, ix, mask, h, q);
    i.local_get(q).local_get(j).i32_const(2).i32_shr_u().i32_const(1).i32_add().i32_store(slot_memarg(I_SLOTS));
    i.local_get(j).i32_const(4).i32_add().local_set(j);
    i.br(0).end().end();
    i.local_get(v).local_get(ix).i32_store(slot_memarg(IDX));
    i.end();
    i.local_get(ix).i32_load(slot_memarg(I_MASK)).local_set(mask);
    i.local_get(name).call(hash).local_get(mask).i32_and().local_set(h);
    i.loop_(BlockType::Empty);
    i.local_get(ix).local_get(h).i32_const(2).i32_shl().i32_add().i32_load(slot_memarg(I_SLOTS)).local_tee(q).i32_eqz().if_(BlockType::Empty);
    i.i32_const(-1).return_();
    i.end();
    i.local_get(q).i32_const(1).i32_sub().i32_const(2).i32_shl().local_set(j);
    pair_key(&mut i, p, j, key_off);
    i.local_get(name).call(F_STR_EQ).if_(BlockType::Empty);
    i.local_get(j).return_();
    i.end();
    i.local_get(h).i32_const(1).i32_add().local_get(mask).i32_and().local_set(h);
    i.br(0);
    i.end();
    i.i32_const(-1);
    i.end();
    f
}

fn emit_push(hash: u32, key_off: u32) -> Function {
    let (v, t) = (0u32, 1u32);
    let (p, q, n, ix, mask, h, s) = (2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 8u32);
    let mut f = Function::new([(7, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).i32_load(slot_memarg(PAY)).local_tee(p).i32_load(len_memarg()).local_set(n);
    i.local_get(p).local_get(t).call(F_LIST_PUSH_4).local_set(q);
    i.local_get(v).local_get(q).i32_store(slot_memarg(PAY));
    i.local_get(v).i32_load(slot_memarg(IDX)).local_tee(ix).if_(BlockType::Empty);
    i.local_get(ix).i32_load(slot_memarg(I_MASK)).local_set(mask);
    i.local_get(ix).i32_load(rc()).i32_const(1).i32_eq();
    i.local_get(ix).i32_load(slot_memarg(I_PAIRS)).local_get(p).i32_eq().i32_and();
    i.local_get(ix).i32_load(slot_memarg(I_COUNT)).local_get(n).i32_const(2).i32_shr_u().i32_eq().i32_and();
    i.local_get(n).i32_const(2).i32_shr_u().i32_const(1).i32_add().i32_const(1).i32_shl();
    i.local_get(mask).i32_const(1).i32_add().i32_le_u().i32_and();
    i.if_(BlockType::Empty);
    i.local_get(t).i32_load(slot_memarg(key_off)).call(hash).local_get(mask).i32_and().local_set(h);
    probe_empty(&mut i, ix, mask, h, s);
    i.local_get(s).local_get(n).i32_const(2).i32_shr_u().i32_const(1).i32_add().i32_store(slot_memarg(I_SLOTS));
    i.local_get(ix).local_get(n).i32_const(2).i32_shr_u().i32_const(1).i32_add().i32_store(slot_memarg(I_COUNT));
    i.local_get(ix).local_get(q).i32_store(slot_memarg(I_PAIRS));
    i.else_();
    i.local_get(ix).call(F_DEC_FLAT);
    i.local_get(v).i32_const(0).i32_store(slot_memarg(IDX));
    i.end();
    i.end();
    i.i32_const(0);
    i.end();
    f
}

fn emit_nests(self_idx: u32, val_off: u32) -> Function {
    let (x, budget) = (0u32, 1u32);
    let (tag, p, n, j, e) = (2u32, 3u32, 4u32, 5u32, 6u32);
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(x).i32_load(slot_memarg(TAG)).local_tee(tag).i32_const(VT_ARRAY).i32_eq();
    i.local_get(tag).i32_const(VT_OBJECT).i32_eq().i32_or().i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(budget).i32_eqz().if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.local_get(x).i32_load(slot_memarg(PAY)).local_tee(p).i32_load(len_memarg()).local_set(n);
    i.i32_const(0).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(n).i32_ge_u().br_if(1);
    i.local_get(p).local_get(j).i32_add().i32_load(slot_memarg(0)).local_set(e);
    i.local_get(tag).i32_const(VT_OBJECT).i32_eq().if_(BlockType::Empty);
    i.local_get(e).i32_load(slot_memarg(val_off)).local_set(e);
    i.end();
    i.local_get(e).local_get(budget).i32_const(1).i32_sub().call(self_idx).if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.local_get(j).i32_const(4).i32_add().local_set(j);
    i.br(0).end().end();
    i.i32_const(0);
    i.end();
    f
}

fn new_pair(i: &mut wasm_encoder::InstructionSink<'_>, fns: &VsetFns, name: u32, child: u32, t: u32) {
    i.i32_const(fns.pair_size as i32).call(F_ALLOC).local_tee(t);
    i.local_get(name).i32_store(slot_memarg(fns.key_off));
    i.local_get(t).local_get(child).i32_store(slot_memarg(fns.val_off));
    i.local_get(name).call(F_INC);
}

fn emit_steps(self_idx: u32, fns: VsetFns) -> Function {
    let (v, steps, k, x) = (0u32, 1u32, 2u32, 3u32);
    let (t, tag, name, p, j, pair, child, b) = (4u32, 5u32, 6u32, 7u32, 8u32, 9u32, 10u32, 11u32);
    let idx = 12u32;
    let mut f = Function::new([(8, ValType::I32), (1, ValType::I64)]);
    let mut i = f.instructions();
    let recurse = |i: &mut wasm_encoder::InstructionSink<'_>| {
        i.local_get(steps).local_get(k).i32_const(1).i32_add().local_get(x).call(self_idx);
    };
    i.local_get(k).i32_const(2).i32_shl().local_get(steps).i32_load(len_memarg()).i32_ge_u().if_(BlockType::Empty);
    i.local_get(v).call(fns.dec_value);
    i.local_get(x).return_();
    i.end();
    i.local_get(steps).local_get(k).i32_const(2).i32_shl().i32_add().i32_load(slot_memarg(0)).local_set(t);
    i.local_get(v).i32_load(slot_memarg(TAG)).local_set(tag);
    i.local_get(t).i32_load(slot_memarg(fns.is_key_off)).if_(BlockType::Result(ValType::I32));
    i.local_get(t).i32_load(slot_memarg(fns.name_off)).local_set(name);
    i.local_get(tag).i32_const(VT_OBJECT).i32_ne().if_(BlockType::Result(ValType::I32));
    i.local_get(v).call(fns.dec_value);
    i.call(fns.empty);
    recurse(&mut i);
    i.local_set(child);
    new_pair(&mut i, &fns, name, child, pair);
    i.i32_const(4).call(F_ALLOC).local_tee(p).local_get(pair).i32_store(slot_memarg(0));
    new_object(&mut i, p, b);
    i.else_();
    i.local_get(v).call(fns.uniq_obj).local_tee(v).local_get(name).call(fns.find).local_tee(j);
    i.i32_const(0).i32_ge_s().if_(BlockType::Empty);
    i.local_get(v).i32_load(slot_memarg(PAY)).local_tee(p).local_get(j).i32_add().i32_load(slot_memarg(0)).local_set(pair);
    unique(&mut i, pair);
    i.i32_eqz().if_(BlockType::Empty);
    i.i32_const(fns.pair_size as i32).call(F_ALLOC).local_tee(b);
    i.local_get(pair).i32_load(slot_memarg(fns.key_off)).i32_store(slot_memarg(fns.key_off));
    i.local_get(b).local_get(pair).i32_load(slot_memarg(fns.val_off)).i32_store(slot_memarg(fns.val_off));
    i.local_get(b).i32_load(slot_memarg(fns.key_off)).call(F_INC);
    i.local_get(b).i32_load(slot_memarg(fns.val_off)).call(F_INC);
    i.local_get(pair).call(fns.dec_pair);
    i.local_get(p).local_get(j).i32_add().local_get(b).i32_store(slot_memarg(0));
    i.local_get(b).local_set(pair);
    i.end();
    i.local_get(pair).i32_load(slot_memarg(fns.val_off)).local_set(child);
    i.local_get(pair).i32_const(0).i32_store(slot_memarg(fns.val_off));
    i.local_get(pair);
    i.local_get(child);
    recurse(&mut i);
    i.i32_store(slot_memarg(fns.val_off));
    i.else_();
    i.call(fns.empty);
    recurse(&mut i);
    i.local_set(child);
    new_pair(&mut i, &fns, name, child, pair);
    i.local_get(v).local_get(pair).call(fns.push).drop();
    i.end();
    i.local_get(v);
    i.end();
    i.else_();
    i.local_get(t).i64_load(slot_memarg(fns.index_off)).local_set(idx);
    i.local_get(tag).i32_const(VT_ARRAY).i32_ne().if_(BlockType::Result(ValType::I32));
    i.i32_const(1);
    i.else_();
    i.local_get(idx).i64_const(0).i64_lt_s();
    i.local_get(idx);
    i.local_get(v).i32_load(slot_memarg(PAY)).i32_load(len_memarg()).i32_const(2).i32_shr_u().i64_extend_i32_u();
    i.i64_ge_s().i32_or();
    i.end();
    i.if_(BlockType::Result(ValType::I32));
    i.local_get(x).call(fns.dec_value);
    i.local_get(v);
    i.else_();
    i.local_get(v).call(fns.uniq_arr).local_tee(v).i32_load(slot_memarg(PAY));
    i.local_get(idx).i32_wrap_i64().i32_const(2).i32_shl().i32_add().local_set(p);
    i.local_get(p).i32_load(slot_memarg(0)).local_set(child);
    i.local_get(p).i32_const(0).i32_store(slot_memarg(0));
    i.local_get(p);
    i.local_get(child);
    recurse(&mut i);
    i.i32_store(slot_memarg(0));
    i.local_get(v);
    i.end();
    i.end();
    i.end();
    f
}

pub(crate) fn helper_params(h: &Helper) -> Option<Vec<ValType>> {
    let i = ValType::I32;
    Some(match h {
        Helper::VsetEmpty => vec![],
        Helper::VsetUnique { .. } => vec![i],
        Helper::VsetFind { .. } | Helper::VsetPush { .. } | Helper::VsetNests { .. } => vec![i, i],
        Helper::VsetSteps { .. } => vec![i, i, i, i],
        _ => return None,
    })
}

pub(crate) fn helper_body(h: &Helper, self_idx: u32) -> Option<Function> {
    Some(match h {
        Helper::VsetEmpty => emit_empty(),
        Helper::VsetUnique { dec_value, tag } => emit_unique(*dec_value, *tag),
        Helper::VsetFind { hash, key_off } => emit_find(*hash, *key_off),
        Helper::VsetPush { hash, key_off } => emit_push(*hash, *key_off),
        Helper::VsetNests { val_off } => emit_nests(self_idx, *val_off),
        Helper::VsetSteps { fns } => emit_steps(self_idx, *fns),
        _ => return None,
    })
}

impl Emitter<'_> {
    pub(crate) fn lower_value_set_path_steps(
        &mut self,
        v: &IrExpr,
        steps: &IrExpr,
        x: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        let pair_ti = self.types.tuple(vec![STR, SliceTy::Value]);
        let pair = self.types.tuple_def(pair_ti);
        let dec_value = self.dec_fn_of(SliceTy::Value);
        let dec_pair = self.dec_fn_of(SliceTy::Tuple(pair_ti));
        let hash = self.work.helper(Helper::MapIdxHash { key: crate::map_index::IdxKey::Str });
        let (key_off, val_off) = (pair.fields[0].1, pair.fields[1].1);
        let reused = self.owned_reuse_source(v, &[steps, x], Some(SliceTy::Value))?.is_some();
        if !reused {
            self.lower_arg(v, Some(SliceTy::Value), ArgMode::Retain)?;
        }
        let hv = self.hold_i32()?;
        self.f.instructions().local_set(hv);
        let step_ti = match self.lower_arg(steps, None, ArgMode::Borrow)? {
            SliceTy::List(h) => match self.types.el(h) {
                SliceTy::Tuple(ti) => ti,
                other => return Err(EmitError::Unsupported(format!("value.set_path-step:{other:?}"))),
            },
            other => return Err(EmitError::Unsupported(format!("value.set_path-steps:{other:?}"))),
        };
        let step = self.types.tuple_def(step_ti);
        if step.fields.len() != 3 || step.fields[0].0 != BOOL || step.fields[1].0 != STR || step.fields[2].0 != INT {
            return Err(EmitError::Unsupported("value.set_path-step-shape".into()));
        }
        let hs = self.hold_i32()?;
        self.f.instructions().local_set(hs);
        self.lower_arg(x, Some(SliceTy::Value), ArgMode::Retain)?;
        let hx = self.hold_i32()?;
        self.f.instructions().local_set(hx);
        let fns = VsetFns {
            empty: self.work.helper(Helper::VsetEmpty),
            uniq_obj: self.work.helper(Helper::VsetUnique { dec_value, tag: VT_OBJECT }),
            uniq_arr: self.work.helper(Helper::VsetUnique { dec_value, tag: VT_ARRAY }),
            find: self.work.helper(Helper::VsetFind { hash, key_off }),
            push: self.work.helper(Helper::VsetPush { hash, key_off }),
            dec_value,
            dec_pair,
            key_off,
            val_off,
            pair_size: pair.size,
            is_key_off: step.fields[0].1,
            name_off: step.fields[1].1,
            index_off: step.fields[2].1,
        };
        let walk = self.work.helper(Helper::VsetSteps { fns });
        let nests = self.work.helper(Helper::VsetNests { val_off });
        let msg = self.pool.intern(&almide_base::json_limits::json_depth_error());
        let hn = self.hold_i32()?;
        let hr = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.i32_const(16).call(F_ALLOC).local_set(hr);
        i.local_get(hs).i32_load(len_memarg()).i32_const(2).i32_shr_u().local_tee(hn);
        i.i32_const(MAX_DEPTH).i32_gt_u().if_(BlockType::Result(ValType::I32));
        i.i32_const(1);
        i.else_();
        i.local_get(hx).i32_const(MAX_DEPTH).local_get(hn).i32_sub().call(nests);
        i.end();
        i.if_(BlockType::Empty);
        i.local_get(hr).i32_const(1).i32_store(slot_memarg(TAG));
        i.local_get(hr).i32_const(msg as i32).i32_store(slot_memarg(PAY));
        i.local_get(hv).call(dec_value);
        i.local_get(hx).call(dec_value);
        let _ = i;
        if reused {
            self.arm_temp_released();
        } else {
            self.arm_retained_released(v);
        }
        self.arm_retained_released(x);
        let mut i = self.f.instructions();
        i.else_();
        i.local_get(hr).i32_const(0).i32_store(slot_memarg(TAG));
        i.local_get(hr);
        i.local_get(hv).local_get(hs).i32_const(0).local_get(hx).call(walk);
        i.i32_store(slot_memarg(PAY));
        i.end();
        i.local_get(hr);
        for _ in 0..5 {
            self.release_i32();
        }
        Ok(SliceTy::Result(self.types.intern(SliceTy::Value), self.types.intern(STR)))
    }
}
