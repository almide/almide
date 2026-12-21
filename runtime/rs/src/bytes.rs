#[inline(always)]
fn bytes_fixed<const N: usize>(b: &[u8], p: usize) -> [u8; N] {
    let mut a = [0u8; N];
    a.copy_from_slice(&b[p..p + N]);
    a
}

#[inline(always)]
fn window(pos: i64, width: usize, len: usize) -> Option<usize> {
    let p = usize::try_from(pos).ok()?;
    (p.checked_add(width)? <= len).then_some(p)
}

/// The array-read ceiling, in ELEMENTS. 8 bytes each, so this is the same
/// 2 GiB `ALMIDE_REPEAT_MAX_BYTES` (string.rs) and the same `268435456` the
/// self-host `list_make.almd` already uses — one limit, one message.

pub fn almide_rt_bytes_len(b: &AlmideList<u8>) -> i64 { b.len() as i64 }
pub fn almide_rt_bytes_eq(a: &[u8], b: &[u8]) -> bool { a == b }
pub fn almide_rt_bytes_is_empty(b: &AlmideList<u8>) -> bool { b.is_empty() }
#[inline(always)] pub fn almide_rt_bytes_get(b: &AlmideList<u8>, i: i64) -> Option<i64> { b.get(i as usize).map(|&x| x as i64) }
pub fn almide_rt_bytes_set(b: &AlmideList<u8>, i: i64, val: i64) -> AlmideList<u8> { let mut b = b.clone(); if (i as usize) < b.len() { b[i as usize] = val as u8; } b }
pub fn almide_rt_bytes_set_owned(b: impl Into<AlmideList<u8>>, i: i64, val: i64) -> AlmideList<u8> { let mut b = b.into(); if (i as usize) < b.len() { b[i as usize] = val as u8; } b }
pub fn almide_rt_bytes_drop_end(b: &AlmideList<u8>, n: i64) -> AlmideList<u8> { let k = (n.max(0) as u64).min(b.len() as u64) as usize; AlmideList::from(&b[..b.len() - k]) }
pub fn almide_rt_bytes_drop_end_owned(b: impl Into<AlmideList<u8>>, n: i64) -> AlmideList<u8> { let mut b = b.into(); let k = (n.max(0) as u64).min(b.len() as u64) as usize; let end = b.len() - k; b.truncate(end); b }
pub fn almide_rt_bytes_freeze(b: &AlmideList<u8>) -> AlmideList<u8> { b.clone() }
pub fn almide_rt_bytes_freeze_owned(b: impl Into<AlmideList<u8>>) -> AlmideList<u8> { b.into() }
pub fn almide_rt_bytes_thaw(b: &AlmideList<u8>) -> AlmideList<u8> { AlmideList::from(&b[..]) }
pub fn almide_rt_bytes_thaw_owned(b: impl Into<AlmideList<u8>>) -> AlmideList<u8> { let mut b = b.into(); b.make_mut(); b }
pub fn almide_rt_bytes_slice(b: &AlmideList<u8>, start: i64, end: i64) -> AlmideList<u8> {
    let s = (start.max(0) as usize).min(b.len());
    let e = (end.max(0) as usize).min(b.len());
    if s >= e { AlmideList::new() } else { AlmideList::from(&b[s..e]) }
}
pub fn almide_rt_bytes_from_list(xs: &[i64]) -> AlmideList<u8> { xs.iter().map(|&x| x as u8).collect() }
pub fn almide_rt_bytes_to_list(b: &AlmideList<u8>) -> AlmideList<i64> { almide_rt_bytes_to_list_iter(b).collect() }
pub fn almide_rt_bytes_to_list_iter(b: &AlmideList<u8>) -> impl Iterator<Item = i64> + '_ { b.iter().map(|&x| x as i64) }
pub fn almide_rt_bytes_concat(a: &AlmideList<u8>, b: &AlmideList<u8>) -> AlmideList<u8> { let mut r = a.clone(); r.extend_from_slice(b); r }
/// `bytes.__join` (the Text requirement `list.join` reads): the parts with `sep` between them.
pub fn almide_rt_bytes_join<B: std::ops::Deref<Target = AlmideList<u8>> + Clone>(xs: &[B], sep: &AlmideList<u8>) -> AlmideList<u8> {
    let mut r: AlmideList<u8> = AlmideList::new();
    for (i, x) in xs.iter().enumerate() {
        if i > 0 { r.extend_from_slice(sep); }
        r.extend_from_slice(x);
    }
    r
}

fn alloc_elems_or_oom<T: Clone>(n: usize) -> AlmideList<T> {
    let mut v: AlmideList<T> = AlmideList::new();
    if v.try_reserve_exact(n).is_err() {
        almide_abort_oom();
    }
    v
}

fn alloc_bytes_or_oom(n: usize) -> AlmideList<u8> {
    let mut v: AlmideList<u8> = AlmideList::new();
    if v.try_reserve_exact(n).is_err() {
        almide_abort_oom();
    }
    v
}
/// `bytes.repeat`'s result ceiling: the repeat family's shared 2^31 bytes
/// (C-054/C-161), declared here because the runtime is flattened per program
/// and string.rs is not always linked beside this module.
pub const ALMIDE_BYTES_REPEAT_MAX_BYTES: i64 = 1 << 31;
pub fn almide_rt_bytes_repeat(b: &AlmideList<u8>, n: i64) -> AlmideList<u8> {
    if b.is_empty() { return AlmideList::new(); }
    let n = n.max(0);
    if (b.len() as i64).saturating_mul(n) > ALMIDE_BYTES_REPEAT_MAX_BYTES {
        almide_abort("repeat result too large");
    }
    let n = n as usize;
    let total = b.len().checked_mul(n).unwrap_or(usize::MAX);
    let mut v = alloc_bytes_or_oom(total);
    for _ in 0..n { v.extend_from_slice(b); }
    v
}
/// `bytes.zeros` / `bytes.buf`: n zero bytes in a block handed over zeroed, so none of them is written here and a
/// large one holds no memory until it is touched (#5588).
pub fn almide_rt_bytes_zeros(len: i64) -> AlmideList<u8> {
    match AlmideList::try_zeroed(len.max(0) as usize) {
        Ok(v) => v,
        Err(_) => almide_abort_oom(),
    }
}
pub fn almide_rt_bytes_zeros_into(b: &mut AlmideList<u8>, len: i64) {
    let n = len.max(0) as usize;
    if n > b.capacity() {
        *b = almide_rt_bytes_zeros(len);
    } else {
        b.clear();
        b.resize(n, 0);
    }
}
pub fn almide_rt_bytes_append_zeros(b: &mut AlmideList<u8>, n: i64) {
    let Ok(n) = usize::try_from(n) else { return };
    let Some(need) = b.len().checked_add(n) else { return };
    if need > b.capacity() {
        let roomy = need.max(b.capacity().saturating_add(b.capacity() / 8));
        if let Ok(mut grown) = AlmideList::try_zeroed(roomy).or_else(|_| AlmideList::try_zeroed(need)) {
            grown[..b.len()].copy_from_slice(b);
            grown.truncate(need);
            *b = grown;
            return;
        }
        if b.try_reserve_exact(n).is_err() { return; }
    }
    b.resize(need, 0);
}
pub fn almide_rt_bytes_push(b: &mut AlmideList<u8>, val: i64) { b.push(val as u8); }
pub fn almide_rt_bytes_append_fresh(b: &AlmideList<u8>, val: i64) -> AlmideList<u8> { let mut r = AlmideList::with_capacity(b.len() + 1); r.extend_from_slice(b); r.push(val as u8); r }
#[inline(always)] pub fn almide_rt_bytes_append_fresh_owned(b: impl Into<AlmideList<u8>>, val: i64) -> AlmideList<u8> { let mut b = b.into(); b.push(val as u8); b }
pub fn almide_rt_bytes_index_checked(b: &AlmideList<u8>, pos: i64) -> i64 { if pos < 0 || pos as usize >= b.len() { eprintln!("Error: index out of bounds"); std::process::exit(1); } b[pos as usize] as i64 }
pub fn almide_rt_bytes_copy_within(b: &mut AlmideList<u8>, src_start: i64, src_end: i64, dst: i64) {
    let len = b.len();
    let Ok(s) = usize::try_from(src_start) else { return; };
    let e = usize::try_from(src_end).map_or(len, |e| e.min(len));
    if s >= e { return; }
    if let Some(d) = window(dst, e - s, len) {
        b.copy_within(s..e, d);
    }
}
pub fn almide_rt_bytes_clear(b: &mut AlmideList<u8>) { b.clear(); }
pub fn almide_rt_bytes_from_string(s: &str) -> AlmideList<u8> { AlmideList::from(s.as_bytes()) }

pub fn almide_rt_bytes_read_i16_le(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(2).is_none_or(|__e| __e > b.len()) { return 0; }
    i16::from_le_bytes([b[p], b[p+1]]) as i64
}
pub fn almide_rt_bytes_read_i16_be(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(2).is_none_or(|__e| __e > b.len()) { return 0; }
    i16::from_be_bytes([b[p], b[p+1]]) as i64
}
pub fn almide_rt_bytes_read_u16_be(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(2).is_none_or(|__e| __e > b.len()) { return 0; }
    u16::from_be_bytes([b[p], b[p+1]]) as i64
}
pub fn almide_rt_bytes_read_i32_be(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(4).is_none_or(|__e| __e > b.len()) { return 0; }
    i32::from_be_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as i64
}
pub fn almide_rt_bytes_read_f32_be(b: &AlmideList<u8>, pos: i64) -> f64 {
    let p = pos as usize;
    if p.checked_add(4).is_none_or(|__e| __e > b.len()) { return 0.0; }
    f32::from_be_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as f64
}

#[inline]
fn almide_bytes_read_16_array(b: &AlmideList<u8>, pos: i64, count: i64, read: fn([u8; 2]) -> i64) -> AlmideList<i64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(2).is_none_or(|end| end > b.len()) { out.push(0); p += 2; continue; }
        out.push(read([b[p], b[p+1]]));
        p += 2;
    }
    out
}

pub fn almide_rt_bytes_read_i16_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    almide_bytes_read_16_array(b, pos, count, |v| i16::from_le_bytes(v) as i64)
}
pub fn almide_rt_bytes_read_u16_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    almide_bytes_read_16_array(b, pos, count, |v| u16::from_le_bytes(v) as i64)
}
pub fn almide_rt_bytes_read_i16_be_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    almide_bytes_read_16_array(b, pos, count, |v| i16::from_be_bytes(v) as i64)
}
pub fn almide_rt_bytes_read_u16_be_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    almide_bytes_read_16_array(b, pos, count, |v| u16::from_be_bytes(v) as i64)
}

pub fn almide_rt_bytes_append_i16_le(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as i16).to_le_bytes()));
}
pub fn almide_rt_bytes_append_i16_be(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as i16).to_be_bytes()));
}
pub fn almide_rt_bytes_set_i16_le(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as i16).to_le_bytes();
    if let Some(p) = window(pos, 2, b.len()) { b[p..p+2].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_u16_be(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as u16).to_be_bytes();
    if let Some(p) = window(pos, 2, b.len()) { b[p..p+2].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_i16_be(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as i16).to_be_bytes();
    if let Some(p) = window(pos, 2, b.len()) { b[p..p+2].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_u32_be(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as u32).to_be_bytes();
    if let Some(p) = window(pos, 4, b.len()) { b[p..p+4].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_i32_be(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as i32).to_be_bytes();
    if let Some(p) = window(pos, 4, b.len()) { b[p..p+4].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_i64_be(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = val.to_be_bytes();
    if let Some(p) = window(pos, 8, b.len()) { b[p..p+8].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_f32_be(b: &mut AlmideList<u8>, pos: i64, val: f64) {
    let bytes = canonical_f32(val).to_be_bytes();
    if let Some(p) = window(pos, 4, b.len()) { b[p..p+4].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_f64_be(b: &mut AlmideList<u8>, pos: i64, val: f64) {
    let bytes = canonical_f64(val).to_be_bytes();
    if let Some(p) = window(pos, 8, b.len()) { b[p..p+8].copy_from_slice(&bytes); }
}

pub fn almide_rt_bytes_xor(a: &AlmideList<u8>, b: &AlmideList<u8>) -> AlmideList<u8> {
    let n = a.len().min(b.len());
    let mut out = AlmideList::with_capacity(n);
    for i in 0..n {
        out.push(a[i] ^ b[i]);
    }
    out
}

pub fn almide_rt_bytes_pad_left(b: &AlmideList<u8>, target_len: i64, val: i64) -> AlmideList<u8> {
    if target_len <= b.len() as i64 {
        return b.clone();
    }
    let target = target_len as usize;
    let mut out = alloc_bytes_or_oom(target);
    out.resize(target - b.len(), val as u8);
    out.extend_from_slice(b);
    out
}

pub fn almide_rt_bytes_pad_right(b: &AlmideList<u8>, target_len: i64, val: i64) -> AlmideList<u8> {
    if target_len <= b.len() as i64 {
        return b.clone();
    }
    let target = target_len as usize;
    let mut out = alloc_bytes_or_oom(target);
    out.extend_from_slice(b);
    out.resize(target, val as u8);
    out
}

pub fn almide_rt_bytes_copy_from(
    dst: &mut AlmideList<u8>,
    src: &AlmideList<u8>,
    dst_off: i64,
    src_off: i64,
    len: i64,
) {
    if len <= 0 || dst_off < 0 || src_off < 0 {
        return;
    }
    let dst_off = dst_off as usize;
    let src_off = src_off as usize;
    let mut len = len as usize;
    if dst_off >= dst.len() || src_off >= src.len() {
        return;
    }
    len = len.min(dst.len() - dst_off).min(src.len() - src_off);
    dst[dst_off..dst_off + len].copy_from_slice(&src[src_off..src_off + len]);
}

pub fn almide_rt_bytes_reverse(b: &AlmideList<u8>) -> AlmideList<u8> {
    let mut out = b.clone();
    out.reverse();
    out
}

pub fn almide_rt_bytes_fill(b: &mut AlmideList<u8>, val: i64) {
    let v = val as u8;
    for byte in b.iter_mut() {
        *byte = v;
    }
}

pub fn almide_rt_bytes_map_each(b: &AlmideList<u8>, f: std::rc::Rc<dyn Fn(i64) -> i64>) -> AlmideList<u8> {
    let f = move |a| f(a);
    b.iter().map(|x| f(*x as i64) as u8).collect()
}

pub fn almide_rt_bytes_insert(b: &AlmideList<u8>, pos: i64, val: i64) -> AlmideList<u8> {
    let mut out = b.clone();
    let p = (pos.max(0) as usize).min(out.len());
    out.insert(p, val as u8);
    out
}

pub fn almide_rt_bytes_remove_at(b: &AlmideList<u8>, pos: i64) -> AlmideList<u8> {
    let p = pos as usize;
    if p >= b.len() {
        return b.clone();
    }
    let mut out = b.clone();
    out.remove(p);
    out
}

pub fn almide_rt_bytes_chunks(b: &AlmideList<u8>, size: i64) -> AlmideList<AlmideList<u8>> {
    if size <= 0 {
        return almide_list![];
    }
    b.chunks(size as usize).map(|c| AlmideList::from(c)).collect()
}

pub fn almide_rt_bytes_split(b: &AlmideList<u8>, sep: &AlmideList<u8>) -> AlmideList<AlmideList<u8>> {
    if sep.is_empty() {
        return almide_list![b.clone()];
    }
    let fail = almide_bytes_kmp_table(sep);
    let mut out: AlmideList<AlmideList<u8>> = AlmideList::new();
    let mut start = 0usize;
    while let Some(i) = almide_bytes_kmp_find(b, sep, &fail, start) {
        out.push(AlmideList::from(&b[start..i]));
        start = i + sep.len();
    }
    out.push(AlmideList::from(&b[start..]));
    out
}

fn almide_bytes_kmp_table(pat: &[u8]) -> AlmideList<usize> {
    let mut fail = almide_list![0usize; pat.len()];
    let mut k = 0usize;
    for q in 1..pat.len() {
        while k > 0 && pat[k] != pat[q] {
            k = fail[k - 1];
        }
        if pat[k] == pat[q] {
            k += 1;
        }
        fail[q] = k;
    }
    fail
}

fn almide_bytes_kmp_find(hay: &[u8], pat: &[u8], fail: &[usize], from: usize) -> Option<usize> {
    let mut k = 0usize;
    let mut i = from;
    while i < hay.len() && hay.len() - i >= pat.len() - k {
        let c = hay[i];
        while k > 0 && pat[k] != c {
            k = fail[k - 1];
        }
        if pat[k] == c {
            k += 1;
        }
        i += 1;
        if k == pat.len() {
            return Some(i - pat.len());
        }
    }
    None
}

pub fn almide_rt_bytes_contains(b: &AlmideList<u8>, pat: &AlmideList<u8>) -> bool {
    almide_rt_bytes_index_of(b, pat).is_some()
}

pub fn almide_rt_bytes_index_of(b: &AlmideList<u8>, pat: &AlmideList<u8>) -> Option<i64> {
    if pat.is_empty() { return Some(0); }
    if pat.len() > b.len() { return None; }
    almide_bytes_kmp_find(b, pat, &almide_bytes_kmp_table(pat), 0).map(|i| i as i64)
}

/// Constant-time equality (#4106). A length mismatch returns false at once
/// (lengths are public); otherwise every byte pair is XORed and ORed into one
/// accumulator, each step passed through `black_box` so neither LLVM's loop
/// idioms (bcmp/memcmp, MergeICmps) nor a future pass can turn the walk back
/// into an early exit on the first difference.
#[inline(never)]
pub fn almide_rt_bytes_is_equal_constant_time(a: &AlmideList<u8>, b: &AlmideList<u8>) -> bool {
    if a.len() != b.len() { return false; }
    let mut acc: u8 = 0;
    for i in 0..a.len() {
        acc |= core::hint::black_box(a[i] ^ b[i]);
    }
    core::hint::black_box(acc) == 0
}

pub fn almide_rt_bytes_starts_with(b: &AlmideList<u8>, prefix: &AlmideList<u8>) -> bool {
    b.starts_with(prefix.as_slice())
}

pub fn almide_rt_bytes_ends_with(b: &AlmideList<u8>, suffix: &AlmideList<u8>) -> bool {
    b.ends_with(suffix.as_slice())
}

pub fn almide_rt_bytes_cmp(a: &AlmideList<u8>, b: &AlmideList<u8>) -> i64 {
    use std::cmp::Ordering;
    match a.as_slice().cmp(b.as_slice()) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

pub fn almide_rt_bytes_to_string(b: &AlmideList<u8>) -> Result<AlmideString, AlmideString> {
    let __almide_v: Result<String, AlmideString> = {
        let __almide_r: Result<String, String> = (|| {
            std::str::from_utf8(b)
                .map(|s| s.to_string())
                .map_err(|e| format!("invalid UTF-8: {}", e))
        })();
        __almide_r.map_err(Into::into)
    };
    __almide_v.into_almide()
}

pub fn almide_rt_bytes_to_string_lossy(b: &AlmideList<u8>) -> AlmideString { let __almide_out: String = String::from_utf8_lossy(b).into_owned(); __almide_out.into() }

pub fn almide_rt_bytes_is_valid_utf8(b: &AlmideList<u8>) -> bool {
    std::str::from_utf8(b).is_ok()
}

pub fn almide_rt_bytes_write_bool(b: &mut AlmideList<u8>, val: bool) { b.push(if val { 1 } else { 0 }); }

pub fn almide_rt_bytes_read_i64_be(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(8).is_none_or(|__e| __e > b.len()) { return 0; }
    i64::from_be_bytes(bytes_fixed::<8>(b, p))
}
pub fn almide_rt_bytes_read_f64_be(b: &AlmideList<u8>, pos: i64) -> f64 {
    let p = pos as usize;
    if p.checked_add(8).is_none_or(|__e| __e > b.len()) { return 0.0; }
    f64::from_be_bytes(bytes_fixed::<8>(b, p))
}
pub fn almide_rt_bytes_read_u32_be(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(4).is_none_or(|__e| __e > b.len()) { return 0; }
    u32::from_be_bytes(bytes_fixed::<4>(b, p)) as i64
}
pub fn almide_rt_bytes_read_bool(b: &AlmideList<u8>, pos: i64) -> bool {
    b.get(pos as usize).map(|&x| x != 0).unwrap_or(false)
}

pub fn almide_rt_bytes_set_f32_le(b: &mut AlmideList<u8>, pos: i64, val: f64) {
    let bytes = canonical_f32(val).to_le_bytes();
    if let Some(p) = window(pos, 4, b.len()) { b[p..p+4].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_u16_le(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as u16).to_le_bytes();
    if let Some(p) = window(pos, 2, b.len()) { b[p..p+2].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_u8(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let p = pos as usize;
    if p < b.len() { b[p] = (val as u8) & 0xFF; }
}
pub fn almide_rt_bytes_set_u32_le(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as u32).to_le_bytes();
    if let Some(p) = window(pos, 4, b.len()) { b[p..p+4].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_i32_le(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = (val as i32).to_le_bytes();
    if let Some(p) = window(pos, 4, b.len()) { b[p..p+4].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_i64_le(b: &mut AlmideList<u8>, pos: i64, val: i64) {
    let bytes = val.to_le_bytes();
    if let Some(p) = window(pos, 8, b.len()) { b[p..p+8].copy_from_slice(&bytes); }
}
pub fn almide_rt_bytes_set_f64_le(b: &mut AlmideList<u8>, pos: i64, val: f64) {
    let bytes = canonical_f64(val).to_le_bytes();
    if let Some(p) = window(pos, 8, b.len()) { b[p..p+8].copy_from_slice(&bytes); }
}

pub fn almide_rt_bytes_skip(b: &AlmideList<u8>, pos: i64, n: i64) -> i64 {
    let np = (pos + n) as i64;
    if np > b.len() as i64 { b.len() as i64 } else { np }
}

pub fn almide_rt_bytes_eof(b: &AlmideList<u8>, pos: i64) -> bool {
    (pos as usize) >= b.len()
}

macro_rules! cursor_read_int {
    ($name:ident, $width:expr, $convert:expr) => {
        pub fn $name(b: &AlmideList<u8>, pos: i64) -> (i64, Option<i64>) {
            let Some(p) = window(pos, $width, b.len()) else { return (pos, None); };
            let bytes = &b[p..p + $width];
            (pos + $width, Some($convert(bytes)))
        }
    };
}

macro_rules! cursor_read_float {
    ($name:ident, $width:expr, $convert:expr) => {
        pub fn $name(b: &AlmideList<u8>, pos: i64) -> (i64, Option<f64>) {
            let Some(p) = window(pos, $width, b.len()) else { return (pos, None); };
            let bytes = &b[p..p + $width];
            (pos + $width, Some($convert(bytes)))
        }
    };
}

cursor_read_int!(almide_rt_bytes_read_u8_at, 1, |b: &[u8]| b[0] as i64);
cursor_read_int!(almide_rt_bytes_read_u16_le_at, 2, |b: &[u8]| u16::from_le_bytes([b[0], b[1]]) as i64);
cursor_read_int!(almide_rt_bytes_read_u16_be_at, 2, |b: &[u8]| u16::from_be_bytes([b[0], b[1]]) as i64);
cursor_read_int!(almide_rt_bytes_read_i16_le_at, 2, |b: &[u8]| i16::from_le_bytes([b[0], b[1]]) as i64);
cursor_read_int!(almide_rt_bytes_read_i16_be_at, 2, |b: &[u8]| i16::from_be_bytes([b[0], b[1]]) as i64);
cursor_read_int!(almide_rt_bytes_read_u32_le_at, 4, |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64);
cursor_read_int!(almide_rt_bytes_read_i32_le_at, 4, |b: &[u8]| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as i64);
cursor_read_int!(almide_rt_bytes_read_i64_le_at, 8, |b: &[u8]| i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));
cursor_read_int!(almide_rt_bytes_read_u32_be_at, 4, |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64);
cursor_read_int!(almide_rt_bytes_read_i32_be_at, 4, |b: &[u8]| i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64);
cursor_read_int!(almide_rt_bytes_read_i64_be_at, 8, |b: &[u8]| i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));

cursor_read_float!(almide_rt_bytes_read_f16_le_at, 2, |b: &[u8]| f16_bits_to_f64(u16::from_le_bytes([b[0], b[1]])) as f64);
cursor_read_float!(almide_rt_bytes_read_f32_le_at, 4, |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64);
cursor_read_float!(almide_rt_bytes_read_f64_le_at, 8, |b: &[u8]| f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));
cursor_read_float!(almide_rt_bytes_read_f32_be_at, 4, |b: &[u8]| f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64);
cursor_read_float!(almide_rt_bytes_read_f64_be_at, 8, |b: &[u8]| f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));

pub fn almide_rt_bytes_read_bool_at(b: &AlmideList<u8>, pos: i64) -> (i64, Option<bool>) {
    let Some(p) = window(pos, 1, b.len()) else { return (pos, None); };
    (pos + 1, Some(b[p] != 0))
}

pub fn almide_rt_bytes_take_at(b: &AlmideList<u8>, pos: i64, n: i64) -> (i64, Option<AlmideList<u8>>) {
    let Ok(nn) = usize::try_from(n) else { return (pos, None); };
    let Some(p) = window(pos, nn, b.len()) else { return (pos, None); };
    (pos + n, Some(AlmideList::from(&b[p..p + nn])))
}

pub fn almide_rt_bytes_append_u16_be(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as u16).to_be_bytes()));
}
pub fn almide_rt_bytes_append_u32_be(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as u32).to_be_bytes()));
}
pub fn almide_rt_bytes_append_i32_be(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as i32).to_be_bytes()));
}
pub fn almide_rt_bytes_append_i64_be(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&val.to_be_bytes());
}
fn canonical_f64(val: f64) -> f64 {
    if val.is_nan() { f64::from_bits(0x7FF8_0000_0000_0000) } else { val }
}
fn canonical_f32(val: f64) -> f32 {
    if val.is_nan() { f32::from_bits(0x7FC0_0000) } else { val as f32 }
}
pub fn almide_rt_bytes_append_f32_be(b: &mut AlmideList<u8>, val: f64) {
    b.extend_from_slice(&canonical_f32(val).to_be_bytes());
}
pub fn almide_rt_bytes_append_f64_be(b: &mut AlmideList<u8>, val: f64) {
    b.extend_from_slice(&canonical_f64(val).to_be_bytes());
}

pub fn almide_rt_bytes_read_u32_be_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(4).is_none_or(|__e| __e > b.len()) { out.push(0); p += 4; continue; }
        out.push(u32::from_be_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as i64);
        p += 4;
    }
    out
}
pub fn almide_rt_bytes_read_i32_be_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(4).is_none_or(|__e| __e > b.len()) { out.push(0); p += 4; continue; }
        out.push(i32::from_be_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as i64);
        p += 4;
    }
    out
}
pub fn almide_rt_bytes_read_i64_be_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(8).is_none_or(|__e| __e > b.len()) { out.push(0); p += 8; continue; }
        out.push(i64::from_be_bytes([b[p], b[p+1], b[p+2], b[p+3], b[p+4], b[p+5], b[p+6], b[p+7]]));
        p += 8;
    }
    out
}
pub fn almide_rt_bytes_read_f32_be_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<f64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(4).is_none_or(|__e| __e > b.len()) { out.push(0.0); p += 4; continue; }
        out.push(f32::from_be_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as f64);
        p += 4;
    }
    out
}
pub fn almide_rt_bytes_read_f64_be_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<f64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(8).is_none_or(|__e| __e > b.len()) { out.push(0.0); p += 8; continue; }
        out.push(f64::from_be_bytes([b[p], b[p+1], b[p+2], b[p+3], b[p+4], b[p+5], b[p+6], b[p+7]]));
        p += 8;
    }
    out
}

pub fn almide_rt_bytes_read_i32_le(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(4).is_none_or(|__e| __e > b.len()) { return 0; }
    i32::from_le_bytes(bytes_fixed::<4>(b, p)) as i64
}
pub fn almide_rt_bytes_read_u32_le(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(4).is_none_or(|__e| __e > b.len()) { return 0; }
    u32::from_le_bytes(bytes_fixed::<4>(b, p)) as i64
}
pub fn almide_rt_bytes_read_u16_le(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(2).is_none_or(|__e| __e > b.len()) { return 0; }
    u16::from_le_bytes(bytes_fixed::<2>(b, p)) as i64
}
pub fn almide_rt_bytes_read_i64_le(b: &AlmideList<u8>, pos: i64) -> i64 {
    let p = pos as usize;
    if p.checked_add(8).is_none_or(|__e| __e > b.len()) { return 0; }
    i64::from_le_bytes(bytes_fixed::<8>(b, p))
}
pub fn almide_rt_bytes_read_f32_le(b: &AlmideList<u8>, pos: i64) -> f64 {
    let p = pos as usize;
    if p.checked_add(4).is_none_or(|__e| __e > b.len()) { return 0.0; }
    f32::from_le_bytes(bytes_fixed::<4>(b, p)) as f64
}
pub fn almide_rt_bytes_read_f64_le(b: &AlmideList<u8>, pos: i64) -> f64 {
    let p = pos as usize;
    if p.checked_add(8).is_none_or(|__e| __e > b.len()) { return 0.0; }
    f64::from_le_bytes(bytes_fixed::<8>(b, p))
}
pub fn almide_rt_bytes_read_f16_le(b: &AlmideList<u8>, pos: i64) -> f64 {
    let p = pos as usize;
    if p.checked_add(2).is_none_or(|__e| __e > b.len()) { return 0.0; }
    let bits = u16::from_le_bytes(bytes_fixed::<2>(b, p));
    f16_bits_to_f64(bits) as f64
}

pub fn almide_rt_bytes_read_i32_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(4).is_none_or(|__e| __e > b.len()) { out.push(0); p += 4; continue; }
        out.push(i32::from_le_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as i64);
        p += 4;
    }
    out
}

pub fn almide_rt_bytes_read_i64_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(8).is_none_or(|__e| __e > b.len()) { out.push(0); p += 8; continue; }
        out.push(i64::from_le_bytes([b[p], b[p+1], b[p+2], b[p+3], b[p+4], b[p+5], b[p+6], b[p+7]]));
        p += 8;
    }
    out
}

pub fn almide_rt_bytes_read_u32_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<i64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(4).is_none_or(|__e| __e > b.len()) { out.push(0); p += 4; continue; }
        out.push(u32::from_le_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as i64);
        p += 4;
    }
    out
}

pub fn almide_rt_bytes_read_f64_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<f64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(8).is_none_or(|__e| __e > b.len()) { out.push(0.0); p += 8; continue; }
        out.push(f64::from_le_bytes([b[p], b[p+1], b[p+2], b[p+3], b[p+4], b[p+5], b[p+6], b[p+7]]));
        p += 8;
    }
    out
}

pub fn almide_rt_bytes_read_f32_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<f64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(4).is_none_or(|__e| __e > b.len()) { out.push(0.0); p += 4; continue; }
        out.push(f32::from_le_bytes([b[p], b[p+1], b[p+2], b[p+3]]) as f64);
        p += 4;
    }
    out
}

pub fn almide_rt_bytes_read_f16_le_array(b: &AlmideList<u8>, pos: i64, count: i64) -> AlmideList<f64> {
    let mut p = pos as usize;
    let n = if count < 0 { 0usize } else { count as usize };
    let mut out = alloc_elems_or_oom(n);
    for _ in 0..n {
        if p.checked_add(2).is_none_or(|__e| __e > b.len()) { out.push(0.0); p += 2; continue; }
        let bits = u16::from_le_bytes([b[p], b[p+1]]);
        out.push(f16_bits_to_f64(bits) as f64);
        p += 2;
    }
    out
}

fn f16_bits_to_f64(bits: u16) -> f32 {
    let sign = (bits >> 15) & 1;
    let exp = ((bits >> 10) & 0x1f) as i32;
    let mant = (bits & 0x3ff) as u32;
    let sign_f = if sign == 1 { -1.0f32 } else { 1.0 };
    if exp == 0 {
        sign_f * (mant as f32) * (2.0f32).powi(-24)
    } else if exp == 31 {
        if mant == 0 { sign_f * f32::INFINITY } else { f32::NAN }
    } else {
        let m = 1.0f32 + (mant as f32) / 1024.0;
        sign_f * m * (2.0f32).powi(exp - 15)
    }
}


pub fn almide_rt_bytes_append_f64_le(b: &mut AlmideList<u8>, val: f64) {
    b.extend_from_slice(&canonical_f64(val).to_le_bytes());
}

pub fn almide_rt_bytes_append_f32_le(b: &mut AlmideList<u8>, val: f64) {
    b.extend_from_slice(&canonical_f32(val).to_le_bytes());
}

pub fn almide_rt_bytes_append_u8(b: &mut AlmideList<u8>, val: i64) {
    b.push((val as u8) & 0xFF);
}

pub fn almide_rt_bytes_append_u16_le(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as u16).to_le_bytes()));
}

pub fn almide_rt_bytes_append_u32_le(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as u32).to_le_bytes()));
}

pub fn almide_rt_bytes_append_i32_le(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&((val as i32).to_le_bytes()));
}

pub fn almide_rt_bytes_append_i64_le(b: &mut AlmideList<u8>, val: i64) {
    b.extend_from_slice(&val.to_le_bytes());
}
