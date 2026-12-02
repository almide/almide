// Shared host lifecycle state for both native renderers.
pub(crate) static ALMIDE_AT_EXIT: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
pub(crate) fn almide_at_exit_run() { if let Some(f) = ALMIDE_AT_EXIT.get() { f() } }
pub(crate) struct AlmideContained(pub String);
thread_local! { pub(crate) static ALMIDE_CONTAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
pub(crate) fn almide_containment(active: bool) { ALMIDE_CONTAIN.with(|c| c.set(active)); }
pub(crate) static ALMIDE_REQUEST_HOOKS: std::sync::Mutex<std::vec::Vec<fn(u8)>> = std::sync::Mutex::new(std::vec::Vec::new());
pub(crate) fn almide_request_hook(f: fn(u8)) { ALMIDE_REQUEST_HOOKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(f) }
pub(crate) fn almide_request_hooks(stage: u8) { let hs: std::vec::Vec<fn(u8)> = ALMIDE_REQUEST_HOOKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(); for f in hs { f(stage) } }
pub(crate) fn almide_contained_unwind(text: impl FnOnce() -> String) { if ALMIDE_CONTAIN.with(|c| c.get()) { std::panic::resume_unwind(Box::new(AlmideContained(text()))) } }
// The `test` block running on this thread (ADR-0020 §4.4): 0 outside one, else a number no other block of the run has. A runtime module that keeps state per block (`kv`) reads it; the prelude names no module.
pub(crate) static ALMIDE_TEST_SCOPES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
thread_local! { pub(crate) static ALMIDE_TEST_SCOPE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
pub(crate) fn almide_test_scope_enter() { ALMIDE_TEST_SCOPE.with(|c| c.set(ALMIDE_TEST_SCOPES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1)); }
pub(crate) fn almide_test_scope() -> u64 { ALMIDE_TEST_SCOPE.with(|c| c.get()) }
