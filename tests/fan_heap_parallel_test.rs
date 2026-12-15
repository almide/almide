use std::process::Command;

const SOURCE: &str = r#"fn spin(seed: Int) -> Int = list.range(0, 200000) |> list.fold(seed, (a, i) => (a * 31 + i) % 1000003)

effect fn label(prefix: String, xs: List[String]) -> List[String] =
  fan.map(xs, (x) => ok(prefix + x + int.to_string(spin(string.len(x)))))!

effect fn main() -> Unit = {
  let words = ["alpha", "be", "gamma", "", "delta"]
  let tag = "t:"
  let shared = ["s1", "s3"]
  let a = fan.map(words, (w) => ok(tag + string.to_upper(w)))!
  let b = fan.map(list.range(0, 4), (i) => ok(list.map(shared, (s) => s + int.to_string(i))))!
  let c = fan.map(list.range(0, 3), (i) => ok(map.set(map.new(), "k${i}", i * 2)))!
  let d = fan.map([3, 1, 3], (i) => ok(set.from_list([i, i + 1])))!
  let e = fan.map(words, (w) => ok(if w == "" then err("empty") else ok(string.len(w))))!
  let f = fan {
    list.map(words, (w) => w + "!")
  }
  println("${a}")
  println("${b}")
  println("${c}")
  println("${d}")
  println("${e}")
  println("${f}")
  println("${label("p-", words)!}")
}
"#;

fn almide(args: &[&str], file: &std::path::Path, env: Option<(&str, &str)>) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    match args.split_first() {
        Some((&"run", rest)) => c.arg("run").arg(file).args(rest),
        _ => c.arg(file).args(args),
    };
    if let Some((k, v)) = env {
        c.env(k, v);
    }
    let out = c.output().expect("almide");
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn heap_shaped_fans_route_to_the_parallel_runtime_and_print_what_the_sequential_run_prints() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("fan_heap.almd");
    std::fs::write(&file, SOURCE).expect("source");
    let rust = almide(&["--target", "rust"], &file, None);
    let body = rust.split("pub fn label").nth(1).expect("label is emitted");
    assert_eq!(body.matches("almide_rt_fan_map_par(").count(), 6, "every fan.map routes parallel:\n{body}");
    assert!(!body.contains("almide_rt_fan_map("), "a fan.map stayed sequential:\n{body}");
    assert!(body.contains("almide_rt_list_par_map("), "the fan block's list.map routes parallel");
    let parallel = almide(&["run"], &file, None);
    let sequential = almide(&["run"], &file, Some(("ALMIDE_FAN_SEQUENTIAL", "1")));
    let wasm = almide(&["run", "--target", "wasm"], &file, None);
    assert_eq!(parallel, sequential, "parallel vs sequential");
    assert_eq!(parallel, wasm, "native vs wasm");
}

const ROW_KERNEL: &str = r#"fn row(v: List[Float], n: Int, i: Int) -> Float = {
  var s = 0.0
  var j = 0
  while j < n { s = s + v[j] * float.from(i + j); j = j + 1 }
  s
}

fn grow(v: List[Float], i: Int) -> Float = {
  var w = v
  w = w + [float.from(i)]
  list.len(w) |> float.from
}

effect fn rows(v: List[Float], n: Int) -> List[Float] =
  fan { list.map(list.range(0, n), (i) => row(v, n, i)) }

effect fn grown(v: List[Float], n: Int) -> List[Float] =
  fan { list.map(list.range(0, n), (i) => grow(v, i)) }

effect fn main() -> Unit = {
  let v = list.map(list.range(0, 64), (i) => float.from(i) * 0.5)
  println("${rows(v, 64)!}")
  println("${grown(v, 4)!}")
}
"#;

#[test]
fn a_scalar_loop_beside_a_heap_parameter_routes_parallel_and_a_heap_local_write_does_not() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("fan_row.almd");
    std::fs::write(&file, ROW_KERNEL).expect("source");
    let rust = almide(&["--target", "rust"], &file, None);
    let body = |name: &str| rust.split(&format!("pub fn {name}(")).nth(1).and_then(|b| b.split("\npub fn ").next()).expect("emitted").to_string();
    assert!(body("rows").contains("almide_rt_list_par_map("), "the scalar-local kernel routes parallel:\n{}", body("rows"));
    assert!(!body("grown").contains("almide_rt_list_par_map("), "a heap local write stays sequential:\n{}", body("grown"));
    let parallel = almide(&["run"], &file, None);
    let sequential = almide(&["run"], &file, Some(("ALMIDE_FAN_SEQUENTIAL", "1")));
    let wasm = almide(&["run", "--target", "wasm"], &file, None);
    assert_eq!(parallel, sequential, "parallel vs sequential");
    assert_eq!(parallel, wasm, "native vs wasm");
}
