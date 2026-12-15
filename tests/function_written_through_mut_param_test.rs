use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    let emitted = Command::new(bin).args(["emit", source]).env("ALMIDE_CERTIFY_OWNERSHIP", "fail").current_dir(dir).output().unwrap();
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

fn prints_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

#[test]
fn an_assignment() {
    prints_everywhere(
        r#"fn set(mut f: () -> Int) -> Unit = {
  f = () => 50
}
effect fn main() -> Unit = {
  var f = () => 1
  set(f)
  println("${f()}")
}
"#,
        "50\n",
    );
}

#[test]
fn a_call_before_and_after_the_return() {
    prints_everywhere(
        r#"fn set(mut f: () -> Int) -> Int = {
  f = () => 50
  f()
}
effect fn main() -> Unit = {
  var f = () => 1
  let a = set(f)
  println("${a} ${f()}")
}
"#,
        "50 50\n",
    );
}

#[test]
fn an_annotated_variable() {
    prints_everywhere(
        r#"fn set(mut f: () -> Int) -> Int = {
  f = () => 50
  f()
}
effect fn main() -> Unit = {
  var f: () -> Int = () => 1
  let a = set(f)
  println("${a} ${f()}")
}
"#,
        "50 50\n",
    );
}

#[test]
fn a_function_with_a_parameter() {
    prints_everywhere(
        r#"fn set(mut f: (Int) -> Int) -> Int = {
  f = (x) => x * 2
  f(4)
}
effect fn main() -> Unit = {
  var f = (x: Int) => x
  let a = set(f)
  println("${a} ${f(5)}")
}
"#,
        "8 10\n",
    );
}

#[test]
fn a_captured_value() {
    prints_everywhere(
        r#"fn set(mut f: () -> Int, k: Int) -> Int = {
  f = () => k
  0
}
effect fn main() -> Unit = {
  let j = 3
  var f = () => j
  let a = set(f, 9)
  println("${a} ${f()}")
}
"#,
        "0 9\n",
    );
}

#[test]
fn two_calls_in_a_row_on_a_string_function() {
    prints_everywhere(
        r#"fn set(mut f: (String) -> String, s: String) -> Unit = {
  f = (x) => x + s
}
effect fn main() -> Unit = {
  var f = (x: String) => x
  set(f, "!")
  set(f, "?")
  println(f("a"))
}
"#,
        "a?\n",
    );
}

#[test]
fn beside_another_mut_parameter() {
    prints_everywhere(
        r#"fn set(mut f: () -> Int, mut n: Int) -> Int = {
  f = () => 50
  n = 2
  f()
}
effect fn main() -> Unit = {
  var f = () => 1
  var n = 1
  let a = set(f, n)
  println("${a} ${f()} ${n}")
}
"#,
        "50 50 2\n",
    );
}

#[test]
fn two_functions_swapped() {
    prints_everywhere(
        r#"fn sw(mut f: () -> Int, mut g: () -> Int) -> Unit = {
  let t = f
  f = g
  g = t
}
effect fn main() -> Unit = {
  var f = () => 1
  var g = () => 2
  sw(f, g)
  println("${f()} ${g()}")
}
"#,
        "2 1\n",
    );
}

#[test]
fn through_two_calls() {
    prints_everywhere(
        r#"fn set(mut f: () -> Int) -> Unit = {
  f = () => 50
}
fn outer(mut f: () -> Int) -> Unit = set(f)
effect fn main() -> Unit = {
  var f = () => 1
  outer(f)
  println("${f()}")
}
"#,
        "50\n",
    );
}

#[test]
fn in_a_record_field() {
    prints_everywhere(
        r#"type H = { cb: () -> Int }
fn set(mut h: H) -> Int = {
  h.cb = () => 50
  h.cb()
}
effect fn main() -> Unit = {
  var h = H { cb: () => 1 }
  let a = set(h)
  println("${a} ${h.cb()}")
}
"#,
        "50 50\n",
    );
}

#[test]
fn in_a_list() {
    prints_everywhere(
        r#"fn set(mut h: List[() -> Int]) -> Int = {
  h[0] = () => 50
  h[0]()
}
effect fn main() -> Unit = {
  var h: List[() -> Int] = [() => 1]
  let a = set(h)
  println("${a} ${h[0]()}")
}
"#,
        "50 50\n",
    );
}
