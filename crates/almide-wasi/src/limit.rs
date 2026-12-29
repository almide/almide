use crate::{mem, mem8, DATA, IOV, NREAD};
use wasm_encoder::{BlockType, GlobalSection, GlobalType, InstructionSink, ConstExpr, MemArg, ValType};

const FD_READ: u32 = 4;
const CLOCK: u32 = 3;
const SUBSCRIPTION: u64 = 48;
const EVENTS: u64 = DATA + 2 * SUBSCRIPTION;
const EVENT: u64 = 32;
const COUNT: u64 = EVENTS + 2 * EVENT;
const CHUNK: i32 = 4096;

/// The deadline of `fan.timeout` a wait has to end at (`WAIT_LIMIT`): stdin
/// is read through `poll_oneoff`, and the process host is told what is left.
#[derive(Clone, Copy)]
pub(crate) struct Limit {
    pub(crate) g_limit: u32,
    pub(crate) back: Option<Back>,
    pub(crate) proc: Option<(u32, i32)>,
}

/// The bytes of stdin read under a deadline: those a cut read took are read
/// again by the next one.
#[derive(Clone, Copy)]
pub(crate) struct Back {
    pub(crate) g_limit: u32,
    pub(crate) g_buf: u32,
    pub(crate) g_cap: u32,
    pub(crate) g_len: u32,
    pub(crate) g_at: u32,
    pub(crate) g_mark: u32,
    pub(crate) f_alloc: u32,
    pub(crate) i_poll: u32,
}

fn word(offset: u64) -> MemArg {
    MemArg { align: 3, ..mem(offset) }
}

impl Limit {
    pub(crate) const BACK_GLOBALS: u32 = 5;

    pub(crate) fn emit_globals(self, globals: &mut GlobalSection) {
        globals.global(GlobalType { val_type: ValType::I64, mutable: true, shared: false }, &ConstExpr::i64_const(i64::MAX));
        for _ in 0..self.back.map_or(0, |_| Self::BACK_GLOBALS) {
            globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(0));
        }
    }

    pub(crate) fn arm(self, i: &mut InstructionSink<'_>, park: u64, (op, left, digits): (u32, u32, u32)) {
        let (a_ptr, a_len, on) = (1u32, 2u32, 3u32);
        i.local_get(op).i32_const(*almide_wasm::host_ops::WAIT_LIMIT.start()).i32_eq().if_(BlockType::Empty);
        i.local_get(on).if_(BlockType::Empty);
        i.local_get(a_ptr).i64_extend_i32_u().local_get(a_len).i64_extend_i32_u().i64_const(32).i64_shl().i64_or().global_set(self.g_limit);
        if let Some(b) = self.back {
            i.global_get(b.g_at).global_get(b.g_len).i32_eq().if_(BlockType::Empty);
            i.i32_const(0).global_set(b.g_at);
            i.i32_const(0).global_set(b.g_len);
            i.end();
            i.global_get(b.g_at).global_set(b.g_mark);
        }
        remaining(i, park, self.g_limit, left);
        self.tell(i, park, Some((left, digits)));
        i.i64_const(0).return_();
        i.end();
        remaining(i, park, self.g_limit, left);
        i.i64_const(i64::MAX).global_set(self.g_limit);
        if let Some(b) = self.back {
            i.local_get(left).i64_eqz().if_(BlockType::Empty);
            i.global_get(b.g_mark).global_set(b.g_at);
            i.end();
        }
        self.tell(i, park, None);
        i.local_get(left).i64_eqz().i64_extend_i32_u().return_();
        i.end();
    }

    fn tell(self, i: &mut InstructionSink<'_>, park: u64, left: Option<(u32, u32)>) {
        let Some((i_call, case)) = self.proc else { return };
        let end = (park + DATA + 24) as i32;
        i.i32_const(case);
        match left {
            Some((left, at)) => {
                i.i32_const(end).local_set(at);
                i.loop_(BlockType::Empty);
                i.local_get(at).i32_const(1).i32_sub().local_tee(at);
                i.local_get(left).i64_const(10).i64_rem_u().i32_wrap_i64().i32_const(48).i32_add().i32_store8(mem8(0));
                i.local_get(left).i64_const(10).i64_div_u().local_tee(left).i64_eqz().i32_eqz().br_if(0);
                i.end();
                i.local_get(at).i32_const(end).local_get(at).i32_sub();
            }
            None => {
                i.i32_const(end).i32_const(0);
            }
        }
        i.i32_const(end).i32_const(0).i32_const((park + crate::proc_service::PROC_RET) as i32).call(i_call);
    }
}

fn remaining(i: &mut InstructionSink<'_>, park: u64, g_limit: u32, left: u32) {
    i.i32_const(1).i64_const(1).i32_const((park + DATA) as i32).call(CLOCK).drop();
    i.global_get(g_limit).i32_const((park + DATA) as i32).i64_load(word(0)).i64_sub().local_tee(left);
    i.i64_const(0).local_get(left).i64_const(0).i64_gt_s().select().local_set(left);
}

impl Back {
    pub(crate) fn read(self, i: &mut InstructionSink<'_>, park: u64, (g_plen, g_ppos): (u32, u32), l: crate::StdinLocals) {
        let crate::StdinLocals { a_len, nread: n, base: cap, total: buf, wide: left, .. } = l;
        let at = |i: &mut InstructionSink<'_>, off: u64| {
            i.i32_const((park + off) as i32);
        };
        i.local_get(a_len).i32_const(0).local_get(a_len).i32_const(0).i32_gt_s().select().local_set(a_len);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.global_get(self.g_len).global_get(self.g_at).i32_sub().local_get(a_len).i32_ge_u().br_if(1);
        i.global_get(self.g_limit).i64_const(i64::MAX).i64_ne().if_(BlockType::Empty);
        remaining(i, park, self.g_limit, left);
        at(i, DATA);
        i.i32_const(0).i32_const(COUNT as i32 - DATA as i32 + 4).memory_fill(0);
        at(i, DATA);
        i.i32_const(1).i32_store8(mem8(8));
        at(i, DATA + SUBSCRIPTION);
        i.i32_const(1).i32_store(mem(16));
        at(i, DATA + SUBSCRIPTION);
        i.local_get(left).i64_store(word(24));
        at(i, DATA);
        at(i, EVENTS);
        i.i32_const(2);
        at(i, COUNT);
        i.call(self.i_poll).br_if(2);
        at(i, EVENTS);
        i.i32_load8_u(mem8(10)).i32_const(1).i32_eq();
        at(i, COUNT);
        i.i32_load(mem(0)).i32_const(2).i32_eq().i32_or().i32_eqz().br_if(2);
        i.end();
        i.global_get(self.g_len).i32_const(CHUNK).i32_add().local_tee(n).global_get(self.g_cap).i32_gt_u().if_(BlockType::Empty);
        i.local_get(n).i32_const(1).i32_shl().local_set(cap);
        i.i32_const(0).i32_const(0).i32_const(8).local_get(cap).call(self.f_alloc).local_set(buf);
        i.local_get(buf).global_get(self.g_buf).global_get(self.g_len).memory_copy(0, 0);
        i.local_get(buf).global_set(self.g_buf);
        i.local_get(cap).global_set(self.g_cap);
        i.end();
        at(i, IOV);
        i.global_get(self.g_buf).global_get(self.g_len).i32_add().i32_store(mem(0));
        at(i, IOV);
        i.local_get(a_len).global_get(self.g_len).global_get(self.g_at).i32_sub().i32_sub().local_tee(n);
        i.i32_const(CHUNK).local_get(n).i32_const(CHUNK).i32_lt_u().select().i32_store(mem(4));
        i.i32_const(0);
        at(i, IOV);
        i.i32_const(1);
        at(i, NREAD);
        i.call(FD_READ).br_if(1);
        at(i, NREAD);
        i.i32_load(mem(0)).local_tee(n).i32_eqz().br_if(1);
        i.global_get(self.g_len).local_get(n).i32_add().global_set(self.g_len);
        i.br(0).end().end();
        i.global_get(self.g_len).global_get(self.g_at).i32_sub().local_tee(n);
        i.local_get(a_len).local_get(n).local_get(a_len).i32_lt_u().select().local_set(n);
        i.global_get(self.g_buf).global_get(self.g_at).i32_add().global_set(g_ppos);
        i.global_get(self.g_at).local_get(n).i32_add().global_set(self.g_at);
        i.local_get(n).global_set(g_plen);
        i.local_get(n).i64_extend_i32_u().return_();
    }
}
