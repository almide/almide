use loom_fan_gate::{helper_turn, offer};

const HELPER_TURNS: usize = 2;

fn builder(bound: Option<usize>) -> loom::model::Builder {
    let mut b = loom::model::Builder::new();
    b.max_branches = 1_000_000;
    if std::env::var_os("LOOM_MAX_PREEMPTIONS").is_none() {
        b.preemption_bound = bound;
    }
    b
}

const STACK: usize = 1 << 20;

fn spawn<F: FnOnce() + Send + 'static>(f: F) -> loom::thread::JoinHandle<()> {
    loom::thread::Builder::new().stack_size(STACK).spawn(f).unwrap()
}

fn model(bound: Option<usize>, body: fn()) {
    builder(bound).check(move || spawn(body).join().unwrap());
}

fn helper() -> loom::thread::JoinHandle<()> {
    spawn(|| {
        for _ in 0..HELPER_TURNS {
            if !helper_turn() {
                loom::thread::yield_now();
            }
        }
    })
}

#[inline(never)]
fn padded_offer(blocks: usize, workers: usize, nested: Option<usize>) -> (usize, bool) {
    let pad = std::hint::black_box([0u8; 16 * 1024]);
    let r = offer(blocks, workers, nested);
    std::hint::black_box(&pad);
    r
}

fn expect(blocks: usize, got: (usize, bool)) {
    assert!(!got.1, "a taker panicked");
    assert_eq!(got.0, blocks, "the offer ran {} of its {blocks} blocks", got.0);
}

#[test]
fn flat_offer_one_helper() {
    model(None, || {
        let h = helper();
        let r = padded_offer(2, 2, None);
        h.join().unwrap();
        expect(2, r);
    });
}

#[test]
fn nested_offer_one_helper() {
    model(Some(3), || {
        let h = helper();
        let r = padded_offer(2, 2, Some(2));
        h.join().unwrap();
        expect(2, r);
    });
}

#[test]
fn two_arms_one_helper() {
    model(Some(2), || {
        let h = helper();
        let arm = spawn(|| {
            let r = padded_offer(2, 2, None);
            expect(2, r);
        });
        let r = padded_offer(2, 2, None);
        arm.join().unwrap();
        h.join().unwrap();
        expect(2, r);
    });
}
