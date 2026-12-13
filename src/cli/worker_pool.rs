use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

pub(super) fn cpu_slots() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

pub(super) fn bounded_parallel<T, R, F>(items: Vec<T>, slots: usize, work: F) -> Vec<R>
where
    T: Send + 'static,
    R: Send + 'static,
    F: Fn(T) -> R + Send + Sync + 'static,
{
    let work = Arc::new(work);
    let (tx, rx) = mpsc::channel();
    let (slot_tx, slot_rx) = mpsc::sync_channel::<()>(slots);
    for _ in 0..slots {
        let _ = slot_tx.send(());
    }
    let slot_tx = Arc::new(slot_tx);
    let slot_rx = Arc::new(Mutex::new(slot_rx));
    let handles: Vec<_> = items
        .into_iter()
        .map(|item| {
            let (tx, work) = (tx.clone(), Arc::clone(&work));
            let (slot_tx, slot_rx) = (Arc::clone(&slot_tx), Arc::clone(&slot_rx));
            std::thread::Builder::new().stack_size(crate::compiler_stack_size()).spawn(move || {
                let _ = slot_rx.lock().unwrap_or_else(PoisonError::into_inner).recv();
                let result = work(item);
                let _ = slot_tx.send(());
                let _ = tx.send(result);
            })
            .expect("failed to spawn a test worker thread")
        })
        .collect();
    drop(tx);
    let results: Vec<R> = rx.iter().collect();
    for h in handles {
        let _ = h.join();
    }
    results
}

pub(super) fn guard_worker_panic<T>(job: impl FnOnce() -> T, on_panic: impl FnOnce(String) -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).unwrap_or_else(|payload| {
        let msg = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(non-string panic payload)".to_string());
        on_panic(format!("the compiler panicked (this is an Almide bug): {msg}"))
    })
}

#[cfg(test)]
mod worker_panic_tests {
    use super::guard_worker_panic;

    #[test]
    fn a_panicking_worker_becomes_a_counted_failure() {
        let got: Result<u32, String> =
            guard_worker_panic(|| panic!("Postcondition violation after pass 'X'"), Err);
        let msg = got.expect_err("a panic must surface as the failure value");
        assert!(msg.contains("the compiler panicked"), "{msg}");
        assert!(msg.contains("Postcondition violation after pass 'X'"), "{msg}");
    }

    #[test]
    fn a_normal_worker_passes_through() {
        let got: Result<u32, String> = guard_worker_panic(|| Ok(7), Err);
        assert_eq!(got, Ok(7));
    }
}
