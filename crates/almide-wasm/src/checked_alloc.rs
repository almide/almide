use std::cell::Cell;

use wasm_encoder::{BlockType, InstructionSink, MemArg};

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static MESSAGE: Cell<u32> = const { Cell::new(0) };
    static OVERRUN_MESSAGE: Cell<u32> = const { Cell::new(0) };
}

/// The exit status of a failed check — distinct from a program's own
/// `exit 1`, so a gate cannot mistake one for the other.
pub const EXIT: i32 = 70;

/// The failed check's message.
pub const TEXT: &str = "Error: heap check: a freed block was written (a use after free, or a stray write)";

/// The broken canary's message.
pub const OVERRUN_TEXT: &str = "Error: heap check: a write ran past the end of a block (a heap overflow)";

pub(crate) fn set_message(addr: u32) {
    MESSAGE.with(|c| c.set(addr));
}

pub(crate) fn set_overrun_message(addr: u32) {
    OVERRUN_MESSAGE.with(|c| c.set(addr));
}

/// The canary: this many bytes past a block's usable capacity, two words of
/// [`CANARY_WORD`].
pub const CANARY: i32 = 8;
const CANARY_WORD: i32 = 0xC3C3_C3C3_u32 as i32;

/// The poison byte, and the word four of them make.
pub const POISON: u8 = 0xA5;
const POISON_WORD: i32 = 0xA5A5_A5A5_u32 as i32;

/// Is the allocator being emitted with its poison and check?
pub fn armed() -> bool {
    ARMED.with(|c| c.get())
}

/// Turn the switch on for a scope and restore the previous state on drop.
#[must_use = "the guard restores the previous state when dropped; binding it to `_` restores immediately"]
pub struct CheckedGuard(bool);

impl CheckedGuard {
    pub fn set() -> Self {
        let prev = armed();
        ARMED.with(|c| c.set(true));
        Self(prev)
    }
}

impl Drop for CheckedGuard {
    fn drop(&mut self) {
        ARMED.with(|c| c.set(self.0));
    }
}

const FIRST: i32 = almide_layout::PAYLOAD as i32 + 4;

pub(crate) fn emit_poison(i: &mut InstructionSink<'_>, block: u32, total: u32) {
    if !armed() {
        return;
    }
    i.local_get(block).i32_const(FIRST).i32_add();
    i.i32_const(i32::from(POISON));
    i.local_get(total).i32_const(FIRST).i32_sub();
    i.memory_fill(0);
}

pub(crate) fn emit_poison_check(i: &mut InstructionSink<'_>, head: u32, p: u32, end: u32) {
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    i.local_get(head)
        .local_get(head)
        .i32_load(word(almide_layout::CAP.offset))
        .i32_const(almide_layout::PAYLOAD as i32 + 3)
        .i32_add()
        .i32_const(-4)
        .i32_and()
        .i32_add()
        .local_set(end);
    i.local_get(head).i32_const(FIRST).i32_add().local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).i32_load(word(0)).i32_const(POISON_WORD).i32_ne().if_(BlockType::Empty);
    i.i32_const(MESSAGE.with(|c| c.get()) as i32).call(crate::F_EPRINTLN_BLOCK);
    i.i32_const(EXIT).call(crate::F_EXIT_IMPORT).unreachable();
    i.end();
    i.local_get(p).i32_const(4).i32_add().local_set(p);
    i.br(0);
    i.end().end();
}

fn word(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub(crate) fn emit_canary_reserve(i: &mut InstructionSink<'_>, len: u32) {
    if !armed() {
        return;
    }
    i.i32_const(-1);
    i.local_get(len).i32_const(CANARY).i32_add();
    i.local_get(len).i32_const(-1 - CANARY).i32_gt_u();
    i.select().local_set(len);
}

pub(crate) fn emit_canary_set(i: &mut InstructionSink<'_>, b: u32, len: u32) {
    if !armed() {
        return;
    }
    let (lenf, capf) = (almide_layout::LEN.offset, almide_layout::CAP.offset);
    i.local_get(b).local_get(len).i32_const(CANARY).i32_sub().i32_store(word(lenf));
    i.local_get(b).local_get(b).i32_load(word(capf)).i32_const(CANARY).i32_sub().i32_store(word(capf));
    emit_canary_words(i, b);
}

pub(crate) fn emit_canary_words(i: &mut InstructionSink<'_>, b: u32) {
    if !armed() {
        return;
    }
    let capf = almide_layout::CAP.offset;
    for k in 0..2 {
        i.local_get(b).local_get(b).i32_load(word(capf)).i32_add();
        i.i32_const(CANARY_WORD).i32_store(word(almide_layout::PAYLOAD + 4 * k));
    }
}

pub(crate) fn emit_canary_check(i: &mut InstructionSink<'_>, block: u32) {
    if !armed() {
        return;
    }
    let capf = almide_layout::CAP.offset;
    for k in 0..2 {
        i.local_get(block).local_get(block).i32_load(word(capf)).i32_add();
        i.i32_load(word(almide_layout::PAYLOAD + 4 * k)).i32_const(CANARY_WORD).i32_ne().if_(BlockType::Empty);
        i.i32_const(OVERRUN_MESSAGE.with(|c| c.get()) as i32).call(crate::F_EPRINTLN_BLOCK);
        i.i32_const(EXIT).call(crate::F_EXIT_IMPORT).unreachable();
        i.end();
    }
    i.local_get(block).local_get(block).i32_load(word(capf)).i32_const(CANARY).i32_add().i32_store(word(capf));
}
