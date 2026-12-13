use std::collections::HashSet;

use wasm_encoder::{BlockType, ConstExpr, Function, GlobalSection, GlobalType, InstructionSink, MemArg, ValType};

use crate::types_table::{NamedDef, TypeTable};
use crate::work::FnWork;
use crate::*;

pub(crate) const DEEP_LIMIT: i32 = 1024;

pub(crate) const DROP_Q: u32 = 0;
pub(crate) const DROP_DEPTH: u32 = 1;
pub(crate) const EQ_Q: u32 = 2;
pub(crate) const EQ_DEPTH: u32 = 3;
pub(crate) const DISP_Q: u32 = 4;
pub(crate) const DISP_DEPTH: u32 = 5;
pub(crate) const DISP_INS_Q: u32 = 6;
const COUNT: u32 = 7;

pub(crate) fn global(work: &FnWork, which: u32) -> u32 {
    work.deep_globals_used.set(true);
    work.deep_global_base.get() + which
}

pub(crate) fn declare_globals(globals: &mut GlobalSection, work: &FnWork) {
    if !work.deep_globals_used.get() {
        return;
    }
    for _ in 0..COUNT {
        globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(0));
    }
}

impl TypeTable {
    pub(crate) fn named_on_cycle(&self, ti: u32) -> bool {
        let mut seen: HashSet<u32> = HashSet::new();
        let mut stack: Vec<SliceTy> = self.named_children(ti);
        while let Some(t) = stack.pop() {
            match t {
                SliceTy::Named(tj) => {
                    if tj == ti {
                        return true;
                    }
                    if seen.insert(tj) {
                        stack.extend(self.named_children(tj));
                    }
                }
                SliceTy::Option(h) | SliceTy::List(h) | SliceTy::Set(h) => stack.push(self.el(h)),
                SliceTy::Result(a, b) | SliceTy::Map(a, b) => {
                    stack.push(self.el(a));
                    stack.push(self.el(b));
                }
                SliceTy::Tuple(id) => stack.extend(self.tuple_def(id).fields.iter().map(|&(t, _)| t)),
                _ => {}
            }
        }
        false
    }

    fn named_children(&self, ti: u32) -> Vec<SliceTy> {
        match self.def(ti) {
            NamedDef::Record(r) => r.fields.iter().map(|f| f.ty).collect(),
            NamedDef::Variant(v) => v.cases.iter().flat_map(|c| c.fields.iter().map(|f| f.ty)).collect(),
            NamedDef::Excluded => Vec::new(),
        }
    }
}

pub(crate) fn global_base(top_lets: usize) -> u32 {
    G_FIXED_COUNT
        + top_lets as u32
        + if crate::alloc_count::armed() { crate::alloc_count::EXPORTS.len() as u32 } else { 0 }
        + u32::from(crate::fuel::omega_replay() >= 0)
}

fn word(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub(crate) fn emit_push(i: &mut InstructionSink<'_>, gq: u32, q: u32, v: u32) {
    i.local_set(v);
    i.global_get(gq).local_tee(q).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).call(F_ALLOC).local_set(q);
    i.end();
    i.local_get(q).local_get(v).call(F_LIST_PUSH_4).global_set(gq);
}

pub(crate) fn emit_pop(i: &mut InstructionSink<'_>, gq: u32, n: u32, q: u32, len: u32) {
    i.global_get(gq).local_tee(q).i32_load(len_memarg()).i32_const((4 * n) as i32).i32_sub().local_set(len);
    i.local_get(q).local_get(len).i32_store(len_memarg());
    for k in 0..n {
        i.local_get(q).local_get(len).i32_add().i32_load(word(almide_layout::PAYLOAD + 4 * k));
    }
}

pub(crate) fn emit_queue_len(i: &mut InstructionSink<'_>, gq: u32) {
    i.global_get(gq).i32_eqz().if_(BlockType::Result(ValType::I32));
    i.i32_const(0);
    i.else_();
    i.global_get(gq).i32_load(len_memarg());
    i.end();
}

pub(crate) type DeepSlot = (u32, u32, u32);

pub(crate) fn emit_deep_drop_shared(h: &crate::work::Helper) -> Function {
    match *h {
        crate::work::Helper::DeepDropDrain { gq, gd, drop_ty } => emit_deep_drop_drain(gq, gd, drop_ty),
        crate::work::Helper::DeepDropPush { gq } => emit_deep_drop_push(gq),
        _ => unreachable!("not a shared deep-drop helper"),
    }
}

pub(crate) fn emit_deep_drop_push(gq: u32) -> Function {
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(0);
    emit_push(&mut i, gq, 2, 3);
    i.local_get(1);
    emit_push(&mut i, gq, 2, 3);
    i.end();
    f
}

pub(crate) fn emit_deep_drop_drain(gq: u32, gd: u32, drop_ty: u32) -> Function {
    let (q, len) = (0u32, 1u32);
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.global_get(gd).i32_const(DEEP_LIMIT).i32_ne().br_if(0);
    i.i32_const(DEEP_LIMIT + 1).global_set(gd);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.global_get(gq).i32_load(len_memarg()).i32_eqz().br_if(1);
    emit_pop(&mut i, gq, 2, q, len);
    i.call_indirect(0, drop_ty);
    i.br(0);
    i.end();
    i.end();
    i.i32_const(DEEP_LIMIT).global_set(gd);
    i.end();
    f
}

pub(crate) fn emit_drop_shape_deep(
    slots: &[DeepSlot],
    tagged: Option<(u32, Vec<(u32, Vec<DeepSlot>)>)>,
    (_gq, gd): (u32, u32),
    (push, drain): (u32, u32),
) -> Function {
    let (block, rc) = (0u32, 1u32);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_sub().local_set(rc);
    i.local_get(rc).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).local_get(rc).i32_store(word(almide_layout::RC.offset));
    i.local_get(rc).i32_eqz().if_(BlockType::Empty);
    let releases = |i: &mut InstructionSink<'_>, queue: bool| {
        let one = |i: &mut InstructionSink<'_>, &(off, dec, slot): &DeepSlot| {
            i.local_get(block).i32_load(word(almide_layout::PAYLOAD + off));
            if queue && slot != 0 {
                i.i32_const(slot as i32).call(push);
            } else {
                i.call(dec);
            }
        };
        for s in slots {
            one(i, s);
        }
        if let Some((tag_off, cases)) = &tagged {
            for (tag, cslots) in cases {
                i.local_get(block).i32_load(word(almide_layout::PAYLOAD + tag_off)).i32_const(*tag as i32).i32_eq();
                i.if_(BlockType::Empty);
                for s in cslots {
                    one(i, s);
                }
                i.end();
            }
        }
    };
    i.global_get(gd).i32_const(DEEP_LIMIT).i32_lt_u().if_(BlockType::Empty);
    i.global_get(gd).i32_const(1).i32_add().global_set(gd);
    releases(&mut i, false);
    i.global_get(gd).i32_const(1).i32_sub().global_set(gd);
    i.else_();
    releases(&mut i, true);
    i.call(drain);
    i.end();
    i.local_get(block).call(F_FREE);
    i.end();
    i.end();
    f
}

impl crate::emitter::Emitter<'_> {
    pub(crate) fn emit_named_eq_deep(&mut self, ti: u32) -> Result<(), EmitError> {
        use crate::work::{Helper, NamedOp};
        let gq = global(self.work, EQ_Q);
        let gd = global(self.work, EQ_DEPTH);
        let op = if self.key_eq { NamedOp::KeyEq } else { NamedOp::Eq };
        let me = self.work.helper(Helper::NamedOp { op, ti });
        let slot = self.work.slot(TableEntry::Direct(me));
        let eq_ty = self.work.itype(vec![ValType::I32, ValType::I32], Some(ValType::I32));
        let q = self.hold_i32()?;
        let v = self.hold_i32()?;
        let len = self.hold_i32()?;
        let r = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.global_get(gd).i32_const(DEEP_LIMIT).i32_ge_u().if_(BlockType::Empty);
            i.local_get(0);
            emit_push(&mut i, gq, q, v);
            i.local_get(1);
            emit_push(&mut i, gq, q, v);
            i.i32_const(slot as i32);
            emit_push(&mut i, gq, q, v);
            i.i32_const(1).return_();
            i.end();
            i.global_get(gd).i32_const(1).i32_add().global_set(gd);
            i.local_get(0).local_get(1);
        }
        self.emit_named_eq(ti, &mut vec![ti])?;
        {
            let mut i = self.f.instructions();
            i.local_set(r);
            i.global_get(gd).i32_const(1).i32_sub().global_set(gd);
            i.global_get(gd).i32_eqz().if_(BlockType::Empty);
            i.i32_const(1).global_set(gd);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(r).i32_eqz().br_if(1);
            emit_queue_len(&mut i, gq);
            i.i32_eqz().br_if(1);
            emit_pop(&mut i, gq, 3, q, len);
            i.call_indirect(0, eq_ty).local_set(r);
            i.br(0);
            i.end();
            i.end();
            i.global_get(gq).if_(BlockType::Empty);
            i.global_get(gq).i32_const(0).i32_store(len_memarg());
            i.end();
            i.i32_const(0).global_set(gd);
            i.end();
            i.local_get(r);
        }
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(())
    }

    pub(crate) fn disp_off(&mut self, f: impl FnOnce(&mut Self) -> Result<(), EmitError>) -> Result<(), EmitError> {
        let saved = self.work.disp_tail.borrow_mut().take();
        let r = f(self);
        *self.work.disp_tail.borrow_mut() = saved;
        r
    }

    pub(crate) fn disp_last(&mut self, close: &'static str, f: impl FnOnce(&mut Self) -> Result<(), EmitError>) -> Result<(), EmitError> {
        if let Some(s) = self.work.disp_tail.borrow_mut().as_mut() {
            s.push(close);
        }
        let r = f(self);
        if let Some(s) = self.work.disp_tail.borrow_mut().as_mut() {
            s.pop();
        }
        r
    }

    pub(crate) fn emit_display_call_deep(&mut self, idx: u32) -> Result<(), EmitError> {
        let gq = global(self.work, DISP_Q);
        let gd = global(self.work, DISP_DEPTH);
        let gi = global(self.work, DISP_INS_Q);
        let slot = self.work.slot(TableEntry::Direct(idx));
        let disp_ty = self.work.itype(vec![ValType::I32, ValType::I32], Some(ValType::I32));
        let cursor = self.cursor_local;
        let tail: Option<String> = self.work.disp_tail.borrow().as_ref().map(|s| s.iter().rev().copied().collect());
        let suffix = tail.as_ref().filter(|s| !s.is_empty()).map(|s| self.pool.intern(s));
        let hv = self.hold_i32()?;
        let hh = self.hold_i32()?;
        let hi = self.hold_i32()?;
        let outer = self.hold_i32()?;
        let q = self.hold_i32()?;
        let v = self.hold_i32()?;
        let hp = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hv);
        i.block(BlockType::Empty);
        i.global_get(gd).i32_const(DEEP_LIMIT).i32_ge_u().if_(BlockType::Empty);
        if tail.is_some() {
            if let Some(base) = suffix {
                i.i32_const(base as i32);
                emit_push(&mut i, gq, q, v);
            }
            i.local_get(hv).local_get(cursor).return_call(idx);
        } else {
            i.local_get(cursor);
            emit_push(&mut i, gi, q, v);
            i.local_get(hv);
            emit_push(&mut i, gi, q, v);
            i.i32_const(slot as i32);
            emit_push(&mut i, gi, q, v);
            i.br(1);
        }
        i.end();
        emit_queue_len(&mut i, gq);
        i.local_set(hh);
        emit_queue_len(&mut i, gi);
        i.local_set(hi);
        i.global_get(gd).i32_eqz().local_set(outer);
        i.global_get(gd).i32_const(1).i32_add().global_set(gd);
        i.local_get(hv).local_get(cursor).call(idx).local_set(cursor);
        i.global_get(gd).i32_const(1).i32_sub().global_set(gd);
        emit_flush_suffixes(&mut i, gq, hh, cursor, q, v);
        i.local_get(outer).if_(BlockType::Empty);
        emit_place_queued(&mut i, gi, hi, cursor, disp_ty, [q, v, hv, hh, hp]);
        i.end();
        i.end();
        drop(i);
        for _ in 0..7 {
            self.release_i32();
        }
        Ok(())
    }
}

fn emit_flush_suffixes(i: &mut InstructionSink<'_>, gq: u32, h: u32, cursor: u32, q: u32, v: u32) {
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    emit_queue_len(i, gq);
    i.local_get(h).i32_le_u().br_if(1);
    emit_pop(i, gq, 1, q, v);
    i.local_set(v);
    i.local_get(cursor);
    i.local_get(v).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.local_get(v).i32_load(len_memarg());
    i.call(F_APPEND_COPY).local_set(cursor);
    i.br(0);
    i.end();
    i.end();
}

fn emit_place_queued(i: &mut InstructionSink<'_>, gi: u32, h: u32, cursor: u32, disp_ty: u32, [q, w, p, a, hp]: [u32; 5]) {
    let phys = |i: &mut InstructionSink<'_>, l: u32| {
        i.local_get(l).global_get(G_LINE_DELTA).i32_add();
    };
    let payload = |i: &mut InstructionSink<'_>, l: u32| {
        i.local_get(l).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    };
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    emit_queue_len(i, gi);
    i.local_get(h).i32_le_u().br_if(1);
    emit_pop(i, gi, 3, q, hp);
    i.local_set(w);
    i.local_set(q);
    i.local_set(p);
    i.local_get(cursor).local_set(a);
    i.local_get(q).local_get(cursor).local_get(w).call_indirect(0, disp_ty).local_set(cursor);
    emit_queue_len(i, gi);
    i.local_set(w);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(w).local_get(hp).i32_le_u().br_if(1);
    i.local_get(w).i32_const(12).i32_sub().local_set(w);
    i.global_get(gi).local_get(w).i32_add();
    i.global_get(gi).local_get(w).i32_add().i32_load(word(almide_layout::PAYLOAD));
    i.local_get(a).local_get(p).i32_sub().i32_sub();
    i.i32_store(word(almide_layout::PAYLOAD));
    i.br(0);
    i.end();
    i.end();
    i.local_get(cursor).local_get(a).i32_sub().call(F_ALLOC).local_set(q);
    payload(i, q);
    phys(i, a);
    i.local_get(cursor).local_get(a).i32_sub();
    i.memory_copy(0, 0);
    phys(i, p);
    i.local_get(cursor).local_get(a).i32_sub().i32_add();
    phys(i, p);
    i.local_get(a).local_get(p).i32_sub();
    i.memory_copy(0, 0);
    phys(i, p);
    payload(i, q);
    i.local_get(cursor).local_get(a).i32_sub();
    i.memory_copy(0, 0);
    i.local_get(q).call(F_FREE);
    i.br(0);
    i.end();
    i.end();
}

impl crate::emitter::Emitter<'_> {
    pub(crate) fn disp_part(
        &mut self,
        last: Option<&'static str>,
        f: impl FnOnce(&mut Self) -> Result<(), EmitError>,
    ) -> Result<(), EmitError> {
        match last {
            Some(close) => self.disp_last(close, f),
            None => self.disp_off(f),
        }
    }

    pub(crate) fn emit_display_call(&mut self, ti: u32, idx: u32) -> Result<(), EmitError> {
        if self.types.named_on_cycle(ti) {
            return self.emit_display_call_deep(idx);
        }
        self.f.instructions().local_get(self.cursor_local).call(idx).local_set(self.cursor_local);
        Ok(())
    }

    pub(crate) fn on_tail_spine(
        &mut self,
        ti: u32,
        f: impl FnOnce(&mut Self) -> Result<(), EmitError>,
    ) -> Result<(), EmitError> {
        *self.work.disp_tail.borrow_mut() = self.types.named_on_cycle(ti).then(Vec::new);
        let r = f(self);
        *self.work.disp_tail.borrow_mut() = None;
        r
    }
}
