pub(crate) fn region_trap_armed() -> bool {
    almide_base::env::flag("ALMIDE_REGION_TRAP_STALE")
}

pub(crate) fn region_arena_prelude(vis: &str, trap: bool) -> String {
    let mut s = String::new();
    push_handle(&mut s, vis, trap);
    push_arena(&mut s, vis, trap);
    s
}

/// The prelude as a standalone-program text (no `pub`), for tests that
/// compile it with rustc and drive the arena directly.
pub fn region_arena_prelude_source(trap: bool) -> String {
    region_arena_prelude("", trap)
}

fn push_handle(s: &mut String, vis: &str, trap: bool) {
    if trap {
        s.push_str(&format!("{vis}struct AlmideRgn<T>({vis}std::ptr::NonNull<T>, {vis}u64);\n"));
        s.push_str(&format!("{vis}const ALMIDE_RGN_POISON: u64 = u64::MAX;\n"));
        s.push_str(&format!("#[cold] #[inline(never)] {vis}fn almide_rgn_stale(stamp: u64, hdr: u64) -> ! {{ let slot = if hdr == ALMIDE_RGN_POISON {{ String::from(\"poisoned by a rewind\") }} else {{ format!(\"re-allocated under generation {{hdr}}\") }}; panic!(\"almide: region window trap (ALMIDE_REGION_TRAP_STALE): a region handle allocated under generation {{stamp}} was read after its window rewound the arena (slot {{slot}}); pass_region_window's region-pure verdict was wrong — report it\") }}\n"));
        // SAFETY: p is a handle almide_rgn_alloc (trapped) made: the 8 bytes before it
        // // are that block's header, inside a chunk the arena keeps for the thread's
        // // life (chunks are never freed, only re-seated), so the read is in bounds.
        s.push_str(&format!("#[inline(always)] {vis}fn almide_rgn_check(p: *const u8, stamp: u64) {{ let hdr = unsafe {{ *(p.sub(8) as *const u64) }}; if hdr != stamp {{ almide_rgn_stale(stamp, hdr) }} }}\n"));
    } else {
        s.push_str(&format!("{vis}struct AlmideRgn<T>({vis}std::ptr::NonNull<T>);\n"));
    }
    s.push_str("impl<T> Clone for AlmideRgn<T> { #[inline(always)] fn clone(&self) -> Self { *self } }\n");
    s.push_str("impl<T> Copy for AlmideRgn<T> {}\n");
    if trap {
        // SAFETY: the check above panics unless the header still holds this handle's
        // // stamp, i.e. no restore rewound past the node, so the T it points at is live.
        s.push_str("impl<T> std::ops::Deref for AlmideRgn<T> { type Target = T; #[inline(always)] fn deref(&self) -> &T { almide_rgn_check(self.0.as_ptr() as *const u8, self.1); unsafe { self.0.as_ref() } } }\n");
    } else {
        // SAFETY: untrapped, the node is live while every handle dies inside its window
        // // (pass_region_window.rs's region-pure verdict); the trapped build and the
        // // CI runs with ALMIDE_REGION_TRAP_STALE=1 check that verdict.
        s.push_str("impl<T> std::ops::Deref for AlmideRgn<T> { type Target = T; #[inline(always)] fn deref(&self) -> &T { unsafe { self.0.as_ref() } } }\n");
    }
    s.push_str("impl<T: std::fmt::Debug> std::fmt::Debug for AlmideRgn<T> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { (**self).fmt(f) } }\n");
    s.push_str("impl<T: PartialEq> PartialEq for AlmideRgn<T> { fn eq(&self, other: &Self) -> bool { **self == **other } }\n");
    s.push_str("impl<T: Eq> Eq for AlmideRgn<T> {}\n");
    s.push_str("impl<T: PartialOrd> PartialOrd for AlmideRgn<T> { fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { (**self).partial_cmp(&**other) } }\n");
    s.push_str("impl<T: Ord> Ord for AlmideRgn<T> { fn cmp(&self, other: &Self) -> std::cmp::Ordering { (**self).cmp(&**other) } }\n");
    s.push_str("impl<T: std::hash::Hash> std::hash::Hash for AlmideRgn<T> { fn hash<H: std::hash::Hasher>(&self, state: &mut H) { (**self).hash(state) } }\n");
}

fn push_arena(s: &mut String, vis: &str, trap: bool) {
    let (trap_fields, trap_init) = if trap {
        (", gen: std::cell::Cell<u64>, hdrs: std::cell::RefCell<std::vec::Vec<*mut u64>>", ", gen: std::cell::Cell::new(0), hdrs: std::cell::RefCell::new(std::vec::Vec::new())")
    } else {
        ("", "")
    };
    s.push_str(&format!("{vis}struct AlmideArena {{ chunks: std::cell::RefCell<std::vec::Vec<std::boxed::Box<[std::mem::MaybeUninit<u8>]>>>, cur: std::cell::Cell<usize>, off: std::cell::Cell<usize>, base: std::cell::Cell<usize>, end: std::cell::Cell<usize>{trap_fields} }}\n"));
    s.push_str("impl AlmideArena {\n");
    s.push_str("    #[inline(always)] fn alloc(&self, size: usize, align: usize) -> *mut u8 {\n");
    s.push_str("        let (base, end) = (self.base.get(), self.end.get());\n");
    s.push_str("        let start = (base + self.off.get() + align - 1) & !(align - 1);\n");
    s.push_str("        if end != 0 && start + size <= end { self.off.set(start + size - base); return start as *mut u8; }\n");
    s.push_str("        self.alloc_slow(size, align)\n");
    s.push_str("    }\n");
    s.push_str("    #[inline(never)] fn alloc_slow(&self, size: usize, align: usize) -> *mut u8 {\n");
    s.push_str("        let next = {\n");
    s.push_str("            let mut chunks = self.chunks.borrow_mut();\n");
    s.push_str("            let mut next = if chunks.is_empty() { 0 } else { self.cur.get() + 1 };\n");
    s.push_str("            while next < chunks.len() && chunks[next].len() < size + align { next += 1; }\n");
    s.push_str("            if next == chunks.len() {\n");
    s.push_str("                let want = ((64usize << 10) << chunks.len().min(10)).max(size + align);\n");
    s.push_str("                chunks.push(vec![std::mem::MaybeUninit::uninit(); want].into_boxed_slice());\n");
    s.push_str("            }\n");
    s.push_str("            next\n");
    s.push_str("        };\n");
    s.push_str("        self.seat(next, 0);\n");
    s.push_str("        self.alloc(size, align)\n");
    s.push_str("    }\n");
    s.push_str("    #[inline(always)] fn seat(&self, cur: usize, off: usize) {\n");
    s.push_str("        self.cur.set(cur); self.off.set(off);\n");
    s.push_str("        match self.chunks.borrow_mut().get_mut(cur) { Some(c) => { let b = c.as_mut_ptr() as usize; self.base.set(b); self.end.set(b + c.len()); } None => { self.base.set(0); self.end.set(0); } }\n");
    s.push_str("    }\n");
    s.push_str("}\n");
    s.push_str(&format!("thread_local! {{ static ALMIDE_ARENA: AlmideArena = const {{ AlmideArena {{ chunks: std::cell::RefCell::new(std::vec::Vec::new()), cur: std::cell::Cell::new(0), off: std::cell::Cell::new(0), base: std::cell::Cell::new(0), end: std::cell::Cell::new(0){trap_init} }} }}; }}\n"));
    // SAFETY: (the node writes) the block `alloc` returns is fresh, sized and
    // aligned for `T`, and inside a chunk the arena owns for the thread's
    // life. The untrapped `almide_rgn_alloc` takes only the block's address
    // out of `with` and writes `v` outside the closure: a closure capturing
    // `v` by reference kept `with` out of line and sent the node through the
    // stack, where x86 reloaded two 8-byte stores with one 16-byte load that
    // store forwarding cannot serve (#3586).
    if trap {
        // SAFETY: the node writes above; the header write lands in the block's first
        // // 8 bytes, which max(align, 8) over-alignment reserves.
        s.push_str(&format!("#[inline(always)] {vis}fn almide_rgn_alloc<T: Copy>(v: T) -> AlmideRgn<T> {{ ALMIDE_ARENA.with(|a| {{ let align = std::mem::align_of::<T>().max(8); let p = a.alloc(std::mem::size_of::<T>() + align, align); let g = a.gen.get(); let hdr = p.wrapping_add(align - 8) as *mut u64; unsafe {{ hdr.write(g) }}; a.hdrs.borrow_mut().push(hdr); let vp = p.wrapping_add(align) as *mut T; unsafe {{ vp.write(v) }}; AlmideRgn(unsafe {{ std::ptr::NonNull::new_unchecked(vp) }}, g) }}) }}\n"));
        s.push_str(&format!("#[inline(always)] {vis}fn almide_region_save() -> (usize, usize, usize) {{ ALMIDE_ARENA.with(|a| (a.cur.get(), a.off.get(), a.hdrs.borrow().len())) }}\n"));
        // SAFETY: each h is a header address alloc pushed, in a chunk still owned by
        // // the arena; poisoning it is a plain aligned u64 store.
        s.push_str(&format!("#[inline(always)] {vis}fn almide_region_restore(mark: (usize, usize, usize)) {{ ALMIDE_ARENA.with(|a| {{ for h in a.hdrs.borrow_mut().drain(mark.2..) {{ unsafe {{ h.write(ALMIDE_RGN_POISON) }} }} a.gen.set(a.gen.get() + 1); a.seat(mark.0, mark.1); }}) }}\n"));
    } else {
        // SAFETY: the node writes above: p is fresh, sized and aligned for T.
        s.push_str(&format!("#[inline(always)] {vis}fn almide_rgn_alloc<T: Copy>(v: T) -> AlmideRgn<T> {{ let p = ALMIDE_ARENA.with(|a| a.alloc(std::mem::size_of::<T>(), std::mem::align_of::<T>())) as *mut T; unsafe {{ p.write(v) }}; AlmideRgn(unsafe {{ std::ptr::NonNull::new_unchecked(p) }}) }}\n"));
        s.push_str(&format!("#[inline(always)] {vis}fn almide_region_save() -> (usize, usize) {{ ALMIDE_ARENA.with(|a| (a.cur.get(), a.off.get())) }}\n"));
        s.push_str(&format!("#[inline(always)] {vis}fn almide_region_restore(mark: (usize, usize)) {{ ALMIDE_ARENA.with(|a| a.seat(mark.0, mark.1)) }}\n"));
    }
    s.push_str(&format!("#[inline(always)] {vis}fn almide_region_window<R>(body: impl FnOnce() -> R) -> R {{ let mark = almide_region_save(); let r = body(); almide_region_restore(mark); r }}\n"));
}
