fn almide_rng_seed() -> u64 {
    use std::hash::{BuildHasher, Hash, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    std::thread::current().id().hash(&mut h);
    h.finish() | 1
}

thread_local! {
    static ALMIDE_RNG_STATE: std::cell::Cell<u64> = std::cell::Cell::new(almide_rng_seed());
}

fn next_u64() -> u64 {
    ALMIDE_RNG_STATE.with(|state| {
        let mut s = state.get();
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        state.set(s);
        s
    })
}

pub fn almide_rt_random_int(min: i64, max: i64) -> i64 {
    if min >= max { return min; }
    let span = (max as u64).wrapping_sub(min as u64).wrapping_add(1);
    let r = next_u64();
    if span == 0 { return r as i64; }
    min.wrapping_add((r % span) as i64)
}

fn almide_float_from_u64(r: u64) -> f64 {
    (r >> 11) as f64 * (1.0 / 9007199254740992.0)
}

pub fn almide_rt_random_float() -> f64 {
    almide_float_from_u64(next_u64())
}

pub fn almide_rt_random_choice<T: Clone>(xs: &[T]) -> Option<T> {
    if xs.is_empty() { return None; }
    let idx = (next_u64() as usize) % xs.len();
    Some(xs[idx].clone())
}

pub fn almide_rt_random_shuffle<T: Clone>(mut xs: AlmideList<T>) -> AlmideList<T> {
    let n = xs.len();
    for i in (1..n).rev() {
        let j = (next_u64() as usize) % (i + 1);
        xs.swap(i, j);
    }
    xs
}

mod almide_random_entropy {
    #[cfg(any(unix, windows))]
    pub fn almide_os_entropy(chunk: &mut [u8]) -> bool {
        super::almide_rt_sys_ffi::fill_entropy(chunk)
    }

    #[cfg(not(any(unix, windows)))]
    pub fn almide_os_entropy(_chunk: &mut [u8]) -> bool {
        false
    }
}
pub use almide_random_entropy::*;

pub fn almide_rt_random_bytes(n: i64) -> AlmideList<u8> {
    if n < 0 {
        almide_abort(format!("random.bytes: negative length {n}"));
    }
    let mut v: AlmideList<u8> = AlmideList::new();
    if v.try_reserve_exact(n as usize).is_err() {
        almide_abort_oom();
    }
    v.resize(n as usize, 0);
    for chunk in v.chunks_mut(256) {
        if !almide_os_entropy(chunk) {
            almide_abort("random.bytes: the OS random source failed");
        }
    }
    v
}
