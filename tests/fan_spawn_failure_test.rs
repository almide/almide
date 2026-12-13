use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const PROGRAM: &str = r#"effect fn f(n: Int, tag: String) -> Int = if n == 0 then {
  println(tag)
  1
} else {
  let (a, b) = fan { f(n - 1, tag + "0")!, f(n - 1, tag + "1")! }
  a + b
}

effect fn main() -> Unit = {
  println(int.to_string(f(5, "")!))
}
"#;

const NO_STACK: &str = "1125899906842624";

fn expected() -> String {
    let mut s: String = (0..32).map(|i| format!("{i:05b}\n")).collect();
    s.push_str("32\n");
    s
}

fn build(dir: &std::path::Path) -> std::path::PathBuf {
    std::fs::write(dir.join("main.almd"), PROGRAM).expect("write");
    let bin = dir.join("fanrec");
    let out = Command::new(almide())
        .args(["build", "main.almd", "-o"])
        .arg(&bin)
        .current_dir(dir)
        .output()
        .expect("almide build");
    assert!(
        out.status.success(),
        "build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    bin
}

#[test]
fn a_refused_arm_thread_runs_the_arm_inline() {
    let dir = tempfile::Builder::new()
        .prefix("t4141")
        .tempdir()
        .expect("tempdir");
    let bin = build(dir.path());
    for min_stack in [None, Some(NO_STACK)] {
        let mut cmd = Command::new(&bin);
        if let Some(v) = min_stack {
            cmd.env("RUST_MIN_STACK", v);
        }
        let out = cmd.output().expect("run");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(0),
            "RUST_MIN_STACK={min_stack:?}: exit\n{stderr}"
        );
        assert!(
            stderr.is_empty(),
            "RUST_MIN_STACK={min_stack:?}: no panic text, got:\n{stderr}"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            expected(),
            "RUST_MIN_STACK={min_stack:?}: stdout"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_recursive_fan_under_a_process_limit_answers() {
    let dir = tempfile::Builder::new()
        .prefix("t4141u")
        .tempdir()
        .expect("tempdir");
    std::fs::write(
        dir.path().join("main.almd"),
        PROGRAM
            .replace("f(5, \"\")", "f(12, \"\")")
            .replace("  println(tag)\n", ""),
    )
    .expect("write");
    let bin = dir.path().join("fanrec");
    let b = Command::new(almide())
        .args(["build", "main.almd", "-o"])
        .arg(&bin)
        .current_dir(dir.path())
        .output()
        .expect("almide build");
    assert!(
        b.status.success(),
        "build failed:\n{}",
        String::from_utf8_lossy(&b.stderr)
    );
    let out = Command::new("bash")
        .arg("-c")
        .arg(format!("ulimit -u 512 && exec {}", bin.display()))
        .output()
        .expect("run under ulimit");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "exit under ulimit -u 512\n{stderr}"
    );
    assert!(
        !stderr.contains("panicked"),
        "no panic text, got:\n{stderr}"
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "4096\n");
}

#[cfg(target_os = "linux")]
#[test]
fn a_deep_fan_holds_at_most_one_arm_thread_per_cpu() {
    let dir = tempfile::Builder::new()
        .prefix("t4141b")
        .tempdir()
        .expect("tempdir");
    std::fs::write(
        dir.path().join("main.almd"),
        r#"fn churn(x: Int, k: Int) -> Int = {
  var acc = x
  var i = 0
  while i < k {
    acc = (acc * 31 + i) % 1000003
    i = i + 1
  }
  acc
}

effect fn f(n: Int) -> Int = if n == 0 then {
  if churn(n, 3000000) >= 0 then 1 else 0
} else {
  let (a, b) = fan { f(n - 1)!, f(n - 1)! }
  a + b
}

effect fn main() -> Unit = {
  println(int.to_string(f(10)!))
}
"#,
    )
    .expect("write");
    let bin = dir.path().join("fandeep");
    let b = Command::new(almide())
        .args(["build", "main.almd", "-o"])
        .arg(&bin)
        .current_dir(dir.path())
        .output()
        .expect("almide build");
    assert!(
        b.status.success(),
        "build failed:\n{}",
        String::from_utf8_lossy(&b.stderr)
    );
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    for (cap, arms) in [(None, cpus), (Some(2usize), cpus.min(2))] {
        let mut cmd = Command::new(&bin);
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        if let Some(c) = cap {
            cmd.env("ALMIDE_FAN_THREADS", c.to_string());
        }
        let mut child = cmd.spawn().expect("run");
        let task = format!("/proc/{}/task", child.id());
        let mut peak = 0usize;
        while child.try_wait().expect("wait").is_none() {
            if let Ok(rd) = std::fs::read_dir(&task) {
                peak = peak.max(rd.count());
            }
            std::thread::sleep(std::time::Duration::from_micros(500));
        }
        let out = child.wait_with_output().expect("output");
        assert_eq!(out.status.code(), Some(0), "ALMIDE_FAN_THREADS={cap:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "1024\n", "ALMIDE_FAN_THREADS={cap:?}");
        let limit = 1 + 2 * arms + 1;
        assert!(
            peak <= limit,
            "ALMIDE_FAN_THREADS={cap:?}: the run held {peak} threads at once, over {limit} (one arm thread per CPU, {cpus} CPUs)"
        );
        assert!(peak >= 1, "the sampler never saw the process");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_sequential_switch_runs_block_fan_arms_inline() {
    let dir = tempfile::Builder::new().prefix("t4618").tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("main.almd"),
        r#"fn churn(x: Int, k: Int) -> Int = {
  var acc = x
  var i = 0
  while i < k {
    acc = (acc * 31 + i) % 1000003
    i = i + 1
  }
  acc
}

effect fn f(n: Int) -> Int = if n == 0 then {
  if churn(n, 2000000) >= 0 then 1 else 0
} else {
  let (a, b) = fan { f(n - 1)!, f(n - 1)! }
  a + b
}

effect fn main() -> Unit = {
  println(int.to_string(f(5)!))
}
"#,
    )
    .expect("write");
    let bin = dir.path().join("fanseq");
    let b = Command::new(almide()).args(["build", "main.almd", "-o"]).arg(&bin).current_dir(dir.path()).output().expect("almide build");
    assert!(b.status.success(), "build failed:\n{}", String::from_utf8_lossy(&b.stderr));
    let peak_of = |sequential: bool| {
        let mut cmd = Command::new(&bin);
        cmd.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        if sequential {
            cmd.env("ALMIDE_FAN_SEQUENTIAL", "1");
        }
        let mut child = cmd.spawn().expect("run");
        let task = format!("/proc/{}/task", child.id());
        let mut peak = 0usize;
        while child.try_wait().expect("wait").is_none() {
            if let Ok(rd) = std::fs::read_dir(&task) {
                peak = peak.max(rd.count());
            }
            std::thread::sleep(std::time::Duration::from_micros(500));
        }
        let out = child.wait_with_output().expect("output");
        assert_eq!(out.status.code(), Some(0), "sequential={sequential}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "32\n", "sequential={sequential}");
        peak
    };
    let sequential = peak_of(true);
    assert!(sequential >= 1, "the sampler never saw the process");
    assert_eq!(sequential, 1, "ALMIDE_FAN_SEQUENTIAL=1: the run held {sequential} threads at once; a block fan's arms must run inline");
    if std::thread::available_parallelism().map_or(1, |n| n.get()) > 1 {
        let threaded = peak_of(false);
        assert!(threaded > 1, "without the switch the arms took no thread ({threaded}): the control no longer tells the two apart");
    }
}
