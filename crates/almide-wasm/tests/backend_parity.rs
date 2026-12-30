mod harness;
use harness::run_wasm;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SUPPORTED_FLOOR: usize = 599;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("test harness invariant")
}

fn normalized_hash(stdout: &[u8]) -> String {
    let no_nul: Vec<u8> = stdout.iter().copied().filter(|b| *b != 0).collect();
    let end = no_nul.iter().rposition(|b| *b != b'\n').map_or(0, |i| i + 1);
    let mut text = no_nul[..end].to_vec();
    if !text.is_empty() {
        text.push(b'\n');
    }
    Sha256::digest(&text).iter().map(|b| format!("{b:02x}")).collect::<String>()
}

enum Outcome {
    FrontSkipped,
    Ran { hash: String, exit: i32 },
    RunError(String),
    Unsupported(String),
    OwnershipLowering(String),
}

const PROGRAM_LIMIT: Duration = Duration::from_secs(180);

fn within<T: Send + 'static>(limit: Duration, rel: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(format!("burn-up {rel}"))
        .spawn(move || {
            let _ = tx.send(work());
        })
        .expect("spawn the burn-up worker");
    match rx.recv_timeout(limit) {
        Ok(outcome) => outcome,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("{rel} did not finish within {} s (front end + emit + run): a hang, or a drastic slowdown (#4210)", limit.as_secs_f64())
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("{rel}: the burn-up worker panicked"),
    }
}

#[test]
#[should_panic(expected = "spec/slow_test.almd did not finish within 0.2 s")]
fn a_program_past_the_limit_fails_the_burn_up_by_name() {
    within(Duration::from_millis(200), "spec/slow_test.almd", || std::thread::sleep(Duration::from_secs(30)));
}

fn one_program(rel: &str, text: &str) -> Outcome {
    let Ok(ir) = almide_spine::s5::lower_to_ir(rel, text) else { return Outcome::FrontSkipped };
    match almide_wasm::emit_program(&ir) {
        Ok(bytes) => match run_wasm(&bytes) {
            Ok(r) => Outcome::Ran { hash: normalized_hash(&r.stdout_bytes), exit: r.exit },
            Err(e) => Outcome::RunError(e.to_string()),
        },
        Err(almide_wasm::EmitError::Unsupported(reason)) => Outcome::Unsupported(reason),
        Err(almide_wasm::EmitError::OwnershipLowering(d)) => Outcome::OwnershipLowering(d.to_string()),
    }
}

const TWO_ERRS_IN_SEQUENCE: &str = r#"effect fn step(x: Int) -> Result[Int, String] = {
  println("element ${x}")
  if x == 2 or x == 4 then err("element ${x} failed") else ok(x * 100)
}

effect fn main() -> Unit =
  match fan.map([1, 2, 3, 4, 5], (x) => step(x)) {
    ok(ys) => println("unexpected ok ${list.len(ys)}"),
    err(e) => println("answered ${e}"),
  }
"#;

#[test]
fn a_sequential_fan_map_answers_its_first_err() {
    let ir = almide_spine::s5::lower_to_ir("two_errs.almd", TWO_ERRS_IN_SEQUENCE).expect("the front end accepts it");
    let bytes = almide_wasm::emit_program(&ir).expect("the wasm backend accepts it");
    let ran = run_wasm(&bytes).expect("it runs");
    let want = "element 1\nelement 2\nelement 3\nelement 4\nelement 5\nanswered element 2 failed\n";
    assert_eq!((String::from_utf8_lossy(&ran.stdout_bytes).as_ref(), ran.exit), (want, 0));
}

#[test]
fn corpus_burn_up() {
    let root = workspace_root();
    let manifest = std::fs::read_to_string(
        root.join("crates/almide-spine/tests/golden/spec-run-manifest.txt"),
    )
    .expect("run manifest (scripts/gen-run-manifest.sh)");

    let mut supported = 0usize;
    let mut divergent: Vec<String> = Vec::new();
    let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
    let mut front_skipped = 0usize;
    let mut total = 0usize;

    let rows = almide_corpus::select(almide_corpus::manifest_rows(&manifest).collect::<Vec<_>>(), "backend_parity", |line| {
        line.splitn(3, '\t').nth(2).expect("manifest row").to_string()
    });
    let limit = PROGRAM_LIMIT;
    let mut timings: Vec<(f64, String)> = Vec::new();
    for line in rows {
        let mut it = line.splitn(3, '\t');
        let want_hash = it.next().expect("test harness invariant");
        let want_exit: i32 = it.next().expect("test harness invariant").parse().expect("test harness invariant");
        let rel = it.next().expect("test harness invariant").to_string();
        total += 1;
        let text = std::fs::read_to_string(almide_corpus::resolve(&root, &rel)).expect("test harness invariant");
        let started = Instant::now();
        let name = rel.clone();
        let outcome = within(limit, &rel, move || one_program(&name, &text));
        timings.push((started.elapsed().as_secs_f64(), rel.clone()));
        match outcome {
            Outcome::FrontSkipped => front_skipped += 1,
            Outcome::Ran { hash, exit } => {
                if hash == want_hash && exit == want_exit {
                    supported += 1;
                } else {
                    divergent.push(format!("{rel} (exit {exit} want {want_exit})"));
                }
            }
            Outcome::RunError(e) => divergent.push(format!("{rel} (runtime: {e})")),
            Outcome::Unsupported(reason) => *unsupported.entry(reason).or_default() += 1,
            Outcome::OwnershipLowering(d) => panic!("{d}"),
        }
    }

    timings.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("unit6 burn-up: slowest programs (front end + emit + run):");
    for (secs, rel) in timings.iter().take(10) {
        println!("  {secs:7.2}s  {rel}");
    }
    println!("unit6 burn-up: {supported} supported / {total} fixtures; {front_skipped} front-skipped; top unsupported:");
    let mut hist: Vec<_> = unsupported.iter().collect();
    hist.sort_by(|a, b| b.1.cmp(a.1));
    for (reason, n) in hist.iter().take(15) {
        println!("  ×{n}: {reason}");
    }
    assert!(
        divergent.is_empty(),
        "{} fixtures the backend claims to support DIVERGE from the oracle: {:?}",
        divergent.len(),
        &divergent[..divergent.len().min(5)]
    );
    let floor = if almide_corpus::full_run() { SUPPORTED_FLOOR } else { 1 };
    assert!(
        supported >= floor,
        "supported count {supported} fell below the grow-only floor {SUPPORTED_FLOOR}"
    );
}
