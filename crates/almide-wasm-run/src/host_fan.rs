use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use almide_wasm::fan_shape::{HEAD, MAGIC, RELEASE_EXPORT, SITE_PREFIX};

use super::{Host, StdinSource};

#[path = "host_fan_image.rs"]
mod image;
use image::{Image, Shape};

const ELEMS: usize = 0;
const RESULTS: usize = 1;

pub(super) const OP_FAN_PAR: i32 = 74;

const RESET_BYTES: usize = 64 << 20;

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

/// What carrying a site's values cost its last offer: ns on the calling
/// thread, and ns the workers shared.
#[derive(Clone, Copy, Default)]
struct Carry {
    caller: u128,
    workers: u128,
}

/// What a site's last offers cost: ns of compute per element, ns of carrying,
/// and how many offers to keep before measuring again.
#[derive(Clone, Copy, Default)]
struct Past {
    per_elem: Option<u128>,
    carry: Carry,
    /// Offers run so far: a site that carries values decides from its second,
    /// whose rooms and pages the first one paid for.
    ran: u32,
    keep: u32,
    kept: u32,
}

const KEEP_FIRST: u32 = 16;
const KEEP_MAX: u32 = 64;

fn plan(n: usize, past: Past) -> (usize, Option<u128>) {
    let off = almide_base::env::flag("ALMIDE_FAN_COST_OFF");
    let injected = almide_base::env::var("ALMIDE_DBG_FAN_ESTIMATE_NS").and_then(|v| v.trim().replace('_', "").parse::<u128>().ok());
    let estimate = past.per_elem.map(|m| injected.unwrap_or(m));
    (decide(n, estimate.filter(|_| !off), past.carry, worker_count(n)), estimate)
}

fn decide(n: usize, per_elem: Option<u128>, carry: Carry, max: usize) -> usize {
    let Some(t) = per_elem else { return max };
    let mut best = (1usize, 0u128);
    for w in 2..=max {
        let saved = t.saturating_mul((n - n.div_ceil(w)) as u128);
        let cost = FAN_OFFER_NS + FAN_WORKER_NS * w as u128;
        let Some(saved) = saved.checked_sub(carry.caller + carry.workers / w as u128) else { continue };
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
    history: Mutex<std::collections::HashMap<String, Past>>,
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

    fn note_copy(&self, site: &str, ns: u64) {
        if let Ok(mut h) = self.history.lock() {
            h.entry(site.to_string()).or_default().carry.caller = u128::from(ns);
        }
    }

    /// A copying site the model keeps answers 0 without running, so nothing
    /// measures it: every `keep`-th offer goes out again, `keep` doubling.
    fn keeps(&self, site: &str) -> bool {
        let Ok(mut h) = self.history.lock() else { return false };
        let past = h.entry(site.to_string()).or_default();
        if past.kept < past.keep.max(KEEP_FIRST) {
            past.kept += 1;
            return true;
        }
        past.kept = 0;
        past.keep = (past.keep.max(KEEP_FIRST) * 2).min(KEEP_MAX);
        false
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
    /// Where the module's own data ends: a block below is static.
    floor: u32,
    /// Blocks held for the captures and for a chunk's elements, with the
    /// payload each has room for; refilled in place.
    rooms: [(u32, usize); 2],
}

const CAPS_ROOM: usize = 0;
const ELEMS_ROOM: usize = 1;

/// One block of elements' results: the list's slots, or (`fan.map`) the
/// first err carrier among them as the image's first block.
struct Answer {
    slots: Vec<u8>,
    handles: bool,
    failed: bool,
    image: Image,
}

type Part = Option<(Worker, Vec<(usize, Answer)>)>;

enum Ran {
    Done(Vec<(usize, Answer)>, usize),
    Kept,
    Failed,
}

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

struct Request {
    site: String,
    n: usize,
    estride: usize,
    rstride: usize,
    /// A Map or a Set crosses: the guest may index its block by address, so
    /// no block is reused or released behind the guest's back.
    indexed: bool,
    shape: Shape,
    caps: Vec<i64>,
    cap_image: Image,
    elems: Vec<u8>,
}

impl Request {
    fn copies(&self) -> bool {
        let caps = (2..self.shape.roots()).any(|i| self.shape.root(i).is_some());
        caps || self.shape.elem_node(ELEMS).is_some() || self.shape.elem_node(RESULTS).is_some()
    }

    /// Copy the captures out of the caller, their bits now block numbers.
    fn load_caps(&mut self, data: &[u8]) -> Option<()> {
        for (j, c) in self.caps.iter_mut().enumerate() {
            if let Some(node) = self.shape.root(2 + j) {
                *c = i64::from(self.cap_image.block(data, u32::try_from(*c).ok()?, node)?);
            }
        }
        self.cap_image.finish(data, &self.shape)
    }
}

fn parse(data: &[u8], fixed: &[u8], room: &[u8]) -> Option<Request> {
    let word = |j: usize| image::word(fixed, 4 * j);
    let slot = |j: usize| -> Option<i64> { Some(i64::from_le_bytes(room.get(8 * j..8 * j + 8)?.try_into().ok()?)) };
    if word(0)? != MAGIC {
        return None;
    }
    let (k, estride, rstride) = (word(1)?, word(2)? as usize, word(3)? as usize);
    let indexed = word(4)? != 0;
    let shape = Shape::parse(fixed.get(4 * HEAD..)?)?;
    let m = shape.roots().checked_sub(2)?;
    if !matches!((estride, rstride), (4 | 8, 4 | 8)) || room.len() != 8 * (1 + m) {
        return None;
    }
    let elems = image::payload(data, usize::try_from(slot(0)?).ok()?)?;
    let caps = (0..m).map(|j| slot(1 + j)).collect::<Option<Vec<_>>>()?;
    Some(Request { site: format!("{SITE_PREFIX}{k}"), n: elems.len() / estride, estride, rstride, indexed, caps, cap_image: Image::default(), elems: elems.to_vec(), shape })
}

pub(super) fn serve(
    caller: &mut wasmtime::Caller<'_, Host>,
    (a_ptr, a_len): (i32, i32),
    (b_ptr, b_len): (i32, i32),
) -> wasmtime::Result<i64> {
    let Some(ctx) = caller.data().par.clone() else { return Ok(0) };
    let mem = super::guest_memory(caller)?;
    let a = super::read_guest(caller, mem, a_ptr, a_len)?;
    let b = super::read_guest(caller, mem, b_ptr, b_len)?;
    let t0 = cpu_ns();
    let Some(req) = parse(mem.data(&*caller), &a, &b) else { return Ok(0) };
    let (site, n, rstride, copies) = (req.site.clone(), req.n, req.rstride, req.copies());
    let carried = req.shape.carried(RESULTS).is_some_and(|(c, _)| c);
    let dbg = almide_base::env::flag("ALMIDE_DBG_FAN");
    let served = match run_all(&ctx, req, mem.data(&*caller)) {
        Ran::Done(parts, workers) => Some((parts, workers)),
        Ran::Kept => {
            if dbg {
                eprintln!("[fan-dbg] {site}: the cost model kept it on the calling instance ({n} elements)");
            }
            return Ok(0);
        }
        Ran::Failed => None,
    };
    let Some((parts, workers)) = served else {
        if dbg {
            eprintln!("[fan-dbg] {site}: not served (a chunk failed), sequential");
        }
        return Ok(0);
    };
    if dbg {
        if workers >= 2 {
            eprintln!("[fan-dbg] {site}: served on separate instances ({n} elements, {workers} workers)");
        } else {
            eprintln!("[fan-dbg] {site}: served on one instance, the cost model kept it sequential ({n} elements)");
        }
    }
    let out = land(caller, mem, n * rstride, &parts, carried)?;
    if copies {
        ctx.note_copy(&site, cpu_ns().wrapping_sub(t0));
    }
    mem.write(&mut *caller, b_ptr as u32 as usize, &i64::from(out).to_le_bytes())?;
    Ok(1)
}

fn land(
    caller: &mut wasmtime::Caller<'_, Host>,
    mem: wasmtime::Memory,
    len: usize,
    parts: &[(usize, Answer)],
    carried: bool,
) -> wasmtime::Result<u32> {
    let alloc = caller
        .get_export("__alloc")
        .and_then(wasmtime::Extern::into_func)
        .ok_or_else(|| wasmtime::Error::msg("fan: the module exports no __alloc"))?
        .typed::<i32, i32>(&*caller)?;
    if let Some((_, first)) = parts.iter().filter(|(_, a)| a.failed).min_by_key(|(at, _)| *at) {
        let handles = first.image.land(caller, mem, &alloc)?;
        return Ok(handles.first().copied().unwrap_or(0));
    }
    let list = alloc.call(&mut *caller, i32::try_from(len)?)? as u32;
    for (at, answer) in parts {
        let mut slots = answer.slots.clone();
        let handles = answer.image.land(caller, mem, &alloc)?;
        if answer.handles {
            image::link(&mut slots, &handles);
        }
        mem.write(&mut *caller, list as usize + almide_layout::PAYLOAD as usize + at, &slots)?;
    }
    if !carried {
        return Ok(list);
    }
    let ok = alloc.call(&mut *caller, OK_CARRIER_BYTES)? as u32;
    let at = |field: u32| ok as usize + (almide_layout::PAYLOAD + field) as usize;
    mem.write(&mut *caller, at(almide_layout::SUM_TAG), &0u32.to_le_bytes())?;
    mem.write(&mut *caller, at(almide_layout::SUM_FIELD), &list.to_le_bytes())?;
    Ok(ok)
}

/// What the emitter allocates for a Result carrier.
const OK_CARRIER_BYTES: i32 = 16;

fn worker_count(n: usize) -> usize {
    let cap = almide_base::env::var("ALMIDE_FAN_THREADS").and_then(|v| v.parse::<usize>().ok()).filter(|&c| c > 0);
    static CPUS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cpus = *CPUS.get_or_init(|| std::thread::available_parallelism().map_or(1, |p| p.get()));
    cpus.min(cap.unwrap_or(usize::MAX)).min(n).max(1)
}

fn run_all(ctx: &Arc<ParCtx>, mut req: Request, data: &[u8]) -> Ran {
    let n = req.n;
    if n == 0 {
        return Ran::Done(Vec::new(), 0);
    }
    let mut past = ctx.history.lock().ok().and_then(|h| h.get(&req.site).copied()).unwrap_or_default();
    if req.copies() && past.ran < 2 {
        past.per_elem = None;
    }
    let (mut workers, estimate) = plan(n, past);
    if almide_base::env::flag("ALMIDE_DBG_FAN") {
        match estimate {
            Some(t) => eprintln!("[fan-dbg] {}: planned {workers} workers from an estimate of {t} ns per element", req.site),
            None => eprintln!("[fan-dbg] {}: planned {workers} workers with no estimate", req.site),
        }
    }
    if req.copies() && workers < 2 && estimate.is_some() {
        if ctx.keeps(&req.site) {
            return Ran::Kept;
        }
        workers = worker_count(n);
    }
    let block = if workers < 2 { n } else { n.div_ceil(workers * 4).max(1) };
    if req.load_caps(data).is_none() {
        return Ran::Failed;
    }
    let Some(blocks) = elem_blocks(&req, block, data) else { return Ran::Failed };
    run_blocks(ctx, req, blocks, workers).map_or(Ran::Failed, |parts| Ran::Done(parts, workers))
}

fn elem_blocks(req: &Request, block: usize, data: &[u8]) -> Option<Vec<Image>> {
    req.elems
        .chunks(block * req.estride)
        .map(|slots| {
            let mut image = Image::default();
            image.list(data, slots, req.shape.elem_node(ELEMS))?;
            image.finish(data, &req.shape)?;
            Some(image)
        })
        .collect()
}

fn run_blocks(ctx: &Arc<ParCtx>, req: Request, blocks: Vec<Image>, workers: usize) -> Option<Vec<(usize, Answer)>> {
    let deal = Arc::new(Deal {
        ctx: Arc::clone(ctx),
        req,
        blocks,
        next: AtomicUsize::new(0),
        failed: AtomicBool::new(false),
        warm: [AtomicU64::new(0), AtomicU64::new(0)],
        cold: [AtomicU64::new(0), AtomicU64::new(0)],
        carried: AtomicU64::new(0),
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
    let Deal { failed, warm, cold, carried, req, .. } = Arc::into_inner(deal)?;
    let mut ok = !failed.into_inner();
    let (mut out, mut back) = (Vec::new(), Vec::new());
    for part in parts {
        let Some((w, done)) = part else {
            ok = false;
            continue;
        };
        out.extend(done);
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
        let past = h.entry(req.site).or_default();
        past.ran = past.ran.saturating_add(1);
        past.per_elem = Some(u128::from(ns) / u128::from(k));
        past.carry.workers = u128::from(carried.into_inner());
    }
    ok.then_some(out)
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
    blocks: Vec<Image>,
    next: AtomicUsize,
    failed: AtomicBool,
    warm: [AtomicU64; 2],
    cold: [AtomicU64; 2],
    carried: AtomicU64,
}

impl Deal {
    fn run(&self, pooled: Option<Worker>) -> Part {
        let got = match pooled {
            Some(w) => Some(w),
            None => instantiate(&self.ctx).ok(),
        }
        .and_then(|mut w| {
            let func = self.arm(&mut w)?;
            let t0 = cpu_ns();
            let caps = self.place_caps(&mut w)?;
            self.carried.fetch_add(cpu_ns().wrapping_sub(t0), Ordering::Relaxed);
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

    fn alloc(w: &mut Worker) -> Option<wasmtime::TypedFunc<i32, i32>> {
        w.instance.get_typed_func::<i32, i32>(&mut w.store, "__alloc").ok()
    }

    fn place(&self, w: &mut Worker, image: &Image, which: usize) -> Option<Vec<u32>> {
        let want = image.room();
        if self.req.indexed || w.rooms[which].1 < want {
            let size = if self.req.indexed { want } else { want.checked_next_power_of_two()? };
            let alloc = Self::alloc(w)?;
            w.rooms[which] = (alloc.call(&mut w.store, i32::try_from(size).ok()?).ok()? as u32, size);
        }
        let room = w.rooms[which].0;
        if self.req.indexed {
            w.rooms[which] = (0, 0);
        }
        image.place(w.memory.data_mut(&mut w.store), room)
    }

    /// Hand a chunk's result back to the guest's allocator once it is read.
    fn release(&self, w: &mut Worker, answer: &Answer, top: &[u32]) -> Option<()> {
        if self.req.indexed {
            return Some(());
        }
        let release = w.instance.get_typed_func::<i32, ()>(&mut w.store, RELEASE_EXPORT).ok()?;
        let data = w.memory.data(&w.store);
        let own = |&b: &u32| b >= w.floor && image::word(data, (b + almide_layout::RC.offset) as usize) == Some(1);
        let spent: Vec<(u32, u32)> = top.iter().copied().filter(own).map(|b| (b, 1)).chain(answer.image.spent(w.floor)).collect();
        for (block, refs) in spent {
            for _ in 0..refs {
                release.call(&mut w.store, block as i32).ok()?;
            }
        }
        Some(())
    }

    fn place_caps(&self, w: &mut Worker) -> Option<Vec<i64>> {
        let mut caps = self.req.caps.clone();
        if self.req.cap_image.is_empty() {
            return Some(caps);
        }
        let handles = self.place(w, &self.req.cap_image, CAPS_ROOM)?;
        for (j, c) in caps.iter_mut().enumerate() {
            if self.req.shape.root(2 + j).is_some() {
                *c = i64::from(image::handle(&handles, u32::try_from(*c).ok()?)?);
            }
        }
        Some(caps)
    }

    fn block_call(&self, w: &mut Worker, func: wasmtime::Func, caps: &[i64], b: usize, len: usize) -> Option<(Answer, u64)> {
        let xs = *self.place(w, &self.blocks[b], ELEMS_ROOM)?.first()?;
        let ty = func.ty(&w.store);
        let args: Vec<wasmtime::Val> =
            std::iter::once(wasmtime::Val::I32(xs as i32)).chain(ty.params().skip(1).zip(caps).map(|(p, &b)| to_val(&p, b))).collect();
        let mut ret = [wasmtime::Val::I32(0)];
        let t0 = cpu_ns();
        func.call(&mut w.store, &args, &mut ret).ok()?;
        let ran = cpu_ns().wrapping_sub(t0);
        if w.store.data().exit.lock().map_or(true, |e| e.is_some()) {
            return None;
        }
        let data = w.memory.data(&w.store);
        let mut out = ret[0].i32()? as u32;
        let mut top = vec![out];
        if let Some((true, _)) = self.req.shape.carried(RESULTS) {
            let carrier = image::payload(data, out as usize)?;
            if image::word(carrier, almide_layout::SUM_TAG as usize)? != 0 {
                let mut image = Image::default();
                image.block(data, out, self.req.shape.root(RESULTS)?)?;
                image.finish(data, &self.req.shape)?;
                return Some((Answer { slots: Vec::new(), handles: false, failed: true, image }, ran));
            }
            out = image::word(carrier, almide_layout::SUM_FIELD as usize)?;
            top.push(out);
        }
        let slots = image::payload(data, out as usize)?;
        if slots.len() != len * self.req.rstride {
            return None;
        }
        let mut slots = slots.to_vec();
        let mut image = Image::default();
        let node = self.req.shape.elem_node(RESULTS);
        if let Some(node) = node {
            image.intern_slots(data, &mut slots, node)?;
            image.finish(data, &self.req.shape)?;
        }
        let answer = Answer { slots, handles: node.is_some(), failed: false, image };
        self.release(w, &answer, &top)?;
        Some((answer, ran))
    }

    fn drain(&self, mut w: Worker, func: wasmtime::Func, caps: &[i64]) -> Part {
        let mut done = Vec::new();
        let per_block = self.blocks.first().map_or(1, |b| b.list_len(self.req.estride));
        loop {
            if self.failed.load(Ordering::SeqCst) {
                return None;
            }
            let b = self.next.fetch_add(1, Ordering::SeqCst);
            let Some(image) = self.blocks.get(b) else { break };
            let len = image.list_len(self.req.estride);
            let t0 = cpu_ns();
            let (answer, ran) = self.block_call(&mut w, func, caps, b, len)?;
            add(if done.is_empty() { &self.cold } else { &self.warm }, ran, len as u64);
            self.carried.fetch_add(cpu_ns().wrapping_sub(t0).saturating_sub(ran), Ordering::Relaxed);
            done.push((b * per_block * self.req.rstride, answer));
        }
        Some((w, done))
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
    let floor = instance
        .get_global(&mut store, "__heap")
        .and_then(|g| g.get(&mut store).i32())
        .ok_or_else(|| anyhow::anyhow!("no __heap"))? as u32;
    Ok(Worker { store, instance, memory, floor, rooms: [(0, 0); 2] })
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
                assert_eq!(decide(8, Some(t), Carry::default(), max), 1, "t={t} max={max}");
            }
        }
    }

    #[test]
    fn an_estimate_past_the_break_even_goes_parallel() {
        assert_eq!(decide(8, Some(8_334), Carry::default(), 4), 4);
        assert_eq!(decide(8, Some(8_334), Carry::default(), 2), 1, "2 workers break even only above 10_000");
        assert_eq!(decide(8, Some(10_001), Carry::default(), 2), 2);
        assert_eq!(decide(8, Some(3_000_000), Carry::default(), 8), 8);
        assert_eq!(decide(8, Some(3_000_000), Carry::default(), 1), 1, "one worker is sequential");
    }

    #[test]
    fn what_the_values_cost_to_carry_counts_against_the_offer() {
        let carry = |caller, workers| Carry { caller, workers };
        assert_eq!(decide(8, Some(20_000), carry(0, 0), 4), 4);
        assert_eq!(decide(8, Some(20_000), carry(80_000, 0), 4), 1, "120 us saved, 130 us spent");
        assert_eq!(decide(8, Some(20_000), carry(0, 200_000), 4), 4, "the workers share what they carry");
        assert_eq!(decide(8, Some(20_000), carry(0, 400_000), 4), 1);
    }

    #[test]
    fn no_estimate_offers_every_worker() {
        for max in 1..=16 {
            assert_eq!(decide(8, None, Carry::default(), max), max);
        }
    }

    fn memory(blocks: &[&[u8]]) -> (Vec<u8>, Vec<i64>) {
        let (mut data, mut at) = (vec![0u8; 16], Vec::new());
        for payload in blocks {
            at.push(data.len() as i64);
            let len = payload.len() as u32;
            data.extend([1, len, len].iter().flat_map(|w| w.to_le_bytes()));
            data.extend_from_slice(payload);
        }
        (data, at)
    }

    const RAW: u32 = almide_wasm::fan_shape::RAW;

    fn fixed(head: [u32; HEAD], shape: &[u32]) -> Vec<u8> {
        head.iter().chain(shape).flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn the_elements_and_a_list_capture_are_read_from_the_callers_memory() {
        let (data, at) = memory(&[&slots(&[10, 20]), &[1, 2, 3]]);
        let ask = fixed([MAGIC, 7, 8, 8, 0], &[4, 0, 0, RAW, 0, 1, 0, 0]);
        let mut req = parse(&data, &ask, &slots(&[at[0], 9, at[1]])).expect("parses");
        req.load_caps(&data).expect("the capture is in memory");
        assert_eq!((req.site.as_str(), req.n, req.caps.clone()), ("__fan_site_7", 2, vec![9, 1]));
        assert_eq!(req.elems, slots(&[10, 20]));
        assert!(!req.cap_image.is_empty() && req.copies());
    }

    #[test]
    fn a_request_the_shape_does_not_describe_is_not_served() {
        let (data, at) = memory(&[&slots(&[10])]);
        let shape = [2, 0, 0, 1, 0, 0];
        let ask = |head, room: &[i64]| parse(&data, &fixed(head, &shape), &slots(room)).is_some();
        assert!(ask([MAGIC, 7, 8, 8, 0], &[at[0]]));
        assert!(!ask([3, 7, 8, 8, 0], &[at[0]]), "another request form");
        assert!(!ask([MAGIC, 7, 8, 8, 0], &[at[0], 1]), "a capture with no shape");
        assert!(!ask([MAGIC, 7, 8, 8, 0], &[1 << 20]), "a list outside the memory");
    }
}
