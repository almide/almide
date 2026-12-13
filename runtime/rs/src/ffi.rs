pub fn almide_rt_ffi_address(b: &AlmideList<u8>) -> *mut u8 {
    if b.is_empty() { std::ptr::null_mut() } else { b.as_ptr() as *mut u8 }
}

pub fn almide_rt_ffi_load(base: *mut u8, off: i64, n: i64) -> AlmideList<u8> {
    if base.is_null() || n <= 0 || off < 0 { return AlmideList::new(); }
    // SAFETY: `ffi.read` checked `off + n <= len` for the Region `base` came
    // from, and the Region keeps its owner (or its foreign release guard)
    // alive while it is borrowed here (ADR-0031 D2). From
    // `almide_rt_ffi_block_lend`, `base` and `n` are an `@export(c)` C
    // caller's buffer and its length, lent for the call (C-452).
    AlmideList::from(unsafe { std::slice::from_raw_parts(base.add(off as usize), n as usize) })
}

pub fn almide_rt_ffi_store(base: *mut u8, off: i64, b: &AlmideList<u8>) {
    if base.is_null() || b.is_empty() || off < 0 { return; }
    // SAFETY: `ffi.write` checked the Region is writable (it came from
    // `ffi.alloc`, whose buffer no Almide value aliases, or from a foreign
    // `@region` declaration) and that `off + len(b) <= len`. From
    // `almide_rt_ffi_block_lent_end`, `base` is the `@region(out = p)` C
    // caller's writable buffer and `b` the block lent over it, of its length.
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), base.add(off as usize), b.len()); }
}

#[derive(Clone)]
pub struct AlmideFfiBlock(std::rc::Rc<[std::cell::Cell<u8>]>);

impl Default for AlmideFfiBlock {
    fn default() -> Self {
        AlmideFfiBlock(std::rc::Rc::from(Vec::new()))
    }
}

pub fn almide_rt_ffi_block(b: &AlmideList<u8>) -> AlmideFfiBlock {
    AlmideFfiBlock(b.iter().map(|&x| std::cell::Cell::new(x)).collect())
}

pub fn almide_rt_ffi_block_load(base: &AlmideFfiBlock, off: i64, n: i64) -> AlmideList<u8> {
    let (Ok(off), Ok(n)) = (usize::try_from(off), usize::try_from(n)) else { return AlmideList::new() };
    off.checked_add(n).and_then(|end| base.0.get(off..end))
        .map(|cells| cells.iter().map(std::cell::Cell::get).collect()).unwrap_or_default()
}

pub fn almide_rt_ffi_block_store(base: &AlmideFfiBlock, off: i64, b: &AlmideList<u8>) -> Result<(), String> {
    let Ok(off) = usize::try_from(off) else { return Ok(()) };
    if let Some(cells) = off.checked_add(b.len()).and_then(|end| base.0.get(off..end)) {
        for (cell, &x) in cells.iter().zip(b) { cell.set(x); }
    }
    Ok(())
}

pub fn almide_rt_ffi_block_ptr(base: &AlmideFfiBlock, off: i64) -> *mut u8 {
    if base.0.is_empty() { return std::ptr::null_mut(); }
    (base.0.as_ptr() as *mut u8).wrapping_add(off.max(0) as usize)
}

pub struct AlmideFfiReleaseGuard<F: FnMut(*mut u8)> {
    base: *mut u8,
    release: F,
}

impl<F: FnMut(*mut u8)> Drop for AlmideFfiReleaseGuard<F> {
    fn drop(&mut self) {
        if !self.base.is_null() {
            (self.release)(self.base)
        }
    }
}

pub fn almide_rt_ffi_release_guard<F: FnMut(*mut u8) + 'static>(base: *mut u8, release: F) -> std::rc::Rc<dyn Fn() -> ()> {
    let guard = AlmideFfiReleaseGuard { base, release };
    std::rc::Rc::new(move || { let _ = &guard; })
}

pub fn almide_rt_ffi_lent_keep() -> std::rc::Rc<dyn Fn() -> ()> {
    std::rc::Rc::new(|| ())
}

pub fn almide_rt_ffi_lent_end(keep: &std::rc::Rc<dyn Fn() -> ()>, symbol: &str, param: &str) {
    if std::rc::Rc::strong_count(keep) > 1 {
        eprintln!("ffi: the Region `{param}` lent to @export(c) fn `{symbol}` is still held after the call returned; a lent Region lives only for its call");
        std::process::abort();
    }
}

pub fn almide_rt_ffi_block_lend(p: *const u8, len: usize) -> AlmideFfiBlock {
    almide_rt_ffi_block(&almide_rt_ffi_load(p as *mut u8, 0, i64::try_from(len).unwrap_or(i64::MAX)))
}

pub fn almide_rt_ffi_block_lent_end(block: &AlmideFfiBlock, p: *mut u8, writable: bool, symbol: &str, param: &str) {
    if std::rc::Rc::strong_count(&block.0) > 1 {
        eprintln!("ffi: the Region `{param}` lent to @export(c) fn `{symbol}` is still held after the call returned; a lent Region lives only for its call");
        std::process::abort();
    }
    if writable {
        let bytes: AlmideList<u8> = block.0.iter().map(std::cell::Cell::get).collect();
        almide_rt_ffi_store(p, 0, &bytes);
    }
}
