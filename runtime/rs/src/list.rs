pub fn almide_rt_list_len<T: Clone>(xs: &[T]) -> i64 { xs.len() as i64 }
pub fn almide_rt_list_is_empty<T: Clone>(xs: &[T]) -> bool { xs.is_empty() }
pub fn almide_rt_list_first<A: Clone>(xs: &[A]) -> Option<A> { xs.first().cloned() }
pub fn almide_rt_list_last<A: Clone>(xs: &[A]) -> Option<A> { xs.last().cloned() }
pub fn almide_rt_list_get<T: Clone>(xs: &[T], i: i64) -> Option<T> { xs.get(i as usize).cloned() }
pub fn almide_rt_list_first_ref<A: Clone>(xs: &[A]) -> Option<&A> { xs.first() }
pub fn almide_rt_list_last_ref<A: Clone>(xs: &[A]) -> Option<&A> { xs.last() }
pub fn almide_rt_list_get_ref<T: Clone>(xs: &[T], i: i64) -> Option<&T> { xs.get(i as usize) }
pub fn almide_rt_list_contains<T: PartialEq + Clone>(xs: &[T], x: T) -> bool { xs.contains(&x) }
pub fn almide_rt_list_index_of<T: PartialEq + Clone>(xs: &[T], x: T) -> Option<i64> { xs.iter().position(|v| *v == x).map(|i| i as i64) }
#[inline]
pub fn almide_rt_list_join(xs: &[AlmideString], sep: &str) -> AlmideString { AlmideString::join(xs, sep) }
pub fn almide_rt_list_reverse<A: Clone>(xs: &[A]) -> AlmideList<A> { xs.iter().rev().cloned().collect() }
pub fn almide_rt_list_sort<A: Ord + Clone>(xs: &[A]) -> AlmideList<A> { let mut v = AlmideList::from(xs); v.sort(); v }
#[inline(always)]
fn almide_float_order_key(x: f64) -> i64 {
    let b = x.to_bits();
    let b = (if (b & 0x7FFF_FFFF_FFFF_FFFF) > 0x7FF0_0000_0000_0000 { 0x7FF8_0000_0000_0000u64 } else { b }) as i64;
    b ^ (((b >> 63) as u64) >> 1) as i64
}
#[inline(always)]
fn almide_float_order(a: &f64, b: &f64) -> std::cmp::Ordering { almide_float_order_key(*a).cmp(&almide_float_order_key(*b)) }
pub fn almide_rt_list_sort_float(xs: &[f64]) -> AlmideList<f64> { let mut v = AlmideList::from(xs); v.sort_by(almide_float_order); v }
pub fn almide_rt_list_min_float(xs: &[f64]) -> Option<f64> { xs.iter().copied().min_by(almide_float_order) }
pub fn almide_rt_list_max_float(xs: &[f64]) -> Option<f64> { xs.iter().copied().max_by(almide_float_order) }
pub fn almide_rt_list_sort_by_float<A: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> f64>) -> AlmideList<A> {
    let mut v = xs;
    if v.len() == 1 { let _ = f(v[0].clone()); }
    v.sort_by_cached_key(|a| almide_float_order_key(f(a.clone())));
    v
}
pub fn almide_rt_list_sum(xs: &[i64]) -> i64 { xs.iter().fold(0i64, |a, &b| a.wrapping_add(b)) }
pub fn almide_rt_list_sum_float(xs: &[f64]) -> f64 { xs.iter().sum() }
pub fn almide_rt_list_product(xs: &[i64]) -> i64 { xs.iter().fold(1i64, |a, &b| a.wrapping_mul(b)) }
pub fn almide_rt_list_product_float(xs: &[f64]) -> f64 { xs.iter().product() }
pub fn almide_rt_list_min<T: Ord + Clone>(xs: &[T]) -> Option<T> { xs.iter().min().cloned() }
pub fn almide_rt_list_max<T: Ord + Clone>(xs: &[T]) -> Option<T> { xs.iter().max().cloned() }
pub fn almide_rt_list_chunk<T: Clone>(xs: &[T], n: i64) -> AlmideList<AlmideList<T>> { if n <= 0 { almide_abort("chunk size must be positive"); } xs.chunks(n as usize).map(|c| AlmideList::from(c)).collect() }
pub fn almide_rt_list_dedup<T: Clone + PartialEq>(xs: &[T]) -> AlmideList<T> { let mut r = AlmideList::new(); for x in xs { if r.last() != Some(x) { r.push(x.clone()); } } r }
pub fn almide_rt_list_unique<T: Clone + PartialEq + 'static>(xs: &[T]) -> AlmideList<T> {
    let mut seen: AlmideMap<T, ()> = AlmideMap::new();
    let mut r = AlmideList::new();
    for x in xs {
        if x != x { r.push(x.clone()); continue; }
        if !seen.contains_key(x) { seen.insert(x.clone(), ()); r.push(x.clone()); }
    }
    r
}
pub fn almide_rt_list_set<T: Clone>(xs: &[T], i: i64, x: T) -> AlmideList<T> { let mut r = AlmideList::from(xs); if let Some(s) = r.get_mut(i as usize) { *s = x; } r }
pub fn almide_rt_list_swap<T: Clone>(xs: &[T], i: i64, j: i64) -> AlmideList<T> { let mut r = AlmideList::from(xs); let (a, b) = (i as usize, j as usize); if a < r.len() && b < r.len() { r.swap(a, b); } r }

pub fn almide_rt_list_map<A: Clone, B: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> B>) -> AlmideList<B> { let f = move |a| f(a); xs.into_iter().map(f).collect() }
pub fn almide_rt_list_filter<A: Clone>(mut xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> bool>) -> AlmideList<A> { let f = move |a| f(a); xs.retain(|x| f(x.clone())); xs }
pub fn almide_rt_list_fold<A: Clone, B: Clone>(xs: AlmideList<A>, init: B, f: std::rc::Rc<dyn Fn(B, A) -> B>) -> B { let f = move |a, b| f(a, b); xs.into_iter().fold(init, f) }
pub fn almide_rt_list_find<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A) -> bool>) -> Option<A> { let f = move |a| f(a); xs.iter().find(|x| f((*x).clone())).cloned() }
pub fn almide_rt_list_any<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A) -> bool>) -> bool { let f = move |a| f(a); xs.iter().any(|x| f(x.clone())) }
pub fn almide_rt_list_all<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A) -> bool>) -> bool { let f = move |a| f(a); xs.iter().all(|x| f(x.clone())) }
pub fn almide_rt_list_each<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A)>) { let f = move |a| f(a); for x in xs { f(x.clone()); } }
pub fn almide_rt_list_count<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A) -> bool>) -> i64 { let f = move |a| f(a); xs.iter().filter(|x| f((*x).clone())).count() as i64 }
pub fn almide_rt_list_enumerate<T: Clone>(xs: AlmideList<T>) -> AlmideList<(i64, T)> { xs.into_iter().enumerate().map(|(i, x)| (i as i64, x)).collect() }
pub fn almide_rt_list_zip<T: Clone, U: Clone>(a: AlmideList<T>, b: AlmideList<U>) -> AlmideList<(T, U)> { a.into_iter().zip(b.into_iter()).collect() }
pub fn almide_rt_list_zip_with<A: Clone, B: Clone, C: Clone>(a: AlmideList<A>, b: AlmideList<B>, f: std::rc::Rc<dyn Fn(A, B) -> C>) -> AlmideList<C> { let f = move |a, b| f(a, b); a.into_iter().zip(b.into_iter()).map(|(x, y)| f(x, y)).collect() }
pub fn almide_rt_list_flatten<T: Clone>(xs: &[AlmideList<T>]) -> AlmideList<T> { xs.iter().flatten().cloned().collect() }
pub fn almide_rt_list_flat_map<A: Clone, B: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> AlmideList<B>>) -> AlmideList<B> {
    let f = move |a| f(a);
    let n = xs.len();
    let mut out: AlmideList<B> = AlmideList::new();
    for a in xs {
        let mut part = f(a);
        if out.capacity() == 0 {
            let _ = out.try_reserve(n.saturating_mul(part.len()));
        }
        out.append(&mut part);
    }
    out
}
pub fn almide_rt_list_flat_map_arr<A: Clone, B: Clone, const N: usize, F: Fn(A) -> [B; N]>(xs: AlmideList<A>, f: F) -> AlmideList<B> {
    let mut out = AlmideList::with_capacity(xs.len().saturating_mul(N));
    for x in xs { out.extend(f(x)); }
    out
}
pub fn almide_rt_list_flat_map_effect<A: Clone, B: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> Result<AlmideList<B>, AlmideString>>) -> Result<AlmideList<B>, AlmideString> { let __almide_r: Result<AlmideList<B>, String> = (|| { let f = move |a| f(a); let mut r = AlmideList::new(); for x in xs { r.extend(f(x)?); } Ok(r) })(); __almide_r.map_err(Into::into) }
pub fn almide_rt_list_filter_map<A: Clone, B: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> Option<B>>) -> AlmideList<B> { let f = move |a| f(a); xs.into_iter().filter_map(f).collect() }
pub fn almide_rt_list_find_index<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A) -> bool>) -> Option<i64> { let f = move |a| f(a); xs.iter().position(|x| f(x.clone())).map(|i| i as i64) }
pub fn almide_list_count(n: i64) -> usize { n.max(0) as usize }
pub fn almide_rt_list_take<T: Clone>(xs: &[T], n: i64) -> AlmideList<T> { xs.iter().take(almide_list_count(n)).cloned().collect() }
pub fn almide_rt_list_drop<T: Clone>(xs: &[T], n: i64) -> AlmideList<T> { xs.iter().skip(almide_list_count(n)).cloned().collect() }
pub fn almide_rt_list_take_while<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A) -> bool>) -> AlmideList<A> { let f = move |a| f(a); xs.iter().take_while(|x| f((*x).clone())).cloned().collect() }
pub fn almide_rt_list_drop_while<A: Clone>(xs: &[A], f: std::rc::Rc<dyn Fn(A) -> bool>) -> AlmideList<A> { let f = move |a| f(a); xs.iter().skip_while(|x| f((*x).clone())).cloned().collect() }
pub fn almide_rt_list_partition<A: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> bool>) -> (AlmideList<A>, AlmideList<A>) { let f = move |a| f(a); xs.into_iter().partition(|x| f(x.clone())) }
pub fn almide_rt_list_group_by<A: Clone, B: PartialEq + Clone + 'static>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> B>) -> AlmideMap<B, AlmideList<A>> {
    let f = move |a| f(a);
    let mut m: AlmideMap<B, AlmideList<A>> = AlmideMap::new();
    for x in xs {
        let k = f(x.clone());
        if let Some(g) = m.get_mut(&k) { g.push(x); } else { m.insert(k, almide_list![x]); }
    }
    m
}
pub fn almide_rt_list_group_count<A: Clone, B: PartialEq + 'static + Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> B>) -> AlmideMap<B, i64> {
    let f = move |a| f(a);
    let mut m: AlmideMap<B, i64> = AlmideMap::new();
    for x in xs {
        m.upsert_with(f(x), 0, |c| c + 1);
    }
    m
}
pub fn almide_rt_list_slice<T: Clone>(xs: &[T], start: i64, end: i64) -> AlmideList<T> { let s = almide_list_count(start); let e = almide_list_count(end).min(xs.len()); if s >= e { almide_list![] } else { AlmideList::from(&xs[s..e]) } }
pub fn almide_rt_list_insert<T: Clone>(mut xs: AlmideList<T>, i: i64, x: T) -> AlmideList<T> { let idx = (i as usize).min(xs.len()); xs.insert(idx, x); xs }
pub fn almide_rt_list_remove_at<T: Clone>(mut xs: AlmideList<T>, i: i64) -> AlmideList<T> { if (i as usize) < xs.len() { xs.remove(i as usize); } xs }
pub fn almide_rt_list_update<A: Clone>(mut xs: AlmideList<A>, i: i64, f: std::rc::Rc<dyn Fn(A) -> A>) -> AlmideList<A> { let f = move |a| f(a); if let Some(s) = xs.get_mut(i as usize) { *s = f(s.clone()); } xs }
pub fn almide_rt_list_intersperse<T: Clone>(xs: AlmideList<T>, sep: T) -> AlmideList<T> { let mut r = AlmideList::new(); for (i, x) in xs.into_iter().enumerate() { if i > 0 { r.push(sep.clone()); } r.push(x); } r }
pub const ALMIDE_LIST_REPEAT_MAX_ELEMS: i64 = (1 << 31) / 8;
#[inline(never)]
pub fn almide_rt_list_repeat<T: Clone>(x: T, n: i64) -> AlmideList<T> {
    if n > ALMIDE_LIST_REPEAT_MAX_ELEMS {
        almide_abort("repeat result too large");
    }
    almide_list![x; n.max(0) as usize]
}
pub fn almide_rt_list_range(start: i64, end: i64) -> AlmideList<i64> {
    let count = end.saturating_sub(start).max(0) as usize;
    let mut v: AlmideList<i64> = AlmideList::new();
    if v.try_reserve_exact(count).is_err() {
        almide_abort_oom();
    }
    v.extend(start..end);
    v
}
pub fn almide_rt_list_reduce<A: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A, A) -> A>) -> Option<A> { let f = move |a, b| f(a, b); xs.into_iter().reduce(f) }
pub fn almide_rt_list_scan<A: Clone, B: Clone>(xs: AlmideList<A>, init: B, f: std::rc::Rc<dyn Fn(B, A) -> B>) -> AlmideList<B> { let f = move |a, b| f(a, b); let mut r = AlmideList::new(); let mut a = init; for x in xs { a = f(a, x); r.push(a.clone()); } r }
pub fn almide_rt_list_sort_by<A: Clone, B: Ord + Clone>(mut xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> B>) -> AlmideList<A> {
    if xs.len() == 1 { let _ = f(xs[0].clone()); }
    xs.sort_by_cached_key(|x| f(x.clone()));
    xs
}
pub fn almide_rt_list_fold_effect<A: Clone, B: Clone>(xs: AlmideList<A>, init: B, f: std::rc::Rc<dyn Fn(B, A) -> Result<B, AlmideString>>) -> Result<B, AlmideString> { let __almide_r: Result<B, String> = (|| { let f = move |a, b| f(a, b); let mut a = init; for x in xs { a = f(a, x)?; } Ok(a) })(); __almide_r.map_err(Into::into) }
pub fn almide_rt_list_map_effect<A: Clone, B: Clone>(xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> Result<B, AlmideString>>) -> Result<AlmideList<B>, AlmideString> { let __almide_r: Result<AlmideList<B>, AlmideString> = (|| { let f = move |a| f(a); xs.into_iter().map(f).collect() })(); __almide_r.map_err(Into::into) }

pub fn almide_rt_list_take_end<T: Clone>(xs: &[T], n: i64) -> AlmideList<T> {
    let start = xs.len() - almide_list_count(n).min(xs.len());
    AlmideList::from(&xs[start..])
}
pub fn almide_rt_list_drop_end<T: Clone>(xs: &[T], n: i64) -> AlmideList<T> {
    let end = xs.len() - almide_list_count(n).min(xs.len());
    AlmideList::from(&xs[..end])
}

pub fn almide_rt_list_take_owned<T: Clone>(mut xs: AlmideList<T>, n: i64) -> AlmideList<T> { xs.truncate(almide_list_count(n)); xs }
pub fn almide_rt_list_drop_owned<T: Clone>(mut xs: AlmideList<T>, n: i64) -> AlmideList<T> { let k = almide_list_count(n).min(xs.len()); xs.drain(..k); xs }
pub fn almide_rt_list_take_while_owned<A: Clone>(mut xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> bool>) -> AlmideList<A> { let k = xs.iter().take_while(|x| f((*x).clone())).count(); xs.truncate(k); xs }
pub fn almide_rt_list_drop_while_owned<A: Clone>(mut xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> bool>) -> AlmideList<A> { let k = xs.iter().take_while(|x| f((*x).clone())).count(); xs.drain(..k); xs }
pub fn almide_rt_list_find_owned<A: Clone>(mut xs: AlmideList<A>, f: std::rc::Rc<dyn Fn(A) -> bool>) -> Option<A> { let i = xs.iter().position(|x| f(x.clone()))?; Some(xs.swap_remove(i)) }
pub fn almide_rt_list_slice_owned<T: Clone>(mut xs: AlmideList<T>, start: i64, end: i64) -> AlmideList<T> { let s = almide_list_count(start); let e = almide_list_count(end).min(xs.len()); if s >= e { return AlmideList::new(); } xs.truncate(e); xs.drain(..s); xs }
pub fn almide_rt_list_take_end_owned<T: Clone>(mut xs: AlmideList<T>, n: i64) -> AlmideList<T> { let start = xs.len() - almide_list_count(n).min(xs.len()); xs.drain(..start); xs }
pub fn almide_rt_list_drop_end_owned<T: Clone>(mut xs: AlmideList<T>, n: i64) -> AlmideList<T> { let end = xs.len() - almide_list_count(n).min(xs.len()); xs.truncate(end); xs }
pub fn almide_rt_list_set_owned<T: Clone>(mut xs: AlmideList<T>, i: i64, x: T) -> AlmideList<T> { if let Some(s) = xs.get_mut(i as usize) { *s = x; } xs }
pub fn almide_rt_list_swap_owned<T: Clone>(mut xs: AlmideList<T>, i: i64, j: i64) -> AlmideList<T> { let (a, b) = (i as usize, j as usize); if a < xs.len() && b < xs.len() { xs.swap(a, b); } xs }
pub fn almide_rt_list_unique_by<T: Clone, K: PartialEq + 'static + Clone>(xs: AlmideList<T>, f: std::rc::Rc<dyn Fn(T) -> K>) -> AlmideList<T> {
    let f = move |a| f(a);
    let mut seen: AlmideMap<K, ()> = AlmideMap::new();
    let mut result = AlmideList::new();
    for x in xs {
        let k = f(x.clone());
        if k != k { result.push(x); continue; }
        if !seen.contains_key(&k) { seen.insert(k, ()); result.push(x); }
    }
    result
}
pub fn almide_rt_list_window<T: Clone>(xs: &[T], n: i64) -> AlmideList<AlmideList<T>> {
    if n <= 0 { almide_abort("window size must be positive"); }
    if (n as usize) > xs.len() { return almide_list![]; }
    xs.windows(n as usize).map(|w| AlmideList::from(w)).collect()
}

const ALMIDE_PARALLEL_THRESHOLD: usize = 2;

/// `ALMIDE_FAN_SEQUENTIAL` — set (non-empty, not "0") means every parallel
/// twin takes its sequential path. Read once; the value is process-wide.
pub fn almide_rt_list_par_sequential() -> bool {
    static SEQ: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SEQ.get_or_init(|| {
        std::env::var("ALMIDE_FAN_SEQUENTIAL").map(|v| !v.is_empty() && v != "0").unwrap_or(false)
    })
}

/// Worker count for `len` items: one per available core, never more than `len`.
/// `ALMIDE_FAN_THREADS=N` (read once) caps it further — the thread-scaling
/// lever #3003 measures both legs with; the result is the same at any N.
pub fn almide_rt_list_par_workers(len: usize) -> usize {
    static CAP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cap = *CAP.get_or_init(|| {
        std::env::var("ALMIDE_FAN_THREADS").ok().and_then(|v| v.parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(usize::MAX)
    });
    static CPUS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cpus = *CPUS.get_or_init(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1));
    cpus.max(1).min(cap).min(len.max(1))
}

pub const ALMIDE_FAN_OFFER_NS: u128 = 1_500;
pub const ALMIDE_FAN_WORKER_NS: u128 = 700;

/// The worker count for an offer of `n` elements whose site last measured
/// `per_elem` ns per element (`None` = its first offer): >= 2 = go parallel
/// on that many workers, 1 = stay sequential.
pub fn almide_rt_fan_plan(n: usize, per_elem: Option<u128>) -> usize {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let off = *OFF.get_or_init(|| std::env::var("ALMIDE_FAN_COST_OFF").map(|v| !v.is_empty() && v != "0").unwrap_or(false));
    let Some(t) = per_elem.filter(|_| !off) else { return almide_rt_list_par_workers(n) };
    let mut best = (1usize, 0u128);
    for w in 2..=almide_rt_list_par_workers(n) {
        let saved = t.saturating_mul((n - n.div_ceil(w)) as u128);
        let cost = ALMIDE_FAN_OFFER_NS + ALMIDE_FAN_WORKER_NS * w as u128;
        if saved > cost && saved - cost > best.1 {
            best = (w, saved - cost);
        }
    }
    best.0
}

struct AlmideFanSite {
    key: std::sync::atomic::AtomicUsize,
    t: std::sync::atomic::AtomicU64,
    skip: std::sync::atomic::AtomicU32,
}

const ALMIDE_FAN_SITE_EMPTY: AlmideFanSite = AlmideFanSite {
    key: std::sync::atomic::AtomicUsize::new(0),
    t: std::sync::atomic::AtomicU64::new(0),
    skip: std::sync::atomic::AtomicU32::new(0),
};
static ALMIDE_FAN_SITES: [AlmideFanSite; 256] = [ALMIDE_FAN_SITE_EMPTY; 256];

fn almide_fan_site(site: usize, insert: bool) -> Option<&'static AlmideFanSite> {
    use std::sync::atomic::Ordering;
    let n = ALMIDE_FAN_SITES.len();
    let mut i = ((site as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as usize % n;
    for _ in 0..n {
        let e = &ALMIDE_FAN_SITES[i];
        match e.key.load(Ordering::Acquire) {
            k if k == site => return Some(e),
            0 if !insert => return None,
            0 => match e.key.compare_exchange(0, site, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(e),
                Err(k) if k == site => return Some(e),
                Err(_) => {}
            },
            _ => {}
        }
        i = (i + 1) % n;
    }
    None
}

const ALMIDE_FAN_RESAMPLE: u32 = 16;
const ALMIDE_FAN_RESAMPLE_PAR: u32 = 8;
const ALMIDE_FAN_PROBE: u32 = u32::MAX;

#[cfg(all(any(target_os = "linux", target_os = "macos"), target_pointer_width = "64"))]
fn almide_fan_cpu_ns() -> u64 {
    almide_rt_sys_ffi::thread_cpu_ns().unwrap_or(0)
}
#[cfg(not(all(any(target_os = "linux", target_os = "macos"), target_pointer_width = "64")))]
fn almide_fan_cpu_ns() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

fn almide_fan_clock_cost() -> u64 {
    static COST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *COST.get_or_init(|| {
        (0..16).map(|_| {
            let a = almide_fan_cpu_ns();
            almide_fan_cpu_ns().wrapping_sub(a)
        }).min().unwrap_or(0)
    })
}

fn almide_fan_cpu_since(t0: u64) -> u64 {
    almide_fan_cpu_ns().wrapping_sub(t0).saturating_sub(almide_fan_clock_cost())
}

struct AlmideFanClock {
    warm: [std::sync::atomic::AtomicU64; 2],
    cold: [std::sync::atomic::AtomicU64; 2],
    site: usize,
    n: usize,
    measure: bool,
    parallel: bool,
}

impl AlmideFanClock {
    fn offer(site: usize, n: usize) -> (usize, Self) {
        let z = || std::sync::atomic::AtomicU64::new(0);
        use std::sync::atomic::Ordering;
        let known = almide_fan_site(site, false).and_then(|e| match e.t.load(Ordering::Acquire) {
            0 => None,
            t => Some((e, u128::from(t - 1))),
        });
        let (workers, measure) = match known {
            Some((e, _)) if e.skip.load(Ordering::Relaxed) == ALMIDE_FAN_PROBE
                && e.skip.compare_exchange(ALMIDE_FAN_PROBE, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok() => (1, true),
            Some((e, t)) => {
                let mut k = e.skip.load(Ordering::Relaxed);
                let skipped = loop {
                    if k == 0 || k == ALMIDE_FAN_PROBE {
                        break false;
                    }
                    match e.skip.compare_exchange_weak(k, k - 1, Ordering::Relaxed, Ordering::Relaxed) {
                        Ok(_) => break true,
                        Err(now) => k = now,
                    }
                };
                (almide_rt_fan_plan(n, Some(t)), !skipped)
            }
            None => (almide_rt_fan_plan(n, None), true),
        };
        (workers, AlmideFanClock { warm: [z(), z()], cold: [z(), z()], site, n, measure, parallel: workers >= 2 })
    }

    fn add(cell: &[std::sync::atomic::AtomicU64; 2], ns: u64, n: u64) {
        cell[0].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
        cell[1].fetch_add(n, std::sync::atomic::Ordering::Relaxed);
    }

    fn calling<R>(&self, g: impl FnOnce() -> (R, usize)) -> R {
        if !self.measure {
            return g().0;
        }
        let t0 = almide_fan_cpu_ns();
        let (r, n) = g();
        Self::add(&self.warm, almide_fan_cpu_since(t0), n as u64);
        r
    }

    fn worker<T>(&self, items: impl IntoIterator<Item = T>, mut each: impl FnMut(T) -> Option<bool>) {
        if !self.measure {
            for x in items {
                if each(x) != Some(true) { break; }
            }
            return;
        }
        let mut it = items.into_iter();
        let Some(first) = it.next() else { return };
        let t0 = almide_fan_cpu_ns();
        let go = each(first);
        let t1 = almide_fan_cpu_ns();
        if go.is_some() {
            Self::add(&self.cold, t1.wrapping_sub(t0).saturating_sub(almide_fan_clock_cost()), 1);
        }
        if go != Some(true) {
            return;
        }
        let mut n = 0u64;
        for x in it {
            match each(x) {
                Some(go_on) => {
                    n += 1;
                    if !go_on { break; }
                }
                None => break,
            }
        }
        Self::add(&self.warm, almide_fan_cpu_since(t1), n);
    }

    fn record(self) {
        if !self.measure {
            return;
        }
        let [w, wn] = self.warm.map(|a| a.into_inner());
        let [c, cn] = self.cold.map(|a| a.into_inner());
        let (ns, n) = if wn > 0 { (w, wn) } else { (c, cn) };
        if n > 0 {
            let t = u128::from(ns) / u128::from(n);
            let Some(e) = almide_fan_site(self.site, true) else { return };
            let was_sequential = match e.t.load(std::sync::atomic::Ordering::Acquire) {
                0 => false,
                old => almide_rt_fan_plan(self.n, Some(u128::from(old - 1))) < 2,
            };
            let skip = if almide_rt_fan_plan(self.n, Some(t)) < 2 {
                ALMIDE_FAN_RESAMPLE - 1
            } else if self.parallel && (wn == 0 || almide_rt_fan_plan(self.n, Some(t / 2)) < 2) {
                ALMIDE_FAN_PROBE
            } else if !self.parallel && was_sequential {
                ALMIDE_FAN_PROBE
            } else {
                ALMIDE_FAN_RESAMPLE_PAR - 1
            };
            e.skip.store(skip, std::sync::atomic::Ordering::Relaxed);
            e.t.store(u64::try_from(t).unwrap_or(u64::MAX - 1) + 1, std::sync::atomic::Ordering::Release);
        }
    }
}

fn almide_fan_panic_if_any(group: &AlmideFanGroup, outcomes: std::vec::Vec<std::thread::Result<()>>) {
    almide_fan_resume_abort(group);
    if outcomes.iter().any(Result::is_err) {
        panic!("a scoped thread panicked");
    }
}

fn almide_fan_block(n: usize, workers: usize) -> usize {
    n.div_ceil(workers * 4).max(1)
}

fn almide_fan_deal<'a, T: Send + 'a>(blocks: std::vec::Vec<T>, workers: usize, work: impl Fn(&mut dyn Iterator<Item = T>) + Sync + 'a) -> std::vec::Vec<std::thread::Result<()>> {
    use std::sync::atomic::Ordering;
    let queue = AlmideFanBlocks::new(blocks);
    let gate = AlmideFanGate {
        parent: ALMIDE_FAN_IN_GATE.with(std::cell::Cell::get),
        inside: std::sync::atomic::AtomicUsize::new(0),
        next: std::sync::atomic::AtomicUsize::new(0),
        len: queue.cells.len(),
        caller: std::thread::current(),
        parking: std::sync::atomic::AtomicBool::new(false),
        counted: std::sync::atomic::AtomicBool::new(false),
        panics: std::sync::Mutex::new(std::vec::Vec::new()),
        take: std::cell::UnsafeCell::new(None),
    };
    let me: &AlmideFanGate = &gate;
    let take = || {
        struct Restore(*const AlmideFanGate);
        impl Drop for Restore {
            fn drop(&mut self) {
                ALMIDE_FAN_IN_GATE.with(|g| g.set(self.0));
            }
        }
        let Some(first) = queue.take(me.draw()) else { return false };
        let _restore = Restore(ALMIDE_FAN_IN_GATE.with(|g| g.replace(me as *const AlmideFanGate)));
        let mut next = std::iter::once(first).chain(std::iter::from_fn(|| queue.take(me.draw())));
        work(&mut next);
        true
    };
    let take: &(dyn Fn() -> bool + Sync + '_) = &take;
    // SAFETY: (the lifetime erasure) a helper calls `take` only from inside
    // the gate, which it can enter only while the gate is published; this
    // function withdraws it and waits until no helper is inside before it
    // returns — so no call outlives the borrow. Written before publishing.
    unsafe {
        *gate.take.get() = Some(std::mem::transmute::<*const (dyn Fn() -> bool + Sync + '_), *const (dyn Fn() -> bool + Sync + 'static)>(take as *const _));
    }
    let _running = AlmideFanRunning::enter();
    gate.counted.store(true, Ordering::SeqCst);
    ALMIDE_FAN_OPEN_BLOCKS.fetch_add(1, Ordering::SeqCst);
    let slot = almide_fan_publish(&gate);
    if slot.is_none() {
        gate.counted.store(false, Ordering::SeqCst);
        ALMIDE_FAN_OPEN_BLOCKS.fetch_sub(1, Ordering::SeqCst);
    } else {
        almide_fan_pool_wake(workers.saturating_sub(1));
    }
    let mine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(take)).map(|_| ());
    almide_abort_caught();
    almide_stdout_flush();
    if let Some(slot) = slot {
        almide_fan_withdraw(slot);
    }
    let root = gate.root();
    almide_fan_wait(
        || {
            if gate.inside.load(Ordering::SeqCst) == 0 {
                return true;
            }
            if let Some(other) = almide_fan_steal(|g| std::ptr::eq(g.root(), root)) {
                let sink = almide_fan_current();
                almide_fan_help(other);
                almide_fan_adopt(sink);
            }
            false
        },
        || {
            gate.parking.store(true, Ordering::SeqCst);
            if gate.inside.load(Ordering::SeqCst) != 0 {
                almide_fan_park();
            }
        },
    );
    let mut outcomes = ::std::vec![mine];
    outcomes.append(&mut gate.panics.lock().unwrap_or_else(|e| e.into_inner()));
    outcomes
}

const ALMIDE_FAN_SPIN: std::time::Duration = std::time::Duration::from_micros(50);

fn almide_fan_wait(mut done: impl FnMut() -> bool, mut sleep: impl FnMut()) {
    let mut start: Option<std::time::Instant> = None;
    let mut polls = 0u32;
    while !done() {
        polls = polls.wrapping_add(1);
        if polls % 64 == 0 {
            let t0 = *start.get_or_insert_with(std::time::Instant::now);
            if t0.elapsed() >= ALMIDE_FAN_SPIN {
                sleep();
                continue;
            }
        }
        std::hint::spin_loop();
    }
}

fn almide_fan_park() {
    std::thread::park_timeout(std::time::Duration::from_millis(1));
}

struct AlmideFanBlocks<T> {
    cells: std::vec::Vec<std::sync::Mutex<Option<T>>>,
}

impl<T> AlmideFanBlocks<T> {
    fn new(blocks: std::vec::Vec<T>) -> Self {
        AlmideFanBlocks { cells: blocks.into_iter().map(|b| std::sync::Mutex::new(Some(b))).collect() }
    }

    fn take(&self, i: usize) -> Option<T> {
        self.cells.get(i).and_then(|c| c.lock().unwrap_or_else(|e| e.into_inner()).take())
    }
}

std::thread_local! {
    static ALMIDE_FAN_IN_GATE: std::cell::Cell<*const AlmideFanGate> = const { std::cell::Cell::new(std::ptr::null()) };
}

struct AlmideFanGate {
    parent: *const AlmideFanGate,
    inside: std::sync::atomic::AtomicUsize,
    next: std::sync::atomic::AtomicUsize,
    len: usize,
    counted: std::sync::atomic::AtomicBool,
    caller: std::thread::Thread,
    parking: std::sync::atomic::AtomicBool,
    panics: std::sync::Mutex<std::vec::Vec<std::thread::Result<()>>>,
    /// (see the SAFETY note there).
    take: std::cell::UnsafeCell<Option<*const (dyn Fn() -> bool + Sync)>>,
}

// SAFETY: `take` points at a `Sync` closure, written before the gate is
// shared and called from other threads only under the gate protocol above;
// `parent` is only read, and outlives the gate.
unsafe impl Sync for AlmideFanGate {}

impl AlmideFanGate {
    fn draw(&self) -> usize {
        use std::sync::atomic::Ordering;
        let i = self.next.fetch_add(1, Ordering::Relaxed);
        if i == self.len && self.counted.load(Ordering::SeqCst) {
            ALMIDE_FAN_OPEN_BLOCKS.fetch_sub(1, Ordering::SeqCst);
        }
        i
    }

    fn root(&self) -> &AlmideFanGate {
        let mut g = self;
        // SAFETY: a parent outlives its children (see `parent`).
        while let Some(p) = unsafe { g.parent.as_ref() } {
            g = p;
        }
        g
    }
}

static ALMIDE_FAN_RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

std::thread_local! {
    static ALMIDE_FAN_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

struct AlmideFanRunning;

impl AlmideFanRunning {
    fn enter() -> Self {
        if ALMIDE_FAN_DEPTH.with(|d| d.replace(d.get() + 1)) == 0 {
            ALMIDE_FAN_RUNNING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        AlmideFanRunning
    }

    fn enter_if_free() -> Option<Self> {
        use std::sync::atomic::Ordering;
        let cores = almide_rt_list_par_workers(usize::MAX);
        let mut r = ALMIDE_FAN_RUNNING.load(Ordering::SeqCst);
        loop {
            if r >= cores {
                return None;
            }
            match ALMIDE_FAN_RUNNING.compare_exchange_weak(r, r + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => break,
                Err(now) => r = now,
            }
        }
        ALMIDE_FAN_DEPTH.with(|d| d.set(d.get() + 1));
        Some(AlmideFanRunning)
    }
}

impl Drop for AlmideFanRunning {
    fn drop(&mut self) {
        if ALMIDE_FAN_DEPTH.with(|d| d.replace(d.get() - 1)) == 1 {
            ALMIDE_FAN_RUNNING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

fn almide_fan_help(gate: *const AlmideFanGate) {
    use std::sync::atomic::Ordering;
    let (caller, inside) = {
        // SAFETY: this helper is inside the gate (it entered through
        // `almide_fan_steal`), so the offer has not returned and the gate is
        // alive until the decrement below; this borrow is not used after it.
        let gate = unsafe { &*gate };
        // SAFETY: inside the gate, the closure is alive; it was written
        // before the gate was published.
        let take = unsafe { &*(*gate.take.get()).expect("set before the gate is published") };
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(take));
        almide_abort_caught();
        if !matches!(outcome, Ok(false)) {
            almide_fan_adopt(None);
            almide_stdout_flush();
        }
        if let Err(panic) = outcome {
            gate.panics.lock().unwrap_or_else(|e| e.into_inner()).push(Err(panic));
        }
        (gate.parking.load(Ordering::SeqCst).then(|| gate.caller.clone()), &gate.inside)
    };
    if inside.fetch_sub(1, Ordering::SeqCst) == 1 {
        if let Some(caller) = caller {
            caller.unpark();
        }
    }
}

struct AlmideFanSlot {
    gate: std::sync::atomic::AtomicPtr<AlmideFanGate>,
    readers: std::sync::atomic::AtomicUsize,
}

const ALMIDE_FAN_SLOT_EMPTY: AlmideFanSlot = AlmideFanSlot {
    gate: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
    readers: std::sync::atomic::AtomicUsize::new(0),
};
static ALMIDE_FAN_SLOTS: [AlmideFanSlot; 64] = [ALMIDE_FAN_SLOT_EMPTY; 64];
static ALMIDE_FAN_HIGH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static ALMIDE_FAN_OPEN_BLOCKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn almide_fan_publish(gate: &AlmideFanGate) -> Option<usize> {
    use std::sync::atomic::Ordering;
    let p = gate as *const AlmideFanGate as *mut AlmideFanGate;
    let i = ALMIDE_FAN_SLOTS.iter().position(|s| s.gate.compare_exchange(std::ptr::null_mut(), p, Ordering::SeqCst, Ordering::Relaxed).is_ok())?;
    ALMIDE_FAN_HIGH.fetch_max(i + 1, Ordering::SeqCst);
    Some(i)
}

fn almide_fan_withdraw(i: usize) {
    use std::sync::atomic::Ordering;
    let slot = &ALMIDE_FAN_SLOTS[i];
    slot.gate.store(std::ptr::null_mut(), Ordering::SeqCst);
    while slot.readers.load(Ordering::SeqCst) > 0 {
        std::hint::spin_loop();
    }
}

fn almide_fan_steal(which: impl Fn(&AlmideFanGate) -> bool) -> Option<*const AlmideFanGate> {
    use std::sync::atomic::Ordering;
    if ALMIDE_FAN_OPEN_BLOCKS.load(Ordering::Relaxed) == 0 {
        return None;
    }
    for slot in &ALMIDE_FAN_SLOTS[..ALMIDE_FAN_HIGH.load(Ordering::Relaxed)] {
        if slot.gate.load(Ordering::Relaxed).is_null() {
            continue;
        }
        slot.readers.fetch_add(1, Ordering::SeqCst);
        let p = slot.gate.load(Ordering::SeqCst);
        // SAFETY: a non-null pointer read under `readers` is a gate whose
        // caller has not finished withdrawing it, so it is alive; once
        // entered, the caller waits for this thread to leave.
        let entered = unsafe { p.as_ref() }.filter(|g| {
            g.next.load(Ordering::Relaxed) < g.len && which(g) && {
                g.inside.fetch_add(1, Ordering::SeqCst);
                true
            }
        });
        slot.readers.fetch_sub(1, Ordering::SeqCst);
        if let Some(g) = entered {
            return Some(g as *const AlmideFanGate);
        }
    }
    None
}

struct AlmideFanPool {
    hands: Box<[AlmideFanHand]>,
    started: std::sync::atomic::AtomicUsize,
    polling: std::sync::atomic::AtomicUsize,
    spawning: std::sync::Mutex<()>,
}

struct AlmideFanHand {
    parked: std::sync::atomic::AtomicBool,
    thread: std::sync::OnceLock<std::thread::Thread>,
}

fn almide_fan_pool() -> &'static AlmideFanPool {
    static POOL: std::sync::OnceLock<AlmideFanPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let cap = almide_rt_list_par_workers(usize::MAX).saturating_sub(1).max(1);
        AlmideFanPool {
            hands: (0..cap).map(|_| AlmideFanHand {
                parked: std::sync::atomic::AtomicBool::new(false),
                thread: std::sync::OnceLock::new(),
            }).collect(),
            started: std::sync::atomic::AtomicUsize::new(0),
            polling: std::sync::atomic::AtomicUsize::new(0),
            spawning: std::sync::Mutex::new(()),
        }
    })
}

fn almide_fan_hand_loop(hand: &'static AlmideFanHand) {
    use std::sync::atomic::Ordering;
    let polling = &almide_fan_pool().polling;
    loop {
        let mut gate = None;
        let mut running = None;
        almide_fan_wait(
            || {
                if ALMIDE_FAN_OPEN_BLOCKS.load(Ordering::Relaxed) == 0 {
                    return false;
                }
                let Some(r) = AlmideFanRunning::enter_if_free() else {
                    std::thread::yield_now();
                    return false;
                };
                gate = almide_fan_steal(|_| true);
                running = gate.is_some().then_some(r);
                gate.is_some()
            },
            || {
                polling.fetch_sub(1, Ordering::SeqCst);
                hand.parked.store(true, Ordering::SeqCst);
                if ALMIDE_FAN_OPEN_BLOCKS.load(Ordering::SeqCst) == 0 {
                    std::thread::park();
                }
                hand.parked.store(false, Ordering::SeqCst);
                polling.fetch_add(1, Ordering::SeqCst);
            },
        );
        polling.fetch_sub(1, Ordering::SeqCst);
        if let Some(gate) = gate {
            almide_fan_help(gate);
        }
        drop(running);
        polling.fetch_add(1, Ordering::SeqCst);
    }
}

fn almide_fan_pool_wake(helpers: usize) {
    use std::sync::atomic::Ordering;
    if helpers == 0 {
        return;
    }
    let pool = almide_fan_pool();
    let mut short = helpers.saturating_sub(pool.polling.load(Ordering::SeqCst));
    if short == 0 {
        return;
    }
    for hand in &pool.hands[..pool.started.load(Ordering::Acquire)] {
        if short == 0 {
            return;
        }
        if hand.parked.swap(false, Ordering::SeqCst) {
            if let Some(t) = hand.thread.get() {
                t.unpark();
            }
            short -= 1;
        }
    }
    if pool.started.load(Ordering::Acquire) == pool.hands.len() {
        return;
    }
    let _spawning = pool.spawning.lock().unwrap_or_else(|e| e.into_inner());
    while short > 0 {
        let i = pool.started.load(Ordering::Acquire);
        if i == pool.hands.len() {
            return;
        }
        pool.polling.fetch_add(1, Ordering::SeqCst);
        let spawned = almide_worker_thread().spawn(move || almide_fan_hand_loop(&almide_fan_pool().hands[i]));
        let Ok(handle) = spawned else {
            pool.polling.fetch_sub(1, Ordering::SeqCst);
            return;
        };
        let _ = pool.hands[i].thread.set(handle.thread().clone());
        pool.started.store(i + 1, Ordering::Release);
        short -= 1;
    }
}

pub fn almide_rt_list_par_map<A: Send + Sync + Clone, B: Send + Clone, F: Fn(A) -> B + Send + Sync>(xs: AlmideList<A>, f: F) -> AlmideList<B> {
    xs.almide_share();
    if xs.len() < ALMIDE_PARALLEL_THRESHOLD || almide_rt_list_par_sequential() {
        return xs.into_iter().map(&f).collect();
    }
    let site = almide_rt_list_par_map::<A, B, F> as fn(AlmideList<A>, F) -> AlmideList<B> as usize;
    let n = xs.len();
    let (workers, clock) = AlmideFanClock::offer(site, n);
    if workers < 2 {
        let out = clock.calling(|| (xs.into_iter().map(&f).collect(), n));
        clock.record();
        return out;
    }
    let block = almide_fan_block(n, workers);
    let mut slots: std::vec::Vec<Option<B>> = (0..n).map(|_| None).collect();
    let blocks: std::vec::Vec<_> = xs.chunks(block).zip(slots.chunks_mut(block)).enumerate().collect();
    let group = almide_fan_group(blocks.len());
    almide_fan_panic_if_any(&group, almide_fan_deal(blocks, workers, |blocks| {
        for (b, (chunk, out)) in blocks {
            let _blk = almide_fan_enter(&group, b);
            clock.worker(out.iter_mut().zip(chunk.iter()), |(slot, x)| {
                *slot = Some(f(x.clone()));
                Some(true)
            });
        }
    }));
    clock.record();
    slots.into_iter().map(|b| b.expect("list.par_map: every slot is written by its worker")).collect()
}

pub fn almide_rt_list_par_filter<A: Send + Sync + Clone, F: Fn(A) -> bool + Send + Sync>(xs: AlmideList<A>, f: F) -> AlmideList<A> {
    xs.almide_share();
    if xs.len() < ALMIDE_PARALLEL_THRESHOLD || almide_rt_list_par_sequential() {
        let mut xs = xs;
        xs.retain(|x| f(x.clone()));
        return xs;
    }
    let site = almide_rt_list_par_filter::<A, F> as fn(AlmideList<A>, F) -> AlmideList<A> as usize;
    let n = xs.len();
    let (workers, clock) = AlmideFanClock::offer(site, n);
    if workers < 2 {
        let out = clock.calling(|| { let mut xs = xs; xs.retain(|x| f(x.clone())); (xs, n) });
        clock.record();
        return out;
    }
    let block = almide_fan_block(n, workers);
    let mut keep = ::std::vec![false; n];
    let blocks: std::vec::Vec<_> = xs.chunks(block).zip(keep.chunks_mut(block)).enumerate().collect();
    let group = almide_fan_group(blocks.len());
    almide_fan_panic_if_any(&group, almide_fan_deal(blocks, workers, |blocks| {
        for (b, (chunk, out)) in blocks {
            let _blk = almide_fan_enter(&group, b);
            clock.worker(out.iter_mut().zip(chunk.iter()), |(k, x)| {
                *k = f(x.clone());
                Some(true)
            });
        }
    }));
    clock.record();
    xs.into_iter().zip(keep).filter_map(|(x, k)| k.then_some(x)).collect()
}

fn almide_fan_search<A: Send + Sync + Clone, F: Fn(A) -> bool + Send + Sync>(site: usize, xs: &[A], f: &F, stop_on: bool) -> bool {
    let (workers, clock) = AlmideFanClock::offer(site, xs.len());
    let look = |x: &A| f(x.clone()) == stop_on;
    let hit = if workers < 2 {
        clock.calling(|| {
            let mut seen = 0usize;
            let hit = xs.iter().any(|x| {
                seen += 1;
                look(x)
            });
            (hit, seen)
        })
    } else {
        let block = almide_fan_block(xs.len(), workers);
        let hit = std::sync::atomic::AtomicBool::new(false);
        let blocks: std::vec::Vec<_> = xs.chunks(block).enumerate().collect();
        let group = almide_fan_group(blocks.len());
        almide_fan_panic_if_any(&group, almide_fan_deal(blocks, workers, |blocks| {
            for (b, chunk) in blocks {
                let _blk = almide_fan_enter(&group, b);
                clock.worker(chunk.iter(), |x| {
                    if hit.load(std::sync::atomic::Ordering::Relaxed) { return None; }
                    if look(x) {
                        hit.store(true, std::sync::atomic::Ordering::Relaxed);
                        return Some(false);
                    }
                    Some(true)
                });
            }
        }));
        hit.load(std::sync::atomic::Ordering::Relaxed)
    };
    clock.record();
    hit
}

pub fn almide_rt_list_par_any<A: Send + Sync + Clone, F: Fn(A) -> bool + Send + Sync>(xs: &[A], f: F) -> bool {
    xs.almide_share();
    if xs.len() < ALMIDE_PARALLEL_THRESHOLD || almide_rt_list_par_sequential() {
        return xs.iter().any(|x| f(x.clone()));
    }
    almide_fan_search(almide_rt_list_par_any::<A, F> as fn(&[A], F) -> bool as usize, xs, &f, true)
}

pub fn almide_rt_list_par_all<A: Send + Sync + Clone, F: Fn(A) -> bool + Send + Sync>(xs: &[A], f: F) -> bool {
    xs.almide_share();
    if xs.len() < ALMIDE_PARALLEL_THRESHOLD || almide_rt_list_par_sequential() {
        return xs.iter().all(|x| f(x.clone()));
    }
    !almide_fan_search(almide_rt_list_par_all::<A, F> as fn(&[A], F) -> bool as usize, xs, &f, false)
}

#[inline(always)] pub fn almide_rt_list_push<A: Clone>(xs: &mut AlmideList<A>, x: A) { xs.push(x); }

pub const ALMIDE_MAX_WITH_CAPACITY_PREALLOC_BYTES: usize = 64 * 1024 * 1024;
#[inline(always)] pub fn almide_rt_list_with_capacity<A>(cap: i64) -> AlmideList<A> {
    let elem_size = std::mem::size_of::<A>().max(1);
    let max_cap = ALMIDE_MAX_WITH_CAPACITY_PREALLOC_BYTES / elem_size;
    AlmideList::with_capacity((cap.max(0) as usize).min(max_cap))
}
pub const ALMIDE_LIST_SHORT_RUN: usize = 32;
#[inline(always)]
pub fn almide_list_flip(xs: &mut [i64], lo: i64, hi: i64, out_of_range: fn() -> !) -> i64 {
    if lo < 0 || hi as usize >= xs.len().min(ALMIDE_LIST_SHORT_RUN) {
        if lo < 0 || hi as usize >= xs.len() { out_of_range() }
        let run = &mut xs[lo as usize..hi as usize + 1];
        run.reverse();
        return (run.len() / 2) as i64;
    }
    let run = &mut xs[lo as usize..hi as usize + 1];
    let (mut a, mut b) = (0usize, run.len().saturating_sub(1));
    while a < b {
        // SAFETY: a < b <= run.len() - 1: `a` only rises, `b` only falls, and the loop tests a < b before every round.
        unsafe {
            let (front, back) = (*run.get_unchecked(a), *run.get_unchecked(b));
            *run.get_unchecked_mut(a) = back;
            *run.get_unchecked_mut(b) = front;
        }
        a += 1;
        b -= 1;
    }
    a as i64
}
#[cold]
#[inline(never)]
pub fn almide_list_copy_long(to: &mut [i64], from: &[i64], n: i64) -> bool {
    if n < 0 || n > to.len() as i64 || n > from.len() as i64 { return false; }
    to[..n as usize].copy_from_slice(&from[..n as usize]);
    true
}
pub fn almide_rt_list_pop<A: Clone>(xs: &mut AlmideList<A>) -> Option<A> { xs.pop() }
pub fn almide_rt_list_clear<A: Clone>(xs: &mut AlmideList<A>) { xs.clear(); }

pub fn almide_rt_list_to_string_int(xs: &[i64]) -> AlmideString { let mut o = String::from("["); for (i, e) in xs.iter().enumerate() { if i > 0 { o.push_str(", "); } let _ = std::fmt::Write::write_fmt(&mut o, format_args!("{}", e)); } o.push(']'); o.into() }
pub fn almide_rt_list_to_string_float(xs: &[f64]) -> AlmideString { let mut o = String::from("["); for (i, e) in xs.iter().enumerate() { if i > 0 { o.push_str(", "); } o.push_str(&format!("{}", e)); } o.push(']'); o.into() }
pub fn almide_rt_list_to_string_bool(xs: &[bool]) -> AlmideString { let mut o = String::from("["); for (i, e) in xs.iter().enumerate() { if i > 0 { o.push_str(", "); } o.push_str(&format!("{}", e)); } o.push(']'); o.into() }
pub fn almide_rt_list_eq_int(a: &[i64], b: &[i64]) -> bool { a == b }
pub fn almide_rt_list_eq_float(a: &[f64], b: &[f64]) -> bool { a == b }
pub fn almide_rt_list_eq_bool(a: &[bool], b: &[bool]) -> bool { a == b }
pub fn almide_rt_list_eq_str(a: &[AlmideString], b: &[AlmideString]) -> bool { a == b }
pub fn almide_rt_list_eq_list_int(a: &[AlmideList<i64>], b: &[AlmideList<i64>]) -> bool { a == b }
pub fn almide_rt_list_eq_list_float(a: &[AlmideList<f64>], b: &[AlmideList<f64>]) -> bool { a == b }
pub fn almide_rt_list_eq_opt_int(a: &[Option<i64>], b: &[Option<i64>]) -> bool { a == b }
pub fn almide_rt_list_eq_any<A: PartialEq + Clone>(a: &[A], b: &[A]) -> bool { a == b }
pub fn almide_rt_list_eq_res_int(a: &[Result<i64, AlmideString>], b: &[Result<i64, AlmideString>]) -> bool { a == b }
pub fn almide_rt_list_to_string_str(xs: &[AlmideString]) -> AlmideString { let mut o = String::from("["); for (i, e) in xs.iter().enumerate() { if i > 0 { o.push_str(", "); } o.push('"'); o.push_str(&e.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")); o.push('"'); } o.push(']'); o.into() }
