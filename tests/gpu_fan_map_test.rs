use std::process::Command;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn almide(src: &str, args: &[&str], env: &[(&str, &str)]) -> Run {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("m.almd"), src).expect("write");
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    let out = Command::new(bin).current_dir(dir.path()).args(args).envs(env.iter().copied()).output().expect("spawn almide");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    Run { code: out.status.code(), stdout: text(&out.stdout), stderr: text(&out.stderr) }
}

fn asked() -> bool {
    let on = almide_base::env::flag("ALMIDE_GPU_REQUIRED");
    if !on {
        eprintln!("SKIP: set ALMIDE_GPU_REQUIRED=1 to build and run the GPU leg");
    }
    on
}

const EDGES: &str = r#"fn lcg(x: Int) -> Int = {
  let a = x * 6364136223846793005 + 1442695040888963407
  let b = a * a
  b - a * 31
}

fn clamp(x: Int) -> Int = if x < -1000 then -1000 else if x > 1000 then 1000 else x

fn show(r: Result[List[Int], String]) -> String = "${r}"

effect fn main() -> Unit = {
  let edges = [0, 1, -1, 65535, 65536, 46341, -46341, 4294967295, 4294967296, -4294967296, 3037000500,
    int.max_value(), int.min_value(), int.max_value() - 1, int.min_value() + 1]
  println(show(fan.map(edges, (x) => ok(lcg(x)))))
  println(show(fan.map(edges, (x) => {
    let y = clamp(x)
    ok(if x >= 0 and y != 1 then y * 10 - x else -y)
  })))
  let many = fan.map(list.range(0, 200000), (x) => ok(lcg(x) + clamp(x)))!
  println("${list.len(many)} ${list.fold(many, 0, (a, y) => a * 31 + y)}")
  for k in 0..<3 {
    println(show(fan.map(list.range(0, k), (x) => ok(x * x))))
  }
}
"#;

#[test]
fn the_gpu_answers_what_the_cpu_answers() {
    if !asked() {
        return;
    }
    let cpu = almide(EDGES, &["run", "m.almd"], &[]);
    assert_eq!(cpu.code, Some(0), "{}", cpu.stderr);
    let gpu = almide(EDGES, &["run", "m.almd", "--gpu"], &[("ALMIDE_DBG_FAN", "1")]);
    assert_eq!(gpu.stdout, cpu.stdout, "{}", gpu.stderr);
    assert_eq!(gpu.code, cpu.code, "{}", gpu.stderr);
    assert!(gpu.stderr.contains("[fan-dbg] fan.map: 200000 elements on "), "the device ran the map: {}", gpu.stderr);
    assert!(!gpu.stderr.contains("runs on the CPU"), "every site was offered and served: {}", gpu.stderr);
}

#[test]
fn a_machine_with_no_adapter_says_so_once_and_answers_the_same() {
    if !asked() {
        return;
    }
    let cpu = almide(EDGES, &["run", "m.almd"], &[]);
    let none = almide(EDGES, &["run", "m.almd", "--gpu"], &[("WGPU_BACKEND", "dx12"), ("ALMIDE_DBG_FAN", "1")]);
    assert_eq!((none.code, &none.stdout), (cpu.code, &cpu.stdout), "{}", none.stderr);
    assert_eq!(none.stderr.matches("warning: --gpu: no GPU adapter").count(), 1, "{}", none.stderr);
    assert!(!none.stderr.contains("elements on "), "{}", none.stderr);
}

#[test]
fn a_list_longer_than_one_dispatch_is_sent_in_parts() {
    if !asked() {
        return;
    }
    let src = r#"effect fn main() -> Unit = {
  let ys = fan.map(list.range(-7, 4194240), (x) => ok(x * 6364136223846793005 + 11))!
  println("${list.len(ys)} ${list.fold(ys, 0, (a, y) => a * 31 + y)} ${list.get(ys, 4194239)} ${list.get(ys, 4194240)}")
}
"#;
    let cpu = almide(src, &["run", "m.almd"], &[]);
    let gpu = almide(src, &["run", "m.almd", "--gpu"], &[("ALMIDE_DBG_FAN", "1")]);
    assert_eq!((gpu.code, &gpu.stdout), (Some(0), &cpu.stdout), "{}", gpu.stderr);
    assert!(cpu.stdout.starts_with("4194247 "), "{}{}", cpu.stdout, cpu.stderr);
    for part in ["4194240", "7"] {
        assert!(gpu.stderr.contains(&format!("[fan-dbg] fan.map: {part} elements on ")), "{part}: {}", gpu.stderr);
    }
}

const REFUSED: &str = r#"fn half(x: Int) -> Int = x / 2

fn down(x: Int) -> Int = if x <= 0 then 0 else down(x - 1)

fn odd(x: Int) -> Result[Int, String] = if x == 3 then err("three") else ok(x)

fn show(r: Result[List[Int], String]) -> String = "${r}"

effect fn main() -> Unit = {
  let k = 7
  let xs = [1, 2, 3]
  println(show(fan.map(xs, (x) => ok(half(x)))))
  println(show(fan.map(xs, (x) => ok(down(x)))))
  println(show(fan.map(xs, (x) => odd(x))))
  println(show(fan.map(xs, (x) => ok(x + k))))
  println(show(fan.map(["a", "bb"], (s) => ok(string.len(s)))))
}
"#;

const REASONS: [&str; 5] = [
    "`/` or `%` on Int",
    "`down` is recursive",
    "the callback can return an error",
    "a variable bound outside the function",
    "only `List[Int]` is offered",
];

#[test]
fn every_site_the_gpu_cannot_take_is_named_with_its_reason() {
    let check = almide(REFUSED, &["check", "m.almd", "--gpu"], &[]);
    assert_eq!(check.code, Some(0), "a refusal is a warning: {}", check.stderr);
    for (reason, line) in REASONS.iter().zip(12..) {
        let warned = format!("--> m.almd:{line}:");
        let at = check.stderr.find(reason).unwrap_or_else(|| panic!("{reason}: {}", check.stderr));
        assert!(check.stderr[at..].lines().nth(1).is_some_and(|l| l.contains(&warned)), "{reason} at {warned}: {}", check.stderr);
    }
    assert_eq!(check.stderr.matches("runs on the CPU, not the GPU").count(), REASONS.len(), "{}", check.stderr);
    assert!(!almide(REFUSED, &["check", "m.almd"], &[]).stderr.contains("GPU"), "without --gpu nothing is said");
}

#[test]
fn a_program_with_no_site_for_the_gpu_builds_without_it_and_runs_the_same() {
    let cpu = almide(REFUSED, &["run", "m.almd"], &[]);
    let gpu = almide(REFUSED, &["run", "m.almd", "--gpu"], &[]);
    assert_eq!(cpu.code, Some(0), "{}", cpu.stderr);
    assert_eq!((gpu.code, &gpu.stdout), (cpu.code, &cpu.stdout), "{}", gpu.stderr);
    assert!(!gpu.stderr.contains("warning: --gpu:"), "no device was opened: {}", gpu.stderr);
}

#[test]
fn a_fan_min_the_writer_did_not_spell_as_a_map_is_not_named() {
    let src = "import env\n\neffect fn main() -> Unit = {\n  let r = fan.min(duration.s(5)) { ok(1), ok(2) }\n  println(\"${r ?? 0}\")\n}\n";
    let check = almide(src, &["check", "m.almd", "--gpu"], &[]);
    assert!(!check.stderr.contains("fan.map"), "{}", check.stderr);
}

#[test]
fn on_wasm_the_flag_says_it_has_no_effect() {
    let src = "effect fn main() -> Unit = {\n  let ys = fan.map([1, 2], (x) => ok(x * 3))!\n  println(\"${ys}\")\n}\n";
    let wasm = almide(src, &["run", "m.almd", "--target", "wasm", "--gpu"], &[]);
    assert_eq!((wasm.code, wasm.stdout.as_str()), (Some(0), "[3, 6]\n"), "{}", wasm.stderr);
    assert!(wasm.stderr.contains("--gpu has no effect on --target wasm"), "{}", wasm.stderr);
}
