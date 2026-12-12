// Shared host lifecycle state for both native renderers.
pub(crate) static ALMIDE_AT_EXIT: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
pub(crate) fn almide_at_exit_run() { if let Some(f) = ALMIDE_AT_EXIT.get() { f() } }
pub(crate) struct AlmideContained(pub String);
thread_local! { pub(crate) static ALMIDE_CONTAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
pub(crate) fn almide_containment(active: bool) { ALMIDE_CONTAIN.with(|c| c.set(active)); }
// A runtime module's hooks around each request a server runs (#4203). Hooks are only added, so each thread keeps its own copy and takes the list again only after one was added (#5139): a request takes no lock and allocates nothing for them.
pub(crate) static ALMIDE_REQUEST_HOOKS: std::sync::Mutex<std::vec::Vec<fn(u8)>> = std::sync::Mutex::new(std::vec::Vec::new());
pub(crate) static ALMIDE_REQUEST_HOOKS_ADDED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); // the emitted program's count of hooks added, never the compiler's: sanctioned
thread_local! { static ALMIDE_REQUEST_HOOKS_SEEN: std::cell::RefCell<(usize, std::vec::Vec<fn(u8)>)> = const { std::cell::RefCell::new((0, std::vec::Vec::new())) }; }
pub(crate) fn almide_request_hook(f: fn(u8)) { ALMIDE_REQUEST_HOOKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(f); ALMIDE_REQUEST_HOOKS_ADDED.fetch_add(1, std::sync::atomic::Ordering::Release); } // the emitted program's count, never the compiler's: sanctioned
pub(crate) fn almide_request_hooks(stage: u8) { let added = ALMIDE_REQUEST_HOOKS_ADDED.load(std::sync::atomic::Ordering::Acquire); if added == 0 { return } ALMIDE_REQUEST_HOOKS_SEEN.with(|seen| { let mut seen = seen.borrow_mut(); if seen.0 != added { seen.1 = ALMIDE_REQUEST_HOOKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(); seen.0 = added } }); let mut i = 0; while let Some(f) = ALMIDE_REQUEST_HOOKS_SEEN.with(|seen| seen.borrow().1.get(i).copied()) { f(stage); i += 1 } }
pub(crate) fn almide_contained_unwind(text: impl FnOnce() -> String) { if ALMIDE_CONTAIN.with(|c| c.get()) { std::panic::resume_unwind(Box::new(AlmideContained(text()))) } }
// A worker thread a host module starts (`http.serve`'s handlers, ADR-0020 §5.5): how to build it and what it runs first. Each render's `almide_stack_guard_install` sets the pair to its own worker rule — the main thread's stack size and the stack-overflow handler — so a handler recursing on a worker ends as it would on the main thread. Unset (a program with no rendered `main`), a worker is std's.
pub(crate) static ALMIDE_HOST_WORKER: std::sync::OnceLock<(fn() -> std::thread::Builder, fn())> = std::sync::OnceLock::new();
pub(crate) fn almide_host_worker_thread() -> std::thread::Builder { match ALMIDE_HOST_WORKER.get() { Some((builder, _)) => builder(), None => std::thread::Builder::new() } }
pub(crate) fn almide_host_worker_enter() { if let Some((_, enter)) = ALMIDE_HOST_WORKER.get() { enter() } }
// When the process last had computing work waiting for a core, as a runtime module that runs such work says (`wasmhost`, guests on every core): `http.serve` then keeps fewer workers (http.rs). The prelude names no module.
pub(crate) static ALMIDE_CORES_TAKEN: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None); // the emitted program's clock, never the compiler's: sanctioned
pub(crate) fn almide_cores_taken() { *ALMIDE_CORES_TAKEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(std::time::Instant::now()) } // the emitted program's clock, never the compiler's: sanctioned
pub(crate) fn almide_cores_taken_lately() -> bool { ALMIDE_CORES_TAKEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(50)) } // the emitted program's clock, never the compiler's: sanctioned
// The `test` block running on this thread (ADR-0020 §4.4): 0 outside one, else a number no other block of the run has. A runtime module that keeps state per block (`kv`) reads it; the prelude names no module.
pub(crate) static ALMIDE_TEST_SCOPES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0); // the emitted program's count of test blocks, never the compiler's: sanctioned
thread_local! { pub(crate) static ALMIDE_TEST_SCOPE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
pub(crate) fn almide_test_scope_enter() { ALMIDE_TEST_SCOPE.with(|c| c.set(ALMIDE_TEST_SCOPES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1)); } // the emitted program's counter above, never the compiler's: sanctioned
pub(crate) fn almide_test_scope() -> u64 { ALMIDE_TEST_SCOPE.with(|c| c.get()) }
