static ALMIDE_MEM_RESERVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const ALMIDE_MEM_PAGE: i64 = 65536;
const ALMIDE_MEM_MAX_PAGES: i64 = 65536;

pub fn almide_rt_mem_reserve(pages: i64) -> AlmideList<u8> {
    if !(1..=ALMIDE_MEM_MAX_PAGES).contains(&pages) {
        almide_abort("mem.reserve: pages is outside 1..=65536");
    }
    if ALMIDE_MEM_RESERVED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        almide_abort("mem.reserve: a program reserves its Mem once");
    }
    let n = (pages * ALMIDE_MEM_PAGE) as usize;
    let mut v: AlmideList<u8> = AlmideList::new();
    if v.try_reserve_exact(n).is_err() {
        almide_abort_oom();
    }
    v.resize(n, 0);
    v
}
pub fn almide_rt_mem_len(m: &AlmideList<u8>) -> i64 { m.len() as i64 }
pub fn almide_rt_mem_grow(m: &mut AlmideList<u8>, pages: i64) -> bool {
    let have = m.len() as i64 / ALMIDE_MEM_PAGE;
    if pages < 0 || pages > ALMIDE_MEM_MAX_PAGES - have {
        return false;
    }
    let n = ((have + pages) * ALMIDE_MEM_PAGE) as usize;
    if m.try_reserve_exact(n - m.len()).is_err() {
        return false;
    }
    m.resize(n, 0);
    true
}
fn almide_mem_at<const N: usize>(m: &[u8], at: i64) -> [u8; N] {
    let p = at as usize;
    let mut a = [0u8; N];
    a.copy_from_slice(&m[p..p + N]);
    a
}

pub fn almide_rt_mem_read_u8(m: &AlmideList<u8>, at: i64) -> i64 { u8::from_le_bytes(almide_mem_at::<1>(m, at)) as i64 }
pub fn almide_rt_mem_read_i8(m: &AlmideList<u8>, at: i64) -> i64 { i8::from_le_bytes(almide_mem_at::<1>(m, at)) as i64 }
pub fn almide_rt_mem_read_u16_le(m: &AlmideList<u8>, at: i64) -> i64 { u16::from_le_bytes(almide_mem_at::<2>(m, at)) as i64 }
pub fn almide_rt_mem_read_u16_be(m: &AlmideList<u8>, at: i64) -> i64 { u16::from_be_bytes(almide_mem_at::<2>(m, at)) as i64 }
pub fn almide_rt_mem_read_i16_le(m: &AlmideList<u8>, at: i64) -> i64 { i16::from_le_bytes(almide_mem_at::<2>(m, at)) as i64 }
pub fn almide_rt_mem_read_i16_be(m: &AlmideList<u8>, at: i64) -> i64 { i16::from_be_bytes(almide_mem_at::<2>(m, at)) as i64 }
pub fn almide_rt_mem_read_u32_le(m: &AlmideList<u8>, at: i64) -> i64 { u32::from_le_bytes(almide_mem_at::<4>(m, at)) as i64 }
pub fn almide_rt_mem_read_u32_be(m: &AlmideList<u8>, at: i64) -> i64 { u32::from_be_bytes(almide_mem_at::<4>(m, at)) as i64 }
pub fn almide_rt_mem_read_i32_le(m: &AlmideList<u8>, at: i64) -> i64 { i32::from_le_bytes(almide_mem_at::<4>(m, at)) as i64 }
pub fn almide_rt_mem_read_i32_be(m: &AlmideList<u8>, at: i64) -> i64 { i32::from_be_bytes(almide_mem_at::<4>(m, at)) as i64 }
pub fn almide_rt_mem_read_i64_le(m: &AlmideList<u8>, at: i64) -> i64 { i64::from_le_bytes(almide_mem_at::<8>(m, at)) as i64 }
pub fn almide_rt_mem_read_i64_be(m: &AlmideList<u8>, at: i64) -> i64 { i64::from_be_bytes(almide_mem_at::<8>(m, at)) as i64 }
pub fn almide_rt_mem_set_8(m: &mut AlmideList<u8>, at: i64, v: i64) { let p = at as usize; m[p..p + 1].copy_from_slice(&(v as u8).to_le_bytes()); }
pub fn almide_rt_mem_set_16_le(m: &mut AlmideList<u8>, at: i64, v: i64) { let p = at as usize; m[p..p + 2].copy_from_slice(&(v as u16).to_le_bytes()); }
pub fn almide_rt_mem_set_16_be(m: &mut AlmideList<u8>, at: i64, v: i64) { let p = at as usize; m[p..p + 2].copy_from_slice(&(v as u16).to_be_bytes()); }
pub fn almide_rt_mem_set_32_le(m: &mut AlmideList<u8>, at: i64, v: i64) { let p = at as usize; m[p..p + 4].copy_from_slice(&(v as u32).to_le_bytes()); }
pub fn almide_rt_mem_set_32_be(m: &mut AlmideList<u8>, at: i64, v: i64) { let p = at as usize; m[p..p + 4].copy_from_slice(&(v as u32).to_be_bytes()); }
pub fn almide_rt_mem_set_64_le(m: &mut AlmideList<u8>, at: i64, v: i64) { let p = at as usize; m[p..p + 8].copy_from_slice(&(v as u64).to_le_bytes()); }
pub fn almide_rt_mem_set_64_be(m: &mut AlmideList<u8>, at: i64, v: i64) { let p = at as usize; m[p..p + 8].copy_from_slice(&(v as u64).to_be_bytes()); }
pub fn almide_rt_mem___copy_within(m: &mut AlmideList<u8>, from: i64, to: i64, n: i64) {
    let (f, t, n) = (from as usize, to as usize, n as usize);
    m.copy_within(f..f + n, t);
}
pub fn almide_rt_mem_zero(m: &mut AlmideList<u8>, at: i64, n: i64) {
    let (a, n) = (at as usize, n as usize);
    m[a..a + n].fill(0);
}
pub fn almide_rt_mem___copy_from(m: &mut AlmideList<u8>, at: i64, src: &[u8]) {
    let a = at as usize;
    m[a..a + src.len()].copy_from_slice(src);
}
pub fn almide_rt_mem___copy_into(m: &AlmideList<u8>, at: i64, dst: &mut AlmideList<u8>, dst_at: i64, n: i64) {
    let (a, d, n) = (at as usize, dst_at as usize, n as usize);
    dst[d..d + n].copy_from_slice(&m[a..a + n]);
}
