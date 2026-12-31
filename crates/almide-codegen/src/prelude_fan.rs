const FAN_PRELUDE: &str = r#"
#[derive(Clone)] VIS struct AlmideFanSink { group: std::sync::Arc<AlmideFanGroup>, index: usize }
VIS struct AlmideFanGroup { state: std::sync::Mutex<AlmideFanState>, cv: std::sync::Condvar, parent: Option<AlmideFanSink>, wait: Option<AlmideWait>, race: Option<&'static AlmideRace>, request: u64 }
VIS struct AlmideFanState { head: usize, done: Vec<bool>, trapped: Vec<bool>, bufs: Vec<Vec<(bool, Vec<u8>)>>, aborted: Option<(usize, String)> }
VIS struct AlmideFanElem(AlmideFanSink, Option<AlmideFanSink>, Option<AlmideWait>, u64);
thread_local! { VIS static ALMIDE_FAN_SINK: std::cell::RefCell<Option<AlmideFanSink>> = const { std::cell::RefCell::new(None) }; }
fn almide_fan_lock(g: &AlmideFanGroup) -> std::sync::MutexGuard<'_, AlmideFanState> { g.state.lock().unwrap_or_else(|e| e.into_inner()) }
VIS fn almide_fan_current() -> Option<AlmideFanSink> { ALMIDE_FAN_SINK.try_with(|c| c.borrow().clone()).ok().flatten() }
VIS fn almide_fan_adopt(sink: Option<AlmideFanSink>) { almide_stack_guard_register(); let _ = ALMIDE_FAN_SINK.try_with(|c| *c.borrow_mut() = sink); }
VIS fn almide_fan_active() -> bool { ALMIDE_FAN_SINK.try_with(|c| c.borrow().is_some()).unwrap_or(false) }
fn almide_out_real(err: bool, bytes: &[u8]) { if err { let _ = std::io::Write::write_all(&mut std::io::stderr().lock(), bytes); } else { almide_stdout_with(|w| { let _ = std::io::Write::write_all(w, bytes); if bytes.contains(&b'\n') || almide_stdout_is_terminal() { let _ = std::io::Write::flush(w); } }); } }
fn almide_out_route(sink: Option<&AlmideFanSink>, err: bool, bytes: &[u8]) {
    let mut cur = sink;
    while let Some(s) = cur {
        let mut st = almide_fan_lock(&s.group);
        if st.head != s.index {
            let segs = &mut st.bufs[s.index];
            match segs.last_mut() { Some((e, b)) if *e == err => b.extend_from_slice(bytes), _ => segs.push((err, bytes.to_vec())) }
            return;
        }
        drop(st);
        cur = s.group.parent.as_ref();
    }
    almide_out_real(err, bytes)
}
VIS fn almide_out_write(err: bool, bytes: &[u8]) { let sink = almide_fan_current(); almide_out_route(sink.as_ref(), err, bytes) }
VIS fn almide_fan_group(n: usize) -> std::sync::Arc<AlmideFanGroup> {
    almide_stdout_flush();
    let state = AlmideFanState { head: 0, done: vec![false; n], trapped: vec![false; n], bufs: (0..n).map(|_| Vec::new()).collect(), aborted: None };
    std::sync::Arc::new(AlmideFanGroup { state: std::sync::Mutex::new(state), cv: std::sync::Condvar::new(), parent: almide_fan_current(), wait: ALMIDE_WAIT.with(|c| c.get()), race: None, request: almide_request() })
}
VIS fn almide_fan_enter(g: &std::sync::Arc<AlmideFanGroup>, index: usize) -> AlmideFanElem {
    almide_stack_guard_register();
    let sink = AlmideFanSink { group: g.clone(), index };
    let prev = ALMIDE_FAN_SINK.with(|c| c.replace(Some(sink.clone())));
    let waited = ALMIDE_WAIT.with(|c| c.replace(g.wait));
    if let Some(w) = g.wait { (w.adopt)(w.deadline); }
    let request = almide_request();
    if g.request != request { almide_contain_for(g.request); almide_request_hooks(0); }
    AlmideFanElem(sink, prev, waited, request)
}
fn almide_fan_drain(g: &AlmideFanGroup, st: &mut AlmideFanState) {
    while st.head < st.done.len() {
        let h = st.head;
        for (e, b) in std::mem::take(&mut st.bufs[h]) { almide_out_route(g.parent.as_ref(), e, &b); }
        if !st.done[h] { break; }
        if st.trapped[h] { st.head = usize::MAX; break; }
        st.head += 1;
    }
    almide_stdout_flush();
}
impl Drop for AlmideFanElem {
    fn drop(&mut self) {
        almide_stdout_flush();
        let g = &self.0.group;
        if let Some(w) = g.wait { (w.adopt)(self.2.map_or(i64::MAX, |p| p.deadline)); }
        let _ = ALMIDE_WAIT.try_with(|c| c.set(self.2));
        let aborted = ALMIDE_ABORTED.try_with(|c| c.borrow().clone()).ok().flatten().filter(|_| g.request != 0);
        if g.request != self.3 {
            almide_request_hooks(if aborted.is_some() { 2 } else { ALMIDE_REQUEST_LENT });
            almide_contain_for(self.3);
        }
        let mut st = almide_fan_lock(g);
        st.done[self.0.index] = true;
        st.trapped[self.0.index] = aborted.is_some();
        if let Some(text) = aborted.filter(|_| st.aborted.as_ref().is_none_or(|(at, _)| self.0.index < *at)) { st.aborted = Some((self.0.index, text)); }
        almide_fan_drain(g, &mut st);
        drop(st);
        g.cv.notify_all();
        let prev = self.1.take();
        let _ = ALMIDE_FAN_SINK.try_with(|c| *c.borrow_mut() = prev);
    }
}
VIS fn almide_fan_resume_abort(g: &AlmideFanGroup) {
    let aborted = almide_fan_lock(g).aborted.take();
    if let Some((_, text)) = aborted { almide_resume(Box::new(AlmideContained(text))) }
}
VIS fn almide_fan_trap_wait() {
    almide_stdout_flush();
    let mut cur = almide_fan_current();
    while let Some(s) = cur {
        let g = &s.group;
        if let Some(r) = g.race {
            if !almide_race_claim(r, ALMIDE_RACE_TRAPPED) { almide_race_leave() }
            almide_race_print(g);
            cur = g.parent.clone();
            continue;
        }
        let mut st = almide_fan_lock(g);
        st.trapped[s.index] = true;
        g.cv.notify_all();
        loop {
            if (0..s.index).any(|i| st.trapped[i] && st.done[i]) {
                drop(st);
                almide_contained_unwind(String::new);
                unreachable!("only a contained abort ends an arm that is not the last thing to run");
            }
            if st.head >= s.index && !st.trapped[..s.index].contains(&true) { break; }
            st = g.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        drop(st);
        cur = g.parent.clone();
    }
}
// `fan.min` over a duration. An arm prints into a group of its own, which
// nothing drains until the arm is decided: the winner's goes to where the
// `fan.min` stands, a loser's is dropped.
const ALMIDE_RACE_TRAPPED: i64 = -2;
static ALMIDE_RACES: std::sync::Mutex<(Vec<&'static AlmideRace>, Vec<usize>)> = std::sync::Mutex::new((Vec::new(), Vec::new()));
VIS fn almide_race_open(deadline: i64) -> i64 {
    let mut races = ALMIDE_RACES.lock().unwrap_or_else(|e| e.into_inner());
    let at = races.1.pop().unwrap_or(races.0.len());
    if at == races.0.len() {
        races.0.push(Box::leak(Box::new(AlmideRace { winner: std::sync::atomic::AtomicI64::new(0), deadline: std::sync::atomic::AtomicI64::new(0), outer: std::sync::Mutex::new(None) }))); // sanctioned: the emitted program's, never the compiler's
    }
    let r = races.0[at];
    *r.outer.lock().unwrap_or_else(|e| e.into_inner()) = almide_wait_race();
    r.deadline.store(deadline, std::sync::atomic::Ordering::Release); // sanctioned: the emitted program's, never the compiler's
    r.winner.store(ALMIDE_RACE_OPEN, std::sync::atomic::Ordering::Release); // sanctioned: the emitted program's, never the compiler's
    at as i64
}
VIS fn almide_race_at(race: i64) -> &'static AlmideRace { ALMIDE_RACES.lock().unwrap_or_else(|e| e.into_inner()).0[race as usize] }
VIS fn almide_race_close(race: i64) -> i64 {
    let winner = almide_race_at(race).winner.load(std::sync::atomic::Ordering::Acquire); // sanctioned: the emitted program's, never the compiler's
    ALMIDE_RACES.lock().unwrap_or_else(|e| e.into_inner()).1.push(race as usize);
    winner
}
VIS fn almide_race_claim(r: &AlmideRace, winner: i64) -> bool {
    r.winner.compare_exchange(ALMIDE_RACE_OPEN, winner, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire).is_ok() // sanctioned: the emitted program's, never the compiler's
}
VIS fn almide_race_hold(r: &'static AlmideRace) {
    almide_stdout_flush();
    let state = AlmideFanState { head: 1, done: vec![false], trapped: vec![false], bufs: vec![Vec::new()], aborted: None };
    let group = AlmideFanGroup { state: std::sync::Mutex::new(state), cv: std::sync::Condvar::new(), parent: almide_fan_current(), wait: None, race: Some(r), request: almide_request() };
    almide_fan_adopt(Some(AlmideFanSink { group: std::sync::Arc::new(group), index: 0 }));
}
fn almide_race_print(g: &AlmideFanGroup) {
    let held = { let mut st = almide_fan_lock(g); st.head = 0; std::mem::take(&mut st.bufs[0]) };
    for (e, b) in held { almide_out_route(g.parent.as_ref(), e, &b); }
    almide_stdout_flush();
}
VIS fn almide_race_release(print: bool) {
    let Some(s) = almide_fan_current().filter(|s| s.group.race.is_some()) else { return };
    if print { almide_race_print(&s.group); }
    almide_fan_adopt(s.group.parent.clone());
}
VIS fn almide_race_abandon(p: &(dyn std::any::Any + Send)) -> bool {
    let Some(r) = almide_fan_current().and_then(|s| s.group.race) else { return true };
    let first = almide_race_claim(r, ALMIDE_RACE_TRAPPED);
    almide_race_release(first);
    let lost = !first && p.is::<AlmideContained>();
    if lost { almide_abort_caught(); }
    !lost
}
fn almide_race_leave() -> ! {
    match ALMIDE_WAIT.with(|c| c.get()) { Some(w) => (w.cut)(), None => loop { std::thread::park() } }
}
VIS fn almide_fan_join<T>(h: std::thread::ScopedJoinHandle<'_, T>) -> T { match h.join() { Ok(v) => v, Err(p) => almide_resume(p) } }
VIS enum AlmideFanArm<'s, T> { Spawned(std::thread::ScopedJoinHandle<'s, T>), Ran(T) }
static ALMIDE_FAN_ARM_THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); // sanctioned: the emitted program's, never the compiler's
fn almide_fan_arm_threads_max() -> usize {
    static MAX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| {
        // The generated program's own read of its run-time switch (not a
        // compiler read, so not through almide_base::env).
        // #4618: `ALMIDE_FAN_SEQUENTIAL` (set, not "0" — list.rs reads it the
        // same way) is the sequential oracle: no arm gets a thread, every arm
        // runs inline in arm order, the evaluation the threaded form reproduces.
        const ALMIDE_FAN_SEQUENTIAL_ENV: &str = "ALMIDE_FAN_SEQUENTIAL";
        if std::env::var(ALMIDE_FAN_SEQUENTIAL_ENV).is_ok_and(|v| !v.is_empty() && v != "0") { return 0; }
        const ALMIDE_FAN_THREADS_ENV: &str = "ALMIDE_FAN_THREADS";
        let cap = std::env::var(ALMIDE_FAN_THREADS_ENV).ok().and_then(|v| v.parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(usize::MAX);
        std::thread::available_parallelism().map_or(1, |n| n.get()).saturating_mul(ALMIDE_FAN_ARM_THREADS_PER_CPU).min(cap).max(1)
    })
}
VIS fn almide_fan_wait_threads_max() -> usize {
    static MAX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| {
        let arms = almide_fan_arm_threads_max();
        if arms == 0 { return 0; }
        const ALMIDE_FAN_THREADS_ENV: &str = "ALMIDE_FAN_THREADS";
        let capped = std::env::var(ALMIDE_FAN_THREADS_ENV).ok().and_then(|v| v.parse::<usize>().ok()).is_some_and(|n| n > 0);
        if capped { arms } else { arms.max(ALMIDE_FAN_IN_FLIGHT) }
    })
}
VIS struct AlmideFanArmSlot;
VIS fn almide_fan_arm_slot(max: usize) -> Option<AlmideFanArmSlot> {
    if ALMIDE_FAN_ARM_THREADS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= max { // sanctioned: the emitted program's, never the compiler's
        drop(AlmideFanArmSlot);
        return None;
    }
    Some(AlmideFanArmSlot)
}
impl Drop for AlmideFanArmSlot { fn drop(&mut self) { ALMIDE_FAN_ARM_THREADS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); } }
VIS fn almide_fan_spawn<'s, 'e, T: Send + 's, F: FnOnce() -> T + Send + 's>(s: &'s std::thread::Scope<'s, 'e>, f: F) -> AlmideFanArm<'s, T> { almide_fan_spawn_under(s, almide_fan_arm_threads_max(), f) }
VIS fn almide_fan_spawn_wait<'s, 'e, T: Send + 's, F: FnOnce() -> T + Send + 's>(s: &'s std::thread::Scope<'s, 'e>, f: F) -> AlmideFanArm<'s, T> { almide_fan_spawn_under(s, almide_fan_wait_threads_max(), f) }
fn almide_fan_spawn_under<'s, 'e, T: Send + 's, F: FnOnce() -> T + Send + 's>(s: &'s std::thread::Scope<'s, 'e>, max: usize, f: F) -> AlmideFanArm<'s, T> {
    let Some(slot) = almide_fan_arm_slot(max) else { return AlmideFanArm::Ran(f()) };
    let cell = std::sync::Arc::new(std::sync::Mutex::new(Some(f)));
    let theirs = cell.clone();
    let spawned = almide_worker_thread().spawn_scoped(s, move || {
        let _slot = slot;
        let f = theirs.lock().unwrap_or_else(|e| e.into_inner()).take();
        match f { Some(f) => f(), None => unreachable!("a fan arm runs once") }
    });
    match spawned {
        Ok(h) => AlmideFanArm::Spawned(h),
        Err(_) => {
            let f = cell.lock().unwrap_or_else(|e| e.into_inner()).take();
            match f { Some(f) => AlmideFanArm::Ran(f()), None => unreachable!("a fan arm runs once") }
        }
    }
}
// #4617: a worker thread (a fan arm, a line-fold worker, a list.par pool
// thread) gets the main thread's stack, so a recursion depth the sequential
// evaluation reaches is reached on a worker too, whatever the core count.
// std's own knob keeps its meaning: with RUST_MIN_STACK set, every spawned
// thread asks for that size, as it would without this.
VIS fn almide_worker_thread() -> std::thread::Builder {
    static STD_MIN_STACK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let b = std::thread::Builder::new();
    if *STD_MIN_STACK.get_or_init(|| std::env::var_os("RUST_MIN_STACK").is_some()) { return b; }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let main = almide_stack_guard::main_stack_size();
        if main > 0 { return b.stack_size(main.min(ALMIDE_WORKER_STACK_MAX)); }
    }
    b
}
VIS fn almide_fan_take<T>(arm: AlmideFanArm<'_, T>) -> T { match arm { AlmideFanArm::Spawned(h) => almide_fan_join(h), AlmideFanArm::Ran(v) => v } }
"#;

const ALMIDE_FAN_ARM_THREADS_PER_CPU: usize = 1;

const ALMIDE_FAN_IN_FLIGHT: usize = 64;

const ALMIDE_WORKER_STACK_MAX: usize = 1 << 30;

pub(crate) fn fan_timeline_prelude(vis: &str) -> String {
    let per_cpu = format!(
        "const ALMIDE_FAN_ARM_THREADS_PER_CPU: usize = {ALMIDE_FAN_ARM_THREADS_PER_CPU};\nconst ALMIDE_FAN_IN_FLIGHT: usize = {ALMIDE_FAN_IN_FLIGHT};\nconst ALMIDE_WORKER_STACK_MAX: usize = {ALMIDE_WORKER_STACK_MAX};\n"
    );
    per_cpu + &FAN_PRELUDE.replace("VIS ", vis)
}
