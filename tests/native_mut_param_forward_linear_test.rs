use std::process::Command;
use std::time::{Duration, Instant};

const SRC: &str = r#"import env

fn desc(mut m: Map[String, Int], mut xs: List[Int], keys: List[Int]) -> Unit = {
  for k in keys {
    list.push(xs, k)
    m["t" + int.to_string(k)] = k
  }
}

fn put(mut m: Map[String, Int], mut xs: List[Int], i: Int) -> Unit = {
  desc(m, xs, if i % 1000 == 0 then [i] else [])
  list.push(xs, i)
}

effect fn main() -> Unit = {
  let n = int.parse(list.get(env.args()!, 0) ?? "1000") ?? 1000
  var m: Map[String, Int] = [:]
  var xs: List[Int] = []
  for i in 0..<n {
    put(m, xs, i)
  }
  println("${list.len(xs)} ${map.len(m)}")
}
"#;

fn best_of_three(exe: &std::path::Path, n: usize) -> Duration {
    let want = format!("{} {}", n + n.div_ceil(1000), n.div_ceil(1000));
    (0..3)
        .map(|_| {
            let start = Instant::now();
            let out = Command::new(exe).arg(n.to_string()).output().expect("run");
            let took = start.elapsed();
            assert!(out.status.success(), "exited {:?}", out.status);
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), want, "n = {n}");
            took
        })
        .min()
        .unwrap()
}

#[test]
fn a_fn_forwarding_two_mut_params_to_a_writer_is_linear_in_its_calls() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("forward.almd");
    std::fs::write(&file, SRC).unwrap();
    let exe = dir.path().join("forward");
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["build", file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .expect("almide build");
    assert!(out.status.success(), "build failed: {}", String::from_utf8_lossy(&out.stderr));
    let small = best_of_three(&exe, 25_000);
    let large = best_of_three(&exe, 200_000);
    let floor = Duration::from_millis(200);
    assert!(
        large < floor || large < small.max(Duration::from_millis(5)) * 20,
        "8x the calls took {:.3}s against {:.3}s: each call copies the parameters it forwards (#5150)",
        large.as_secs_f64(),
        small.as_secs_f64()
    );
}
