thread_local! {
    static HEAP_CAP: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The active cap in bytes; 0 = no ceiling.
pub fn heap_cap() -> u32 {
    HEAP_CAP.with(|c| c.get())
}

pub fn set_heap_cap(bytes: u32) {
    HEAP_CAP.with(|c| c.set(bytes));
}

/// Set the cap for a scope and restore the previous value on drop.
#[must_use = "the guard restores the previous cap when dropped; binding it to `_` restores immediately"]
pub struct HeapCapGuard(u32);

impl HeapCapGuard {
    pub fn set(bytes: u32) -> Self {
        let prev = heap_cap();
        set_heap_cap(bytes);
        Self(prev)
    }
}

impl Drop for HeapCapGuard {
    fn drop(&mut self) {
        set_heap_cap(self.0);
    }
}
