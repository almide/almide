use almide_base::intern::{resolve, sym};
use std::sync::{Arc, Barrier};

#[test]
fn concurrent_intern_and_resolve_never_reads_an_in_flight_key() {
    const THREADS: usize = 8;
    const PER_THREAD: usize = 20_000;
    let gate = Arc::new(Barrier::new(THREADS));
    let workers: Vec<_> = (0..THREADS)
        .map(|t| {
            let gate = Arc::clone(&gate);
            std::thread::spawn(move || {
                gate.wait();
                for i in 0..PER_THREAD {
                    let name = format!("intern_threads_{t}_{i}");
                    let s = sym(&name);
                    assert_eq!(resolve(s), name);
                    assert_eq!(sym(&name), s);
                }
            })
        })
        .collect();
    for w in workers {
        w.join().expect("a worker panicked");
    }
}
