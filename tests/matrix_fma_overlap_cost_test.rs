use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SCALING: &str = r#"import env

effect fn run(n: Int, d: Int) -> Unit = {
  let one = matrix.from_lists([[1.5]])
  let big = matrix.ones(n, n)
  let t0 = datetime.monotonic_ns()!
  var acc = 0.0
  for i in 0..<d {
    let r = matrix.scale(one, 2.0) + matrix.scale(big, 3.0)
    let r3 = matrix.scale(big, 1.0) + matrix.scale(one, 1.0) + matrix.scale(big, 0.5)
    acc = acc + (matrix.get(r, 0, 0) ?? 0.0) + (matrix.get(r3, 0, 0) ?? 0.0)
  }
  let t1 = datetime.monotonic_ns()!
  println("${acc} ${t1 - t0}")
}

effect fn main() -> Unit = {
  let args = env.args()
  let n = int.parse(list.get(args, 0) ?? "0") ?? 0
  let d = int.parse(list.get(args, 1) ?? "0") ?? 0
  run(n, d)!
}
"#;

const PER_RUN_LIMIT: Duration = Duration::from_secs(180);

fn run_capped(file: &Path, wasm: bool, args: &[&str]) -> (i32, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.arg("run").arg("--release").arg(file);
    if wasm {
        c.args(["--target", "wasm"]);
    }
    if !args.is_empty() {
        c.arg("--").args(args);
    }
    let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("spawn almide run");
    let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let to = std::thread::spawn(move || {
        let mut s = String::new();
        so.read_to_string(&mut s).ok();
        s
    });
    let te = std::thread::spawn(move || {
        let mut s = String::new();
        se.read_to_string(&mut s).ok();
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().expect("wait") {
            break Some(st);
        }
        if start.elapsed() > PER_RUN_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (out, err) = (to.join().unwrap(), te.join().unwrap());
    let leg = if wasm { "wasm" } else { "native" };
    let Some(status) = status else {
        panic!("{leg} {args:?}: still running after {PER_RUN_LIMIT:?} — killed (a whole-operand fma again?)");
    };
    (status.code().unwrap_or(-1), out, err)
}

fn loop_ns(file: &Path, wasm: bool, n: u64, d: u64) -> f64 {
    let (n_s, d_s) = (n.to_string(), d.to_string());
    let want = format!("{}", 9 * d);
    (0..3)
        .map(|_| {
            let (code, out, err) = run_capped(file, wasm, &[&n_s, &d_s]);
            assert_eq!(code, 0, "wasm={wasm} n={n}: exit {code}\n{err}");
            let fields: Vec<&str> = out.split_whitespace().collect();
            assert_eq!(fields.len(), 2, "wasm={wasm} n={n}: unexpected output {out:?}");
            assert_eq!(fields[0], want, "wasm={wasm} n={n}: the fma cells moved");
            fields[1].parse::<f64>().expect("elapsed ns")
        })
        .fold(f64::INFINITY, f64::min)
}

fn ns_per_added_round(file: &Path, wasm: bool, n: u64, (few, many): (u64, u64)) -> f64 {
    let short = loop_ns(file, wasm, n, few);
    let long = loop_ns(file, wasm, n, many);
    (long - short) / (many - few) as f64
}

#[test]
#[cfg_attr(debug_assertions, ignore = "times the fma loop: runs in CI's release-only root step")]
fn a_larger_operand_outside_the_overlap_costs_nothing() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("matrix_fma_scaling.almd");
    std::fs::write(&file, SCALING).expect("write source");
    let (n, rounds) = (300u64, (2_000u64, 42_000u64));
    for wasm in [false, true] {
        let small = ns_per_added_round(&file, wasm, n, rounds);
        let large = ns_per_added_round(&file, wasm, 2 * n, rounds);
        let ratio = large / small.max(1.0);
        assert!(
            ratio < 2.0,
            "wasm={wasm}: an fma round took {large:.0} ns against a {}x{} operand and {small:.0} ns against {n}x{n} — ratio {ratio:.1}, the whole operand is walked again",
            2 * n,
            2 * n
        );
    }
}
