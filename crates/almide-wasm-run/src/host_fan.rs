use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use super::{Host, StdinSource};

pub(super) const OP_FAN_PAR: i32 = 74;

const RESET_BYTES: usize = 64 << 20;

const PINNED_RC: u32 = 1 << 30;

const FAN_OFFER_NS: u128 = 30_000;
const FAN_WORKER_NS: u128 = 5_000;

#[cfg(unix)]
fn cpu_ns() -> u64 {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    (ts.tv_sec as u64).wrapping_mul(1_000_000_000).wrapping_add(ts.tv_nsec as u64)
}
#[cfg(not(unix))]
fn cpu_ns() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

fn plan(n: usize, measured: Option<u128>) -> (usize, Option<u128>) {
    let off = almide_base::env::flag("ALMIDE_FAN_COST_OFF");
    let injected = almide_base::env::var("ALMIDE_DBG_FAN_ESTIMATE_NS").and_then(|v| v.trim().replace('_', "").parse::<u128>().ok());
    let estimate = measured.map(|m| injected.unwrap_or(m));
    (decide(n, estimate.filter(|_| !off), worker_count(n)), estimate)
}

fn decide(n: usize, per_elem: Option<u128>, max: usize) -> usize {
    let Some(t) = per_elem else { return max };
    let mut best = (1usize, 0u128);
    for w in 2..=max {
        let saved = t.saturating_mul((n - n.div_ceil(w)) as u128);
        let cost = FAN_OFFER_NS + FAN_WORKER_NS * w as u128;
        if saved > cost && saved - cost > best.1 {
            best = (w, saved - cost);
        }
    }
    best.0
}

pub(super) struct ParCtx {
    engine: wasmtime::Engine,
    module: wasmtime::Module,
    linker: wasmtime::Linker<Host>,
    budget: Arc<super::budget::Budget>,
    ticked: Option<Arc<AtomicBool>>,
    args: Vec<String>,
    allowed_ops: super::AllowedOps,
    pool: Mutex<Vec<Worker>>,
    crew: Mutex<Crew>,
    history: Mutex<std::collections::HashMap<String, u128>>,
}

impl ParCtx {
    pub(super) fn new(
        (engine, module, linker): (wasmtime::Engine, wasmtime::Module, wasmtime::Linker<Host>),
        budget: Arc<super::budget::Budget>,
        ticked: Option<Arc<AtomicBool>>,
        args: Vec<String>,
        allowed_ops: super::AllowedOps,
    ) -> Self {
        ParCtx { engine, module, linker, budget, ticked, args, allowed_ops, pool: Mutex::new(Vec::new()), crew: Mutex::default(), history: Mutex::default() }
    }

    pub(super) fn compiled(&self) -> (&wasmtime::Engine, &wasmtime::Module, Arc<super::budget::Budget>, &[String], &super::AllowedOps) {
        (&self.engine, &self.module, Arc::clone(&self.budget), &self.args, &self.allowed_ops)
    }

    pub(super) fn release_pool(&self) {
        let idle = match self.pool.lock() {
            Ok(mut pool) => std::mem::take(&mut *pool),
            Err(_) => return,
        };
        drop(idle);
    }
}

struct Worker {
    store: wasmtime::Store<Host>,
    instance: wasmtime::Instance,
    memory: wasmtime::Memory,
}

type Part = Option<(Worker, Vec<(usize, Vec<i64>)>)>;

type Job = (Arc<Deal>, Option<Worker>, mpsc::Sender<Part>);

#[derive(Default)]
struct Crew {
    hands: Vec<(mpsc::Sender<Job>, std::thread::JoinHandle<()>)>,
}

impl Crew {
    fn dispatch(&mut self, jobs: Vec<Job>) -> Vec<Job> {
        let mut refused = Vec::new();
        for (i, job) in jobs.into_iter().enumerate() {
            let job = match self.hands.get(i) {
                Some((tx, _)) => match tx.send(job) {
                    Ok(()) => continue,
                    Err(mpsc::SendError(job)) => job,
                },
                None => job,
            };
            let (tx, rx) = mpsc::channel::<Job>();
            match crate::host::spawn_resident_guest_thread(move || hand(&rx)) {
                Ok(handle) => {
                    let _ = tx.send(job);
                    if i < self.hands.len() {
                        self.hands[i] = (tx, handle);
                    } else {
                        self.hands.push((tx, handle));
                    }
                }
                Err(_) => refused.push(job),
            }
        }
        refused
    }
}

impl Drop for Crew {
    fn drop(&mut self) {
        let me = std::thread::current().id();
        for (tx, handle) in self.hands.drain(..) {
            drop(tx);
            if handle.thread().id() != me {
                let _ = handle.join();
            }
        }
    }
}

fn hand(rx: &mpsc::Receiver<Job>) {
    while let Ok((deal, worker, back)) = rx.recv() {
        let part = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| deal.run(worker))).ok().flatten();
        if part.is_none() {
            deal.failed.store(true, Ordering::SeqCst);
        }
        drop(deal);
        let _ = back.send(part);
    }
}

const FAN_MAGIC: i64 = 0x4641_4e32;

struct Request {
    site: String,
    n: usize,
    estride: usize,
    rkind: i64,
    rstride: usize,
    fields: Vec<(i64, u32)>,
    caps: Vec<i64>,
    elems: Vec<u8>,
    lists: Vec<(usize, Vec<u8>)>,
}

fn parse(a: &[u8]) -> Option<Request> {
    let slot = |j: usize| -> Option<i64> { Some(i64::from_le_bytes(a.get(8 * j..8 * j + 8)?.try_into().ok()?)) };
    let size = |j: usize| -> Option<usize> { usize::try_from(slot(j)?).ok() };
    if slot(0)? != FAN_MAGIC {
        return None;
    }
    let (k, n, m, r) = (slot(1)?, size(2)?, size(3)?, size(4)?);
    let (estride, rkind, rstride) = (size(6)?, slot(7)?, size(8)?);
    if !matches!(estride, 4 | 8) || !matches!((rkind, rstride), (0 | 1, 8) | (2 | 3, 4)) || (rkind == 3) != (r > 0) {
        return None;
    }
    let fields = (0..r).map(|j| Some((slot(9 + 2 * j)?, u32::try_from(slot(10 + 2 * j)?).ok()?))).collect::<Option<Vec<_>>>()?;
    let pairs = (0..m).map(|j| Some((slot(9 + 2 * r + 2 * j)?, slot(10 + 2 * r + 2 * j)?))).collect::<Option<Vec<_>>>()?;
    let mut at = 8 * (9 + 2 * r + 2 * m);
    let mut blob = |len: usize| -> Option<Vec<u8>> {
        let bytes = a.get(at..at + len)?.to_vec();
        at += len.div_ceil(8) * 8;
        Some(bytes)
    };
    let elems = blob(n.checked_mul(estride)?)?;
    let mut caps = Vec::with_capacity(m);
    let mut lists = Vec::new();
    for (j, (kind, cap)) in pairs.into_iter().enumerate() {
        match kind {
            0 => {}
            1 => lists.push((j, blob(usize::try_from(cap).ok()?)?)),
            _ => return None,
        }
        caps.push(cap);
    }
    (at == a.len()).then_some(Request { site: format!("__fan_site_{k}"), n, estride, rkind, rstride, fields, caps, elems, lists })
}

pub(super) fn serve(
    caller: &mut wasmtime::Caller<'_, Host>,
    (a_ptr, a_len): (i32, i32),
    (b_ptr, b_len): (i32, i32),
) -> wasmtime::Result<i64> {
    let Some(ctx) = caller.data().par.clone() else { return Ok(0) };
    let mem = super::guest_memory(caller)?;
    let a = super::read_guest(caller, mem, a_ptr, a_len)?;
    let Some(req) = parse(&a) else { return Ok(0) };
    let width = req.fields.len().max(1);
    let room = 8usize.checked_mul(width).and_then(|w| w.checked_mul(req.n));
    if room != Some(b_len as u32 as usize) {
        return Ok(0);
    }
    if !super::guest_span_fits(caller, mem, b_ptr, b_len as u32 as usize) {
        return Err(wasmtime::Trap::MemoryOutOfBounds.into());
    }
    let site = req.site.clone();
    let n = req.n;
    let Some((results, workers)) = run_all(&ctx, req) else {
        if almide_base::env::flag("ALMIDE_DBG_FAN") {
            eprintln!("[fan-dbg] {site}: not served (a chunk failed), sequential");
        }
        return Ok(0);
    };
    if almide_base::env::flag("ALMIDE_DBG_FAN") {
        if workers >= 2 {
            eprintln!("[fan-dbg] {site}: served on separate instances ({n} elements, {workers} workers)");
        } else {
            eprintln!("[fan-dbg] {site}: served on one instance, the cost model kept it sequential ({n} elements)");
        }
    }
    let mut b = Vec::with_capacity(b_len as u32 as usize);
    for v in results {
        b.extend_from_slice(&v.to_le_bytes());
    }
    mem.write(&mut *caller, b_ptr as u32 as usize, &b)?;
    Ok(1)
}

fn worker_count(n: usize) -> usize {
    let cap = almide_base::env::var("ALMIDE_FAN_THREADS").and_then(|v| v.parse::<usize>().ok()).filter(|&c| c > 0);
    static CPUS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cpus = *CPUS.get_or_init(|| std::thread::available_parallelism().map_or(1, |p| p.get()));
    cpus.min(cap.unwrap_or(usize::MAX)).min(n).max(1)
}

fn run_all(ctx: &Arc<ParCtx>, req: Request) -> Option<(Vec<i64>, usize)> {
    let n = req.n;
    let width = req.fields.len().max(1);
    let mut out = vec![0i64; n * width];
    if n == 0 {
        return Some((out, 0));
    }
    let measured = ctx.history.lock().ok().and_then(|h| h.get(&req.site).copied());
    let (workers, estimate) = plan(n, measured);
    if almide_base::env::flag("ALMIDE_DBG_FAN") {
        match estimate {
            Some(t) => eprintln!("[fan-dbg] {}: planned {workers} workers from an estimate of {t} ns per element", req.site),
            None => eprintln!("[fan-dbg] {}: planned {workers} workers with no estimate", req.site),
        }
    }
    let block = if workers < 2 { n } else { n.div_ceil(workers * 4).max(1) };
    let deal = Arc::new(Deal {
        ctx: Arc::clone(ctx),
        req,
        block,
        next: AtomicUsize::new(0),
        failed: AtomicBool::new(false),
        warm: [AtomicU64::new(0), AtomicU64::new(0)],
        cold: [AtomicU64::new(0), AtomicU64::new(0)],
    });
    let mut taken = take(ctx, workers);
    let mut parts: Vec<Part> = Vec::with_capacity(workers);
    if workers < 2 {
        parts.push(deal.run(taken.pop()));
    } else {
        let (back, parts_rx) = mpsc::channel();
        let jobs = (0..workers).map(|_| (Arc::clone(&deal), taken.pop(), back.clone())).collect();
        drop(back);
        let refused = ctx.crew.lock().map_or_else(|_| Vec::new(), |mut crew| crew.dispatch(jobs));
        if !refused.is_empty() {
            deal.failed.store(true, Ordering::SeqCst);
        }
        drop(refused);
        parts.extend(parts_rx.iter());
        if parts.len() < workers {
            deal.failed.store(true, Ordering::SeqCst);
        }
    }
    let Deal { failed, warm, cold, req, .. } = Arc::into_inner(deal)?;
    let mut ok = !failed.into_inner();
    let mut back = Vec::new();
    for part in parts {
        let Some((w, done)) = part else {
            ok = false;
            continue;
        };
        for (i, vals) in done {
            out[i * width..i * width + width].copy_from_slice(&vals);
        }
        if reusable(&w) {
            back.push(w);
        }
    }
    if let Ok(mut pool) = ctx.pool.lock() {
        pool.extend(back);
    }
    let [w, wn] = warm.map(AtomicU64::into_inner);
    let [c, cn] = cold.map(AtomicU64::into_inner);
    let (ns, k) = if wn > 0 { (w, wn) } else { (c, cn) };
    if almide_base::env::flag("ALMIDE_DBG_FAN") {
        eprintln!("[fan-dbg] {}: {workers} workers, measured {} ns per element (warm {w} ns / {wn}, warm-up {c} ns / {cn})", req.site, ns / k.max(1));
    }
    if ok && k > 0 && let Ok(mut h) = ctx.history.lock() {
        h.insert(req.site, u128::from(ns) / u128::from(k));
    }
    ok.then_some((out, workers))
}

fn take(ctx: &ParCtx, k: usize) -> Vec<Worker> {
    let Ok(mut pool) = ctx.pool.lock() else { return Vec::new() };
    let keep = pool.len().saturating_sub(k);
    pool.split_off(keep)
}

fn reusable(w: &Worker) -> bool {
    let h = w.store.data();
    let quiet = |m: &Arc<Mutex<Vec<u8>>>| m.lock().is_ok_and(|s| s.is_empty());
    let exited = h.exit.lock().map_or(true, |e| e.is_some());
    !exited && quiet(&h.out) && quiet(&h.err) && w.memory.data_size(&w.store) <= RESET_BYTES
}

struct Deal {
    ctx: Arc<ParCtx>,
    req: Request,
    block: usize,
    next: AtomicUsize,
    failed: AtomicBool,
    warm: [AtomicU64; 2],
    cold: [AtomicU64; 2],
}

impl Deal {
    fn run(&self, pooled: Option<Worker>) -> Part {
        let got = match pooled {
            Some(w) => Some(w),
            None => instantiate(&self.ctx).ok(),
        }
        .and_then(|mut w| {
            let func = self.arm(&mut w)?;
            let caps = self.place_lists(&mut w)?;
            self.drain(w, func, &caps)
        });
        if got.is_none() {
            self.failed.store(true, Ordering::SeqCst);
        }
        got
    }

    fn arm(&self, w: &mut Worker) -> Option<wasmtime::Func> {
        if let Some(t) = &self.ctx.ticked {
            w.store.set_epoch_deadline(1);
            if t.load(Ordering::SeqCst) {
                return None;
            }
        }
        let func = w.instance.get_func(&mut w.store, &self.req.site)?;
        let ty = func.ty(&w.store);
        let shape = ty.params().len() == 1 + self.req.caps.len()
            && ty.params().next().is_some_and(|p| matches!(p, wasmtime::ValType::I32))
            && matches!(ty.results().collect::<Vec<_>>().as_slice(), [wasmtime::ValType::I32]);
        shape.then_some(func)
    }

    fn place(w: &mut Worker, alloc: &wasmtime::TypedFunc<i32, i32>, bytes: &[u8]) -> Option<i32> {
        let block = alloc.call(&mut w.store, i32::try_from(bytes.len()).ok()?).ok()?;
        let at = block as u32 as usize;
        let data = w.memory.data_mut(&mut w.store);
        let payload = at + almide_layout::PAYLOAD as usize;
        data.get_mut(payload..payload + bytes.len())?.copy_from_slice(bytes);
        let rc = at + almide_layout::RC.offset as usize;
        data.get_mut(rc..rc + 4)?.copy_from_slice(&PINNED_RC.to_le_bytes());
        Some(block)
    }

    fn alloc(w: &mut Worker) -> Option<wasmtime::TypedFunc<i32, i32>> {
        w.instance.get_typed_func::<i32, i32>(&mut w.store, "__alloc").ok()
    }

    fn place_lists(&self, w: &mut Worker) -> Option<Vec<i64>> {
        let mut caps = self.req.caps.clone();
        if self.req.lists.is_empty() {
            return Some(caps);
        }
        let alloc = Self::alloc(w)?;
        for (j, bytes) in &self.req.lists {
            caps[*j] = i64::from(Self::place(w, &alloc, bytes)? as u32);
        }
        Some(caps)
    }

    fn block_call(&self, w: &mut Worker, func: wasmtime::Func, caps: &[i64], (lo, hi): (usize, usize)) -> Option<Vec<Vec<i64>>> {
        let alloc = Self::alloc(w)?;
        let xs = Self::place(w, &alloc, self.req.elems.get(lo * self.req.estride..hi * self.req.estride)?)?;
        let ty = func.ty(&w.store);
        let args: Vec<wasmtime::Val> =
            std::iter::once(wasmtime::Val::I32(xs)).chain(ty.params().skip(1).zip(caps).map(|(p, &b)| to_val(&p, b))).collect();
        let mut ret = [wasmtime::Val::I32(0)];
        func.call(&mut w.store, &args, &mut ret).ok()?;
        if w.store.data().exit.lock().map_or(true, |e| e.is_some()) {
            return None;
        }
        let list = ret[0].i32()? as u32 as usize;
        let data = w.memory.data(&w.store);
        let word = |at: usize| -> Option<u32> { Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?)) };
        let len = word(list + almide_layout::LEN.offset as usize)? as usize;
        if len != (hi - lo) * self.req.rstride {
            return None;
        }
        let payload = list + almide_layout::PAYLOAD as usize;
        (0..hi - lo).map(|e| self.read_result(data, payload + e * self.req.rstride)).collect()
    }

    fn drain(&self, mut w: Worker, func: wasmtime::Func, caps: &[i64]) -> Part {
        let mut done = Vec::new();
        let mut first = true;
        loop {
            if self.failed.load(Ordering::SeqCst) {
                return None;
            }
            let lo = self.next.fetch_add(self.block, Ordering::SeqCst);
            if lo >= self.req.n {
                break;
            }
            let hi = (lo + self.block).min(self.req.n);
            let t0 = cpu_ns();
            let vals = self.block_call(&mut w, func, caps, (lo, hi))?;
            add(if first { &self.cold } else { &self.warm }, cpu_ns().wrapping_sub(t0), (hi - lo) as u64);
            first = false;
            done.extend((lo..hi).zip(vals));
        }
        Some((w, done))
    }

    fn read_result(&self, data: &[u8], at: usize) -> Option<Vec<i64>> {
        let word = |at: usize| -> Option<i64> { Some(i64::from(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))) };
        let dword = |at: usize| -> Option<i64> { Some(i64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?)) };
        match self.req.rkind {
            0 | 1 => Some(vec![dword(at)?]),
            2 => Some(vec![word(at)?]),
            _ => {
                let base = word(at)? as usize;
                self.req.fields.iter().map(|&(kind, off)| if kind == 2 { word(base + off as usize) } else { dword(base + off as usize) }).collect()
            }
        }
    }
}

fn add(cell: &[AtomicU64; 2], ns: u64, n: u64) {
    cell[0].fetch_add(ns, Ordering::Relaxed);
    cell[1].fetch_add(n, Ordering::Relaxed);
}

fn instantiate(ctx: &ParCtx) -> anyhow::Result<Worker> {
    let host = Host {
        out: Arc::default(),
        err: Arc::default(),
        exit: Arc::new(Mutex::new(None)),
        fs_buf: Arc::default(),
        stdin: Arc::new(Mutex::new(StdinSource::Buf(Vec::new()))),
        args: ctx.args.clone(),
        meter: super::budget::Meter::new(Arc::clone(&ctx.budget)),
        calls: Arc::default(),
        serve: Arc::default(),
        net: Arc::default(),
        kv: Arc::default(),
        procs: Arc::default(),
        live_out: None,
        err_last: Arc::default(),
        par: None,
        abort_site: -1,
        allowed_ops: ctx.allowed_ops.clone(),
        contain: Arc::default(),
        race: Arc::default(),
    };
    let mut store = wasmtime::Store::new(&ctx.engine, host);
    store.limiter(|h| h as &mut dyn wasmtime::ResourceLimiter);
    if ctx.ticked.is_some() {
        store.set_epoch_deadline(1);
    }
    let instance = ctx.linker.instantiate(&mut store, &ctx.module)?;
    let memory = instance.get_memory(&mut store, "memory").ok_or_else(|| anyhow::anyhow!("no memory"))?;
    Ok(Worker { store, instance, memory })
}

fn to_val(ty: &wasmtime::ValType, bits: i64) -> wasmtime::Val {
    match ty {
        wasmtime::ValType::I64 => wasmtime::Val::I64(bits),
        wasmtime::ValType::F64 => wasmtime::Val::F64(bits as u64),
        _ => wasmtime::Val::I32(bits as i32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots(v: &[i64]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn a_cheap_estimate_keeps_the_offer_sequential_at_every_worker_count() {
        for max in 1..=64 {
            for t in [0, 1, 500, 1_803, 2_350, 8_333] {
                assert_eq!(decide(8, Some(t), max), 1, "t={t} max={max}");
            }
        }
    }

    #[test]
    fn an_estimate_past_the_break_even_goes_parallel() {
        assert_eq!(decide(8, Some(8_334), 4), 4);
        assert_eq!(decide(8, Some(8_334), 2), 1, "2 workers break even only above 10_000");
        assert_eq!(decide(8, Some(10_001), 2), 2);
        assert_eq!(decide(8, Some(3_000_000), 8), 8);
        assert_eq!(decide(8, Some(3_000_000), 1), 1, "one worker is sequential");
    }

    #[test]
    fn no_estimate_offers_every_worker() {
        for max in 1..=16 {
            assert_eq!(decide(8, None, max), max);
        }
    }

    fn request(n: i64, caps: &[(i64, i64)], blobs: &[u8]) -> Vec<u8> {
        let mut a = slots(&[FAN_MAGIC, 7, n, caps.len() as i64, 0, 0, 8, 1, 8]);
        for &(k, c) in caps {
            a.extend(slots(&[k, c]));
        }
        a.extend_from_slice(blobs);
        a
    }

    #[test]
    fn the_elements_and_a_list_capture_ride_as_blobs_padded_to_8() {
        let mut blobs = slots(&[10, 20]);
        blobs.extend((1..=12).collect::<Vec<u8>>());
        blobs.extend([0u8; 4]);
        let req = parse(&request(2, &[(0, 9), (1, 12)], &blobs)).expect("parses");
        assert_eq!((req.site.as_str(), req.n, req.caps.clone()), ("__fan_site_7", 2, vec![9, 12]));
        assert_eq!(req.elems, slots(&[10, 20]));
        assert_eq!(req.lists, vec![(1, (1..=12).collect::<Vec<u8>>())]);
    }

    #[test]
    fn a_request_that_does_not_account_for_every_byte_is_not_served() {
        assert!(parse(&request(2, &[], &slots(&[10]))).is_none(), "short elements");
        assert!(parse(&request(2, &[], &slots(&[10, 20, 30]))).is_none(), "extra bytes");
        assert!(parse(&request(1, &[(2, 0)], &slots(&[10]))).is_none(), "unknown capture kind");
        let mut stale = request(1, &[], &slots(&[10]));
        stale[0..8].copy_from_slice(&3i64.to_le_bytes());
        assert!(parse(&stale).is_none(), "the per-element form (no magic)");
    }
}
