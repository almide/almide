use std::cell::Cell;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static KEEP_TOP_LETS: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn releases_top_lets() -> bool {
    armed() && !KEEP_TOP_LETS.with(|c| c.get())
}

/// Negative-test hook (tests/live_at_exit.rs): drop the armed `main`'s
/// top-let releases — one release the emitter omits — so the live-heap
/// gate has a leak to see. Thread-local; restores on drop.
#[doc(hidden)]
#[must_use = "the guard restores the previous state when dropped"]
pub struct KeepTopLetsGuard(bool);

impl KeepTopLetsGuard {
    pub fn set() -> Self {
        let prev = KEEP_TOP_LETS.with(|c| c.replace(true));
        Self(prev)
    }
}

impl Drop for KeepTopLetsGuard {
    fn drop(&mut self) {
        KEEP_TOP_LETS.with(|c| c.set(self.0));
    }
}

/// Is the counter being emitted into the module under emission?
pub fn armed() -> bool {
    ARMED.with(|c| c.get())
}

/// The exported counter globals, in the order they are appended after the
/// top-let globals (each an i64 starting at 0).
pub const EXPORTS: [&str; 5] = ["__alloc_count", "__alloc_reused", "__alloc_bytes", "__free_count", "__region_reclaimed"];

pub(crate) const COUNT: u32 = 0;
pub(crate) const REUSED: u32 = 1;
pub(crate) const BYTES: u32 = 2;
pub(crate) const FREES: u32 = 3;
pub(crate) const RECLAIMED: u32 = 4;

pub(crate) fn declare_globals(globals: &mut wasm_encoder::GlobalSection, counters: Option<u32>) {
    use wasm_encoder::{ConstExpr, GlobalType, ValType};
    if counters.is_none() {
        return;
    }
    for _ in EXPORTS {
        globals.global(
            GlobalType { val_type: ValType::I64, mutable: true, shared: false },
            &ConstExpr::i64_const(0),
        );
    }
}

pub(crate) fn export_globals(exports: &mut wasm_encoder::ExportSection, counters: Option<u32>) {
    let Some(base) = counters else { return };
    for (k, name) in EXPORTS.iter().enumerate() {
        exports.export(name, wasm_encoder::ExportKind::Global, base + k as u32);
    }
}

/// Turn the switch on for a scope and restore the previous state on drop.
#[must_use = "the guard restores the previous state when dropped; binding it to `_` restores immediately"]
pub struct CountGuard(bool);

impl CountGuard {
    pub fn set() -> Self {
        let prev = armed();
        ARMED.with(|c| c.set(true));
        Self(prev)
    }
}

impl Drop for CountGuard {
    fn drop(&mut self) {
        ARMED.with(|c| c.set(self.0));
    }
}
