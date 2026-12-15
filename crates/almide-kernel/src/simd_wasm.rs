use std::arch::wasm32::{v128, v128_load, v128_store};

#[inline(always)]
pub(crate) fn load_f64x2(w: &[f64; 2]) -> v128 {
    // SAFETY: `w` is exactly 2 × 8 = 16 bytes, the width `v128_load` reads,
    // and the load is unaligned.
    unsafe { v128_load(w.as_ptr() as *const v128) }
}

#[inline(always)]
pub(crate) fn store_f64x2(w: &mut [f64; 2], v: v128) {
    // SAFETY: same 16-byte, unaligned-store argument as [`load_f64x2`].
    unsafe { v128_store(w.as_mut_ptr() as *mut v128, v) };
}

#[inline(always)]
pub(crate) fn load_f32x4(w: &[f32; 4]) -> v128 {
    // SAFETY: `w` is exactly 4 × 4 = 16 bytes, the width `v128_load` reads,
    // and the load is unaligned.
    unsafe { v128_load(w.as_ptr() as *const v128) }
}

#[inline(always)]
#[allow(dead_code)]
pub(crate) fn store_f32x4(w: &mut [f32; 4], v: v128) {
    // SAFETY: same 16-byte, unaligned-store argument as [`load_f32x4`].
    unsafe { v128_store(w.as_mut_ptr() as *mut v128, v) };
}
