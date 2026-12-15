use std::cell::Cell;

use wasm_encoder::{InstructionSink, MemArg};

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

/// Is `$alloc` being emitted without its free-list paths?
pub fn armed() -> bool {
    ARMED.with(|c| c.get())
}

/// Turn the switch on for a scope and restore the previous state on drop.
#[must_use = "the guard restores the previous state when dropped; binding it to `_` restores immediately"]
pub struct CanonicalGuard(bool);

impl CanonicalGuard {
    pub fn set() -> Self {
        let prev = armed();
        ARMED.with(|c| c.set(true));
        Self(prev)
    }
}

impl Drop for CanonicalGuard {
    fn drop(&mut self) {
        ARMED.with(|c| c.set(self.0));
    }
}

pub(crate) fn emit_class_head<'a, 'b>(i: &'a mut InstructionSink<'b>, canonical: bool, slot: u32, (head, p, end): (u32, u32, u32)) -> &'a mut InstructionSink<'b> {
    if canonical {
        i.i32_const(0)
    } else if crate::checked_alloc::armed() {
        i.local_get(slot).i32_load(MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }).local_tee(head);
        i.if_(wasm_encoder::BlockType::Empty);
        crate::checked_alloc::emit_poison_check(i, head, p, end);
        i.end();
        i.local_get(head)
    } else {
        i.local_get(slot).i32_load(MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None })
    }
}

pub(crate) fn emit_large_release(i: &mut InstructionSink<'_>, canonical: bool, (b, t): (u32, u32), walk: (u32, u32, u32)) {
    if !canonical {
        crate::runtime_large::emit_lfree(i, (b, t), walk);
    }
}
