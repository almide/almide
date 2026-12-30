pub(crate) static ALMIDE_AT_EXIT: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
pub(crate) fn almide_at_exit_run() { if let Some(f) = ALMIDE_AT_EXIT.get() { f() } }
pub(crate) struct AlmideContained(pub String);
thread_local! { pub(crate) static ALMIDE_CONTAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
pub(crate) fn almide_containment(active: bool) { almide_contain_for(if active { ALMIDE_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) } else { 0 }); } // sanctioned: the emitted program's, never the compiler's
static ALMIDE_REQUESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1); // sanctioned: the emitted program's, never the compiler's
thread_local! { static ALMIDE_REQUEST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
pub(crate) fn almide_request() -> u64 { if ALMIDE_CONTAIN.with(|c| c.get()) { ALMIDE_REQUEST.with(|c| c.get()) } else { 0 } }
pub(crate) fn almide_contain_for(request: u64) { if request != 0 { ALMIDE_REQUEST.with(|c| c.set(request)); } ALMIDE_CONTAIN.with(|c| c.set(request != 0)); almide_abort_caught(); }
pub(crate) const ALMIDE_REQUEST_LENT: u8 = 3;
pub(crate) struct AlmideLent<T>(std::sync::Mutex<std::vec::Vec<(u64, T)>>);
impl<T> AlmideLent<T> {
    pub(crate) const fn new() -> Self { AlmideLent(std::sync::Mutex::new(std::vec::Vec::new())) }
    pub(crate) fn give(&self, opened: std::vec::Vec<T>) { let of = ALMIDE_REQUEST.with(|c| c.get()); if !opened.is_empty() { self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(opened.into_iter().map(|o| (of, o))) } }
    pub(crate) fn take(&self) -> std::vec::Vec<T> { let of = ALMIDE_REQUEST.with(|c| c.get()); let mut all = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner); let (mine, rest) = std::mem::take(&mut *all).into_iter().partition(|(r, _)| *r == of); *all = rest; mine.into_iter().map(|(_, o)| o).collect() }
}
thread_local! { pub(crate) static ALMIDE_ABORTED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }
pub(crate) fn almide_abort_caught() { let _ = ALMIDE_ABORTED.try_with(|c| c.borrow_mut().take()); }
pub(crate) fn almide_resume(p: Box<dyn std::any::Any + Send>) -> ! { if let Some(c) = p.downcast_ref::<AlmideContained>() { let _ = ALMIDE_ABORTED.try_with(|a| *a.borrow_mut() = Some(c.0.clone())); } std::panic::resume_unwind(p) }
pub(crate) static ALMIDE_REQUEST_HOOKS: std::sync::Mutex<std::vec::Vec<fn(u8)>> = std::sync::Mutex::new(std::vec::Vec::new());
pub(crate) static ALMIDE_REQUEST_HOOKS_ADDED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); // sanctioned: the emitted program's, never the compiler's
thread_local! { static ALMIDE_REQUEST_HOOKS_SEEN: std::cell::RefCell<(usize, std::vec::Vec<fn(u8)>)> = const { std::cell::RefCell::new((0, std::vec::Vec::new())) }; }
pub(crate) fn almide_request_hook(f: fn(u8)) { ALMIDE_REQUEST_HOOKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(f); ALMIDE_REQUEST_HOOKS_ADDED.fetch_add(1, std::sync::atomic::Ordering::Release); } // sanctioned: the emitted program's, never the compiler's
pub(crate) fn almide_request_hooks(stage: u8) { let added = ALMIDE_REQUEST_HOOKS_ADDED.load(std::sync::atomic::Ordering::Acquire); if added == 0 { return } ALMIDE_REQUEST_HOOKS_SEEN.with(|seen| { let mut seen = seen.borrow_mut(); if seen.0 != added { seen.1 = ALMIDE_REQUEST_HOOKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(); seen.0 = added } }); let mut i = 0; while let Some(f) = ALMIDE_REQUEST_HOOKS_SEEN.with(|seen| seen.borrow().1.get(i).copied()) { f(stage); i += 1 } }
pub(crate) fn almide_contained_unwind(text: impl FnOnce() -> String) { if ALMIDE_CONTAIN.with(|c| c.get()) { almide_resume(Box::new(AlmideContained(text()))) } }
pub(crate) static ALMIDE_HOST_WORKER: std::sync::OnceLock<(fn() -> std::thread::Builder, fn())> = std::sync::OnceLock::new();
pub(crate) fn almide_host_worker_thread() -> std::thread::Builder { match ALMIDE_HOST_WORKER.get() { Some((builder, _)) => builder(), None => std::thread::Builder::new() } }
pub(crate) fn almide_host_worker_enter() { if let Some((_, enter)) = ALMIDE_HOST_WORKER.get() { enter() } }
pub(crate) static ALMIDE_TEST_SCOPES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0); // sanctioned: the emitted program's, never the compiler's
thread_local! { pub(crate) static ALMIDE_TEST_SCOPE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
pub(crate) fn almide_test_scope_enter() { ALMIDE_TEST_SCOPE.with(|c| c.set(ALMIDE_TEST_SCOPES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1)); } // sanctioned: the emitted program's, never the compiler's
pub(crate) fn almide_test_scope() -> u64 { ALMIDE_TEST_SCOPE.with(|c| c.get()) }
pub(crate) struct AlmideRace { pub winner: std::sync::atomic::AtomicI64, pub deadline: std::sync::atomic::AtomicI64, pub outer: std::sync::Mutex<Option<&'static AlmideRace>> } // sanctioned: the emitted program's, never the compiler's
pub(crate) const ALMIDE_RACE_OPEN: i64 = -1;
pub(crate) fn almide_race_outer(r: &AlmideRace) -> Option<&'static AlmideRace> { *r.outer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
pub(crate) fn almide_race_over(r: Option<&'static AlmideRace>) -> bool { let mut cur = r; while let Some(r) = cur { if r.winner.load(std::sync::atomic::Ordering::Acquire) != ALMIDE_RACE_OPEN { return true } cur = almide_race_outer(r) } false } // sanctioned: the emitted program's, never the compiler's
#[derive(Clone, Copy)] pub(crate) struct AlmideWait { pub until: Option<std::time::Instant>, pub deadline: i64, pub begin: fn(), pub cut: fn() -> !, pub adopt: fn(i64), pub race: Option<&'static AlmideRace> } // sanctioned: the emitted program's, never the compiler's
thread_local! { pub(crate) static ALMIDE_WAIT: std::cell::Cell<Option<AlmideWait>> = const { std::cell::Cell::new(None) }; }
pub(crate) fn almide_wait_set(w: Option<AlmideWait>) { ALMIDE_WAIT.with(|c| c.set(w)); }
pub(crate) fn almide_wait_begin() -> Option<std::time::Instant> { ALMIDE_WAIT.with(|c| c.get()).and_then(|w| { (w.begin)(); w.until }) } // sanctioned: the emitted program's, never the compiler's
pub(crate) fn almide_wait_cut() -> ! { match ALMIDE_WAIT.with(|c| c.get()) { Some(w) => (w.cut)(), None => unreachable!("a wait outside a time limit is never cut") } }
pub(crate) fn almide_wait_race() -> Option<&'static AlmideRace> { ALMIDE_WAIT.with(|c| c.get()).and_then(|w| w.race) }
pub(crate) fn almide_wait_lost() -> bool { almide_race_over(almide_wait_race()) }
pub(crate) fn almide_wait_sleep(full: std::time::Duration) { // sanctioned: the emitted program's, never the compiler's
    let left = almide_wait_begin().map(|t| t.saturating_duration_since(std::time::Instant::now())); // sanctioned: the emitted program's, never the compiler's
    let cut = left.is_some_and(|left| left < full);
    let nap = if cut { left.unwrap_or(full) } else { full };
    if almide_wait_race().is_some() {
        let began = std::time::Instant::now(); // sanctioned: the emitted program's, never the compiler's
        while let Some(rest) = nap.checked_sub(began.elapsed()).filter(|r| !r.is_zero()) {
            std::thread::sleep(rest.min(std::time::Duration::from_millis(5))); // sanctioned: the emitted program's, never the compiler's
            if almide_wait_lost() { almide_wait_cut() }
        }
    } else {
        std::thread::sleep(nap);
    }
    if cut { almide_wait_cut() }
}
